//! Fetches a page and lays it out so that its text falls on terminal cells.

pub mod frames;
mod workshop;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::future::poll_fn;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use blitz_dom::text::{TextSetup, set_up_text};
use blitz_dom::{
    BaseDocument, DocumentConfig, FontContext, Node, NodeId, StyleThreading, UserAgentStylesheet,
};
use blitz_html::HtmlDocument;
use blitz_traits::net::{Body, Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use encoding_rs::UTF_8;
use image::ImageDecoder;
use parley::GenericFamily;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use reqwest::Method;
use reqwest::header::{ACCEPT, CACHE_CONTROL, HeaderValue};
use rustc_hash::FxHasher;
use serde::{Deserialize, Serialize};
use stylo_dom::ElementState;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout};
use url::Url;

use crate::address::readable;
use crate::avif::{self, is_avif};
use crate::blocker::Blocker;
use crate::cache::Cache;
use crate::cell_font::{self, CELL_H, CELL_W};
use crate::charset::{self, Charset};
use crate::databases::Databases;
use crate::dom::{attr, flatten, inside, plain_text, tag};
use crate::downloads::{self, Offer, Origin};
use crate::early::Scout;
use crate::external;
use crate::files;
use crate::film::{Made, Recipe, Reel};
use crate::fixes::{self, Fixes};
use crate::forms::{self, Choice, Control, Entered};
use crate::formulas;
use crate::glyphs;
use crate::grid::InTheDark;
use crate::html;
use crate::icons;
use crate::late;
use crate::live::{self, Live, Scripts};
use crate::logins::{Demand, Logins};
use crate::net::{
    self, Client, Jar, MAX_BODY, Response, decode_data, for_layout, lock, sending_time,
};
use crate::overlays::{Lifts, Overlays};
use crate::paint::{self, Field, Form, Ground, Painting, Playing};
use crate::paper::{Paper, Zoom};
use crate::policy::{Asker, Gate, Stance, Ties};
use crate::prints::{Negatives, Tile};
use crate::reading::Reading;
use crate::refresh::{Next, Refresh, may_refresh, of_markup};
use crate::sliders::Originals;
use crate::slots::{self, Slots};
use crate::states::{self, Places};
use crate::storage::{Memory, Sites, Storage};
use crate::unfold::{FrameRows, Unfolded};
use crate::uploads::Uploads;
use crate::vector;
use crate::wire::{
    self, Extent, FileWish, Framing, FromPage, Kind, Opener, Reuse, ToPage, Upload, View, Window,
};
use frames::{FrameId, Frames, World, next_id};
use workshop::{Answer, Workshop, aside, wait_for};

const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
/// The user waits this long at most for the article of a page that goes on loading.
const ARTICLE_PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });
/// Pictures that take longer than this are not shown, but can still be saved.
const PICTURE_TIMEOUT: Duration = Duration::from_secs(20);
/// Asks for a page to read. Some servers answer "not found" to anything that does not say this,
/// because they take it for a program that wants data.
const ACCEPT_PAGE: HeaderValue =
    HeaderValue::from_static("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8");
/// A page is shown without what takes longer than this. It is added when it arrives.
pub const RESOURCE_TIMEOUT: Duration = Duration::from_secs(10);

const CRASHED: &str = "This page crashed the layout engine";

/// How many pages can send the user on before one shows something.
pub const MAX_FORWARDS: usize = 10;

/// Gives all text the size of a terminal cell. `!important` in a browser stylesheet beats anything
/// the page says, except that texts without a size stay hidden, see `vendor/stylo/properties/cascade.rs`.
/// The root element keeps its own font size, because pages use it to scale `rem`.
/// Headings are always bold, since their size can no longer set them apart. The sizes in vector
/// pictures say how large their texts are in their own coordinates, so these stay.
///
/// Columns are off because they would have to be read by scrolling down and back up, and because
/// Blitz loses text in columns beside a float.
///
/// Selectors with ancestors like `:root` would not match in components, which are trees of their own.
const CELL_CSS: &str = r#"
@namespace svg url("http://www.w3.org/2000/svg");
svg|* {
    font-family: "Ocelot Cell" !important;
}
*, *::before, *::after, *::marker {
    line-height: 16px !important;
    letter-spacing: normal !important;
    word-spacing: normal !important;
    column-count: auto !important;
    column-width: auto !important;
}
:not(:root, svg|*), svg|svg:not(:root, svg|* > svg|svg),
:not(:root)::before, :not(:root)::after, :not(:root)::marker {
    font-size: 16px !important;
    line-height: 1 !important;
}
/* As in other browsers, the texts in these do not take their size from the element around them. */
input, select, textarea, button {
    font-size: medium;
}
h1, h2, h3, h4, h5, h6 {
    font-weight: bold !important;
}
sub, sup, a, b, i, em, strong, small, span, code, label {
    vertical-align: baseline !important;
}
/* Keeps boxes that hide what does not fit level with the text beside them. */
:not(:root) {
    baseline-source: last !important;
}
/* Sites hide all of a page until their scripts have picked a variant of it or loaded its fonts. */
html, body {
    opacity: 1 !important;
    visibility: visible !important;
}
/* Puts the middle of these level with the middle of the text beside them. */
input, select, button, textarea, progress, meter,
img, svg, video, canvas, object, embed, iframe,
i:empty, span:empty {
    vertical-align: middle !important;
}
/* Space between rows has to be a whole row. */
table {
    border-spacing: 2px 0;
}
iframe {
    border-width: 0;
}
/* Pages that consist of frames have them side by side, which leaves each of them too few columns. */
frameset {
    display: block;
}
frame {
    display: block;
    width: 100%;
    height: 100vh;
}
/* What a page leaves to the browser is dark if the page says that it can be. */
:root {
    color: CanvasText;
}
a[href] {
    color: LinkText;
}
input, select, textarea {
    color: FieldText;
    background-color: Field;
}
button, input[type="submit"], input[type="reset"], input[type="button"] {
    color: ButtonText;
    background-color: light-dark(#EFEFEF, ButtonFace);
}
select {
    display: inline-block;
}
/* Without borders and with this padding, controls fill whole cells. */
input, select, textarea, button,
input[type="submit"], input[type="reset"], input[type="button"], input[type="file"] {
    border-width: 0;
    padding: 0;
    margin: 0;
}
button, input[type="submit"], input[type="reset"], input[type="button"] {
    padding: 0 8px;
}
input[type="checkbox"], input[type="radio"] {
    width: 16px;
    height: 16px;
    margin: 0;
}
audio[controls] {
    display: inline-block;
    width: 72px;
    height: 16px;
    overflow: hidden;
}
/* Components have no place for these. */
[ocelot-unplaced][ocelot-unplaced][ocelot-unplaced] {
    display: none !important;
}
/* Names that stand sideways next to the rows of a table have their letters below each other. The
   margins take back the width of the letters, because pages leave no room for it. */
[ocelot-upright][ocelot-upright] {
    position: static !important;
    transform: none !important;
    width: 8px !important;
    margin: 0 -4px !important;
    text-align: center !important;
}
[ocelot-upright][ocelot-upright], [ocelot-upright][ocelot-upright] * {
    white-space: normal !important;
    word-break: break-all !important;
    line-break: anywhere !important;
}
/* Text says what these show. It is before a picture, and in a formula. See `fixes.rs`. */
img[ocelot-said], math[ocelot-said] > *, mjx-container[ocelot-said] > *, mtd[ocelot-said] > *,
span[ocelot-said] > *, [ocelot-covered],
[ocelot-around] > :not([ocelot-around], [ocelot-rows]) {
    display: none !important;
}
/* The description of a picture that cannot be loaded is a text like others. The color is the one that
   `paint.rs` gives to other missing pictures. */
img[ocelot-described] {
    background: rgb(50% 50% 50% / 35%) !important;
    color: inherit !important;
    text-indent: 0 !important;
    white-space: normal !important;
    overflow-wrap: break-word !important;
}
/* Pages often take the size from the text around pictures, because there should not be any. */
img[ocelot-described] {
    font-size: medium;
}
/* It gets the room that it needs. What the page has placed freely has other things around it. */
img[ocelot-described=""] {
    width: auto !important;
    height: auto !important;
    min-width: auto !important;
    min-height: 0 !important;
    max-width: none !important;
    max-height: none !important;
    aspect-ratio: auto !important;
}
img[ocelot-described="placed"] {
    overflow: hidden !important;
}
/* These stay hidden until a script has loaded them. */
img[ocelot-late] {
    opacity: 1 !important;
    visibility: visible !important;
}
math {
    white-space: pre-line !important;
}
math[display="block"] {
    display: block;
    text-align: center;
}
/* Equations below each other line up, for example at the equals sign. */
[ocelot-around] {
    display: block !important;
}
[ocelot-rows] {
    display: table !important;
    margin: 0 !important;
    padding: 0 !important;
    width: auto !important;
}
[ocelot-rows] > * {
    display: table-row !important;
}
[ocelot-rows] > * > [ocelot-cell] {
    display: table-cell !important;
    padding: 0 !important;
    width: auto !important;
    white-space: nowrap !important;
}
math[display="block"] [ocelot-rows] {
    margin: 0 auto !important;
}
[ocelot-cell~="left"] {
    text-align: left !important;
}
[ocelot-cell~="right"] {
    text-align: right !important;
}
[ocelot-cell~="center"] {
    text-align: center !important;
}
[ocelot-rows] > * > [ocelot-cell~="near"] {
    padding-left: 8px !important;
}
[ocelot-rows] > * > [ocelot-cell~="far"] {
    padding-left: 24px !important;
}
[ocelot-rows] > * > [ocelot-cell~="last"] {
    white-space: pre-line !important;
}
/* Where there is not enough space for that, they are lines of text. */
[ocelot-rows="lines"], [ocelot-rows="lines"] > * {
    display: block !important;
}
[ocelot-rows="lines"] > * > [ocelot-cell] {
    display: inline !important;
    padding: 0 !important;
    white-space: pre-line !important;
}
[ocelot-rows="lines"] > * > [ocelot-cell]::before {
    content: " ";
}
[ocelot-rows] > * > [ocelot-cell~="gone"] {
    display: none !important;
}
/* Libraries for formulas have them once for the eye and once for programs that read them out. */
.katex-mathml, mjx-assistive-mml, .MJX_Assistive_MathML {
    display: inline !important;
    position: static !important;
    width: auto !important;
    height: auto !important;
}
.katex-mathml ~ .katex-html,
mjx-container:has(> mjx-assistive-mml) > :not(mjx-assistive-mml),
[data-mathml]:has(> .MJX_Assistive_MathML) > :not(.MJX_Assistive_MathML) {
    display: none !important;
}
/* Popovers stay at their place in the window. The style sheet of Blitz has this only for Firefox. */
[popover] {
    position: fixed;
    inset: 0;
    width: fit-content;
    height: fit-content;
    margin: auto;
    border: solid;
    padding: 0.25em;
    overflow: auto;
    background: Canvas;
    color: CanvasText;
}
dialog:popover-open {
    display: block;
}
/* These are in front of everything, wherever they are on the page. */
dialog:modal, :popover-open {
    z-index: 2147483647 !important;
}
/* Areas that scroll are as tall as all that is in them, and what is around them grows along. See
   `unfold.rs`. */
[ocelot-full] {
    height: auto !important;
    max-height: none !important;
    min-height: var(--ocelot-least) !important;
    contain: none !important;
}
/* Frames have to be exactly as tall as what is in them. */
[ocelot-full][ocelot-full~="frame"] {
    box-sizing: border-box !important;
    height: var(--ocelot-least) !important;
    min-height: 0 !important;
    aspect-ratio: auto !important;
}
[ocelot-full~="item"] {
    flex-basis: auto !important;
    flex-shrink: 0 !important;
}
[ocelot-full~="placed"] {
    top: var(--ocelot-top) !important;
    bottom: auto !important;
}
[ocelot-full~="rows"] {
    grid-template-rows: none !important;
    grid-auto-rows: auto !important;
}
/* Shows only the article of a page, in one column. See `reading.rs`. */
[ocelot-read~="out"][ocelot-read~="out"][ocelot-read~="out"] {
    display: none !important;
}
[ocelot-read~="way"], [ocelot-read~="part"], [ocelot-read~="held"] {
    position: relative !important;
    inset: auto !important;
    float: none !important;
    transform: none !important;
    width: auto !important;
    min-width: 0 !important;
}
[ocelot-read~="way"], [ocelot-read~="part"] {
    height: auto !important;
    min-height: 0 !important;
    max-height: none !important;
    border-width: 0 !important;
}
[ocelot-read~="way"], [ocelot-read~="stack"] {
    display: block !important;
}
[ocelot-read~="way"] {
    max-width: none !important;
    margin: 0 !important;
    padding: 0 !important;
    overflow: visible !important;
}
/* Text that has no element of its own cannot be hidden in another way. */
:not(html)[ocelot-read~="way"] {
    font-size: 0 !important;
}
[ocelot-read~="way"]::before, [ocelot-read~="way"]::after {
    display: none !important;
}
body[ocelot-read~="way"] {
    padding: 0 8px !important;
}
[ocelot-read~="part"] {
    max-width: 640px !important;
    margin-left: auto !important;
    margin-right: auto !important;
    padding-left: 0 !important;
    padding-right: 0 !important;
}
[ocelot-read~="top"] {
    margin-top: 0 !important;
    padding-top: 0 !important;
}
[ocelot-read~="held"] {
    box-sizing: border-box !important;
    max-width: 100% !important;
    margin-left: 0 !important;
    margin-right: 0 !important;
    padding-left: 0 !important;
    padding-right: 0 !important;
}
/* What is too wide for its area or for the page wraps or gets narrower. See `fit.rs`. */
[ocelot-fit~="text"], [ocelot-fit~="text"] * {
    text-wrap-mode: wrap !important;
    overflow-wrap: break-word !important;
}
pre[ocelot-fit~="text"], pre [ocelot-fit~="text"] {
    text-indent: 16px hanging each-line !important;
}
[ocelot-fit~="picture"] {
    box-sizing: border-box !important;
    min-width: 0 !important;
    max-width: 100% !important;
    height: auto !important;
}
[ocelot-fit~="narrow"] {
    box-sizing: border-box !important;
    min-width: 0 !important;
}
[ocelot-fit~="narrow"]:not([ocelot-fit~="room"]) {
    max-width: 100% !important;
}
[ocelot-fit~="wide"] {
    overflow-x: auto !important;
    max-width: 100% !important;
}
table[ocelot-fit~="wide"] {
    display: block !important;
}
[ocelot-fit~="start"] {
    left: 0 !important;
    right: auto !important;
    margin-left: 0 !important;
}
[ocelot-fit~="row"] {
    flex-wrap: wrap !important;
}
[ocelot-fit~="grid"] {
    grid-template-columns: 100% !important;
    grid-template-areas: none !important;
    grid-auto-flow: row !important;
}
[ocelot-fit~="item"] {
    grid-area: auto !important;
    min-width: 0 !important;
}
[ocelot-fit~="item"]:not([ocelot-fit~="room"]) {
    max-width: 100% !important;
}
[ocelot-fit~="tall"] {
    height: auto !important;
}
[ocelot-fit~="table"] {
    width: auto !important;
    min-width: 0 !important;
    max-width: 100% !important;
    border-spacing: 0 !important;
}
[ocelot-parts] {
    table-layout: auto !important;
}
[ocelot-parts][ocelot-fit~="narrow"] {
    width: 100% !important;
}
[ocelot-fit~="table"] :is(td, th) {
    padding-left: 0 !important;
    padding-right: 8px !important;
    border-left-width: 0 !important;
    border-right-width: 0 !important;
}
[ocelot-fit~="table"] [ocelot-upright][ocelot-upright] {
    margin: 0 !important;
}
[ocelot-fit~="tight"] :is(td, th) {
    width: auto !important;
    min-width: auto !important;
}
[ocelot-fit~="tight"] :is(td, th), [ocelot-fit~="tight"] :is(td, th) * {
    text-wrap-mode: wrap !important;
}
:is(td, th)[ocelot-fit~="break"], :is(td, th)[ocelot-fit~="break"] * {
    overflow-wrap: anywhere !important;
}
"#;

/// Tells pages apart, also if they have the same address.
pub type PageId = FrameId;

/// A loaded page, laid out and drawn for one terminal width.
pub struct Page {
    pub id: PageId,
    pub url: Url,
    pub charset: Charset,
    pub title: String,
    /// What the server said if this page explains why it could not do what was asked.
    pub problem: Option<String>,
    /// Set if the user can log in to see more.
    pub login: Option<Wish>,
    pub painting: Painting,
    /// How often the page has been drawn.
    pub drawings: usize,
    /// Set if this is a picture that the user has opened by itself.
    pub picture: Option<PictureFile>,
    /// The same for a PDF.
    pub paper: Option<Paper>,
    /// Whether this is what a server has answered to a form.
    pub is_answer: bool,
    /// Where the page goes by itself.
    pub next: Option<Next>,
    /// The page to go to if the user turns on the scripts. That one has only sent them here because
    /// these are off.
    pub with_scripts: Option<Url>,
    pub ties: Ties,
    source: Source,
    /// Whether there is something to see. A page with scripts has to send it first.
    has_view: bool,
    /// How far the area should scroll that the page is about, once that is possible.
    main_start: usize,
    /// Where a page in a frame wants the user to be, but which the page is too short for until it knows how tall the
    /// frame is.
    unmet: Option<frames::Unmet>,
    /// Whether the page has stopped changing.
    is_settled: bool,
    /// Whether the user wants to see only its article, and what they see.
    wants_article: bool,
    extent: Extent,
    /// When the user asked for the article, or when there first was something to see after that.
    asked_at: Option<Instant>,
    /// The row of the article that has to be at the top of the screen when it comes.
    starts_at: Option<usize>,
    /// Whether it has got dark colors, as far as that is decided.
    is_darkened: Option<bool>,
    /// Whether what is out of sight is from before the last change.
    is_partial: bool,
    frames: Frames,
}

/// A picture as the server has sent it.
pub struct PictureFile {
    pub name: String,
    pub bytes: Bytes,
    /// The same picture in a format that Ocelot can draw.
    drawable: Bytes,
    /// The height of the terminal that it is laid out for.
    rows: usize,
}

enum Source {
    /// Only changes when the user enters something.
    Still(Box<Still>),
    /// Runs scripts, which change it at any time.
    Live(Box<Live>),
}

struct Still {
    workshop: Workshop<Sheet>,
    /// What the user can operate. This stays the same without scripts.
    controls: HashMap<NodeId, Control>,
    has_scripts: bool,
    /// Whether the user has entered something.
    is_used: bool,
    /// Whether the styles of the page depend on what has changed since the last layout.
    has_new_states: bool,
    /// The part of the page that the user has gone to, by the end of its address.
    part: Option<String>,
    counts: Arc<Counts>,
    /// How many resources had arrived when the page was last laid out.
    used: usize,
    /// How many rows the terminal had then.
    height: usize,
    /// How tall its frames were then.
    rows: FrameRows,
    redraw: Option<Redraw>,
    /// The boxes that the user wants in their original width.
    originals: Originals,
    /// The video or sound that Ocelot plays.
    playing: Option<Playing>,
    /// What the page has been laid out for, unless it still is as it was first.
    fit: Option<Fit>,
    /// The parts of pictures that are being worked out.
    tiles: Vec<(Tile, Answer<Vec<u8>>)>,
    /// The same for whole pictures that move.
    films: Vec<(Reel, Making)>,
}

/// A film that is on its way.
enum Making {
    /// First comes what it is made from.
    Recipe(Answer<Option<Recipe>>),
    Film(Answer<Made>),
}

impl Making {
    fn poll(&mut self, cx: &mut Context) -> Poll<Made> {
        if let Self::Recipe(answer) = self {
            let Some(recipe) = ready!(Pin::new(answer).poll(cx)).ok().flatten() else {
                return Poll::Ready(Made::Gone);
            };
            *self = Self::Film(aside(move |is_wanted| recipe.make(is_wanted)));
        }
        match self {
            Self::Film(answer) => {
                let made = Pin::new(answer).poll(cx);
                made.map(|made| made.unwrap_or(Made::Nothing))
            }
            Self::Recipe(_) => Poll::Pending,
        }
    }
}

/// What a page without scripts is laid out for.
#[derive(Clone)]
struct Fit {
    cols: usize,
    rows: usize,
    /// The row at the top of the screen.
    top: usize,
    is_article: bool,
    frame_rows: FrameRows,
    /// The boxes that the user wants in their original width.
    originals: Originals,
    playing: Option<Playing>,
}

/// A new layout of a page without scripts that is on its way.
struct Redraw {
    fit: Fit,
    /// How many layouts there will have been for the same reason.
    round: usize,
    /// Whether everything stays where it is, because only a box has scrolled sideways or a video plays.
    is_slide: bool,
    answer: Answer<Drawn>,
    drawn: Option<Result<Drawn, String>>,
}

struct Drawn {
    painting: Painting,
    /// The row that should be at the top of the screen, if the user gets back to one.
    back: Option<usize>,
    extent: Extent,
    /// How many resources had arrived.
    used: usize,
}

/// The document of a page without scripts, and what else its drawing depends on. It stays on a thread of
/// its own.
struct Sheet {
    doc: BaseDocument,
    fixes: Fixes,
    entered: Entered,
    places: Places,
    /// Whether the page may look different now because of what the user has done.
    is_touched: bool,
    unfolded: Unfolded,
    overlays: Overlays,
    ground: Ground,
    /// The pictures in the last drawing, if the terminal can draw them.
    negatives: Negatives,
    /// Set if it only shows its article.
    reading: Option<Reading>,
    counts: Arc<Counts>,
    /// How many resources had arrived at the last layout.
    used: usize,
    originals: Originals,
}

/// What there is to know about a page without scripts when it is shown for the first time.
struct Opened {
    title: String,
    painting: Painting,
    controls: HashMap<NodeId, Control>,
    has_scripts: bool,
}

impl Still {
    /// Has the pixels of a tile worked out.
    fn develop(&mut self, tile: Tile) {
        let answer = self
            .workshop
            .ask(move |sheet| sheet.negatives.develop(tile, None));
        self.tiles.push((tile, answer));
    }

    /// Has all frames of a picture worked out. The page can be laid out again in the meantime.
    fn film(&mut self, reel: Reel) {
        let answer = self.workshop.ask(move |sheet| sheet.negatives.recipe(reel));
        self.films.push((reel, Making::Recipe(answer)));
    }

    fn poll_pictures(&mut self, cx: &mut Context) -> Poll<FromPage> {
        for (index, (tile, answer)) in self.tiles.iter_mut().enumerate() {
            if let Poll::Ready(pixels) = Pin::new(answer).poll(cx) {
                let (tile, pixels) = (*tile, pixels.unwrap_or_default());
                self.tiles.remove(index);
                return Poll::Ready(FromPage::Developed { tile, pixels });
            }
        }
        for (index, (reel, making)) in self.films.iter_mut().enumerate() {
            if let Poll::Ready(made) = making.poll(cx) {
                let reel = *reel;
                self.films.remove(index);
                return Poll::Ready(FromPage::Filmed { reel, made });
            }
        }
        Poll::Pending
    }
}

impl Sheet {
    fn new(doc: BaseDocument, ground: Ground, counts: Arc<Counts>, has_pictures: bool) -> Self {
        let mut sheet = Self {
            doc,
            fixes: Fixes::new(has_pictures),
            entered: Entered::default(),
            places: Places::default(),
            is_touched: false,
            unfolded: Unfolded::default(),
            overlays: Overlays::default(),
            ground,
            negatives: Negatives::default(),
            reading: None,
            counts,
            used: 0,
            originals: Originals::new(),
        };
        sheet.settle();
        sheet
    }

    /// Lets the styles know what has been entered. Tells whether they depend on that.
    fn settle(&mut self) -> bool {
        let root = self.doc.root_node().id;
        let changed = states::settle(&mut self.doc, &self.entered, root);
        self.has_effect(changed)
    }

    /// Goes to a part of the page, by the end of its address. Tells whether the page may look different then.
    fn aim(&mut self, part: Option<&str>) -> bool {
        let changed = self.places.aim(&mut self.doc, part);
        self.has_effect(changed)
    }

    fn has_effect(&mut self, changed: ElementState) -> bool {
        let has_effect = self.doc.style_depends_on_state(changed);
        if has_effect {
            states::restyle(&mut self.doc);
            self.is_touched = true;
        }
        has_effect
    }

    /// Draws the page for the first time, after it has been laid out.
    fn open(&mut self) -> Opened {
        let doc = &mut self.doc;
        let title = doc.find_title_node().map(plain_text).unwrap_or_default();
        let nodes = || inside(doc, doc.root_node().id);
        let controls = nodes().filter_map(|node| Some((node.id, Control::of(node)?)));
        let controls = controls.collect();
        let has_scripts = nodes().any(|node| tag(node) == "script" && attr(node, "src").is_some());
        self.fixes.apply(doc);
        let (painting, _) = self.unfold(&FrameRows::default(), 0);
        Opened {
            title,
            painting,
            controls,
            has_scripts,
        }
    }

    fn draw(&mut self) -> Painting {
        let mut painting =
            paint::paint(&self.doc, &self.entered, None, &self.unfolded, self.ground);
        self.negatives = std::mem::take(&mut painting.negatives);
        painting
    }

    /// Opens the areas of the page and draws it. Takes the row at the top of the screen, and gives the one that
    /// should be there afterwards if the user gets back to one.
    fn unfold(&mut self, frames: &FrameRows, top: usize) -> (Painting, Option<usize>) {
        let (doc, overlays) = (&mut self.doc, &mut self.overlays);
        let is_touched = std::mem::take(&mut self.is_touched);
        if self.reading.is_some() {
            let (lifts, originals) = (Lifts::default(), &self.originals);
            self.unfolded = Unfolded::with_panes(doc, frames, lifts, originals, false);
            return (self.draw(), None);
        }
        let top = top as f64 * CELL_H;
        if is_touched {
            overlays.touch(doc, top, None);
        } else {
            overlays.leave(top);
        }
        let lifts = overlays.find(doc, top, None);
        let (originals, has_panes) = (&self.originals, self.ground.has_panes);
        self.unfolded = Unfolded::with_panes(doc, frames, lifts, originals, has_panes);
        let back = overlays.put(doc, &mut self.unfolded);
        let painting = self.draw();
        self.overlays.remember(&self.doc, painting.own_rows(), None);
        let back = back.map(|back| (back / CELL_H).round() as usize);
        (painting, back)
    }

    /// Lays the page out again.
    fn refit(&mut self, fit: &Fit) -> Drawn {
        self.used = self.counts.finished();
        self.originals.clone_from(&fit.originals);
        (self.ground.cols, self.ground.playing) = (fit.cols, fit.playing);
        let doc = &mut self.doc;
        self.unfolded.fold(doc);
        if let Some(reading) = self.reading.take() {
            reading.undo(doc);
        }
        resize(doc, fit.cols, fit.rows);
        // Pictures can also fail after the page has been shown.
        doc.handle_messages();
        self.fixes.describe_pictures(doc);
        fixes::refit(doc);
        if fit.is_article {
            self.reading = Reading::new(doc);
        }
        let (painting, back) = self.unfold(&fit.frame_rows, fit.top);
        Drawn {
            painting,
            back,
            extent: self.extent(fit),
            used: self.used,
        }
    }

    fn extent(&self, fit: &Fit) -> Extent {
        match self.reading {
            Some(_) => Extent::Article,
            None if fit.is_article => Extent::NoArticle,
            None => Extent::Whole,
        }
    }

    /// Only draws the page again, after a box has scrolled sideways or a video has started or ended.
    fn slide(&mut self, fit: &Fit) -> Drawn {
        self.originals.clone_from(&fit.originals);
        self.ground.playing = fit.playing;
        self.unfolded.slide(&mut self.doc, &self.originals);
        Drawn {
            painting: self.draw(),
            back: None,
            extent: self.extent(fit),
            used: self.used,
        }
    }
}

/// Lays out and draws a page that only has text, and that needs nothing from anywhere.
pub fn lay_out_text(html: String, rows: usize, ground: Ground) -> Painting {
    let viewport = viewport_in(ground.cols, rows, false);
    let mut doc = parse_still(&html.into(), viewport, None, None, "");
    doc.resolve_at_time_origin();
    let mut sheet = Sheet::new(doc, ground, Arc::default(), false);
    sheet.open().painting
}

impl Page {
    #[cfg(test)]
    pub fn new(url: Url, html: String, cols: usize, rows: usize) -> Result<Self, String> {
        Self::with_titles(url, html, (cols, rows), false)
    }

    /// The same with large titles, or without.
    #[cfg(test)]
    pub fn with_titles(
        url: Url,
        html: String,
        size: (usize, usize),
        are_large: bool,
    ) -> Result<Self, String> {
        Self::drawn_on(url, html, size, are_large, Ground::white(size.0, true))
    }

    /// The same with areas that scroll by themselves.
    #[cfg(test)]
    pub fn with_areas(url: Url, html: String, cols: usize, rows: usize) -> Result<Self, String> {
        let ground = Ground {
            has_panes: true,
            ..Ground::white(cols, true)
        };
        Self::drawn_on(url, html, (cols, rows), false, ground)
    }

    #[cfg(test)]
    fn drawn_on(
        url: Url,
        html: String,
        (cols, rows): (usize, usize),
        are_large: bool,
        ground: Ground,
    ) -> Result<Self, String> {
        let base = Some(url.to_string());
        let part = url.fragment().map(str::to_owned);
        let make = move || {
            let pane = Pane::new(viewport(cols, rows), None, are_large);
            let doc = parse_still(&html.into(), pane, base, None, "");
            let mut sheet = Sheet::new(doc, ground, Arc::default(), true);
            sheet.aim(part.as_deref());
            sheet.doc.resolve_at_time_origin();
            sheet
        };
        let open = async { Self::still_on(Workshop::open(make).await?, url, rows).await };
        wait_for(open, None).unwrap()
    }

    /// A page that does not run scripts.
    async fn still_on(workshop: Workshop<Sheet>, url: Url, rows: usize) -> Result<Self, String> {
        let open = |sheet: &mut Sheet| (sheet.open(), sheet.counts.clone());
        let (mut opened, counts) = workshop.ask(open).await?;
        opened.painting.arrange();
        let part = url.fragment().map(str::to_owned);
        Ok(Self {
            id: next_id(),
            url,
            charset: UTF_8,
            title: opened.title,
            problem: None,
            login: None,
            painting: opened.painting,
            drawings: 1,
            picture: None,
            paper: None,
            is_answer: false,
            next: None,
            with_scripts: None,
            ties: Ties::Any,
            source: Source::Still(Box::new(Still {
                workshop,
                controls: opened.controls,
                has_scripts: opened.has_scripts,
                is_used: false,
                has_new_states: false,
                part,
                counts,
                used: 0,
                height: rows,
                rows: FrameRows::default(),
                redraw: None,
                originals: Originals::new(),
                playing: None,
                fit: None,
                tiles: Vec::new(),
                films: Vec::new(),
            })),
            has_view: true,
            main_start: 0,
            unmet: None,
            is_settled: true,
            wants_article: false,
            extent: Extent::Whole,
            asked_at: None,
            starts_at: None,
            is_darkened: None,
            is_partial: false,
            frames: Frames::default(),
        })
    }

    /// A page that runs scripts. It is empty until it sends a view.
    pub fn live(url: Url, live: Live, cols: usize) -> Self {
        Self {
            id: next_id(),
            url,
            charset: UTF_8,
            title: String::new(),
            problem: None,
            login: None,
            painting: Painting::empty(cols),
            drawings: 1,
            picture: None,
            paper: None,
            is_answer: false,
            next: None,
            with_scripts: None,
            ties: Ties::Any,
            source: Source::Live(Box::new(live)),
            has_view: false,
            main_start: 0,
            unmet: None,
            is_settled: false,
            wants_article: false,
            extent: Extent::Whole,
            asked_at: None,
            starts_at: None,
            is_darkened: None,
            is_partial: false,
            frames: Frames::default(),
        }
    }

    fn still(&self) -> Option<&Still> {
        match &self.source {
            Source::Still(still) => Some(still),
            Source::Live(_) => None,
        }
    }

    pub fn as_live(&mut self) -> Option<&mut Live> {
        match &mut self.source {
            Source::Still(_) => None,
            Source::Live(live) => Some(live),
        }
    }

    pub fn stance(&self) -> Stance {
        Stance {
            origin: self.url.origin().ascii_serialization(),
            ties: self.ties,
        }
    }

    /// Whether this is a PDF that the user sees as it is printed, and not only its text.
    pub fn is_printed(&self) -> bool {
        self.paper.is_some() && !self.painting.prints.is_empty()
    }

    /// Whether some letters of a PDF are still on their way.
    pub fn awaits_letters(&self) -> bool {
        self.is_printed() && self.paper.as_ref().is_some_and(|paper| !paper.is_read())
    }

    pub fn is_live(&self) -> bool {
        matches!(self.source, Source::Live(_))
    }

    /// Whether its scripts have heard of everything that has happened in other pages.
    fn knows_all(&self) -> bool {
        match &self.source {
            Source::Still(_) => true,
            Source::Live(live) => live.knows_all(),
        }
    }

    pub fn has_view(&self) -> bool {
        self.has_view
    }

    /// Whether this page has scripts that do not run, and almost nothing else.
    pub fn needs_scripts(&self) -> bool {
        /// A page with fewer letters than this has nothing to read.
        const LITTLE: usize = 250;
        let letters = self.painting.whole().text_cells();
        let letters = letters.flat_map(|shown| shown.text().collect::<Vec<_>>());
        let letters = letters.filter(|c| c.is_alphanumeric());
        self.still().is_some_and(|still| still.has_scripts) && letters.take(LITTLE).count() < LITTLE
    }

    /// Notes that the page wants to do something by itself. Only the first time counts.
    pub fn plan(&mut self, refresh: Refresh) {
        if self.next.is_none() {
            self.next = Next::new(refresh, Place::of(&self.url));
        }
    }

    /// The request for where the page goes by itself.
    pub fn next_request(&self) -> Option<Request> {
        let next = self.next.as_ref()?;
        Some(forms::follow(&self.url, next.url.clone()))
    }

    /// Waits until the page goes somewhere by itself. It stays if the user has entered something, which
    /// would be lost.
    pub fn poll_next(&mut self, cx: &mut Context) -> Poll<Request> {
        let is_used = self.is_used();
        let Some(next) = &mut self.next else {
            return Poll::Pending;
        };
        if is_used && !next.is_at_once() {
            self.next = None;
            return Poll::Pending;
        }
        if next.poll(cx).is_pending() {
            return Poll::Pending;
        }
        let request = self.next_request();
        self.next = None;
        request.map_or(Poll::Pending, Poll::Ready)
    }

    /// Whether the user has entered something.
    pub fn is_used(&self) -> bool {
        self.is_unsaved() || self.has_entries()
    }

    /// Whether this is a PDF with something filled in that the user has not saved.
    pub fn is_unsaved(&self) -> bool {
        let is_unsaved = self.paper.as_ref().is_some_and(Paper::is_unsaved);
        is_unsaved || self.is_filling() && self.has_entries()
    }

    /// Whether the process of a PDF has yet to deal with what the user has filled in.
    pub fn is_filling(&self) -> bool {
        match (&self.paper, &self.source) {
            (Some(paper), Source::Live(live)) => live.told != paper.filled && !live.is_over(),
            _ => false,
        }
    }

    fn has_entries(&self) -> bool {
        match &self.source {
            Source::Still(still) => still.is_used,
            Source::Live(live) => live.is_used,
        }
    }

    /// Shows what a page with scripts looks like now. Takes the row at the top of the screen, and
    /// gives the row that should be there afterwards.
    pub fn show(&mut self, mut view: View, top: usize) -> usize {
        // At its start, a page stays there even if something is added above.
        let is_start = view.extent.is_article() && self.starts_at.take() == Some(top);
        let has_other_rows = view.extent.is_article() != self.shows_article();
        let (panes, scrolls) = (&view.painting.panes, view.scrolls);
        let live = self.as_live();
        let knows_all = live.is_none_or(|live| live.note_panes(panes, scrolls));
        // What the user has done since counts more than what scripts have done.
        let is_kept = |pane: &crate::panes::Pane| !pane.is_moved || !knows_all;
        view.painting.scroll_like(&self.painting, is_kept);
        let is_part = view.painting.part.is_some();
        if is_part && !Form::of(&self.painting).fits(&Form::of(&view.painting)) {
            if let Some(live) = self.as_live() {
                live.tell(ToPage::Seen);
                live.tell(ToPage::Whole);
            }
            return top;
        }
        let has_started = top == 0 && self.painting.main_scroll() == 0;
        let rows = self.as_live().map_or(0, |live| live.rows());
        let on_paper = (self.paper.as_mut())
            .map(|paper| paper.follow(&self.painting, &view.painting, top, rows));
        let row = view.scroll.unwrap_or_else(|| match top {
            _ if is_start => top,
            _ if let Some(row) = on_paper => row,
            0 if has_started || !has_other_rows => 0,
            _ => (self.painting).follow(top, &mut view.painting, has_other_rows),
        });
        self.title = view.title;
        if let Some(paper) = self.paper.as_ref().filter(|_| self.title.is_empty()) {
            self.title.clone_from(&paper.name);
        }
        self.extent = view.extent;
        self.asked_at.get_or_insert_with(Instant::now);
        (self.has_view, self.is_settled) = (true, false);
        self.is_partial = is_part;
        match is_part {
            true => self.add_part(view.painting),
            false => self.set_painting(view.painting),
        }
        let row = self.meet(row);
        if let Some(live) = self.as_live() {
            live.tell(ToPage::Seen);
            if has_other_rows {
                live.start_at(row);
            }
        }
        row
    }

    /// Shows the pages of a PDF in another size. Tells whether that changes anything.
    pub fn zoom(&mut self, zoom: Zoom) -> bool {
        let Some(paper) = &mut self.paper else {
            return false;
        };
        let has_changed = paper.take_zoom(zoom);
        let percent = paper.zoom();
        if let Some(live) = self.as_live().filter(|_| has_changed) {
            live.tell(ToPage::Zoom(percent));
        }
        has_changed
    }

    /// Scrolls a PDF sideways.
    pub fn shift(&mut self, cols: i32) {
        if let Some(live) = self.as_live() {
            live.tell(ToPage::Shift(cols));
        }
    }

    /// Shows only the article of the page, or all of it again. A page without scripts needs a
    /// [`Page::refit`] afterwards.
    pub fn read(&mut self, is_wanted: bool) {
        self.wants_article = is_wanted;
        self.asked_at = self.has_view.then(Instant::now);
        if let Some(live) = self.as_live() {
            live.tell(ToPage::Read(is_wanted));
            self.is_settled = false;
        }
    }

    /// The same for a page that has just loaded, and that starts at a row of its article. A page without
    /// scripts needs a [`Page::show_refit`] afterwards.
    pub fn open_article(&mut self, row: usize) {
        self.read(true);
        self.starts_at = Some(row);
        if !self.is_live() {
            let (cols, rows) = self.size();
            self.begin_refit(cols, rows, 0);
        }
    }

    /// Whether the user wants to see only the article of the page.
    pub fn wants_article(&self) -> bool {
        self.wants_article
    }

    pub fn shows_article(&self) -> bool {
        self.extent.is_article()
    }

    /// Whether the article may still come.
    pub fn awaits_article(&self) -> bool {
        self.wants_article && !self.shows_article()
    }

    /// Whether the user wants to see the article of a page that has none. Scripts can still add one until
    /// the page has loaded, but some pages never stop loading.
    pub fn lacks_article(&self) -> bool {
        let is_late = || {
            self.asked_at
                .is_some_and(|at| at.elapsed() >= ARTICLE_PATIENCE)
        };
        self.wants_article && self.extent == Extent::NoArticle && (self.is_settled || is_late())
    }

    /// Lays the page out again, for another terminal size or with resources that have arrived.
    /// Takes the row at the top of the screen, and gives the row where the same content is now.
    /// Pages with scripts do this themselves when they get to it.
    pub fn refit(&mut self, cols: usize, rows: usize, top: usize) -> Result<usize, String> {
        self.begin_refit(cols, rows, top);
        self.show_refit(top, None).unwrap_or(Ok(top))
    }

    /// Starts to lay the page out again. It looks as before until [`Page::show_refit`].
    pub fn begin_refit(&mut self, cols: usize, rows: usize, top: usize) {
        let has_new_frames = self.renew_frames();
        match &mut self.source {
            Source::Still(still) => {
                let fit = Fit {
                    cols,
                    rows,
                    top,
                    is_article: self.wants_article,
                    frame_rows: self.frames.rows(),
                    originals: still.originals.clone(),
                    playing: still.playing,
                };
                self.begin_round(fit, 1);
            }
            Source::Live(live) => {
                live.resize(cols, rows);
                if has_new_frames {
                    self.draw_frames();
                }
            }
        }
    }

    fn begin_round(&mut self, fit: Fit, round: usize) {
        if let Source::Still(still) = &mut self.source {
            still.has_new_states = false;
            let wanted = fit.clone();
            still.fit = Some(fit.clone());
            let answer = still.workshop.ask(move |sheet| sheet.refit(&wanted));
            // If there is one on its way already, nobody needs that any more.
            still.redraw = Some(Redraw {
                fit,
                round,
                is_slide: false,
                answer,
                drawn: None,
            });
        }
    }

    /// Begins to show a box in its original width, or as it was before.
    pub fn widen(&mut self, node: NodeId, is_wide: bool, (cols, rows, top): (usize, usize, usize)) {
        match &mut self.source {
            Source::Still(still) => {
                match is_wide {
                    true => still.originals.insert(node, 0),
                    false => still.originals.remove(&node),
                };
                self.begin_refit(cols, rows, top);
            }
            Source::Live(live) => live.tell(ToPage::Widen { node, is_wide }),
        }
    }

    /// Begins to scroll a box sideways that has its original width.
    pub fn slide(&mut self, node: NodeId, col: usize) {
        self.painting.slide(node, col);
        let still = match &mut self.source {
            Source::Still(still) => still,
            Source::Live(live) => return live.tell(ToPage::Slide { node, col }),
        };
        still.originals.insert(node, col);
        if still.fit.is_some() {
            self.redraw(0);
        }
    }

    /// Leaves room for a video that plays, in front of the player that the page has for it, or shows that again. Takes
    /// the row at the top of the screen.
    pub fn play(&mut self, playing: Playing, is_on: bool, top: usize) {
        match &mut self.source {
            Source::Still(still) => {
                still.playing = is_on.then_some(playing);
                self.redraw(top);
            }
            Source::Live(live) => {
                let Playing { node, is_clip } = playing;
                live.tell(ToPage::Play {
                    node,
                    is_on,
                    is_clip,
                });
            }
        }
    }

    /// Begins to draw the page again. Everything stays where it is.
    fn redraw(&mut self, top: usize) {
        let frame_rows = self.frames.rows();
        let Source::Still(still) = &mut self.source else {
            return;
        };
        let is_slide = still.redraw.as_ref().is_none_or(|redraw| redraw.is_slide);
        let fit = still.fit.get_or_insert_with(|| Fit {
            cols: self.painting.grid.cols,
            rows: still.height,
            top,
            is_article: self.wants_article,
            frame_rows,
            originals: Originals::new(),
            playing: None,
        });
        fit.originals.clone_from(&still.originals);
        fit.playing = still.playing;
        let (fit, wanted) = (fit.clone(), fit.clone());
        // A new layout that is on its way comes too early.
        let answer = still.workshop.ask(move |sheet| match is_slide {
            true => sheet.slide(&wanted),
            false => sheet.refit(&wanted),
        });
        let round = still.redraw.as_ref().map_or(1, |redraw| redraw.round);
        still.redraw = Some(Redraw {
            fit,
            round,
            is_slide,
            answer,
            drawn: None,
        });
    }

    /// Keeps the page from being laid out until the guard is gone.
    #[cfg(test)]
    pub fn hold_up(&self) -> std::sync::mpsc::Sender<()> {
        let (guard, end) = std::sync::mpsc::channel();
        if let Some(still) = self.still() {
            still.workshop.tell(move |_| {
                let _ = end.recv();
            });
        }
        guard
    }

    /// Does as if a picture had arrived.
    #[cfg(test)]
    pub fn get_picture(&self) {
        if let Some(still) = self.still() {
            still.counts.started.fetch_add(1, Ordering::SeqCst);
            drop(InFlight(still.counts.clone()));
        }
    }

    /// Whether a new layout is on its way.
    pub fn awaits_refit(&self) -> bool {
        self.still().is_some_and(|still| still.redraw.is_some())
    }

    /// Waits until the new layout is ready.
    pub fn poll_refit(&mut self, cx: &mut Context) -> Poll<()> {
        let Source::Still(still) = &mut self.source else {
            return Poll::Pending;
        };
        let Some(redraw) = &mut still.redraw else {
            return Poll::Pending;
        };
        if redraw.drawn.is_none() {
            redraw.drawn = Some(ready!(Pin::new(&mut redraw.answer).poll(cx)));
        }
        Poll::Ready(())
    }

    /// Shows the new layout, but does not wait for it longer than the limit. Takes the row at the top of
    /// the screen, and gives the row where the same content is now, or nothing if the page looks as before.
    pub fn show_refit(
        &mut self,
        mut top: usize,
        limit: Option<Duration>,
    ) -> Option<Result<usize, String>> {
        /// Frames can get narrower when they get taller. This is for pages where that never ends.
        const MOST_ROUNDS: usize = 3;
        let start = Instant::now();
        let mut has_come = self.is_live();
        while self.awaits_refit() {
            let left = limit.map(|limit| limit.saturating_sub(start.elapsed()));
            let ready = poll_fn(|cx| self.poll_refit(cx));
            if wait_for(ready, left).is_none() {
                break;
            }
            let Source::Still(still) = &mut self.source else {
                break;
            };
            let Redraw {
                fit, round, drawn, ..
            } = still.redraw.take()?;
            let mut drawn = match drawn? {
                Ok(drawn) => drawn,
                Err(message) => {
                    // There is no use in trying again until something else arrives.
                    still.used = still.counts.finished();
                    return Some(Err(message));
                }
            };
            (still.used, still.height) = (drawn.used, fit.rows);
            if let Some(picture) = &mut self.picture {
                picture.rows = fit.rows;
            }
            let is_start = drawn.extent.is_article() && self.starts_at.take() == Some(top);
            drawn.painting.scroll_like(&self.painting, |_| true);
            if let Some(back) = drawn.back {
                top = back;
            } else if !is_start {
                let has_other_rows = drawn.extent.is_article() != self.extent.is_article();
                top = (self.painting).follow(top, &mut drawn.painting, has_other_rows);
            }
            self.extent = drawn.extent;
            self.set_painting(drawn.painting);
            has_come = true;
            let frame_rows = self.frames.rows();
            if fit.frame_rows != frame_rows && round < MOST_ROUNDS {
                self.begin_round(Fit { frame_rows, ..fit }, round + 1);
            } else if let Source::Still(still) = &mut self.source {
                still.rows = frame_rows;
            }
        }
        has_come.then_some(Ok(top))
    }

    /// Whether the page is laid out for this terminal size and shows what the user wants to see, or will be
    /// soon. Only pictures and areas that scroll by themselves depend on the height.
    pub fn fits(&self, cols: usize, rows: usize) -> bool {
        let picture = self.picture.as_ref();
        if let Some(redraw) = self.still().and_then(|still| still.redraw.as_ref()) {
            let has_areas = !self.painting.panes.is_empty();
            let has_rows = (picture.is_none() && !has_areas) || redraw.fit.rows == rows;
            return redraw.fit.cols == cols
                && has_rows
                && redraw.fit.is_article == self.wants_article;
        }
        let is_right = self.is_live() || self.wants_article == self.shows_article();
        let is_right = is_right && !self.has_new_states();
        let height = self.still().map(|still| still.height);
        let has_rows = picture.is_none_or(|picture| picture.rows == rows)
            && (self.painting.panes.is_empty() || height.is_none_or(|height| height == rows));
        self.painting.grid.cols == cols && has_rows && is_right
    }

    /// How many columns and rows a page without scripts is laid out for.
    pub fn size(&self) -> (usize, usize) {
        let rows = self.still().map_or(0, |still| still.height);
        (self.painting.grid.cols, rows)
    }

    fn set_painting(&mut self, painting: Painting) {
        self.painting = painting;
        self.darken();
        self.start_in_main(self.main_start);
        self.drawings += 1;
        self.place_frames();
    }

    /// Asks for everything that has changed out of sight, for someone who wants to go through all of the page.
    pub fn catch_up(&mut self) {
        if self.is_partial
            && let Some(live) = self.as_live()
        {
            live.tell(ToPage::Whole);
        }
    }

    /// Puts some rows that have been drawn again in their places.
    fn add_part(&mut self, mut part: Painting) {
        if self.frames.darkens() && self.is_darkened == Some(true) {
            turn_dark(&mut part);
        }
        self.painting.put_in(part);
        self.start_in_main(self.main_start);
        self.drawings += 1;
        self.place_frames();
    }

    /// Scrolls the area that the page is about to where it was when the page was here the last time. If scripts still
    /// have to fill it, this happens later.
    pub fn start_in_main(&mut self, row: usize) {
        self.main_start = row;
        if row > 0
            && let Some(main) = self.painting.main_pane()
        {
            let is_there = self.painting.panes[main].last() >= row;
            let has_started = self.painting.panes[main].scroll > 0;
            if is_there && !has_started {
                self.painting.scroll_pane(main, row);
            }
            if is_there || has_started {
                self.main_start = 0;
            }
        }
    }

    /// Gives the page dark colors if it should have some and is light, and puts it together. What is in its frames comes
    /// later.
    fn darken(&mut self) {
        if self.frames.darkens() {
            self.painting.take_apart();
            self.darken_drawing();
        }
        self.painting.arrange();
    }

    fn darken_drawing(&mut self) {
        // A page that is almost as dark as light should not change all the time.
        let least = match self.is_darkened {
            None => 0.5,
            Some(true) => 0.35,
            Some(false) => 0.65,
        };
        let is_light = self.painting.grid.lightness() >= least;
        self.is_darkened = Some(is_light);
        if is_light {
            turn_dark(&mut self.painting);
        }
    }

    /// Draws the page again without changing its layout, to show what the user has entered.
    fn repaint(&mut self) -> Result<(), String> {
        // What is on its way does not show it yet, and must not come later.
        let _ = self.show_refit(0, None);
        if let Source::Still(still) = &self.source {
            let mut painting = still.workshop.ask(|sheet| sheet.draw()).wait()?;
            painting.scroll_like(&self.painting, |_| true);
            self.set_painting(painting);
        }
        Ok(())
    }

    /// Changes what the user has entered in a page without scripts. If it [`Page::has_new_states`] then,
    /// it needs a [`Page::refit`].
    fn enter(&mut self, change: impl FnOnce(&mut Sheet) + Send + 'static) {
        if let Source::Still(still) = &mut self.source {
            let change = still.workshop.ask(|sheet| {
                change(sheet);
                (!sheet.entered.is_empty(), sheet.settle())
            });
            let (is_used, has_effect) = change.wait().unwrap_or((true, false));
            still.is_used = is_used;
            still.has_new_states |= has_effect;
        }
    }

    /// Whether the styles of a page without scripts depend on what has changed since the last layout.
    pub fn has_new_states(&self) -> bool {
        self.still().is_some_and(|still| still.has_new_states)
    }

    /// Goes to the part of a page without scripts that an address names. The page needs a [`Page::refit`]
    /// if it [`Page::has_new_states`] afterwards.
    pub fn aim(&mut self, url: &Url) {
        let part = url.fragment().map(str::to_owned);
        if let Source::Still(still) = &mut self.source
            && still.part != part
        {
            still.part.clone_from(&part);
            let aim = still.workshop.ask(move |sheet| sheet.aim(part.as_deref()));
            still.has_new_states |= aim.wait().unwrap_or(false);
        }
    }

    /// What an element of the page is to the user. In a page with scripts, only text fields and
    /// menus that can be used are anything, because the page itself decides what the others do.
    pub fn control(&self, id: NodeId) -> Option<Control> {
        match &self.source {
            Source::Still(still) => still.controls.get(&id).copied(),
            Source::Live(_) => {
                let field = self.field(id).filter(|field| field.is_usable)?;
                Some(field.control)
            }
        }
    }

    fn field(&self, id: NodeId) -> Option<&Field> {
        self.painting.own_fields().find(|field| field.id == id)
    }

    pub fn text(&self, field: NodeId) -> String {
        self.field(field)
            .map_or(String::new(), |field| field.text.clone())
    }

    /// How many letters fit in a field, if that is not the business of the page itself.
    pub fn longest_text(&self, field: NodeId) -> Option<usize> {
        self.field(field)?.longest
    }

    /// Stores what the user has typed in a field and is done with.
    pub fn set_text(&mut self, field: NodeId, text: String) -> Result<(), String> {
        match &mut self.source {
            // It has learned about every key already.
            Source::Live(live) => live.tell(ToPage::Leave(field)),
            Source::Still(_) if self.painting.text_of(field) != Some(&text) => {
                self.enter(move |sheet| {
                    sheet.entered.type_text(field, text);
                    sheet.entered.leave([field]);
                });
                self.repaint()?;
            }
            Source::Still(_) => {}
        }
        Ok(())
    }

    /// What a menu lets the user choose.
    pub fn choices(&self, select: NodeId) -> Vec<Choice> {
        self.field(select)
            .map_or(Vec::new(), |field| field.choices.clone())
    }

    pub fn chosen(&self, select: NodeId) -> Vec<NodeId> {
        self.field(select)
            .map_or(Vec::new(), |field| field.chosen.clone())
    }

    pub fn takes_several(&self, select: NodeId) -> bool {
        self.field(select).is_some_and(|field| field.takes_several)
    }

    /// What to choose for a file field on a page without scripts.
    pub fn file_wish(&self, field: NodeId) -> Option<FileWish> {
        let wish = move |sheet: &mut Sheet| sheet.doc.get_node(field).map(FileWish::of);
        self.still()?.workshop.ask(wish).wait().ok()?
    }

    /// Whether the user has just used this page, so that it may ask for files.
    pub fn take_touch(&mut self) -> bool {
        match &mut self.source {
            Source::Live(live) => live.take_touch(),
            Source::Still(_) => false,
        }
    }

    /// Puts the files that the user has chosen in a field.
    pub fn attach(&mut self, field: NodeId, files: Vec<Upload>) -> Result<(), String> {
        match &mut self.source {
            Source::Live(live) => live.tell(ToPage::Attach { field, files }),
            Source::Still(_) => {
                self.enter(move |sheet| {
                    sheet.entered.set_files(field, files);
                    sheet.entered.leave([field]);
                });
                self.repaint()?;
            }
        }
        Ok(())
    }

    pub fn choose(&mut self, select: NodeId, option: NodeId) -> Result<(), String> {
        match &mut self.source {
            Source::Live(live) => live.tell(ToPage::Choose { select, option }),
            Source::Still(_) => {
                self.enter(move |Sheet { doc, entered, .. }| {
                    if let Some(node) = doc.get_node(select) {
                        entered.choose(doc, node, option);
                        entered.leave([select]);
                    }
                });
                self.repaint()?;
            }
        }
        Ok(())
    }

    /// Operates a control that has only one use. The page needs a [`Page::refit`] afterwards,
    /// because this can show or hide other parts of it.
    pub fn toggle(&mut self, control: NodeId) {
        if let Some(still) = self.still() {
            let toggle = move |sheet: &mut Sheet| {
                forms::toggle(&mut sheet.doc, control);
                sheet.entered.leave([control]);
                sheet.settle();
                states::restyle(&mut sheet.doc);
                sheet.is_touched = true;
            };
            still.workshop.tell(toggle);
        }
    }

    /// Undoes everything the user entered in the form that a button belongs to. The page needs a
    /// [`Page::refit`] afterwards.
    pub fn reset(&mut self, button: NodeId) {
        self.enter(move |Sheet { doc, entered, .. }| {
            let node = doc.get_node(button);
            if let Some(form) = node.and_then(|node| forms::owner(doc, node)) {
                entered.reset(doc, form);
            }
        });
    }

    /// The request that sends the form a control belongs to.
    pub fn submit(&self, control: NodeId) -> Result<Request, String> {
        match &self.source {
            Source::Still(still) => {
                let (url, charset) = (self.url.clone(), self.charset);
                let send = move |Sheet { doc, entered, .. }: &mut Sheet| {
                    entered.send(doc, (&url, charset), control)
                };
                still.workshop.ask(send).wait()?
            }
            Source::Live(_) => Err("This page sends its forms itself".into()),
        }
    }

    /// The name of the window that shows the answer to the form that a control belongs to.
    pub fn form_window(&self, control: NodeId) -> String {
        let window = move |sheet: &mut Sheet| forms::window(&sheet.doc, control);
        let window = self.still().map(|still| still.workshop.ask(window).wait());
        window.and_then(Result::ok).unwrap_or_default()
    }

    /// Whether resources are still on their way.
    pub fn is_waiting(&self) -> bool {
        let is_waiting = |still: &Still| still.counts.pending() > 0;
        self.still().is_some_and(is_waiting) || self.frames.are_waiting()
    }

    /// Whether resources have arrived that the page neither shows yet nor will show soon.
    pub fn is_stale(&self) -> bool {
        let has_new = |still: &Still| {
            let is_old = still.counts.finished() > still.used || still.rows != self.frames.rows();
            is_old && still.redraw.is_none()
        };
        self.still().is_some_and(has_new) || self.frames.are_stale()
    }

    /// The full address of an image on this page.
    pub fn resolve_image(&self, source: &str) -> Result<Url, String> {
        match self.base().join(source.trim()) {
            Ok(url) if url.scheme() == "data" => Ok(url),
            _ => self.resolve(source),
        }
    }

    /// The full address of a link on this page, if it is one the browser can open.
    pub fn resolve(&self, href: &str) -> Result<Url, String> {
        let base = self.base();
        self.place(&base).resolve(href)
    }

    /// The complete address of a link, even if Ocelot cannot open it.
    pub fn complete(&self, href: &str) -> Result<Url, String> {
        let base = self.base();
        self.place(&base).complete(href)
    }

    /// What the addresses on this page are relative to.
    fn base(&self) -> Cow<'_, Url> {
        let base = self.painting.base.as_deref();
        let base = base.and_then(|base| Url::parse(base).ok());
        base.map_or(Cow::Borrowed(&self.url), Cow::Owned)
    }

    fn place<'a>(&'a self, base: &'a Url) -> Place<'a> {
        Place {
            page: &self.url,
            base,
            charset: self.charset,
        }
    }
}

/// What the addresses on a page depend on.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub page: &'a Url,
    /// What they are relative to. Pages choose this freely, so it says nothing about what they may do.
    pub base: &'a Url,
    pub charset: Charset,
}

impl<'a> Place<'a> {
    /// The page itself, for addresses that are complete.
    pub fn of(page: &'a Url) -> Self {
        Self {
            page,
            base: page,
            charset: UTF_8,
        }
    }

    /// The full address of a link or form.
    pub fn resolve(self, href: &str) -> Result<Url, String> {
        let url = self.complete(href)?;
        match url.scheme() {
            "http" | "https" => Ok(url),
            // A page from the web has no business opening local files.
            "file" if self.page.scheme() == "file" => Ok(url),
            scheme => Err(format!("Cannot open {scheme}: links")),
        }
    }

    fn complete(self, href: &str) -> Result<Url, String> {
        Url::options()
            .base_url(Some(self.base))
            .encoding_override(Some(&|query| charset::encode_query(query, self.charset)))
            .parse(href.trim())
            .map_err(|_| format!("Not a valid link: {href}"))
    }
}

/// Loads pages. Clones share connections, cookies and everything else.
#[derive(Clone)]
pub struct Loader {
    gate: Arc<Gate>,
    pub scripts: Arc<Scripts>,
    /// What the pages of the tab have stored.
    session: Arc<Memory>,
    /// Where the user does not want dark colors.
    pub light_sites: Arc<Mutex<Sites>>,
    /// The PDFs that the user wants to see here although their servers want them to be saved.
    shown_files: Arc<Mutex<HashSet<Url>>>,
    /// Those of PDFs, by their [`fingerprint`]. They are only kept until Ocelot quits.
    passwords: Arc<Mutex<HashMap<u64, String>>>,
}

/// Tells files apart.
fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hasher = FxHasher::default();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Which pages may run scripts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Allow {
    /// The ones that the user has chosen.
    Chosen,
    None,
    All,
}

/// What the user should know before they log in.
#[derive(Clone, PartialEq, Debug)]
pub struct Wish {
    /// The name that they have given last if the server did not accept it with its password.
    pub refused: Option<String>,
}

/// How to show a page.
#[derive(Clone, Copy)]
pub struct Manner {
    pub cols: usize,
    pub rows: usize,
    /// How long images may hold up the page. The ones that take longer only show after a
    /// [`Page::refit`].
    pub patience: Duration,
    pub scripts: Allow,
    /// Whether the page can use files that Ocelot has kept.
    pub reuse: Reuse,
    /// Whether to show pictures and not only text.
    pub has_pictures: bool,
    /// The same for those that pages have behind their text.
    pub has_backdrops: bool,
    /// Whether the user prefers dark pages.
    pub is_dark: bool,
    /// Whether to give dark colors to those that have none.
    pub darkens: bool,
    /// How many pixels there are for one of the page, if the terminal can draw pictures itself.
    pub density: Option<f32>,
    /// Whether the terminal can draw large letters, for titles.
    pub has_large_titles: bool,
    /// Whether some areas of the page scroll by themselves.
    pub has_panes: bool,
    /// How wide and high a cell is, in pixels, if the terminal can draw pictures itself.
    pub cell: Option<(u16, u16)>,
}

impl Manner {
    fn runs_scripts_of(&self, scripts: &Scripts, page: &Url) -> bool {
        match self.scripts {
            Allow::Chosen => lock(&scripts.sites).contains(page),
            Allow::None => false,
            Allow::All => true,
        }
    }

    /// The stylesheet that hides what nobody should see. Takes the one that hides ads.
    fn hiding(&self, ads: String) -> String {
        if self.has_pictures {
            ads
        } else {
            ads + NO_PICTURES
        }
    }
}

/// The text that a page is made from.
#[derive(Clone, Serialize, Deserialize)]
pub struct Markup {
    pub text: String,
    /// How the server has stored the text. What the page sends has to be the same.
    pub charset: Charset,
    /// Whether it follows the rules of XML. Only what the server says matters, because many pages
    /// claim to be XHTML without following its rules.
    pub is_xml: bool,
    /// Whether another page has written this into one of its frames, so that it has no address.
    pub is_part: bool,
}

impl From<String> for Markup {
    fn from(text: String) -> Self {
        Self {
            text,
            charset: UTF_8,
            is_xml: false,
            is_part: false,
        }
    }
}

/// What the user finds at an address.
pub enum Visit {
    Page(Box<Page>),
    /// Something that is not shown.
    File(Box<Offer>),
    /// A PDF that needs a password.
    Locked(Box<Locked>),
}

/// The same before a page is laid out.
enum Loaded {
    Html(Box<Html>),
    File(Box<Offer>),
    Paper(Box<PaperFile>),
}

/// A PDF as the server has sent it.
struct PaperFile {
    about: Response,
    bytes: Vec<u8>,
    /// How to ask for it again.
    origin: Option<Origin>,
}

impl PaperFile {
    /// Lets the user save it.
    fn into_offer(self) -> Offer {
        let mut response = self.about;
        response.body = self.bytes.into();
        Offer::new(response, self.origin)
    }
}

/// A PDF that can only be read with a password.
pub struct Locked {
    file: PaperFile,
    manner: Manner,
    /// Whether the user has typed one that is wrong.
    pub is_again: bool,
}

impl Locked {
    pub fn name(&self) -> String {
        downloads::file_name(&self.file.about)
    }

    /// Where it is from.
    pub fn url(&self) -> &Url {
        &self.file.about.url
    }

    /// Lets the user save it as it is.
    pub fn into_offer(self) -> Offer {
        let mut offer = self.file.into_offer();
        offer.note = "it has a password".into();
        offer
    }
}

/// The same as the server has sent it.
enum Sent {
    /// What it is, and all of its bytes.
    Text(Box<Response>, Vec<u8>),
    /// The same, and a copy in another format if Ocelot needs that.
    Picture(Box<Response>, Vec<u8>, Option<Vec<u8>>),
    File(Box<Offer>),
    /// A PDF that has only begun to arrive, and how to ask for it again.
    Paper(Box<Response>, Option<Origin>),
}

/// A page as the server has sent it.
struct Html {
    markup: Markup,
    problem: Option<String>,
    login: Option<Wish>,
    asker: Asker,
    /// The stylesheet that hides ads.
    hiding: String,
    /// Set if the page only shows this picture.
    picture: Option<PictureFile>,
    /// What the server wants the page to do by itself.
    refresh: Option<Refresh>,
    ties: Ties,
}

/// The page that has opened a window for another one.
#[derive(Clone)]
pub struct Caller {
    pub asker: Asker,
    /// What it calls the window.
    pub name: String,
    /// The page that the window shows now, or that of the caller if there is none.
    pub before: Stance,
    pub is_first: bool,
}

impl Caller {
    /// What a page may know about this, or nothing if there is no tie between them.
    fn as_opener(&self, page: &Asker, ties: Ties) -> Option<Opener> {
        let origin = page.origin();
        let next = Stance { origin, ties };
        self.before.leads_to(&next, self.is_first).then(|| Opener {
            name: self.name.clone(),
            glimpse: self.asker.seen_by(page),
        })
    }
}

/// The way through pages that send the user on before they show anything.
struct Trail {
    /// How many there have been.
    count: usize,
    /// Whether they may do that without scripts.
    is_free: bool,
    /// The first one that did it because its scripts are off.
    with_scripts: Option<Url>,
    caller: Option<Caller>,
}

impl Trail {
    fn new(is_free: bool) -> Self {
        Self {
            count: 0,
            is_free,
            with_scripts: None,
            caller: None,
        }
    }

    /// Whether to stay with this page even if it sends the user on at once.
    fn has_ended(&self) -> bool {
        self.count >= MAX_FORWARDS
    }
}

impl Loader {
    /// The large requests that pages are sending.
    pub fn uploads(&self) -> Arc<Uploads> {
        self.gate.client.uploads.clone()
    }

    /// What the user has typed for servers that want a name and a password.
    pub fn logins(&self) -> &Logins {
        &self.gate.client.logins
    }

    /// Uses the user's own cookies and everything else that Ocelot remembers.
    pub fn open(shows_log: bool) -> Result<Self, String> {
        let (data, cached) = (files::data_dir().ok(), files::cache_dir().ok());
        let file = |name: &str| Some(data.as_ref()?.join(name));
        let cached = |name: &str| Some(cached.as_ref()?.join(name));

        let cache = cached("files").map_or_else(Cache::default, Cache::open);
        let blocker = Blocker::open(cached("lists"), Sites::open(file("tracker-sites")));
        let mut gate = Gate::new(Client::new(Jar::open_default())?, cache, blocker);
        gate.shows_log = shows_log;
        let storage = file("storage").map_or_else(Storage::default, Storage::open);
        let databases = file("databases").map_or_else(Databases::default, Databases::open);
        let sites = Sites::open(file("script-sites"));
        let mut loader = Self::new(gate, storage, databases, sites);
        loader.light_sites = Arc::new(Mutex::new(Sites::open(file("light-sites"))));
        Ok(loader)
    }

    fn new(gate: Gate, storage: Storage, databases: Databases, sites: Sites) -> Self {
        let gate = Arc::new(gate);
        Self {
            scripts: Arc::new(Scripts::new(gate.clone(), storage, databases, sites)),
            gate,
            session: Arc::default(),
            light_sites: Arc::new(Mutex::new(Sites::open(None))),
            shown_files: Arc::default(),
            passwords: Arc::default(),
        }
    }

    /// The same for the pages of a tab with its own things.
    pub fn in_tab(&self, session: &Arc<Memory>) -> Self {
        Self {
            session: session.clone(),
            ..self.clone()
        }
    }

    /// Remembers nothing, and leaves the user's own files alone.
    #[cfg(test)]
    pub fn forgetful() -> Self {
        Self::with(Blocker::open(None, Sites::open(None)))
    }

    #[cfg(test)]
    pub fn with(blocker: Arc<Blocker>) -> Self {
        Self::with_databases(blocker, Databases::default())
    }

    #[cfg(test)]
    pub fn with_databases(blocker: Arc<Blocker>, databases: Databases) -> Self {
        let client = Client::new(Jar::default()).unwrap();
        let gate = Gate::new(client, Cache::default(), blocker);
        Self::new(gate, Storage::default(), databases, Sites::open(None))
    }

    /// Fetches a file as it is.
    pub async fn load_file(self, url: Url) -> Result<Vec<u8>, String> {
        let request = Request::get(url.clone());
        in_time(&url, PAGE_TIMEOUT, async {
            let response = self.gate.client.open(request, false).await?;
            match response.problem {
                Some(status) => Err(format!("the server answered {status}")),
                None => response.body.all().await,
            }
        })
        .await
    }

    /// How to ask for a file again.
    pub fn origin(&self, request: Request, packed: bool) -> Origin {
        Origin {
            gate: self.gate.clone(),
            request,
            packed,
        }
    }

    /// Asks for something that the user wants to see. Only reads all of it if it can be shown.
    async fn ask(&self, request: Request, manner: &Manner) -> Result<Sent, String> {
        let mut response = self.gate.client.open(request.clone(), false).await?;
        let start = response.body.start().await?.to_vec();
        if response.problem.is_some() || is_readable(&response, &start) {
            let mut body = std::mem::take(&mut response.body);
            let mut scout = self.scout(&response, manner);
            let mut bytes = Vec::new();
            while let Some(part) = body.next().await? {
                if let Some(scout) = &mut scout {
                    scout.read(&part);
                }
                net::add_part(&mut bytes, &part)?;
            }
            return Ok(Sent::Text(Box::new(response), bytes));
        }
        let can_ask_again = request.method == Method::GET;
        let is_wanted = lock(&self.shown_files).contains(&request.url);
        if is_paper(&response, &start, is_wanted) {
            if is_wanted {
                // This is the address that it gets in the history.
                lock(&self.shown_files).insert(response.url.clone());
            }
            let origin = can_ask_again.then(|| self.origin(request, false));
            return Ok(Sent::Paper(Box::new(response), origin));
        }
        let was_unpacked = downloads::was_unpacked(&response, &start);
        if !was_unpacked && is_picture(&response, &start) {
            let bytes = std::mem::take(&mut response.body).all();
            let bytes = timeout(PICTURE_TIMEOUT, bytes).await;
            match bytes.unwrap_or_else(|_| Err("the server took too long".into())) {
                Ok(bytes) => {
                    let png = avif::to_png(&bytes, self.gate.shows_log).await;
                    if picture_style(png.as_ref().unwrap_or(&bytes)).is_some() {
                        return Ok(Sent::Picture(Box::new(response), bytes, png));
                    }
                    response.body = bytes.into();
                }
                // It may still be possible to save it, which can take as long as it needs.
                Err(_) if can_ask_again => {
                    response = self.gate.client.open(request.clone(), false).await?;
                }
                Err(error) => return Err(error),
            }
        }
        let mut packed = false;
        if can_ask_again && was_unpacked {
            let raw = self.gate.client.open(request.clone(), true).await;
            if let Ok(raw) = raw
                && raw.problem.is_none()
            {
                (response, packed) = (raw, true);
            }
        }
        let origin = can_ask_again.then(|| self.origin(request, packed));
        Ok(Sent::File(Box::new(Offer::new(response, origin))))
    }

    /// Someone who asks for the files of a page while it arrives, if it is one.
    fn scout(&self, response: &Response, manner: &Manner) -> Option<Scout> {
        let is_page = response.kind == "text/html" && response.problem.is_none();
        is_page.then(|| {
            let page = &response.url;
            let asker = Asker::new(page.clone(), response.is_local, manner.reuse);
            let runs_scripts = manner.runs_scripts_of(&self.scripts, page);
            Scout::new(self.gate.clone(), asker, runs_scripts)
        })
    }

    /// What has gone wrong since the last time this was called that the user should know.
    pub fn problem(&self) -> Option<String> {
        let cookies = self.gate.client.cookie_problem();
        cookies.or_else(|| self.gate.blocker.problem())
    }

    /// Where the user wants to have ads and trackers.
    pub fn tracker_sites(&self) -> &Mutex<Sites> {
        &self.gate.blocker.allowed
    }

    /// Loads a page. Anything else is an error.
    pub async fn load(self, request: Request, manner: Manner) -> Result<Page, String> {
        let url = request.url.clone();
        match self.visit(request, manner, None).await? {
            Visit::Page(page) => Ok(*page),
            Visit::File(offer) if !offer.note.is_empty() => {
                Err(format!("Could not show {}: {}", readable(&url), offer.note))
            }
            Visit::File(_) => Err(not_a_page(&url)),
            Visit::Locked(_) => Err(format!(
                "Could not show {}: it has a password",
                readable(&url)
            )),
        }
    }

    /// Shows the PDF with an address from now on, even if its server wants the user to save it.
    pub fn show_file(&self, url: &Url) {
        lock(&self.shown_files).insert(url.clone());
    }

    /// Reads the rest of a PDF. That can take as long as it needs, if something keeps arriving.
    async fn load_paper(
        &self,
        mut response: Response,
        origin: Option<Origin>,
    ) -> Result<Loaded, String> {
        let mut body = std::mem::take(&mut response.body);
        let mut bytes = Vec::new();
        loop {
            let part = in_time(&response.url, PICTURE_TIMEOUT, body.next()).await?;
            let Some(part) = part else { break };
            if net::add_part(&mut bytes, &part).is_err() {
                // The server has not said that it is so large. Ocelot can still save it.
                let Some(Origin { request, .. }) = origin else {
                    return Err(not_a_page(&response.url));
                };
                let response = self.gate.client.open(request.clone(), false).await?;
                let origin = self.origin(request, false);
                let offer = Offer::new(response, Some(origin));
                return Ok(Loaded::File(Box::new(offer)));
            }
        }
        Ok(Loaded::Paper(Box::new(PaperFile {
            about: response,
            bytes,
            origin,
        })))
    }

    /// Shows a PDF, or offers to save it if that does not work.
    /// The user may have typed a password for it just now.
    async fn open_paper(
        &self,
        file: PaperFile,
        mut manner: Manner,
        typed: Option<String>,
    ) -> Result<Visit, String> {
        let PaperFile {
            about,
            bytes,
            origin,
        } = file;
        let url = about.url.clone();
        if lock(&self.light_sites).contains(&url) {
            (manner.is_dark, manner.darkens) = (false, false);
        }
        let print = fingerprint(&bytes);
        let known = || lock(&self.passwords).get(&print).cloned();
        let password = typed.clone().or_else(known).unwrap_or_default();
        let asker = Asker::new(url.clone(), about.is_local, manner.reuse);
        let source = live::Source {
            markup: String::new().into(),
            hiding: String::new(),
            has_pictures: manner.has_pictures,
            is_dark: false,
            density: manner.density,
            has_large_titles: false,
            asker: asker.clone(),
            session: Arc::default(),
            ground: Ground::white(manner.cols, false),
            rows: manner.rows,
            framing: None,
            opener: None,
            referrer: String::new(),
            paper: Some(wire::Paper {
                file: bytes.clone(),
                password,
                cell: manner.cell,
            }),
        };
        // It has nothing to do with what the pages of its site have stored.
        let mut live = Live::start(Arc::new(self.scripts.stranger()), source)?;
        let mut early = Vec::new();
        let view = loop {
            match poll_fn(|cx| live.poll_message(cx)).await {
                Some(FromPage::View(view)) => break Ok(view),
                Some(FromPage::Unfit(reason)) => break Err(reason),
                Some(FromPage::Locked) => {
                    let file = PaperFile {
                        about,
                        bytes,
                        origin,
                    };
                    return Ok(Visit::Locked(Box::new(Locked {
                        file,
                        manner,
                        is_again: typed.is_some(),
                    })));
                }
                Some(message) => early.push(message),
                None => break Err("it is broken, or too hard to draw".into()),
            }
        };
        let bytes = Bytes::from(bytes);
        let view = match view {
            Ok(view) => view,
            Err(reason) if url.scheme() == "file" => {
                return Err(format!("Could not show {}: {reason}", readable(&url)));
            }
            Err(reason) => {
                let bytes = bytes.to_vec();
                let file = PaperFile {
                    about,
                    bytes,
                    origin,
                };
                let mut offer = file.into_offer();
                offer.note = reason;
                return Ok(Visit::File(Box::new(offer)));
            }
        };
        if let Some(password) = typed {
            lock(&self.passwords).insert(print, password);
        }
        live.keep(early);
        let mut page = Page::live(url, live, manner.cols);
        page.paper = Some(Paper::new(downloads::file_name(&about), bytes));
        page.settle_in(World::new(self.clone(), asker, manner, None));
        page.show(*view, 0);
        Ok(Visit::Page(Box::new(page)))
    }

    /// Shows a PDF with the password that the user has typed.
    pub async fn unlock(self, locked: Box<Locked>, password: String) -> Result<Visit, String> {
        let Locked { file, manner, .. } = *locked;
        self.open_paper(file, manner, Some(password)).await
    }

    /// Loads a page, or finds a file that the user can save.
    pub async fn visit(
        self,
        mut request: Request,
        manner: Manner,
        caller: Option<Caller>,
    ) -> Result<Visit, String> {
        let mut trail = Trail::new(true);
        trail.caller = caller;
        while !trail.has_ended() {
            let is_form = request.method == Method::POST;
            let asked = request.url.clone();
            if manner.runs_scripts_of(&self.scripts, &asked) {
                self.scripts.expect_page();
            }
            let html = match self.load_html(request, &manner).await? {
                Loaded::Html(html) => *html,
                Loaded::File(offer) => return Ok(Visit::File(offer)),
                Loaded::Paper(file) => return self.open_paper(*file, manner, None).await,
            };
            if !html.asker.is_local {
                self.gate.blocker.keep_up();
            }
            let is_on = manner.runs_scripts_of(&self.scripts, &html.asker.page);
            let mut manner = manner;
            if lock(&self.light_sites).contains(&html.asker.page) {
                (manner.is_dark, manner.darkens) = (false, false);
            }
            let ties = html.ties;
            let world = World::new(self.clone(), html.asker.clone(), manner, None);
            let ground = Ground {
                has_prints: manner.density.is_some(),
                has_panes: manner.has_panes,
                ..Ground::white(manner.cols, manner.has_backdrops)
            };
            let started = self.start(html, manner, ground, is_on, None, &mut trail);
            let mut page = match started.await? {
                Started::Page(page) => page,
                Started::Forward(next) => {
                    request = *next;
                    continue;
                }
            };
            // Servers often answer a form by sending the browser on to an ordinary page.
            page.is_answer = is_form && page.url == asked;
            page.with_scripts = trail.with_scripts;
            page.ties = ties;
            page.settle_in(world);
            return Ok(Visit::Page(page));
        }
        Err("The pages keep sending each other on".into())
    }

    async fn load_html(&self, mut request: Request, manner: &Manner) -> Result<Loaded, String> {
        let reuse = manner.reuse;
        self.logins().take_from(&mut request.url, false);
        let url = request.url.clone();
        request.headers.insert(ACCEPT, ACCEPT_PAGE);
        if reuse != Reuse::Allowed {
            let value = HeaderValue::from_static("no-cache");
            request.headers.insert(CACHE_CONTROL, value);
        }
        let sending = match &request.body {
            Body::Bytes(body) => sending_time(body.len()),
            _ => Duration::ZERO,
        };
        let limit = PAGE_TIMEOUT + sending;
        // Pictures of the page before can wait.
        let _urgent = self.gate.client.line.hurry();
        let (response, bytes) = match in_time(&url, limit, self.ask(request, manner)).await? {
            Sent::Text(response, bytes) => (response, bytes),
            Sent::Picture(response, bytes, png) => {
                let html = picture_page(*response, bytes, png, reuse);
                return Ok(Loaded::Html(Box::new(html)));
            }
            Sent::Paper(response, origin) => return self.load_paper(*response, origin).await,
            Sent::File(_) if url.scheme() == "file" => return Err(not_a_page(&url)),
            Sent::File(offer) => return Ok(Loaded::File(offer)),
        };
        let mut html = read_answer(&url, *response, &bytes, reuse)?;
        let page = &html.asker.page;
        html.hiding = self.gate.blocker.hiding(page, page).await;
        Ok(Loaded::Html(Box::new(html)))
    }

    /// Shows a page, or finds out where it sends the user.
    async fn start(
        &self,
        html: Html,
        manner: Manner,
        ground: Ground,
        runs_scripts: bool,
        framing: Option<(Framing, String)>,
        trail: &mut Trail,
    ) -> Result<Started, String> {
        trail.count += 1;
        let runs_scripts = runs_scripts && html.picture.is_none();
        let url = html.asker.page.clone();
        // Pages with scripts say it themselves once they have loaded.
        let found = match &html.refresh {
            Some(refresh) => Some((refresh.clone(), false)),
            None if runs_scripts => None,
            None if may_refresh(&html.markup.text) => {
                let (markup, url) = (html.markup.clone(), url.clone());
                let found = Workshop::open(move || of_markup(&markup, &url)).await;
                found?.ask(Option::take).await?
            }
            None => None,
        };
        let mut found = found
            .filter(|_| trail.is_free)
            .and_then(|(refresh, needs_no_scripts)| {
                Some((Next::new(refresh, Place::of(&url))?, needs_no_scripts))
            });
        if let Some((next, needs_no_scripts)) = found.take_if(|(next, _)| next.is_at_once())
            && !trail.has_ended()
        {
            if needs_no_scripts {
                trail.with_scripts.get_or_insert_with(|| url.clone());
            }
            let request = forms::follow(&url, next.url);
            return Ok(Started::Forward(Box::new(request)));
        }
        let next = found.map(|(next, _)| next);
        let mut page = if runs_scripts {
            let is_planned = next.is_some();
            let started = self.run(html, manner, ground, framing, trail, is_planned);
            match started.await? {
                Started::Page(page) => page,
                forward => return Ok(forward),
            }
        } else {
            Box::new(self.show(html, manner, ground).await?)
        };
        page.next = next;
        Ok(Started::Page(page))
    }

    /// Starts a page with scripts, and waits until there is something to see. What it wants to do by
    /// itself does not matter if something `is_planned` already.
    async fn run(
        &self,
        html: Html,
        manner: Manner,
        ground: Ground,
        framing: Option<(Framing, String)>,
        trail: &Trail,
        is_planned: bool,
    ) -> Result<Started, String> {
        let is_framed = framing.is_some();
        let (framing, referrer) = framing.unzip();
        let caller = trail.caller.as_ref();
        let opener = caller.and_then(|caller| caller.as_opener(&html.asker, html.ties));
        let source = live::Source {
            markup: html.markup.clone(),
            hiding: manner.hiding(html.hiding.clone()),
            has_pictures: manner.has_pictures,
            is_dark: manner.is_dark,
            density: manner.density,
            has_large_titles: manner.has_large_titles,
            asker: html.asker.clone(),
            session: self.session.clone(),
            ground,
            rows: manner.rows,
            framing,
            opener,
            referrer: referrer.unwrap_or_default(),
            paper: None,
        };
        let mut live = Live::start(self.scripts.clone(), source)?;
        let (url, charset) = (html.asker.page.clone(), html.markup.charset);
        let is_own = |window: &Window| match window {
            Window::Own => true,
            Window::Parent | Window::Top => !is_framed,
            _ => false,
        };
        let mut early = Vec::new();
        loop {
            match poll_fn(|cx| live.poll_message(cx)).await {
                // Many pages do nothing but send the user to another one.
                Some(FromPage::Open(open)) if is_own(&open.window) => {
                    let next = live::request(&url, open)?;
                    return Ok(Started::Forward(Box::new(next)));
                }
                Some(FromPage::Refresh(_)) if is_planned => {}
                Some(FromPage::Refresh(refresh)) => {
                    let next = Next::new(refresh.clone(), Place::of(&url));
                    match next.filter(Next::is_at_once) {
                        Some(_) if trail.has_ended() => {}
                        Some(next) => {
                            let next = forms::follow(&url, next.url);
                            return Ok(Started::Forward(Box::new(next)));
                        }
                        None => early.push(FromPage::Refresh(refresh)),
                    }
                }
                Some(message) => {
                    // It waits for the user to answer a question, or there will never be more to see.
                    let is_ready = matches!(
                        message,
                        FromPage::View(_) | FromPage::Ask { .. } | FromPage::Close(Window::Own)
                    );
                    early.push(message);
                    if is_ready {
                        break;
                    }
                }
                None => {
                    let mut page = self.show(html, manner, ground).await?;
                    page.problem = Some("The scripts of this page have crashed".into());
                    return Ok(Started::Page(Box::new(page)));
                }
            }
        }
        // The page's address can have changed already, so everything has to be done in order.
        live.keep(early);
        let mut page = Page::live(url, live, manner.cols);
        page.charset = charset;
        (page.problem, page.login) = (html.problem, html.login);
        Ok(Started::Page(Box::new(page)))
    }

    /// Lays out a page that does not run scripts.
    async fn show(&self, html: Html, manner: Manner, ground: Ground) -> Result<Page, String> {
        let Manner {
            cols,
            rows,
            patience,
            ..
        } = manner;
        let Html {
            markup,
            problem,
            login,
            asker,
            hiding,
            mut picture,
            ..
        } = html;
        if let Some(picture) = &mut picture {
            picture.rows = rows;
        }
        let hiding = manner.hiding(hiding);
        let url = asker.page.clone();
        let counts = Arc::new(Counts::default());
        let resources = Resources {
            gate: self.gate.clone(),
            asker: Arc::new(asker),
            charset: markup.charset,
            counts: counts.clone(),
            has_pictures: manner.has_pictures,
            picture: picture.as_ref().map(|picture| picture.drawable.clone()),
            tasks: Mutex::default(),
        };
        let base = Some(url.to_string());
        let part = url.fragment().map(str::to_owned);
        let charset = markup.charset;
        let arrived = counts.clone();
        let workshop = Workshop::open(move || {
            let resources: Arc<dyn NetProvider> = Arc::new(resources);
            let viewport = viewport_in(cols, rows, manner.is_dark);
            let pane = Pane::new(viewport, manner.density, manner.has_large_titles);
            let doc = parse_still(&markup, pane, base, Some(resources), &hiding);
            let mut sheet = Sheet::new(doc, ground, arrived, manner.has_pictures);
            sheet.aim(part.as_deref());
            sheet
        });
        let workshop = workshop.await?;

        // Laying out the page can ask for more resources, such as backgrounds named in a stylesheet
        // that has just arrived, so repeat until a layout asks for nothing new.
        let start = Instant::now();
        loop {
            let mut out_of_time = false;
            while counts.pending() > 0 && !out_of_time {
                sleep(Duration::from_millis(5)).await;
                let is_blocked = workshop.ask(|sheet| {
                    sheet.doc.handle_messages();
                    sheet.doc.has_pending_critical_resources()
                });
                let limit = if is_blocked.await? {
                    RESOURCE_TIMEOUT
                } else {
                    patience
                };
                out_of_time = start.elapsed() >= limit;
            }
            let (started, used) = (counts.started(), counts.finished());
            let lay_out = |sheet: &mut Sheet| sheet.doc.resolve_at_time_origin();
            workshop.ask(lay_out).await?;
            if counts.started() == started || out_of_time {
                let mut page = Page::still_on(workshop, url, rows).await?;
                (page.problem, page.charset, page.picture) = (problem, charset, picture);
                page.login = login;
                if let Source::Still(still) = &mut page.source {
                    still.used = used;
                }
                return Ok(page);
            }
        }
    }
}

enum Started {
    Page(Box<Page>),
    /// The page has sent the user to another one before it showed anything.
    Forward(Box<Request>),
}

/// Fetches what one page asks for, and keeps count so that the page knows when it is complete.
struct Resources {
    gate: Arc<Gate>,
    asker: Arc<Asker>,
    charset: Charset,
    counts: Arc<Counts>,
    has_pictures: bool,
    /// The only thing on the page, which has arrived already.
    picture: Option<Bytes>,
    /// What is on its way. It stops when the page is gone, because the next one needs the connection.
    tasks: Mutex<JoinSet<()>>,
}

#[derive(Default)]
struct Counts {
    started: AtomicUsize,
    finished: AtomicUsize,
}

impl Counts {
    fn started(&self) -> usize {
        self.started.load(Ordering::SeqCst)
    }
    fn finished(&self) -> usize {
        self.finished.load(Ordering::SeqCst)
    }
    fn pending(&self) -> usize {
        // Read in this order, so that a request that ends in between cannot make this negative.
        let finished = self.finished();
        self.started() - finished
    }
}

/// Counts a request as finished when dropped, however it ended.
struct InFlight(Arc<Counts>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.finished.fetch_add(1, Ordering::SeqCst);
    }
}

impl NetProvider for Resources {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.clone();
        let fetch = for_layout(request);
        if fetch.kind == Kind::Image && !self.has_pictures {
            return handler.error(url.into(), "nobody would see this".into());
        }
        self.counts.started.fetch_add(1, Ordering::SeqCst);
        let in_flight = InFlight(self.counts.clone());
        let (gate, asker, charset) = (self.gate.clone(), self.asker.clone(), self.charset);
        let is_style = fetch.kind == Kind::Style;
        let picture = self.picture.clone();
        let mut tasks = lock(&self.tasks);
        while tasks.try_join_next().is_some() {}
        tasks.spawn(async move {
            if let Some(picture) = picture {
                handler.bytes(url.into(), picture);
                return drop(in_flight);
            }
            let get = async {
                if url.scheme() == "data" {
                    let (kind, body) = decode_data(&url)?;
                    let png = avif::to_png(&body, gate.shows_log).await;
                    return Ok((url.to_string(), kind, png.unwrap_or(body)));
                }
                let answer = gate.fetch(&asker, fetch).await?;
                match answer.status {
                    200..300 => {
                        let kind = answer.content_type().to_owned();
                        Ok((answer.url, kind, answer.body))
                    }
                    // The explanation is a page, not the image or stylesheet that was asked for.
                    status => Err(format!("the server answered {status}")),
                }
            };
            match get.await {
                Ok((url, kind, body)) if is_style => {
                    let style = charset::convert_style(&body, &kind, charset);
                    handler.bytes(url, style.into_owned().into());
                }
                Ok((url, _, body)) => handler.bytes(url, body.into()),
                Err(error) => handler.error(url.into(), error),
            }
            drop(in_flight);
        });
    }
}

/// Makes the layout of a page match its elements and styles.
pub fn lay_out(doc: &mut BaseDocument) {
    if guarded(|| doc.resolve_at_frame_time()).is_err() {
        // Updating only what has changed is new in Blitz, and has more bugs than the rest.
        doc.set_incremental_layout(false);
        doc.resolve_at_frame_time();
    }
}

/// Runs layout code, turning a crash into an error. Blitz is still in beta, and one bad page should
/// not take the browser down.
pub fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| CRASHED.to_owned())
}

/// Waits for something from a server that the user wants to see.
async fn in_time<T>(
    url: &Url,
    limit: Duration,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let result = timeout(limit, work).await;
    let result = result.unwrap_or_else(|_| Err("the server took too long".into()));
    result.map_err(|reason| format!("Could not load {}: {reason}", readable(url)))
}

fn not_a_page(url: &Url) -> String {
    format!("{} is not a page of text", readable(url))
}

/// Whether the user can read an answer here, going by what the server says and how it starts.
fn is_readable(response: &Response, start: &[u8]) -> bool {
    /// These can look like text.
    const FILES: [&str; 3] = [
        "application/pdf",
        "application/postscript",
        "application/x-bittorrent",
    ];
    let kind = response.kind.as_str();
    let (family, _) = kind.split_once('/').unwrap_or_default();
    let is_file = downloads::is_attachment(&response.disposition)
        || matches!(family, "image" | "audio" | "video" | "font")
        || FILES.contains(&kind)
        || start.starts_with(b"%PDF-")
        || response.body.size > Some(MAX_BODY as u64);
    if is_file || !charset::is_text(start, response.charset) {
        return false;
    }
    let is_known = ["json", "xml", "javascript"];
    let is_known = is_known.iter().any(|ending| kind.ends_with(ending));
    if family == "text" || is_known {
        return true;
    }
    // Many servers do not know what they have, so the rest is text if it looks like it.
    let is_binary = |byte: &u8| matches!(byte, 1..=8 | 11 | 14..=26 | 28..=31);
    let is_empty_file = start.is_empty() && !kind.is_empty();
    !is_empty_file && !start.iter().any(is_binary)
}

/// Whether an answer is a PDF that Ocelot can show. Most servers say so, but some do not know it. `shows_all` is for
/// those that the server wants to be saved.
fn is_paper(response: &Response, start: &[u8], shows_all: bool) -> bool {
    /// What comes before it does not matter to the programs that read these files.
    const REACH: usize = 1024;
    const START: &[u8] = b"%PDF-";
    let start = &start[..start.len().min(REACH)];
    let is_known = match response.kind.as_str() {
        "application/pdf" | "application/x-pdf" => start.windows(START.len()).any(|it| it == START),
        _ => start.starts_with(START),
    };
    is_known
        && (shows_all || !downloads::is_attachment(&response.disposition))
        && response.body.size <= Some(MAX_BODY as u64)
}

/// Whether an answer is a picture, although Ocelot may not know how to draw it.
fn is_picture(response: &Response, start: &[u8]) -> bool {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    if downloads::is_attachment(&response.disposition) || response.body.size > Some(MAX_BODY as u64)
    {
        return false;
    }
    match response.kind.as_str() {
        // Nobody has said what it is.
        "" | "application/octet-stream" => {
            matches!(image::guess_format(start), Ok(Gif | Jpeg | Png | WebP)) || is_avif(start)
        }
        kind => kind.starts_with("image/"),
    }
}

/// How to lay out a picture so that all of it is on screen, and its size if it has one. Gives
/// nothing if Ocelot cannot draw it.
fn picture_style(bytes: &[u8]) -> Option<(String, Option<(u32, u32)>)> {
    /// Small pictures grow until each of their pixels has a block of its own.
    const GROWTH: u32 = 6;
    /// Pictures that are this many times as high as wide would be too narrow to see anything, so
    /// they only fit the width of the screen.
    const STRIP: f64 = 3.0;
    let Some((width, height)) = picture_size(bytes) else {
        let is_svg = external::image_type(bytes) == Some("svg");
        let style = "width: 100vw; height: 100vh; object-fit: contain";
        return is_svg.then(|| (style.into(), None));
    };
    let ratio = f64::from(width) / f64::from(height);
    let widest = u64::from(width) * u64::from(GROWTH);
    let style = if ratio * STRIP < 1.0 {
        format!("width: min(100vw, {width}px)")
    } else {
        format!("width: min(100vw, {widest}px, 100vh * {ratio})")
    };
    Some((style, Some((width, height))))
}

/// The width and height of a picture that is made of pixels.
fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    use image::metadata::Orientation;
    let reader = image::ImageReader::new(Cursor::new(bytes));
    let mut decoder = reader.with_guessed_format().ok()?.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    let is_turned = matches!(
        decoder.orientation(),
        Ok(Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH)
    );
    Some(if is_turned {
        (height, width)
    } else {
        (width, height)
    })
    .filter(|(width, height)| *width > 0 && *height > 0)
}

/// A page that only has a picture. If Ocelot cannot draw that, it also needs the same one in another
/// format.
fn picture_page(
    mut response: Response,
    bytes: Vec<u8>,
    png: Option<Vec<u8>>,
    reuse: Reuse,
) -> Html {
    // The server may not know what it is.
    if is_avif(&bytes) {
        response.kind = "image/avif".into();
    } else if let Ok(format) = image::guess_format(&bytes) {
        response.kind = format.to_mime_type().into();
    }
    let bytes = Bytes::from(bytes);
    let drawable = png.map_or_else(|| bytes.clone(), Bytes::from);
    let name = downloads::file_name(&response);
    let mut about = downloads::size_text(bytes.len() as u64);
    let (style, size) = picture_style(&drawable).unwrap_or_default();
    if let Some((width, height)) = size {
        about = format!("{width} × {height}, {about}");
    }
    let title = escape(&format!("{name} ({about})"));
    let text = format!(
        "<!doctype html><title>{title}</title><style>body {{ margin: 0 }} \
         img {{ display: block; margin: 0 auto; {style} }}</style><img src='data:,'>"
    );
    Html {
        markup: text.into(),
        problem: None,
        login: None,
        asker: Asker::new(response.url, response.is_local, reuse),
        hiding: String::new(),
        picture: Some(PictureFile {
            name,
            bytes,
            drawable,
            rows: 0,
        }),
        refresh: None,
        ties: Ties::Any,
    }
}

/// A page of what a server has sent, if that is text. The first address is the one that it was asked for.
fn read_answer(url: &Url, response: Response, bytes: &[u8], reuse: Reuse) -> Result<Html, String> {
    // A server that reports a problem usually sends a page that explains it.
    let problem = response.problem;
    let mut problem = problem.map(|status| format!("The server answered {status}"));
    let mut login = None;
    match &response.demand {
        Some(Demand::Password { refused }) => {
            let refused = refused.clone();
            login = Some(Wish { refused });
        }
        Some(Demand::Other(kind)) => {
            let known = problem.unwrap_or_default();
            problem = Some(format!("{known}. Ocelot cannot log in with {kind}"));
        }
        None => {}
    }
    let is_missing = problem.is_some() && is_blank(bytes);
    let markup = to_markup(&response, bytes).filter(|_| !is_missing);
    // The user can only log in if there is a page to do that on.
    let empty = || login.as_ref().map(|_| Markup::from(String::new()));
    let markup = markup.or_else(empty).ok_or_else(|| match &problem {
        Some(problem) => format!("Could not load {}. {problem}", readable(url)),
        None => not_a_page(url),
    })?;
    let mut page = response.url;
    // Nobody can be sure who has said it otherwise.
    let is_safe = page.scheme() == "https" || response.is_local;
    if page.fragment().is_none() {
        page.set_fragment(url.fragment());
    }
    Ok(Html {
        markup,
        problem,
        login,
        asker: Asker::new(page, response.is_local, reuse),
        hiding: String::new(),
        picture: None,
        refresh: response.refresh.as_deref().and_then(Refresh::parse),
        ties: if is_safe { response.ties } else { Ties::Any },
    })
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

fn is_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_whitespace)
}

/// What a page is made from. Plain text is wrapped to keep its lines, and other files give nothing.
fn to_markup(response: &Response, bytes: &[u8]) -> Option<Markup> {
    /// How pages start when nobody says that they are one.
    const STARTS: [&str; 21] = [
        "<!doctype",
        "<!--",
        "<?xml",
        "<html",
        "<head",
        "<body",
        "<title",
        "<meta",
        "<link",
        "<style",
        "<script",
        "<iframe",
        "<div",
        "<table",
        "<font",
        "<h1",
        "<br",
        "<center",
        "<p",
        "<a",
        "<b",
    ];
    let kind = response.kind.as_str();
    if !charset::is_text(bytes, response.charset) {
        return None;
    }
    let charset = charset::of_page(bytes, response.charset, kind, &response.url);
    let (text, charset, _) = charset.decode(bytes);
    let start: String = text.trim_start().chars().take(4096).collect();
    let start = start.to_ascii_lowercase();
    // The server has to be believed when it says that this is only text. Someone else may have
    // written it, and the scripts of a page can do whatever the user can do on its site.
    let is_page = match kind {
        "text/html" | "application/xhtml+xml" => true,
        "text/xml" | "application/xml" => start.contains("<html"),
        "" => STARTS.iter().any(|tag| {
            let rest = start.strip_prefix(tag);
            let is_whole = |rest: &str| !rest.starts_with(|c: char| c.is_ascii_alphanumeric());
            rest.is_some_and(|rest| tag.starts_with("<!") || is_whole(rest))
        }),
        _ => false,
    };
    if is_page {
        return Some(Markup {
            text: text.into_owned(),
            charset,
            is_xml: kind.ends_with("xml") || (kind.is_empty() && start.starts_with("<?xml")),
            is_part: false,
        });
    }
    let escaped = escape(&text);
    Some(Markup {
        text: format!("<!doctype html><pre style='white-space:pre-wrap'>\n{escaped}</pre>"),
        charset,
        is_xml: false,
        is_part: false,
    })
}

pub fn viewport(cols: usize, rows: usize) -> Viewport {
    viewport_in(cols, rows, false)
}

/// The same with the colors that the user prefers.
pub fn viewport_in(cols: usize, rows: usize, is_dark: bool) -> Viewport {
    let (width, height) = (cols as f64 * CELL_W, rows as f64 * CELL_H);
    let scheme = match is_dark {
        true => ColorScheme::Dark,
        false => ColorScheme::Light,
    };
    Viewport::new(width as u32, height as u32, 1.0, scheme)
}

/// Gives a page another size. It keeps its colors.
pub fn resize(doc: &mut BaseDocument, cols: usize, rows: usize) {
    let is_dark = doc.viewport().color_scheme == ColorScheme::Dark;
    doc.set_viewport(viewport_in(cols, rows, is_dark));
}

/// Turns transitions off. They are over at once, so only scripts can notice them, and they take a lot of
/// time where all elements have some. Documents for which they matter can do without this stylesheet.
pub static NO_TRANSITIONS: LazyLock<UserAgentStylesheet> = LazyLock::new(|| {
    UserAgentStylesheet::parse("*, *::before, *::after, *::marker { transition: none !important }")
});

/// Leaves the text of a page. Captions are often as wide as their picture, or lie on top of it, so they need a place of their own.
const NO_PICTURES: &str = "
    img, svg, video, canvas { display: none !important }
    figure, figcaption {
        float: none !important; margin: 1em 0 !important; padding: 0 !important;
        width: 100% !important; max-width: none !important; height: auto !important;
    }
    figcaption { position: static !important; margin: 0 !important }
";

/// Lets titles have letters that are two rows high. What else gets this size stays as it is, see
/// `vendor/stylo/properties/cascade.rs`. Fields have one row for each line, and formulas say with rows what is
/// above what.
const TITLES: &str = r#"
@namespace svg url("http://www.w3.org/2000/svg");
:not(:root, svg|*, input, select, textarea, button, button *,
    math, math *, .katex, .katex *, mjx-container, mjx-container *),
:not(:root, input, select, textarea, button, button *)::before,
:not(:root, input, select, textarea, button, button *)::after {
    font-size: 32px !important;
}
"#;

/// Browsers that run scripts do not show this, and pages count on that.
static NO_NOSCRIPT: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse("noscript { display: none !important }"));

/// How many pixels of a picture there should be for one of the page, if it is drawn with blocks. A cell shows few
/// of them, and smaller pictures arrive sooner.
const IMAGE_DENSITY: f32 = 0.5;

/// What a page is laid out for.
pub struct Pane {
    viewport: Viewport,
    /// How many pixels of a picture there should be for one of the page.
    density: f32,
    has_icon_fonts: bool,
    has_large_titles: bool,
}

impl Pane {
    /// Takes the density of a terminal that can draw pictures itself, and whether it can draw large letters.
    pub fn new(viewport: Viewport, density: Option<f32>, has_large_titles: bool) -> Self {
        Self {
            viewport,
            density: density.unwrap_or(IMAGE_DENSITY),
            has_icon_fonts: density.is_some(),
            has_large_titles,
        }
    }
}

impl From<Viewport> for Pane {
    fn from(viewport: Viewport) -> Self {
        Self::new(viewport, None, false)
    }
}

/// Builds a document that still has to be laid out with one of its `resolve` methods. Takes a
/// stylesheet that hides ads.
fn parse(
    markup: &Markup,
    runs_scripts: bool,
    pane: Pane,
    base_url: Option<String>,
    net_provider: Option<Arc<dyn NetProvider>>,
    hiding: &str,
) -> BaseDocument {
    // Off in Blitz, which does not notice when a change elsewhere makes a difference for it. Pages
    // with scripts take care of that themselves.
    stylo_static_prefs::set_pref!("layout.css.has-selector.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.text-overflow.enabled", true);
    // Off as well. Charts say with these where their texts go, among other things.
    stylo_static_prefs::set_pref!("layout.css.svg-properties.enabled", true);
    set_up_text(TextSetup {
        font: cell_font::FAMILY,
        symbol: icons::symbol,
        read_icons: glyphs::read,
    });
    let config = DocumentConfig {
        viewport: Some(pane.viewport),
        base_url,
        ua_stylesheets: vec![
            UserAgentStylesheet::default_sheet(),
            UserAgentStylesheet::parse(CELL_CSS),
            UserAgentStylesheet::parse(if pane.has_large_titles { TITLES } else { "" }),
            UserAgentStylesheet::parse(hiding),
            NO_TRANSITIONS.clone(),
        ],
        net_provider,
        font_ctx: Some(cell_fonts()),
        // What is in frames are pages of their own, see `page/frames.rs`.
        subdocument_depth: usize::MAX,
        svg_zoom: Some(vector::zoom),
        image_density: Some(pane.density),
        has_icon_fonts: pane.has_icon_fonts,
        style_threading: StyleThreading::Parallel,
        ..Default::default()
    };
    let mut doc = if markup.is_xml {
        HtmlDocument::from_xml(&markup.text, config).into_inner()
    } else {
        html::read_page(&markup.text, config, runs_scripts)
    };
    if let Some(sheet) = color_scheme(&doc) {
        doc.add_user_agent_stylesheet(sheet);
    }
    doc
}

/// Pages can also say in a `<meta>` which colors they are made for. Their stylesheets come first.
fn color_scheme(doc: &BaseDocument) -> Option<UserAgentStylesheet> {
    let is_scheme = |node: &&Node| {
        let name = attr(node, "name").unwrap_or_default();
        tag(node) == "meta" && name.eq_ignore_ascii_case("color-scheme")
    };
    let meta = inside(doc, doc.root_node().id).find(is_scheme)?;
    let content = attr(meta, "content")?.to_ascii_lowercase();
    let words = content.split_ascii_whitespace();
    let known: Vec<_> = words
        .filter(|word| matches!(*word, "light" | "dark" | "only"))
        .collect();
    let css = format!(":root {{ color-scheme: {} }}", known.join(" "));
    (!known.is_empty()).then(|| UserAgentStylesheet::parse(&css))
}

/// Builds the document of a page that runs scripts.
pub fn parse_live(
    markup: &Markup,
    pane: impl Into<Pane>,
    base_url: Option<String>,
    net_provider: Option<Arc<dyn NetProvider>>,
    hiding: &str,
) -> BaseDocument {
    let mut doc = parse(markup, true, pane.into(), base_url, net_provider, hiding);
    doc.add_user_agent_stylesheet(NO_NOSCRIPT.clone());
    doc
}

/// The same for a page that runs no scripts, which cannot draw the formulas in its text.
pub fn parse_still(
    markup: &Markup,
    pane: impl Into<Pane>,
    base_url: Option<String>,
    net_provider: Option<Arc<dyn NetProvider>>,
    hiding: &str,
) -> BaseDocument {
    let mut doc = parse(markup, false, pane.into(), base_url, net_provider, hiding);
    flatten(&mut doc);
    formulas::write_in_text(&mut doc);
    late::show(&mut doc);
    // Without scripts, everything in a component stays in the same slot.
    let trees = slots::trees(&doc);
    Slots::default().fill(&mut doc, trees.into_iter(), |_| true);
    doc
}

/// A font collection that holds only the cell font, whatever family is asked for.
fn cell_fonts() -> FontContext {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    let families: Vec<_> = collection
        .register_fonts(Blob::new(Arc::new(cell_font::build())), None)
        .into_iter()
        .map(|(family, _)| family)
        .collect();
    for generic in [
        GenericFamily::Serif,
        GenericFamily::SansSerif,
        GenericFamily::Monospace,
        GenericFamily::SystemUi,
        GenericFamily::Emoji,
    ] {
        collection.set_generic_families(generic, families.iter().copied());
    }
    FontContext {
        collection,
        source_cache: SourceCache::new_shared(),
    }
}

/// Gives a light drawing dark colors.
fn turn_dark(painting: &mut Painting) {
    let Painting { grid, prints, .. } = painting;
    // Icons can become light, like texts.
    for id in grid.prints_on_light() {
        if let Some(print) = prints.get_mut(id as usize)
            && let Some(light) = print.light
        {
            (print.key, print.is_dark) = (light, false);
        }
    }
    // Drawings on light sheets are part of the page.
    for print in prints.iter_mut().filter(|print| print.is_sheet) {
        if let Some(light) = print.light {
            (print.key, print.is_dark) = (light, false);
            print.before = print.before.map(|[light, dark]| [dark, light]);
        }
    }
    grid.darken(|print| match prints.get(print as usize) {
        Some(print) if print.is_sheet => InTheDark::Turns,
        Some(print) if !print.is_dark => InTheDark::Fits,
        _ => InTheDark::NeedsLight,
    });
}
