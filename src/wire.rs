//! What Ocelot and the process that runs a page's scripts say to each other.

use std::io::{self, Read, Write};

use blitz_dom::NodeId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::crypto::Secret;
use crate::film::{Made, Reel};
use crate::grid::Rgb;
use crate::page::Markup;
use crate::paint::Painting;
use crate::paper::{Chapter, Leaf, Note};
use crate::prints::Tile;
use crate::refresh::Refresh;

/// No message is larger than this. A page that asks for more is broken or up to no good.
pub const MAX_LENGTH: usize = 128 << 20;
/// How much a page can send at once. This leaves room for everything else in the message.
pub const MAX_SENT: usize = 120 << 20;
/// How many bytes a page can have waiting for a server that it is connected to. A connection that
/// needs more than this is given up.
pub const MOST_UNSENT: usize = 64 << 20;
/// How many bytes of a server's messages a page can be behind with. Then the server has to wait.
pub const MOST_UNHEARD: usize = 512 << 10;
/// The same for each [`Answer`] that it gets in parts. Most answers are smaller, so that nobody has
/// to wait if the page does not care for the rest.
pub const MOST_UNREAD: usize = 4 << 20;
/// Ports with numbers from here on are known to all pages. Those below only belong to their own page. All
/// of them are small enough for the bit operators of JavaScript.
pub const SHARED_PORTS: u32 = 1 << 30;
/// How much a site can keep in all its databases together. One of them has to fit in a message.
pub const DATABASE_LIMIT: usize = if cfg!(test) { 1 << 20 } else { 100 << 20 };

/// What a page is told.
#[derive(Serialize, Deserialize)]
pub enum ToPage {
    /// Always the first message.
    Start(Box<Start>),
    /// How many bytes of a [`Fetch`] have been sent so far.
    Sent {
        id: u32,
        bytes: u64,
    },
    /// What came of a [`Fetch`].
    Answer {
        id: u32,
        result: Result<Answer, String>,
    },
    /// What follows an [`Answer`] that was not whole.
    More {
        id: u32,
        more: More,
    },
    /// What has happened to a connection that the page has asked for with [`FromPage::Connect`]
    /// or [`FromPage::Listen`].
    Socket {
        id: u32,
        news: SocketNews,
    },
    /// The answer to a [`FromPage::Database`], for the same asker.
    Database {
        asker: u32,
        reply: DatabaseReply,
    },
    /// The cookies that the page asked for with [`FromPage::Cookies`].
    Cookies(String),
    /// The answer to a [`FromPage::Ask`]. Nothing if the user said no.
    Reply(Option<String>),
    Resize {
        cols: usize,
        rows: usize,
    },
    /// Whether the user can see the page. It stands still while they cannot.
    Shown(bool),
    /// How many rows there are in the frames of the page. They get as much room when it is drawn.
    Frames(Vec<FrameRows>),
    /// The page in a frame of this page has loaded.
    FrameLoaded(#[serde(with = "crate::dom::id")] NodeId),
    /// A frame of this page is only loaded when the user gets near it.
    FrameWaits(#[serde(with = "crate::dom::id")] NodeId),
    /// A script in another window has sent a message.
    Posted(Box<Posted>),
    /// The other end of a port has said something.
    Port(PortMessage),
    /// Another page of the site has changed something that both have stored.
    Stored(Stored),
    /// Another page of the site has said something to whoever listens to a channel.
    Broadcast(Broadcast),
    /// Something has changed about the page in another window.
    Glimpse {
        window: Window,
        glimpse: Glimpse,
    },
    /// The last [`View`] was used, so the page may send another one.
    Seen,
    /// Wants to know what the page is waiting for, as a [`FromPage::Waits`].
    Explain,
    /// Whether the user wants to see only the article of the page.
    Read(bool),
    /// Wants to have a drawing of the whole page now, and not only of what is on screen.
    Whole,
    /// Wants to have the pixels of a part of a picture, as a [`FromPage::Developed`].
    Develop(Tile),
    /// Wants to have all frames of a picture that moves, as a [`FromPage::Filmed`].
    Film(Reel),
    /// How large the user wants to see the pages of a PDF, in percent of the width of the screen.
    Zoom(u16),
    /// The user has scrolled a PDF by so many columns to the right, or to the left if that is less than zero.
    Shift(i32),
    /// The user has scrolled, so that this row is the first one on screen.
    Scroll(usize),
    /// The user has scrolled an area that does so by itself.
    ScrollPane {
        #[serde(with = "crate::dom::id")]
        node: NodeId,
        /// Its first row that can be seen.
        row: usize,
        /// Whether that is as far as it goes.
        is_end: bool,
    },
    /// The user wants a box in its original width, or no longer.
    Widen {
        #[serde(with = "crate::dom::id")]
        node: NodeId,
        is_wide: bool,
    },
    /// A video or sound of the page plays now, or no longer. Its scripts only learn about this if it is a clip that
    /// plays while the mouse is on it.
    Play {
        #[serde(with = "crate::dom::id")]
        node: NodeId,
        is_on: bool,
        is_clip: bool,
    },
    /// The user has scrolled such a box sideways, to this column.
    Slide {
        #[serde(with = "crate::dom::id")]
        node: NodeId,
        col: usize,
    },
    Click(#[serde(with = "crate::dom::id")] NodeId),
    /// The mouse rests here now, or no longer on the page.
    Point(Option<Pointed>),
    Type(Typed),
    /// The user has finished typing in a field.
    Leave(#[serde(with = "crate::dom::id")] NodeId),
    Choose {
        #[serde(with = "crate::dom::id")]
        select: NodeId,
        #[serde(with = "crate::dom::id")]
        option: NodeId,
    },
    /// The user has chosen files after a [`FromPage::Pick`].
    Attach {
        #[serde(with = "crate::dom::id")]
        field: NodeId,
        files: Vec<Upload>,
    },
    /// The font that a PDF has asked for with [`FromPage::Font`], and the number of it in its file. Nothing if there is
    /// none.
    Font(Option<Font>),
    /// The user went back or forward to an address that the page itself added to the history.
    Visit {
        entry: u32,
        url: String,
    },
}

impl ToPage {
    /// Whether this is something that the user did with an element of the page.
    pub fn is_input(&self) -> bool {
        matches!(self, Self::Leave(_)) || self.used().is_some()
    }

    /// The element of the page that the user is using, if this is about that.
    pub fn used(&self) -> Option<NodeId> {
        match self {
            Self::Click(node) => Some(*node),
            Self::Type(typed) => Some(typed.field),
            Self::Choose { select, .. } => Some(*select),
            Self::Attach { field, .. } => Some(*field),
            _ => None,
        }
    }

    /// Whether this is something that has happened in a frame of the page, or around it.
    pub fn is_from_frames(&self) -> bool {
        matches!(
            self,
            Self::Frames(_)
                | Self::FrameLoaded(_)
                | Self::FrameWaits(_)
                | Self::Posted(_)
                | Self::Port(_)
        )
    }
}

/// A font of the computer.
#[derive(Serialize, Deserialize)]
pub struct Font {
    #[serde(with = "bytes")]
    pub data: Vec<u8>,
    /// Some files have several fonts.
    pub index: u32,
}

/// What kind of font a PDF needs. That is all it can say, so that it does not find out which ones there are.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct FontWish {
    pub style: FontStyle,
    /// What it is needed for.
    pub letters: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct FontStyle {
    pub class: FontClass,
    pub is_bold: bool,
    pub is_italic: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum FontClass {
    #[default]
    Sans,
    Serif,
    /// All letters have the same width.
    Fixed,
}

/// What the mouse is on.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pointed {
    /// The link or control that the user sees there, if it is one.
    #[serde(with = "crate::dom::maybe_id")]
    pub node: Option<NodeId>,
    /// The cell in the last drawing of the page.
    pub row: usize,
    pub col: usize,
    /// Whether Ocelot plays videos without sound that are there.
    pub plays_clips: bool,
}

/// How tall the content of a frame is.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct FrameRows {
    #[serde(with = "crate::dom::id")]
    pub node: NodeId,
    pub rows: usize,
}

/// A page that is around another one or in it, as the other one knows it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Window {
    /// The page itself.
    Own,
    Parent,
    Top,
    /// The page in one of its own frames.
    Inside(#[serde(with = "crate::dom::id")] NodeId),
    /// Another one that has sent it a message, by a number that only Ocelot understands.
    Other(u32),
    /// The name that a link has for it, such as `_blank`.
    Named(String),
    /// The page that has opened the window of this one.
    Opener,
    /// One that a script of the page has opened, by the name that it has there.
    Opened(String),
}

/// What a page may know about the one in a window that it has opened, or that has opened its own.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Glimpse {
    /// There is no page yet.
    Empty,
    /// The address of a page from the same site.
    Address(String),
    /// There is a page of another site.
    Hidden,
    Closed,
}

/// What a page knows about how its window was opened.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Opener {
    /// The name that the page there has given to this window. Empty if it has none.
    pub name: String,
    pub glimpse: Glimpse,
}

/// A message from the scripts of one page to those of another one.
#[derive(Serialize, Deserialize)]
pub struct Post {
    pub to: Window,
    /// The only site that may get it, or empty if it does not matter which one does.
    pub site: String,
    /// What it says, as `web/workers.js` packs it.
    pub text: String,
    #[serde(with = "bytes")]
    pub bytes: Vec<u8>,
    /// The numbers of the ports that go along.
    pub ports: Vec<u32>,
}

#[derive(Serialize, Deserialize)]
pub struct Posted {
    pub from: Window,
    /// The site that the message comes from.
    pub site: String,
    pub text: String,
    #[serde(with = "bytes")]
    pub bytes: Vec<u8>,
    pub ports: Vec<u32>,
}

/// A message to a port, which may be in another page.
#[derive(Default, Serialize, Deserialize)]
pub struct PortMessage {
    /// The port that gets it.
    pub port: u32,
    pub text: String,
    #[serde(with = "bytes")]
    pub bytes: Vec<u8>,
    pub ports: Vec<u32>,
}

/// What a page in a frame knows about its place.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Framing {
    /// The name that others know the frame by.
    pub name: String,
    /// The sites of the pages around it, starting with the closest one.
    pub around: Vec<String>,
    /// The addresses of those that belong to its own site, and nothing for the others.
    pub places: Vec<Option<String>>,
    /// Whether it is treated as if it belonged to no site.
    pub is_nobody: bool,
}

/// A file that the user gives to a page. This is all that the page learns about it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Upload {
    pub name: String,
    /// Such as `image/png`. Empty if it is not known.
    pub kind: String,
    /// When it was last changed, in milliseconds since 1970.
    pub modified: u64,
    #[serde(with = "bytes")]
    pub content: Vec<u8>,
}

/// What a page wants the user to choose.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct FileWish {
    #[serde(with = "crate::dom::id")]
    pub field: NodeId,
    pub several: bool,
    /// The kinds of files that the page can use, such as `.pdf, image/*`. Empty if it says nothing.
    pub accept: String,
}

#[derive(Serialize, Deserialize)]
pub struct Start {
    pub url: String,
    pub markup: Markup,
    /// The stylesheet that hides ads.
    pub hiding: String,
    pub has_pictures: bool,
    pub referrer: String,
    pub cols: usize,
    pub rows: usize,
    pub local: Vec<(String, String)>,
    pub session: Vec<(String, String)>,
    pub user_agent: String,
    /// The name of the user's time zone, such as `Europe/Berlin`. Empty if it has none.
    pub time_zone: String,
    /// Whether to send a [`FromPage::Report`] for everything that scripts log.
    pub shows_log: bool,
    /// What the keys of scripts are sealed with wherever scripts could find them.
    pub secret: Secret,
    /// What can be seen where the page has no color.
    pub background: Rgb,
    /// Whether that is meant to be dark.
    pub is_ground_dark: bool,
    /// Whether the user prefers dark pages.
    pub is_dark: bool,
    /// Whether to show the pictures that the page has behind its texts.
    pub has_backdrops: bool,
    /// How many pixels there are for one of the page, if the terminal can draw pictures itself.
    pub density: Option<f32>,
    /// Whether the terminal can draw large letters, for titles.
    pub has_large_titles: bool,
    /// Whether some areas of the page scroll by themselves.
    pub has_panes: bool,
    /// Nothing if the page has the whole window for itself.
    pub framing: Option<Framing>,
    /// Nothing if no script has opened the window.
    pub opener: Option<Opener>,
    /// Set if this is not a page but a PDF. Most of the rest does not matter then.
    pub paper: Option<Paper>,
}

/// A PDF to show, see `pdf.rs`.
#[derive(Serialize, Deserialize)]
pub struct Paper {
    #[serde(with = "bytes")]
    pub file: Vec<u8>,
    /// What the user has typed for it. Most files need none.
    pub password: String,
    /// How wide and high a cell is, in pixels. Nothing if the terminal cannot draw pictures.
    pub cell: Option<(u16, u16)>,
}

/// A key that the user pressed in a text field.
#[derive(Clone, Serialize, Deserialize)]
pub struct Typed {
    #[serde(with = "crate::dom::id")]
    pub field: NodeId,
    /// The key's name as scripts know it, such as `a` or `Enter`. Nothing for pasted text.
    pub key: String,
    /// What the user saw in the field before that. By now, the page may have changed it.
    pub before: String,
    /// What the user sees in the field now.
    pub text: String,
}

#[derive(Serialize, Deserialize)]
pub struct Answer {
    pub status: u16,
    /// Where the answer came from after any redirects.
    pub url: String,
    pub headers: Vec<(String, String)>,
    #[serde(with = "bytes")]
    pub body: Vec<u8>,
    /// Whether this is all of the body. The rest comes as [`ToPage::More`].
    pub is_whole: bool,
}

#[derive(PartialEq, Debug, Serialize, Deserialize)]
pub enum More {
    Part(#[serde(with = "bytes")] Vec<u8>),
    /// That was all.
    End,
    /// The rest will not come, for this reason.
    Lost(String),
}

impl Answer {
    pub fn content_type(&self) -> &str {
        let mut headers = self.headers.iter();
        let found = headers.find(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        found.map_or("", |(_, value)| value)
    }
}

/// What a page tells.
#[derive(Serialize, Deserialize)]
pub enum FromPage {
    View(Box<View>),
    /// The page has finished loading or reacting to the user, and has stopped changing for now. Says how
    /// many of the messages it has got for which [`ToPage::is_from_frames`] says yes.
    Settled(u32),
    Fetch(Fetch),
    /// The page no longer needs what it asked for.
    Cancel(u32),
    /// Opens a connection to a server that stays open.
    Connect(Connect),
    /// The same for one where only the server can talk.
    Listen(Listen),
    /// Sends a message through such a connection.
    Transmit {
        id: u32,
        message: SocketMessage,
    },
    /// The page has dealt with this many bytes of messages from a server, or of an answer that it
    /// gets in parts.
    Heard {
        id: u32,
        bytes: usize,
    },
    HangUp {
        id: u32,
        /// What to tell the server. Nothing ends the connection without waiting for anything.
        goodbye: Option<Goodbye>,
    },
    /// Asks for the cookies that scripts may read.
    Cookies,
    SetCookie(String),
    Store(Store),
    /// Says something to the other pages of the site.
    Broadcast(Broadcast),
    /// Wants something with the databases of the page's site, and waits for the answer.
    Database {
        /// Zero for the page itself. Each of its workers has another number, because it knows other
        /// things about the databases.
        asker: u32,
        wish: DatabaseWish,
    },
    /// Whoever has this number does not want to change any databases for now, so that others do not
    /// have to wait for it.
    LeaveDatabases(u32),
    /// The worker with this number has ended.
    Gone(u32),
    /// The page has loaded. Only pages in frames say this, because the pages around them want to know.
    Loaded,
    Post(Post),
    /// Says something to a port that is not in this page.
    Port(PortMessage),
    /// Has closed a port whose other end is in another page.
    ClosePort(u32),
    /// Goes to another page.
    Open(Open),
    /// Closes its own window or one that it has opened.
    Close(Window),
    /// Goes to another page after some time, or loads itself again. The address is complete.
    Refresh(Refresh),
    /// Changes the address of the page without loading anything.
    Entry {
        /// Identifies the entry in [`ToPage::Visit`].
        entry: u32,
        url: String,
        /// Whether this changes the current entry in the history instead of adding one.
        is_replacement: bool,
    },
    /// Goes this many pages forward in the history, or back.
    Go(i32),
    /// Shows a message to the user.
    Say(String),
    /// Asks the user something, and waits for the answer.
    Ask {
        question: String,
        /// What to suggest as the answer. Nothing if it can only be yes or no.
        suggestion: Option<String>,
    },
    /// Says the same as a [`View`] about what the user has done, if that has changed nothing that one can see.
    Handled {
        focus: Focus,
        handled: u32,
    },
    /// Lets the user choose files of their own.
    Pick(FileWish),
    /// Wants to play a video or sound.
    Play,
    /// The pixels of a part of a picture that the page was asked for. None if it does not have that anymore.
    Developed {
        tile: Tile,
        #[serde(with = "bytes")]
        pixels: Vec<u8>,
    },
    /// The frames that the page was asked for.
    Filmed {
        reel: Reel,
        made: Made,
    },
    /// The letters of some pages of a PDF, with the numbers of these pages. They start with zero.
    Leaves(Vec<(u32, Leaf)>),
    /// The table of contents of a PDF, which has nothing in it if the file has none.
    Chapters(Vec<Chapter>),
    /// The notes on a page of a PDF with this number.
    Notes(u32, Vec<Note>),
    /// A PDF needs a font for what the user fills in.
    Font(FontWish),
    /// A PDF has dealt with what the user has done to its fields.
    Filled {
        /// How many things these are so far, as in [`View::handled`].
        handled: u32,
        /// Whether the next one is another one than before.
        is_changed: bool,
        /// What to write after the end of the file to have it with everything that is filled in.
        #[serde(with = "bytes")]
        more: Vec<u8>,
    },
    /// A PDF cannot be shown, for this reason.
    Unfit(String),
    /// A PDF has another password.
    Locked,
    /// Something went wrong in a script. Only people who write pages want to know.
    Report(String),
    /// Everything that keeps the page from coming to rest.
    Waits(Vec<String>),
}

impl FromPage {
    /// Whether Ocelot can use this. The process of a page could send anything.
    pub fn is_valid(&self) -> bool {
        match self {
            Self::View(view) => view.painting.is_valid(),
            Self::Filmed { made, .. } => made.is_valid(),
            Self::Leaves(leaves) => leaves.iter().all(|(_, leaf)| leaf.is_valid()),
            Self::Chapters(chapters) => chapters.iter().all(Chapter::is_valid),
            Self::Notes(page, notes) => notes
                .iter()
                .all(|note| note.page == *page && note.is_valid()),
            _ => true,
        }
    }

    /// Whether a PDF has a use for this. Everything else is only for pages.
    pub fn is_from_paper(&self) -> bool {
        matches!(
            self,
            Self::View(_)
                | Self::Settled(_)
                | Self::Developed { .. }
                | Self::Leaves(_)
                | Self::Chapters(_)
                | Self::Notes(..)
                | Self::Say(_)
                | Self::Font(_)
                | Self::Filled { .. }
                | Self::Unfit(_)
                | Self::Locked
        )
    }
}

/// What the page looks like now.
#[derive(Serialize, Deserialize)]
pub struct View {
    pub title: String,
    pub painting: Painting,
    pub focus: Focus,
    /// The row that the page wants to have at the top of the screen.
    pub scroll: Option<usize>,
    /// How many things that the user did the page has handled so far. They are the messages for
    /// which [`ToPage::is_input`] says yes.
    pub handled: u32,
    /// The same for [`ToPage::ScrollPane`].
    pub scrolls: u32,
    pub extent: Extent,
}

/// How much of a page is in a drawing.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Extent {
    Whole,
    /// Only its article, as the user wants it.
    Article,
    /// Everything, because it has no article.
    NoArticle,
}

impl Extent {
    pub fn is_article(self) -> bool {
        self == Self::Article
    }
}

/// Which text field the page wants the user to type in.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Focus {
    /// Whichever it was before.
    Same,
    Nothing,
    Field(#[serde(with = "crate::dom::id")] NodeId),
}

/// Something that a page wants from a server. Ocelot decides whether the page may have it.
#[derive(Serialize, Deserialize)]
pub struct Fetch {
    pub id: u32,
    /// Whether the page wants to know how much of it has been sent.
    pub is_watched: bool,
    /// Whether the page wants to have the answer while it arrives.
    pub in_parts: bool,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    #[serde(with = "bytes")]
    pub body: Vec<u8>,
    pub purpose: Purpose,
    pub kind: Kind,
    pub credentials: Credentials,
    pub reuse: Reuse,
}

/// A connection that a page wants to have. Scripts know it as a `WebSocket`.
#[derive(Serialize, Deserialize)]
pub struct Connect {
    pub id: u32,
    /// An address that starts with `ws:` or `wss:`.
    pub url: String,
    /// The kinds of messages that the page knows. The server chooses one of them.
    pub protocols: Vec<String>,
}

/// A connection on which the page only wants to listen. Scripts know it as an `EventSource`.
#[derive(Serialize, Deserialize)]
pub struct Listen {
    pub id: u32,
    pub url: String,
    pub credentials: Credentials,
    /// The last message that the page has got from there before. Empty if it does not matter.
    pub last: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum SocketMessage {
    Text(String),
    Bytes(#[serde(with = "bytes")] Vec<u8>),
}

impl SocketMessage {
    pub fn len(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Bytes(bytes) => bytes.len(),
        }
    }

    /// How much room to count for it. Even an empty one takes some.
    pub fn weight(&self) -> usize {
        self.len() + 64
    }
}

/// Why one side ends a connection.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Goodbye {
    pub code: Option<u16>,
    pub reason: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum SocketNews {
    /// The connection is there. Gives the protocol that the server has chosen, or empty for none.
    /// If the page only listens, this is the address that it has ended up at.
    Open(String),
    /// If the page only listens, this can be any part of a message, or several.
    Message(SocketMessage),
    /// This many more bytes of the page's messages are on their way.
    Sent(usize),
    /// The server has ended the connection, or agreed to end it. This is always the last news.
    Closed(Goodbye),
    /// The connection could not be opened or was lost. This is always the last news too.
    Lost(String),
    /// The page may not listen to this, or there is nothing to listen to, so there is no use in
    /// trying again. This is always the last news as well.
    Refused(String),
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Purpose {
    /// To show it or run it, which pages may do with the files of other sites.
    Part,
    /// To read it, which other sites have to allow.
    Data,
    /// To tell a server something without learning the answer.
    Notice,
    /// To show it as a page of its own in a frame. The process of a page cannot ask for this, since it
    /// would get to see the pages of other sites.
    #[serde(skip)]
    Frame,
}

/// What the page needs something for. Lists of ads and trackers make a difference between these.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Kind {
    Script,
    Style,
    Image,
    Font,
    Data,
    Notice,
    /// A connection that stays open.
    Socket,
    #[serde(skip)]
    Frame,
}

/// Whether an answer from before will do. The later ones are stricter.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Reuse {
    /// For as long as the server allows.
    Allowed,
    /// Only if the server says that nothing has changed.
    Checked,
    /// No, but the new one can be used again.
    Renewed,
    Never,
}

/// When to send the user's cookies along.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Credentials {
    Never,
    SameOrigin,
    Always,
}

/// A change to what a page has stored.
#[derive(Clone, Serialize, Deserialize)]
pub struct Store {
    /// Whether it is kept when Ocelot quits.
    pub is_lasting: bool,
    /// Nothing means everything the site has stored.
    pub key: Option<String>,
    /// Nothing removes it.
    pub value: Option<String>,
}

/// A change that another page has made.
#[derive(Serialize, Deserialize)]
pub struct Stored {
    pub store: Store,
    /// The address of that page.
    pub url: String,
    /// How many changes the page that gets this had made before. The later ones have replaced this one.
    pub after: u32,
}

/// A message to all pages of a site and their workers.
#[derive(Clone, Serialize, Deserialize)]
pub struct Broadcast {
    /// The channel that they have to listen to.
    pub name: String,
    /// What it says, as `web/workers.js` packs it.
    pub text: String,
    #[serde(with = "bytes")]
    pub bytes: Vec<u8>,
}

/// What a page can do with a database, which is given by its name.
#[derive(Serialize, Deserialize)]
pub enum DatabaseWish {
    /// Asks what is new since the last time. Pages that are open at the same time can change the
    /// same database.
    Read {
        name: String,
        /// Whether changes will follow. Then other pages should wait until this one is done.
        to_change: bool,
    },
    /// Either all of these changes are kept or none.
    Write {
        name: String,
        changes: Vec<Change>,
    },
    Delete(String),
    /// Asks for the names of all databases.
    Names,
    /// Asks how many bytes they take up.
    Size,
}

#[derive(PartialEq, Debug, Serialize, Deserialize)]
pub enum DatabaseReply {
    News {
        /// Whether the page has to forget what it knows, because this is everything.
        is_all: bool,
        changes: Vec<Change>,
    },
    Done(Result<(), Refusal>),
    Names(Vec<String>),
    Size(u64),
}

/// Why changes could not be kept.
#[derive(PartialEq, Debug, Serialize, Deserialize)]
pub enum Refusal {
    /// The site has too much already.
    Full,
    /// Someone else has changed the database, and the page does not know that yet.
    Outdated,
    Broken(String),
}

/// A part of a database. Only the page's process knows what it means.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Change {
    pub name: String,
    /// Nothing removes it.
    pub content: Option<Content>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Content(#[serde(with = "bytes")] pub Vec<u8>);

#[derive(Serialize, Deserialize)]
pub struct Open {
    pub url: String,
    /// The content type and body of a form that is sent with POST.
    pub form: Option<(String, Vec<u8>)>,
    /// Whether the new page takes the place of this one in the history.
    pub is_replacement: bool,
    /// Which window shows it.
    pub window: Window,
}

/// Bytes as one piece, because sending them one by one is slow.
pub mod bytes {
    use serde::de::{Deserializer, Visitor};
    use serde::ser::Serializer;

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        struct Bytes;
        impl Visitor<'_> for Bytes {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Vec<u8>, E> {
                Ok(bytes.to_vec())
            }
        }
        from.deserialize_bytes(Bytes)
    }
}

/// A message as it is sent: its length and then its content.
pub fn encode(message: &impl Serialize) -> Vec<u8> {
    // Nothing in these messages can fail to be written to memory.
    let mut bytes = postcard::to_extend(message, vec![0; 4]).unwrap_or_default();
    let length = u32::try_from(bytes.len().saturating_sub(4)).unwrap_or(u32::MAX);
    if let Some(start) = bytes.first_chunk_mut() {
        *start = length.to_le_bytes();
    }
    bytes
}

pub fn decode<T: DeserializeOwned>(content: &[u8]) -> io::Result<T> {
    postcard::from_bytes(content).map_err(io::Error::other)
}

/// The length of the content that follows.
pub fn length(start: [u8; 4]) -> io::Result<usize> {
    let length = u32::from_le_bytes(start) as usize;
    if length > MAX_LENGTH {
        return Err(io::Error::other("the message is too long"));
    }
    Ok(length)
}

pub fn write(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    to.write_all(&encode(message))?;
    to.flush()
}

pub fn read<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    let mut start = [0; 4];
    from.read_exact(&mut start)?;
    let mut content = vec![0; length(start)?];
    from.read_exact(&mut content)?;
    decode(&content)
}
