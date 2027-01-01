//! What only the page itself has, and not its workers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use blitz_dom::NodeId;
use blitz_traits::net::Body;
use rquickjs::{Ctx, Function, Object, Result};

use super::crew::{Parcel, lock};
use super::document::{self, Document, Entries, Id, Text};
use super::engine::{Shared, host_steps};
use super::styles;
use crate::forms;
use crate::page::Place;
use crate::refresh::{Next, Refresh};
use crate::wire::{self, FromPage, Glimpse, MAX_SENT, Post, Start, Store, ToPage, Window};

/// The page's part of the web's interfaces, which are one program in several files.
pub const WEB: &str = concat!(
    "(host) => { 'use strict';\n",
    include_str!("web/base.js"),
    include_str!("web/events.js"),
    include_str!("web/canvas.js"),
    include_str!("web/nodes.js"),
    include_str!("web/elements.js"),
    include_str!("web/styles.js"),
    include_str!("web/network.js"),
    include_str!("web/tools.js"),
    include_str!("web/crypto.js"),
    include_str!("web/programs.js"),
    include_str!("web/window.js"),
    include_str!("web/workers.js"),
    include_str!("web/database.js"),
    include_str!("web/frames.js"),
    include_str!("web/looks.js"),
    include_str!("web/dates.js"),
    include_str!("web/numbers.js"),
    include_str!("web/language.js"),
    include_str!("web/running.js"),
    "\n}"
);

pub struct Stage {
    pub shared: Rc<Shared>,
    pub page: RefCell<Document>,
    /// The field that the page wants the user to type in, or zero for none, if that is new.
    pub focus: Cell<Option<u64>>,
    /// Whether scripts want to do something before the page is drawn again.
    pub wants_frame: Cell<bool>,
    pub progress: Cell<Progress>,
    /// What the page wants to do by itself. Only the first time counts.
    pub refresh: RefCell<Option<Refresh>>,
}

/// How far the page has come with its scripts.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Progress {
    Starting,
    /// The styles are there, but no script of the page has run.
    Styled,
    /// All scripts that belong to the page from the start have run.
    Read,
    Loaded,
}

impl Stage {
    pub fn new(shared: Rc<Shared>, page: Document) -> Self {
        Self {
            shared,
            page: RefCell::new(page),
            focus: Cell::new(None),
            wants_frame: Cell::new(false),
            progress: Cell::new(Progress::Starting),
            refresh: RefCell::default(),
        }
    }

    /// Whether the page goes to another one before anyone can read it.
    pub fn leaves_at_once(&self) -> bool {
        let refresh = self.refresh.borrow().clone();
        refresh.is_some_and(|refresh| {
            let page = self.page.borrow();
            let next = Next::new(refresh, Place::of(page.doc.own_url()));
            next.is_some_and(|next| next.is_at_once())
        })
    }

    /// What addresses in the page are relative to.
    pub fn base(&self) -> String {
        self.page.borrow().doc.base_url().to_string()
    }
}

/// The window that the web's interfaces mean. They say which kind it is, and its number or name.
fn window(kind: &str, name: String) -> Window {
    match kind {
        "parent" => Window::Parent,
        "top" => Window::Top,
        "inside" => name.parse().map_or(Window::Own, |number| {
            Window::Inside(NodeId::from_u64(number))
        }),
        "other" => name.parse().map_or(Window::Own, Window::Other),
        "named" => Window::Named(name),
        "opened" => Window::Opened(name),
        "opener" => Window::Opener,
        _ => Window::Own,
    }
}

/// The words in which the web's interfaces learn about the page in another window: what it is and, if they
/// may know that, its address.
pub fn glimpse(glimpse: &Glimpse) -> [&str; 2] {
    match glimpse {
        Glimpse::Empty => ["empty", ""],
        Glimpse::Address(address) => ["address", address],
        Glimpse::Hidden => ["hidden", ""],
        Glimpse::Closed => ["closed", ""],
    }
}

/// What the web's interfaces need from the page.
pub fn define<'js>(
    ctx: &Ctx<'js>,
    host: &Object<'js>,
    stage: &Rc<Stage>,
    start: &Start,
) -> Result<()> {
    document::define(ctx, host, stage)?;
    styles::define(ctx, host, stage)?;
    let flat = |pairs: &[(String, String)]| {
        let pairs = pairs.iter().flat_map(|(name, value)| [name, value]);
        pairs.cloned().collect::<Vec<_>>()
    };
    host.set("url", &start.url)?;
    host.set("charset", start.markup.charset.name())?;
    host.set("referrer", &start.referrer)?;
    host.set("local", flat(&start.local))?;
    host.set("session", flat(&start.session))?;
    if let Some(framing) = &start.framing {
        host.set("frame_name", &framing.name)?;
        host.set("around", framing.around.clone())?;
        host.set("places", framing.places.clone())?;
        host.set("is_nobody", framing.is_nobody)?;
    }
    if let Some(opener) = &start.opener {
        host.set("window_name", &opener.name)?;
        host.set("opener", glimpse(&opener.glimpse).to_vec())?;
    }
    let is_part = start.markup.is_part;
    host_steps! { ctx, host, stage;
        cookies = |it| {
            it.shared.outbox.send(&FromPage::Cookies);
            it.shared.wait(|message| match message {
                ToPage::Cookies(cookies) => Ok(cookies),
                other => Err(other),
            })
            .unwrap_or_default()
        };
        set_cookie = |it, cookie: Text| it.shared.outbox.send(&FromPage::SetCookie(cookie.0));
        store = |it, is_lasting: bool, key: Option<Text>, value: Option<Text>| {
            it.shared.outbox.send(&FromPage::Store(Store {
                is_lasting,
                key: key.map(|key| key.0),
                value: value.map(|value| value.0),
            }));
        };
        say = |it, message: Text| it.shared.outbox.send(&FromPage::Say(message.0));
        ask = |it, question: Text, suggestion: Option<Text>| {
            it.shared.outbox.send(&FromPage::Ask {
                question: question.0,
                suggestion: suggestion.map(|text| text.0),
            });
            it.shared.wait(|message| match message {
                ToPage::Reply(reply) => Ok(reply),
                other => Err(other),
            })
            .flatten()
        };
        open = |it, url: Text, is_replacement: bool, kind: Text, name: Text| {
            it.shared.outbox.send(&FromPage::Open(wire::Open {
                url: url.0,
                form: None,
                is_replacement,
                window: window(&kind.0, name.0),
            }));
        };
        shut = |it, kind: Text, name: Text| {
            it.shared.outbox.send(&FromPage::Close(window(&kind.0, name.0)));
        };
        // Sends a message to another page.
        post = |it, kind: Text, name: Text, site: Text, parcel: Parcel| {
            if parcel.is_too_long() {
                it.shared.outbox.crew.close_ports(&parcel.ports);
                return it.shared.report("The message for another page is too long".into());
            }
            let ports = parcel.ports.clone();
            let message = FromPage::Post(Post {
                to: window(&kind.0, name.0),
                site: site.0,
                text: parcel.text,
                bytes: parcel.bytes,
                ports: parcel.ports,
            });
            it.shared.outbox.crew.send_away(&ports, &message);
        };
        fill_frame = |it, frame: Id, page: Option<Text>| {
            it.page.borrow_mut().fill_frame(frame, page.map(|page| page.0));
        };
        await_frame = |it, frame: Id| it.page.borrow_mut().await_frame(frame);
        // The name of the window that a link or the form of a button leads to.
        window_of = |it, link: Id| forms::window(&it.page.borrow().doc, link.0);
        send_form = |it, address: Text, form: Id, button: Id, entries: Entries, to: Text, name: Text| {
            let request = it.page.borrow().submission(&address.0, (form, button), &entries);
            let Some(request) = request else {
                return;
            };
            let body: Vec<u8> = match request.body {
                Body::Bytes(body) => body.into(),
                _ => Vec::new(),
            };
            if body.len() > MAX_SENT {
                let problem = "This form is too large to send".into();
                return it.shared.outbox.send(&FromPage::Say(problem));
            }
            it.shared.outbox.send(&FromPage::Open(wire::Open {
                url: request.url.into(),
                form: request.content_type.map(|kind| (kind, body)),
                is_replacement: false,
                window: window(&to.0, name.0),
            }));
        };
        pick_file = |it, field: Id| {
            let wish = it.page.borrow().file_wish(field);
            if let Some(wish) = wish {
                it.shared.outbox.send(&FromPage::Pick(wish));
            }
        };
        play = |it| it.shared.outbox.send(&FromPage::Play);
        refresh = |it, content: Text| {
            let page = it.page.borrow();
            let place = Place {
                page: page.doc.own_url(),
                base: page.doc.base_url(),
                charset: page.charset,
            };
            let mut refresh = it.refresh.borrow_mut();
            if refresh.is_none() {
                *refresh = Refresh::read(&content.0, place, is_part);
            }
        };
        add_entry = |it, entry: u32, url: Text, is_replacement: bool| {
            it.page.borrow_mut().change_address(&url.0);
            let url = url.0;
            it.shared.outbox.send(&FromPage::Entry { entry, url, is_replacement });
        };
        go = |it, steps: i32| it.shared.outbox.send(&FromPage::Go(steps));
        // The user has gone to an entry that is already there.
        change_address = |it, url: Text| it.page.borrow_mut().change_address(&url.0);
        base_url = |it| it.base();
        // What a canvas of the page shows.
        canvas = |it, id: Id, width: f64, height: f64, is_solid: bool| {
            let sheet = it.shared.sheet(width, height, is_solid);
            it.page.borrow_mut().add_drawing(id, &sheet);
            sheet
        };
        // What an image of the page shows, if the page has got that from the given address.
        picture = |it, id: Id, url: Text| {
            let page = it.page.borrow();
            let image = page.image(id)?;
            let sources = lock(&it.shared.outbox.sources);
            let from = sources.get(&url.0).unwrap_or(&url.0);
            it.shared.sheet_of_image(image, from)
        };
        focus = |it, id: f64| it.focus.set(Some(id as u64));
        want_frame = |it| it.wants_frame.set(true);
        advance = |it, progress: Text| it.progress.set(match progress.0.as_str() {
            "loaded" => Progress::Loaded,
            "styled" => Progress::Styled,
            _ => Progress::Read,
        });
        // 0 if it was never asked for, 1 if it is on its way, 2 if it is here and 3 if it failed.
        part_state = |it, url: Text| match lock(&it.shared.outbox.parts).get(&url.0) {
            None => 0,
            Some(None) => 1,
            Some(Some(true)) => 2,
            Some(Some(false)) => 3,
        };

        map_import = |it, name: Text, target: Text| {
            it.shared.imports.borrow_mut().push((name.0, target.0));
        };
    }
    Ok(())
}
