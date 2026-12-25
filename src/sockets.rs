//! Connections that stay open, so that a server can tell a page something at any time. Scripts know
//! them as `WebSocket`, or as `EventSource` if only the server can talk. [`Gate::connect`] and
//! [`Gate::listen`] decide whether a page may have one.

use std::collections::HashMap;
use std::future::pending;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use aws_lc_rs::digest;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{StatusCode, Upgraded};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Notify, oneshot};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::error::{Error, ProtocolError};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Message, Role, WebSocketConfig};

use crate::net::{MAX_BODY, cause, lock};
use crate::policy::{Asker, Gate, words};
use crate::wire::{
    Connect, Goodbye, Listen, MOST_UNHEARD, MOST_UNSENT, SocketMessage, SocketNews, ToPage,
};

/// How many connections a page can have, which is about what other browsers allow.
const MOST_LINES: usize = 200;
/// How long a server has to agree to the end of a connection.
const CLOSING_PATIENCE: Duration = Duration::from_secs(10);
/// How long to stay for the last words of a connection that nobody needs any more.
const LEAVING_PATIENCE: Duration = Duration::from_secs(2);
/// The page is told how much has been sent after about this many bytes.
const PART: usize = 64 << 10;
/// How much a page that only listens gets at once. This can be hundreds of messages.
const HEARD_PART: usize = 16 << 10;

/// The connections of one page.
pub struct Sockets {
    to: mpsc::Sender<ToPage>,
    lines: Mutex<Lines>,
}

#[derive(Default)]
struct Lines {
    open: HashMap<u32, Line>,
    /// Whether the user has gone on to another page. This one stands still until they come back, so
    /// it cannot answer its servers.
    is_hidden: bool,
    /// The connections that the page has lost while it was hidden. It gets to know that later.
    lost: Vec<u32>,
}

/// The page's end of a connection. The connection ends when this is dropped.
struct Line {
    orders: UnboundedSender<Order>,
    load: Arc<Load>,
    _stays: oneshot::Sender<()>,
}

/// The other end of a [`Line`].
struct Duty {
    orders: UnboundedReceiver<Order>,
    load: Arc<Load>,
    /// Gives an error when the page no longer needs the connection.
    is_gone: oneshot::Receiver<()>,
}

enum Order {
    Say(SocketMessage),
    Close(Goodbye),
}

/// How much is waiting at either end of a connection.
struct Load {
    /// What the page has said and the server has not got yet.
    unsent: AtomicUsize,
    /// What the server has said and the page has not dealt with yet.
    unheard: Backlog,
}

/// How many bytes from a server a page has not dealt with yet. The server has to wait if this is too
/// much.
pub struct Backlog {
    most: usize,
    bytes: AtomicUsize,
    has_room: Notify,
}

impl Backlog {
    pub fn new(most: usize) -> Self {
        Self {
            most,
            bytes: AtomicUsize::new(0),
            has_room: Notify::new(),
        }
    }

    /// Waits until the page is no longer too far behind.
    pub async fn room(&self) {
        while self.bytes.load(Ordering::Acquire) >= self.most {
            self.has_room.notified().await;
        }
    }

    pub fn add(&self, bytes: usize) {
        self.bytes.fetch_add(bytes, Ordering::AcqRel);
    }

    /// The page has dealt with this much.
    pub fn done(&self, bytes: usize) {
        let less = |waiting: usize| Some(waiting.saturating_sub(bytes));
        let _ = self
            .bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, less);
        self.has_room.notify_one();
    }
}

/// How a connection has ended.
struct End {
    news: SocketNews,
    /// What the server has done wrong, if it should know.
    complaint: Option<CloseCode>,
}

impl End {
    fn lost(reason: impl Into<String>) -> Self {
        Self {
            news: SocketNews::Lost(reason.into()),
            complaint: None,
        }
    }
}

impl Sockets {
    pub fn new(to: mpsc::Sender<ToPage>) -> Arc<Self> {
        Arc::new(Self {
            to,
            lines: Mutex::default(),
        })
    }

    fn tell(&self, id: u32, news: SocketNews) {
        // A page that has ended does not need to know.
        let _ = self.to.send(ToPage::Socket { id, news });
    }

    /// Notes down a new connection, unless the page cannot have one now.
    fn begin(&self, id: u32) -> Option<Duty> {
        let mut lines = lock(&self.lines);
        if lines.is_hidden {
            lines.lost.push(id);
            return None;
        }
        if lines.open.len() >= MOST_LINES {
            let problem = "the page has too many connections";
            self.tell(id, SocketNews::Lost(problem.into()));
            return None;
        }
        let (sender, orders) = unbounded_channel();
        let (stays, is_gone) = oneshot::channel();
        let load = Arc::new(Load {
            unsent: AtomicUsize::new(0),
            unheard: Backlog::new(MOST_UNHEARD),
        });
        let line = Line {
            orders: sender,
            load: load.clone(),
            _stays: stays,
        };
        lines.open.insert(id, line);
        Some(Duty {
            orders,
            load,
            is_gone,
        })
    }

    /// Opens a connection on which only the server can talk. It lasts until one side has enough, and
    /// it is up to the page to ask for another one.
    pub fn listen(self: &Arc<Self>, gate: Arc<Gate>, asker: Asker, wish: Listen, on: &Handle) {
        let id = wish.id;
        let Some(Duty { load, is_gone, .. }) = self.begin(id) else {
            return;
        };
        let sockets = self.clone();
        on.spawn(async move {
            let listen = async {
                let (mut answer, url) = match gate.listen(&asker, &wish).await {
                    Ok(answer) => answer,
                    Err(problem) => return problem,
                };
                sockets.tell(id, SocketNews::Open(url.into()));
                loop {
                    load.unheard.room().await;
                    let bytes = match answer.chunk().await {
                        Ok(Some(bytes)) => bytes,
                        Ok(None) => return SocketNews::Closed(Goodbye::default()),
                        Err(error) => return SocketNews::Lost(cause(&error)),
                    };
                    for part in bytes.chunks(HEARD_PART) {
                        let part = SocketMessage::Bytes(part.to_vec());
                        load.unheard.add(part.weight());
                        sockets.tell(id, SocketNews::Message(part));
                    }
                }
            };
            tokio::select! {
                news = listen => sockets.end(id, news),
                _ = is_gone => {}
            }
        });
    }

    pub fn connect(self: &Arc<Self>, gate: Arc<Gate>, asker: Asker, wish: Connect, on: &Handle) {
        let id = wish.id;
        let Some(duty) = self.begin(id) else {
            return;
        };
        let Duty {
            orders,
            load,
            mut is_gone,
        } = duty;
        let sockets = self.clone();
        on.spawn(async move {
            let opened = tokio::select! {
                opened = gate.connect(&asker, &wish) => opened,
                _ = &mut is_gone => return,
            };
            let (connection, protocol) = match opened {
                Ok(opened) => opened,
                Err(problem) => return sockets.end(id, SocketNews::Lost(problem)),
            };
            let config = WebSocketConfig::default()
                .read_buffer_size(16 << 10)
                .max_message_size(Some(MAX_BODY))
                .max_frame_size(Some(MAX_BODY));
            let role = Role::Client;
            let mut socket = WebSocketStream::from_raw_socket(connection, role, Some(config)).await;
            sockets.tell(id, SocketNews::Open(protocol));
            let tell = |news| sockets.tell(id, news);
            let complaint = tokio::select! {
                end = talk(&mut socket, orders, &load, tell) => {
                    sockets.end(id, end.news);
                    end.complaint
                }
                _ = is_gone => Some(CloseCode::Away),
            };
            let leave = async {
                if let Some(code) = complaint {
                    let reason = "".into();
                    let _ = socket.close(Some(CloseFrame { code, reason })).await;
                }
                // Servers like to be the ones who end it.
                while let Some(Ok(_)) = socket.next().await {}
            };
            let _ = timeout(LEAVING_PATIENCE, leave).await;
        });
    }

    /// Tells the page about the end of a connection, unless it has given up on it before.
    fn end(&self, id: u32, news: SocketNews) {
        if lock(&self.lines).open.remove(&id).is_some() {
            self.tell(id, news);
        }
    }

    pub fn transmit(&self, id: u32, message: SocketMessage) {
        let mut lines = lock(&self.lines);
        let Some(line) = lines.open.get(&id) else {
            return;
        };
        let weight = message.weight();
        let unsent = line.load.unsent.fetch_add(weight, Ordering::AcqRel);
        // The page's own process also takes care of this, but it may have been taken over.
        if unsent.saturating_add(weight) > 2 * MOST_UNSENT {
            lines.open.remove(&id);
            return self.tell(id, SocketNews::Lost("the page sends too much".into()));
        }
        // This only fails when the connection has just ended.
        let _ = line.orders.send(Order::Say(message));
    }

    pub fn heard(&self, id: u32, bytes: usize) {
        if let Some(line) = lock(&self.lines).open.get(&id) {
            line.load.unheard.done(bytes);
        }
    }

    pub fn hang_up(&self, id: u32, goodbye: Option<Goodbye>) {
        let mut lines = lock(&self.lines);
        match goodbye {
            Some(goodbye) => {
                if let Some(line) = lines.open.get(&id) {
                    let _ = line.orders.send(Order::Close(goodbye));
                }
            }
            None => {
                lines.open.remove(&id);
                lines.lost.retain(|lost| *lost != id);
            }
        }
    }

    /// A page that nobody looks at loses its connections. When the user comes back, it gets to know
    /// and can open new ones.
    pub fn set_shown(&self, is_shown: bool) {
        let mut lines = lock(&self.lines);
        lines.is_hidden = !is_shown;
        if is_shown {
            for id in std::mem::take(&mut lines.lost) {
                self.tell(id, SocketNews::Lost("the page was not on screen".into()));
            }
        } else {
            let mut lost: Vec<_> = lines.open.drain().map(|(id, _)| id).collect();
            lost.sort_unstable();
            lines.lost.append(&mut lost);
        }
    }
}

/// Passes messages on in both directions until the connection ends.
async fn talk(
    socket: &mut WebSocketStream<Upgraded>,
    mut orders: UnboundedReceiver<Order>,
    load: &Load,
    tell: impl Fn(SocketNews),
) -> End {
    let (mut sink, mut stream) = socket.split();
    let listen = async {
        loop {
            load.unheard.room().await;
            let message = match stream.next().await {
                Some(Ok(Message::Text(text))) => SocketMessage::Text(text.to_string()),
                Some(Ok(Message::Binary(bytes))) => SocketMessage::Bytes(bytes.into()),
                Some(Ok(Message::Close(goodbye))) => {
                    let goodbye = goodbye.map(|goodbye| Goodbye {
                        code: Some(goodbye.code.into()),
                        reason: goodbye.reason.to_string(),
                    });
                    return End {
                        news: SocketNews::Closed(goodbye.unwrap_or_default()),
                        complaint: None,
                    };
                }
                // The library answers the server's questions whether anybody is there.
                Some(Ok(_)) => continue,
                Some(Err(error)) => return explain(&error),
                None => return End::lost("the connection was lost"),
            };
            load.unheard.add(message.weight());
            tell(SocketNews::Message(message));
        }
    };
    let speak = async {
        while let Some(first) = orders.recv().await {
            let mut next = Some(first);
            let (mut bytes, mut weight) = (0, 0);
            let mut goodbye = None;
            while let Some(order) = next.take() {
                let message = match order {
                    Order::Say(message) => message,
                    Order::Close(end) => {
                        goodbye = Some(end);
                        break;
                    }
                };
                bytes += message.len();
                weight += message.weight();
                let message = match message {
                    SocketMessage::Text(text) => Message::Text(text.into()),
                    SocketMessage::Bytes(bytes) => Message::Binary(bytes.into()),
                };
                sink.feed(message).await?;
                if bytes < PART {
                    next = orders.try_recv().ok();
                }
            }
            sink.flush().await?;
            load.unsent.fetch_sub(weight, Ordering::AcqRel);
            if bytes > 0 {
                tell(SocketNews::Sent(bytes));
            }
            if let Some(Goodbye { code, reason }) = goodbye {
                let frame = code.map(|code| CloseFrame {
                    code: code.into(),
                    reason: reason.into(),
                });
                sink.send(Message::Close(frame)).await?;
                sleep(CLOSING_PATIENCE).await;
                return Ok::<_, Error>(End::lost("the server did not agree to the end"));
            }
        }
        pending().await
    };
    let speak = async {
        match speak.await {
            Ok(end) => end,
            // What the server has said last explains this better, if it has said something.
            Err(_) => pending().await,
        }
    };
    tokio::select! {
        end = listen => end,
        end = speak => end,
    }
}

/// What it means when a connection fails.
fn explain(error: &Error) -> End {
    let complaint = match error {
        Error::Protocol(ProtocolError::ResetWithoutClosingHandshake) | Error::Io(_) => {
            return End::lost("the connection was lost");
        }
        Error::Protocol(_) => Some(CloseCode::Protocol),
        Error::Utf8(_) => Some(CloseCode::Invalid),
        Error::Capacity(_) => Some(CloseCode::Size),
        _ => None,
    };
    End {
        complaint,
        ..End::lost(error.to_string())
    }
}

/// How a request turns into a connection that stays open. Both sides have to show that they mean the
/// same by that, so that pages cannot talk to servers that know nothing of it.
pub struct Handshake<'a> {
    protocols: &'a [String],
    key: String,
}

impl<'a> Handshake<'a> {
    pub fn new(protocols: &'a [String]) -> Result<Self, String> {
        let mut key = [0; 16];
        getrandom::fill(&mut key).map_err(|error| error.to_string())?;
        Ok(Self {
            protocols,
            key: BASE64.encode(key),
        })
    }

    /// What a server says if it has understood the request.
    fn proof(&self) -> String {
        const SUFFIX: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
        let text = format!("{}{SUFFIX}", self.key);
        let digest = digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, text.as_bytes());
        BASE64.encode(digest)
    }

    pub fn ask(&self, headers: &mut HeaderMap) -> Result<(), String> {
        let text = |text: &str| HeaderValue::from_str(text).map_err(|error| error.to_string());
        headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
        headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        headers.insert(
            header::SEC_WEBSOCKET_VERSION,
            HeaderValue::from_static("13"),
        );
        headers.insert(header::SEC_WEBSOCKET_KEY, text(&self.key)?);
        if !self.protocols.is_empty() {
            let protocols = text(&self.protocols.join(", "))?;
            headers.insert(header::SEC_WEBSOCKET_PROTOCOL, protocols);
        }
        for (name, value) in [
            (header::PRAGMA, "no-cache"),
            (header::CACHE_CONTROL, "no-cache"),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        Ok(())
    }

    /// Whether the server has agreed, and to which protocol.
    pub fn check(&self, status: StatusCode, headers: &HeaderMap) -> Result<String, String> {
        if status != StatusCode::SWITCHING_PROTOCOLS {
            return Err(format!("the server answered {status}"));
        }
        let says = |name, word: &str| {
            let words = words(headers, &name);
            words.iter().any(|said| said.eq_ignore_ascii_case(word))
        };
        let proof = headers.get(header::SEC_WEBSOCKET_ACCEPT);
        if !says(header::CONNECTION, "upgrade")
            || !says(header::UPGRADE, "websocket")
            || proof.is_none_or(|proof| proof.as_bytes() != self.proof().as_bytes())
        {
            return Err("the server has not understood the request".into());
        }
        if headers.contains_key(header::SEC_WEBSOCKET_EXTENSIONS) {
            return Err("the server wants something that it was not offered".into());
        }
        match words(headers, &header::SEC_WEBSOCKET_PROTOCOL).as_slice() {
            [] if self.protocols.is_empty() => Ok(String::new()),
            [] => Err("the server knows none of the page's protocols".into()),
            [chosen] if self.protocols.contains(chosen) => Ok(chosen.clone()),
            _ => Err("the server has chosen a protocol that it was not offered".into()),
        }
    }
}

#[cfg(test)]
pub mod tests;
