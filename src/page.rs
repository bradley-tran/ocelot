//! Fetches a page and lays it out so that its text falls on terminal cells.

use std::borrow::Cow;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use blitz_dom::{BaseDocument, DocumentConfig, FontContext, UserAgentStylesheet};
use blitz_html::HtmlDocument;
use blitz_net::{Provider, ProviderError};
use blitz_traits::net::{NetHandler, NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use parley::GenericFamily;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use tokio::time::{Instant, sleep, timeout};
use url::Url;

use crate::cell_font::{self, CELL_H, CELL_W};
use crate::fixes;
use crate::grid::Grid;
use crate::paint::{self, Painting};

const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
/// Stylesheets and images that take longer than this are left out.
const RESOURCE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long images may hold up a page whose stylesheets have arrived.
const IMAGE_PATIENCE: Duration = Duration::from_secs(2);

/// Gives all text the size of a terminal cell. `!important` in a browser stylesheet beats anything
/// the page says. The root element keeps its own font size, because pages use it to scale `rem`.
/// Headings are always bold, since their size can no longer set them apart.
///
/// Columns are off because they would have to be read by scrolling down and back up, and because
/// Blitz loses text in columns beside a float.
const CELL_CSS: &str = r#"
*, *::before, *::after, *::marker {
    font-family: "Ocelot Cell" !important;
    line-height: 16px !important;
    letter-spacing: normal !important;
    word-spacing: normal !important;
    column-count: auto !important;
    column-width: auto !important;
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
"#;

/// A loaded page, laid out and drawn for one terminal width.
pub struct Page {
    pub url: Url,
    pub title: String,
    pub grid: Grid,
    /// Link targets as the page wrote them. Cells in the grid refer to them by position.
    pub links: Vec<String>,
    /// The row where each element with an `id` starts.
    pub anchors: HashMap<String, usize>,
    doc: BaseDocument,
}

impl Page {
    pub fn new(url: Url, mut doc: BaseDocument, cols: usize) -> Result<Self, String> {
        let title = doc
            .find_title_node()
            .map(|node| node.text_content())
            .unwrap_or_default();
        let Painting {
            grid,
            links,
            anchors,
        } = guarded(|| {
            fixes::apply(&mut doc);
            paint::paint(&doc, cols)
        })?;
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(Self {
            url,
            title,
            grid,
            links,
            anchors,
            doc,
        })
    }

    /// Lays the page out again for another terminal size.
    pub fn refit(&mut self, cols: usize, rows: usize) -> Result<(), String> {
        let doc = &mut self.doc;
        let Painting {
            grid,
            links,
            anchors,
        } = guarded(|| {
            doc.set_viewport(viewport(cols, rows));
            fixes::refit(doc);
            paint::paint(doc, cols)
        })?;
        (self.grid, self.links, self.anchors) = (grid, links, anchors);
        Ok(())
    }

    /// The full address of a link on this page, if it is one the browser can open.
    pub fn resolve(&self, href: &str) -> Result<Url, String> {
        let url = self
            .url
            .join(href.trim())
            .map_err(|_| format!("Not a valid link: {href}"))?;
        match url.scheme() {
            "http" | "https" => Ok(url),
            // A page from the web has no business opening local files.
            "file" if self.url.scheme() == "file" => Ok(url),
            scheme => Err(format!("Cannot open {scheme}: links")),
        }
    }
}

/// Loads pages. Clones share connections and cookies.
#[derive(Clone)]
pub struct Loader {
    provider: Arc<Provider>,
}

impl Loader {
    pub fn new() -> Self {
        Self {
            provider: Arc::new(Provider::new(None)),
        }
    }

    pub async fn load(self, url: Url, cols: usize, rows: usize) -> Result<Page, String> {
        let request = self.provider.fetch_async(Request::get(url.clone()));
        let (final_url, bytes) = timeout(PAGE_TIMEOUT, request)
            .await
            .map_err(|_| format!("Could not load {url}: the server took too long"))?
            .map_err(|error| format!("Could not load {url}: {}", describe(&error)))?;
        let html = to_html(&bytes).ok_or_else(|| format!("{url} is not a page of text"))?;

        let mut final_url = Url::parse(&final_url).unwrap_or_else(|_| url.clone());
        if final_url.fragment().is_none() {
            final_url.set_fragment(url.fragment());
        }

        let counts = Arc::new(Counts::default());
        let resources = Resources {
            provider: self.provider,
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
                let patience = if doc.has_pending_critical_resources() {
                    RESOURCE_TIMEOUT
                } else {
                    IMAGE_PATIENCE
                };
                out_of_time = start.elapsed() >= patience;
            }
            let started = counts.started();
            guarded(|| doc.resolve_at_time_origin())?;
            if counts.started() == started || out_of_time {
                return Page::new(final_url, doc, cols);
            }
        }
    }
}

/// Fetches what one page asks for, and keeps count so that the page knows when it is complete.
struct Resources {
    provider: Arc<Provider>,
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
    fn pending(&self) -> usize {
        self.started() - self.finished.load(Ordering::SeqCst)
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
        let provider = self.provider.clone();
        tokio::spawn(async move {
            match timeout(RESOURCE_TIMEOUT, provider.fetch_async(request)).await {
                Ok(Ok((url, bytes))) => handler.bytes(url, bytes),
                Ok(Err(error)) => handler.error(url, error.to_string()),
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

/// Explains a failed request by its underlying cause, such as a name that does not exist.
fn describe(error: &ProviderError) -> String {
    match error {
        ProviderError::ReqwestError(error) => {
            let mut cause: &dyn std::error::Error = error;
            while let Some(source) = cause.source() {
                cause = source;
            }
            cause.to_string()
        }
        ProviderError::HttpStatus { status, .. } => format!("the server answered {status}"),
        ProviderError::Io(error) => error.to_string(),
        other => other.to_string(),
    }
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
