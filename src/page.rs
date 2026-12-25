//! Fetches a page and lays it out so that its text falls on terminal cells.

use std::borrow::Cow;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use blitz_dom::{BaseDocument, DocumentConfig, FontContext, NodeId, UserAgentStylesheet};
use blitz_html::HtmlDocument;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use parley::GenericFamily;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use reqwest::header::{ACCEPT, HeaderValue};
use tokio::time::{Instant, sleep, timeout};
use url::Url;

use crate::cell_font::{self, CELL_H, CELL_W};
use crate::dom::plain_text;
use crate::fixes;
use crate::forms::{self, Choice, Control, Entered};
use crate::net::{Client, Jar, Response};
use crate::paint::{self, Area, Painting};

const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
/// Asks for a page to read. Some servers answer "not found" to anything that does not say this,
/// because they take it for a program that wants data.
const ACCEPT_PAGE: HeaderValue =
    HeaderValue::from_static("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8");
/// Stylesheets and images that take longer than this are left out.
pub const RESOURCE_TIMEOUT: Duration = Duration::from_secs(10);

/// Gives all text the size of a terminal cell. `!important` in a browser stylesheet beats anything
/// the page says. The root element keeps its own font size, because pages use it to scale `rem`.
/// Headings are always bold, since their size can no longer set them apart.
///
/// Columns are off because they would have to be read by scrolling down and back up, and because
/// Blitz loses text in columns beside a float.
///
/// Transitions are off because time stands still on a page, so they would never get anywhere.
const CELL_CSS: &str = r#"
*, *::before, *::after, *::marker {
    font-family: "Ocelot Cell" !important;
    line-height: 16px !important;
    letter-spacing: normal !important;
    word-spacing: normal !important;
    column-count: auto !important;
    column-width: auto !important;
    transition: none !important;
}
:root *, :root *::before, :root *::after, :root *::marker {
    font-size: 16px !important;
}
h1, h2, h3, h4, h5, h6 {
    font-weight: bold !important;
}
sub, sup, a, b, i, em, strong, small, span, code, label {
    vertical-align: baseline !important;
}
/* Puts the middle of a control level with the middle of the text beside it. */
input, select, button {
    vertical-align: middle !important;
}
input, select, textarea {
    color: black;
    background-color: white;
}
select {
    display: inline-block;
}
/* Borders are not drawn. Without them and with this padding, controls fill whole cells. */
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
"#;

/// A loaded page, laid out and drawn for one terminal width.
pub struct Page {
    pub url: Url,
    pub title: String,
    /// What the server said if this page explains why it could not do what was asked.
    pub problem: Option<String>,
    pub painting: Painting,
    entered: Entered,
    doc: BaseDocument,
    counts: Arc<Counts>,
    /// How many resources had arrived when the page was last laid out.
    used: usize,
}

impl Page {
    pub fn new(url: Url, mut doc: BaseDocument, cols: usize) -> Result<Self, String> {
        let title = doc.find_title_node().map(plain_text).unwrap_or_default();
        let entered = Entered::default();
        let painting = guarded(|| {
            fixes::apply(&mut doc);
            paint::paint(&doc, &entered, cols)
        })?;
        Ok(Self {
            url,
            title,
            problem: None,
            painting,
            entered,
            doc,
            counts: Arc::default(),
            used: 0,
        })
    }

    /// Lays the page out again, for another terminal size or with resources that have arrived.
    /// Takes the row at the top of the screen, and gives the row where the same content is now.
    pub fn refit(&mut self, cols: usize, rows: usize, top: usize) -> Result<usize, String> {
        let used = self.counts.finished();
        let doc = &mut self.doc;
        let painting = guarded(|| {
            doc.set_viewport(viewport(cols, rows));
            fixes::refit(doc);
            paint::paint(doc, &self.entered, cols)
        })?;
        let new_top = self.follow_row(top, &painting);
        (self.painting, self.used) = (painting, used);
        Ok(new_top)
    }

    /// Draws the page again without changing its layout, to show what the user has entered.
    fn repaint(&mut self) -> Result<(), String> {
        let cols = self.painting.grid.cols;
        self.painting = guarded(|| paint::paint(&self.doc, &self.entered, cols))?;
        Ok(())
    }

    pub fn control(&self, id: NodeId) -> Option<Control> {
        Control::of(self.doc.get_node(id)?)
    }

    /// Where a text field or menu shows its value, if it can be seen.
    pub fn field_area(&self, id: NodeId) -> Option<&Area> {
        let mut fields = self.painting.fields.iter();
        fields.find(|(field, _)| *field == id).map(|(_, area)| area)
    }

    /// The text fields that the user can type in, with the row where they start.
    pub fn text_fields(&self) -> Vec<(NodeId, usize)> {
        let is_usable = |id| {
            matches!(self.control(id), Some(Control::Text { .. }))
                && self
                    .doc
                    .get_node(id)
                    .is_some_and(|node| forms::target(&self.doc, node).is_some())
        };
        let fields = self.painting.fields.iter();
        fields
            .filter(|(id, _)| is_usable(*id))
            .map(|(id, area)| (*id, area.rows.start))
            .collect()
    }

    pub fn text(&self, field: NodeId) -> String {
        let node = self.doc.get_node(field);
        node.map(|node| self.entered.text(node)).unwrap_or_default()
    }

    pub fn set_text(&mut self, field: NodeId, text: String) -> Result<(), String> {
        if text == self.text(field) {
            return Ok(());
        }
        self.entered.set_text(field, text);
        self.repaint()
    }

    /// What a menu lets the user choose.
    pub fn choices(&self, select: NodeId) -> Vec<Choice> {
        let choices = self
            .doc
            .get_node(select)
            .map(|node| forms::choices(&self.doc, node));
        let mut choices = choices.unwrap_or_default();
        choices.retain(|choice| forms::is_choosable(&self.doc, choice.id));
        choices
    }

    pub fn chosen(&self, select: NodeId) -> Vec<NodeId> {
        let node = self.doc.get_node(select);
        node.map(|node| self.entered.chosen(&self.doc, node))
            .unwrap_or_default()
    }

    pub fn takes_several(&self, select: NodeId) -> bool {
        self.doc.get_node(select).is_some_and(forms::takes_several)
    }

    pub fn choose(&mut self, select: NodeId, option: NodeId) -> Result<(), String> {
        if let Some(node) = self.doc.get_node(select) {
            self.entered.choose(&self.doc, node, option);
        }
        self.repaint()
    }

    /// Operates a control that has only one use. The page needs a [`Page::refit`] afterwards,
    /// because this can show or hide other parts of it.
    pub fn toggle(&mut self, control: NodeId) {
        forms::toggle(&mut self.doc, control);
    }

    /// Undoes everything the user entered in the form that a button belongs to. The page needs a
    /// [`Page::refit`] afterwards.
    pub fn reset(&mut self, button: NodeId) {
        let node = self.doc.get_node(button);
        if let Some(form) = node.and_then(|node| forms::owner(&self.doc, node)) {
            self.entered.reset(&mut self.doc, form);
        }
    }

    /// The request that sends the form a control belongs to.
    pub fn submit(&self, control: NodeId) -> Result<Request, String> {
        self.entered.request(&self.doc, &self.url, control)
    }

    /// Finds the row in a new painting that shows what is in the given row now.
    fn follow_row(&self, row: usize, new: &Painting) -> usize {
        let new_rows: HashMap<NodeId, usize> = new.rows.iter().copied().collect();
        let moved = self
            .painting
            .rows
            .iter()
            .filter_map(|(node, old)| Some((*old, *new_rows.get(node)?)));
        // The last element that starts at this row or above it.
        let (old, new_row) = moved
            .clone()
            .filter(|(old, _)| *old <= row)
            .max_by_key(|(old, _)| *old)
            .unwrap_or((0, 0));
        let inside = row - old;
        if new.grid.cols == self.painting.grid.cols {
            return new_row + inside;
        }
        // Text has wrapped differently, so go equally far towards the next element.
        let end = (self.painting.grid.height(), new.grid.height());
        let next = moved
            .filter(|(old, _)| *old > row)
            .min_by_key(|(old, _)| *old)
            .unwrap_or(end);
        let old_length = next.0.saturating_sub(old).max(1);
        new_row + inside * next.1.saturating_sub(new_row) / old_length
    }

    /// Whether resources are still on their way.
    pub fn is_waiting(&self) -> bool {
        self.counts.pending() > 0
    }

    /// Whether resources have arrived that the page does not show yet.
    pub fn is_stale(&self) -> bool {
        self.counts.finished() > self.used
    }

    /// The full address of an image on this page.
    pub fn resolve_image(&self, source: &str) -> Result<Url, String> {
        match self.url.join(source.trim()) {
            Ok(url) if url.scheme() == "data" => Ok(url),
            _ => self.resolve(source),
        }
    }

    /// The full address of a link on this page, if it is one the browser can open.
    pub fn resolve(&self, href: &str) -> Result<Url, String> {
        resolve(&self.url, href)
    }
}

/// The full address of a link or form on the given page.
pub fn resolve(page: &Url, href: &str) -> Result<Url, String> {
    let url = page
        .join(href.trim())
        .map_err(|_| format!("Not a valid link: {href}"))?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        // A page from the web has no business opening local files.
        "file" if page.scheme() == "file" => Ok(url),
        scheme => Err(format!("Cannot open {scheme}: links")),
    }
}

/// Loads pages. Clones share connections and cookies.
#[derive(Clone)]
pub struct Loader {
    client: Arc<Client>,
}

impl Loader {
    pub fn new(jar: Jar) -> Result<Self, String> {
        Ok(Self {
            client: Arc::new(Client::new(jar)?),
        })
    }

    async fn fetch(&self, request: Request) -> Result<Response, String> {
        let url = request.url.clone();
        timeout(PAGE_TIMEOUT, self.client.fetch(request))
            .await
            .unwrap_or_else(|_| Err("the server took too long".into()))
            .map_err(|reason| format!("Could not load {url}: {reason}"))
    }

    /// Fetches a file as it is.
    pub async fn load_file(self, url: Url) -> Result<Bytes, String> {
        let response = self.fetch(Request::get(url.clone())).await?;
        match response.problem {
            Some(status) => Err(format!(
                "Could not load {url}: the server answered {status}"
            )),
            None => Ok(response.body),
        }
    }

    /// What went wrong with storing cookies since the last time this was called, if anything.
    pub fn cookie_problem(&self) -> Option<String> {
        self.client.cookie_problem()
    }

    /// Loads a page. Images may hold it up for `patience`, and only show after a
    /// [`Page::refit`] if they take longer.
    pub async fn load(
        self,
        mut request: Request,
        cols: usize,
        rows: usize,
        patience: Duration,
    ) -> Result<Page, String> {
        let url = request.url.clone();
        request.headers.insert(ACCEPT, ACCEPT_PAGE);
        let Response {
            url: mut final_url,
            body,
            problem,
        } = self.fetch(request).await?;
        // A server that reports a problem usually sends a page that explains it.
        let problem = problem.map(|status| format!("The server answered {status}"));
        let html = to_html(&body).filter(|_| !(problem.is_some() && is_blank(&body)));
        let html = html.ok_or_else(|| match &problem {
            Some(problem) => format!("Could not load {url}. {problem}"),
            None => format!("{url} is not a page of text"),
        })?;

        if final_url.fragment().is_none() {
            final_url.set_fragment(url.fragment());
        }

        let counts = Arc::new(Counts::default());
        let resources = Resources {
            client: self.client,
            counts: counts.clone(),
            allow_files: final_url.scheme() == "file",
        };
        let mut doc = guarded(|| {
            parse(
                &html,
                cols,
                rows,
                Some(final_url.to_string()),
                Some(Arc::new(resources)),
            )
        })?;

        // Laying out the page can ask for more resources, such as backgrounds named in a stylesheet
        // that has just arrived, so repeat until a layout asks for nothing new.
        let start = Instant::now();
        loop {
            let mut out_of_time = false;
            while counts.pending() > 0 && !out_of_time {
                sleep(Duration::from_millis(5)).await;
                guarded(|| doc.handle_messages())?;
                let limit = if doc.has_pending_critical_resources() {
                    RESOURCE_TIMEOUT
                } else {
                    patience
                };
                out_of_time = start.elapsed() >= limit;
            }
            let (started, used) = (counts.started(), counts.finished());
            guarded(|| doc.resolve_at_time_origin())?;
            if counts.started() == started || out_of_time {
                let mut page = Page::new(final_url, doc, cols)?;
                (page.counts, page.used, page.problem) = (counts, used, problem);
                return Ok(page);
            }
        }
    }
}

/// Fetches what one page asks for, and keeps count so that the page knows when it is complete.
struct Resources {
    client: Arc<Client>,
    counts: Arc<Counts>,
    allow_files: bool,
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
        let url = request.url.to_string();
        // Blitz reads local files for any page. A web page could use that to make the browser read
        // something endless, such as /dev/zero.
        if request.url.scheme() == "file" && !self.allow_files {
            handler.error(url, "local files are off limits to web pages".into());
            return;
        }
        self.counts.started.fetch_add(1, Ordering::SeqCst);
        let in_flight = InFlight(self.counts.clone());
        let client = self.client.clone();
        tokio::spawn(async move {
            match timeout(RESOURCE_TIMEOUT, client.fetch(request)).await {
                Ok(Ok(response)) => match response.problem {
                    // The explanation is a page, not the image or stylesheet that was asked for.
                    Some(status) => handler.error(url, status.to_string()),
                    None => handler.bytes(response.url.into(), response.body),
                },
                Ok(Err(error)) => handler.error(url, error),
                Err(_) => handler.error(url, "timed out".into()),
            }
            drop(in_flight);
        });
    }
}

/// Runs layout code, turning a crash into an error. Blitz is still in beta, and one bad page should
/// not take the browser down.
pub fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work))
        .map_err(|_| "This page crashed the layout engine".to_string())
}

fn is_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_whitespace)
}

/// The page's HTML. Plain text is wrapped to keep its lines, and other files give nothing.
fn to_html(bytes: &[u8]) -> Option<Cow<'_, str>> {
    const TAGS: [&str; 10] = [
        "<!doctype",
        "<html",
        "<head",
        "<body",
        "<title",
        "<meta",
        "<div",
        "<p",
        "<h1",
        "<table",
    ];
    let start = &bytes[..bytes.len().min(4096)];
    if start.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let start = String::from_utf8_lossy(start).to_ascii_lowercase();
    if TAGS.iter().any(|tag| start.contains(tag)) {
        return Some(text);
    }
    let escaped = text.replace('&', "&amp;").replace('<', "&lt;");
    Some(format!("<!doctype html><pre style='white-space:pre-wrap'>\n{escaped}</pre>").into())
}

fn viewport(cols: usize, rows: usize) -> Viewport {
    let (width, height) = (cols as f64 * CELL_W, rows as f64 * CELL_H);
    Viewport::new(width as u32, height as u32, 1.0, ColorScheme::Light)
}

/// Builds a document that still has to be laid out with one of its `resolve` methods.
pub fn parse(
    html: &str,
    cols: usize,
    rows: usize,
    base_url: Option<String>,
    net_provider: Option<Arc<dyn NetProvider>>,
) -> BaseDocument {
    let config = DocumentConfig {
        viewport: Some(viewport(cols, rows)),
        base_url,
        ua_stylesheets: vec![
            UserAgentStylesheet::default_sheet(),
            UserAgentStylesheet::parse(CELL_CSS),
        ],
        net_provider,
        font_ctx: Some(cell_fonts()),
        // Incremental layout keeps the old height of text that rewraps because a float beside it
        // changed size, which cuts off the end of the page.
        incremental: Some(false),
        ..Default::default()
    };
    HtmlDocument::from_markup(html, config).into_inner()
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
