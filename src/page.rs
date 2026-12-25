//! Fetches a page and lays it out so that its text falls on terminal cells.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use blitz_dom::{BaseDocument, DocumentConfig, FontContext, UserAgentStylesheet};
use blitz_html::HtmlDocument;
use blitz_net::{Provider, ProviderError};
use blitz_traits::net::{NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use parley::GenericFamily;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use tokio::time::{Instant, sleep};
use url::Url;

use crate::cell_font::{self, CELL_H, CELL_W};
use crate::fixes;

/// Stylesheets and images that take longer than this are left out.
const RESOURCE_TIMEOUT: Duration = Duration::from_secs(10);

/// Gives all text the size of a terminal cell. `!important` in a browser stylesheet beats anything
/// the page says. The root element keeps its own font size, because pages use it to scale `rem`.
///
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

pub async fn load(url: Url, cols: usize, rows: usize) -> Result<BaseDocument, String> {
    let finished = Arc::new(AtomicUsize::new(0));
    let net = {
        let finished = finished.clone();
        Arc::new(Provider::new(Some(Arc::new(move |_: usize| {
            finished.fetch_add(1, Ordering::SeqCst);
        }))))
    };

    let (final_url, bytes) = net
        .fetch_async(Request::get(url.clone()))
        .await
        .map_err(|error| format!("could not load {url}: {}", describe(&error)))?;

    let html = String::from_utf8_lossy(&bytes);
    let mut doc = parse(&html, cols, rows, Some(final_url), Some(net.clone()));

    // Laying out the page can ask for more resources, such as backgrounds named in a stylesheet
    // that has just arrived, so repeat until a layout asks for nothing new.
    let deadline = Instant::now() + RESOURCE_TIMEOUT;
    loop {
        while net.count() > 0 && Instant::now() < deadline {
            sleep(Duration::from_millis(5)).await;
        }
        let finished_before = finished.load(Ordering::SeqCst);
        doc.resolve_at_time_origin();
        let settled = net.count() == 0 && finished.load(Ordering::SeqCst) == finished_before;
        if settled || Instant::now() >= deadline {
            fixes::apply(&mut doc);
            return Ok(doc);
        }
    }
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
        other => other.to_string(),
    }
}

/// Builds a document that still has to be laid out with one of its `resolve` methods.
pub fn parse(
    html: &str,
    cols: usize,
    rows: usize,
    base_url: Option<String>,
    net_provider: Option<Arc<dyn NetProvider>>,
) -> BaseDocument {
    let viewport = Viewport::new(
        (cols as f64 * CELL_W) as u32,
        (rows as f64 * CELL_H) as u32,
        1.0,
        ColorScheme::Light,
    );
    let config = DocumentConfig {
        viewport: Some(viewport),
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
