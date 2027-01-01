//! What the threads of a page do with news that all of them can get.

use rquickjs::{ArrayBuffer, Ctx, IntoJs, Result, Value};

use super::crew::{News, Parcel, Word, lock};
use super::crypto;
use super::engine::{Delivered, Engine};
use super::stream::Item;
use crate::wire::{
    Answer, FromPage, Goodbye, MOST_UNHEARD, More, SocketMessage, SocketNews, ToPage,
};

/// News that only the page itself can use.
pub enum Rest {
    /// A stylesheet or image, by its address, and whether it is of any use.
    Part(String, bool),
    Message(ToPage),
}

impl Engine {
    /// Tells scripts about what others have done, and gives back what is not about that.
    pub fn hear(&self, news: News) -> Option<Rest> {
        match news {
            News::Crew(Word::Read(url, kind, is_good)) => {
                self.shared.readers.count(kind);
                lock(&self.shared.outbox.parts).insert(url.clone(), Some(is_good));
                return Some(Rest::Part(url, is_good));
            }
            News::Crew(word) => {
                if let Word::Calculated(..) = word {
                    self.shared.calculator.count();
                }
                self.call::<_, ()>("heed", |ctx| word_values(ctx, word));
            }
            News::Ocelot(ToPage::Answer { id, result }) => match self.shared.answer(id, result) {
                Delivered::Script(result) => {
                    self.call::<_, ()>("answered", |ctx| answer_values(ctx, id, result));
                }
                Delivered::Module => {
                    self.call::<_, ()>("modules", |_| Ok(Vec::new()));
                }
                Delivered::Nothing(url) => return Some(Rest::Part(url, false)),
                Delivered::Later | Delivered::Nobody => {}
            },
            News::Ocelot(ToPage::More { id, more }) => {
                if self.shared.takes(id, &more) {
                    let tell =
                        |more| self.call::<_, ()>("arriving", |ctx| more_values(ctx, id, more));
                    if tell(more).is_none() {
                        // Nobody should take an answer with a hole for a good one.
                        self.shared.cancel(id);
                        tell(More::Lost("there is no room for it".into()));
                    }
                }
            }
            News::Ocelot(ToPage::Socket { id, news }) => self.hear_server(id, news),
            News::Ocelot(ToPage::Sent { id, bytes }) => {
                self.call::<_, ()>("sending", |ctx| {
                    Ok(vec![id.into_js(ctx)?, (bytes as f64).into_js(ctx)?])
                });
            }
            News::Ocelot(message) => return Some(Rest::Message(message)),
        }
        None
    }

    /// Tells scripts what has happened to a connection, and the server's side that there is room for
    /// more once they have dealt with it.
    fn hear_server(&self, id: u32, news: SocketNews) {
        let tell = |news| {
            self.call::<_, ()>("hear", |ctx| socket_values(ctx, id, news));
        };
        let lines = &self.shared.lines;
        let SocketNews::Message(message) = news else {
            if !matches!(news, SocketNews::Open(_) | SocketNews::Sent(_)) {
                lines.borrow_mut().remove(&id);
            }
            return tell(news);
        };
        let weight = message.weight();
        let stream = lines
            .borrow_mut()
            .get_mut(&id)
            .and_then(|line| line.stream.take());
        match (stream, message) {
            (Some(mut stream), SocketMessage::Bytes(bytes)) => {
                for item in stream.read(&bytes) {
                    self.call::<_, ()>("hear", |ctx| item_values(ctx, id, item));
                }
                if stream.is_too_long() {
                    let goodbye = None;
                    self.shared.outbox.send(&FromPage::HangUp { id, goodbye });
                    lines.borrow_mut().remove(&id);
                    self.shared.outbox.crew.forget_request(id);
                    return tell(SocketNews::Refused("a message is too long".into()));
                }
                // The page may have closed the connection by now.
                if let Some(line) = lines.borrow_mut().get_mut(&id) {
                    line.stream = Some(stream);
                }
            }
            (_, message) => tell(SocketNews::Message(message)),
        }
        if let Some(line) = lines.borrow_mut().get_mut(&id) {
            line.heard += weight;
            // There is no need to do this for each small message.
            if line.heard >= MOST_UNHEARD / 4 {
                let bytes = std::mem::take(&mut line.heard);
                self.shared.outbox.send(&FromPage::Heard { id, bytes });
            }
        }
    }
}

/// What another thread has said, as the web's interfaces get it.
fn word_values<'js>(ctx: &Ctx<'js>, word: Word) -> Result<Vec<Value<'js>>> {
    let start = |kind: &str, who: u32| Ok(vec![kind.into_js(ctx)?, who.into_js(ctx)?]);
    let with = |mut values: Vec<Value<'js>>, parcel: Parcel| {
        let Parcel { text, bytes, ports } = parcel;
        values.push(text.into_js(ctx)?);
        values.push(ArrayBuffer::new(ctx.clone(), bytes)?.into_js(ctx)?);
        values.push(ports.into_js(ctx)?);
        Ok(values)
    };
    match word {
        Word::Worker(worker, parcel) => with(start("worker", worker)?, parcel),
        Word::Boss(parcel) => with(start("boss", 0)?, parcel),
        Word::Port(port, parcel) => with(start("port", port)?, parcel),
        Word::Channel(name, parcel) => {
            with(vec!["channel".into_js(ctx)?, name.into_js(ctx)?], parcel)
        }
        Word::Problem(worker, problem) => {
            let mut values = start("problem", worker)?;
            values.push(problem.into_js(ctx)?);
            Ok(values)
        }
        Word::Failed(worker, problem) => {
            let mut values = start("failed", worker)?;
            values.push(problem.into_js(ctx)?);
            Ok(values)
        }
        Word::Over(worker) => start("over", worker),
        // This is only for the page itself.
        Word::Read(..) => Ok(Vec::new()),
        Word::Calculated(id, answer) => {
            let mut values = start("calculated", id)?;
            values.push(crypto::values(ctx, answer)?);
            Ok(values)
        }
    }
}

/// What the web's interfaces are told about a connection that stays open.
fn socket_values<'js>(ctx: &Ctx<'js>, id: u32, news: SocketNews) -> Result<Vec<Value<'js>>> {
    let text = |text: &str| text.into_js(ctx);
    let mut values = vec![id.into_js(ctx)?];
    values.extend(match news {
        SocketNews::Open(protocol) => [text("open")?, text(&protocol)?].to_vec(),
        SocketNews::Message(SocketMessage::Text(message)) => {
            [text("message")?, text(&message)?].to_vec()
        }
        SocketNews::Message(SocketMessage::Bytes(bytes)) => {
            let bytes = ArrayBuffer::new(ctx.clone(), bytes)?.into_js(ctx)?;
            [text("message")?, bytes].to_vec()
        }
        SocketNews::Sent(bytes) => [text("sent")?, (bytes as f64).into_js(ctx)?].to_vec(),
        SocketNews::Closed(Goodbye { code, reason }) => {
            [text("closed")?, code.into_js(ctx)?, text(&reason)?].to_vec()
        }
        SocketNews::Lost(problem) => [text("lost")?, text(&problem)?].to_vec(),
        SocketNews::Refused(problem) => [text("refused")?, text(&problem)?].to_vec(),
    });
    Ok(values)
}

/// The same for what a server says on a connection where only it can talk.
fn item_values<'js>(ctx: &Ctx<'js>, id: u32, item: Item) -> Result<Vec<Value<'js>>> {
    let text = |text: &str| text.into_js(ctx);
    let mut values = vec![id.into_js(ctx)?];
    values.extend(match item {
        Item::Event { kind, data, id } => {
            [text("event")?, text(&id)?, text(&kind)?, text(&data)?].to_vec()
        }
        Item::Id(id) => [text("id")?, text(&id)?].to_vec(),
        Item::Retry(delay) => [text("retry")?, delay.into_js(ctx)?].to_vec(),
    });
    Ok(values)
}

/// What the rest of an answer looks like to the web's interfaces: a part of it, or nothing at the
/// end. An error comes after that.
fn more_values<'js>(ctx: &Ctx<'js>, id: u32, more: More) -> Result<Vec<Value<'js>>> {
    let id = id.into_js(ctx)?;
    let nothing = Value::new_null(ctx.clone());
    Ok(match more {
        // Scripts can keep these, so they count as their memory.
        More::Part(part) => vec![id, ArrayBuffer::new_copy(ctx.clone(), part)?.into_js(ctx)?],
        More::End => vec![id, nothing],
        More::Lost(error) => vec![id, nothing, error.into_js(ctx)?],
    })
}

/// What an answer looks like to the web's interfaces: an error, or its status, address, headers
/// and content, and whether that is all of it.
pub fn answer_values<'js>(
    ctx: &Ctx<'js>,
    id: u32,
    result: std::result::Result<Answer, String>,
) -> Result<Vec<Value<'js>>> {
    let id = id.into_js(ctx)?;
    match result {
        Err(error) => Ok(vec![id, error.into_js(ctx)?]),
        Ok(answer) => {
            let headers = answer.headers.into_iter();
            let headers: Vec<_> = headers.flat_map(|(name, value)| [name, value]).collect();
            Ok(vec![
                id,
                Value::new_null(ctx.clone()),
                answer.status.into_js(ctx)?,
                answer.url.into_js(ctx)?,
                headers.into_js(ctx)?,
                ArrayBuffer::new(ctx.clone(), answer.body)?.into_js(ctx)?,
                answer.is_whole.into_js(ctx)?,
            ])
        }
    }
}
