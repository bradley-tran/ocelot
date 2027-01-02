mod address;
mod avif;
mod blocker;
mod bookmarks;
mod cache;
mod cell_font;
mod charset;
mod colors;
mod corners;
mod crypto;
mod databases;
mod dom;
mod downloads;
mod drawing;
mod early;
mod external;
mod faults;
mod files;
mod film;
mod filters;
mod find;
mod fit;
mod fixes;
mod forms;
mod formulas;
mod gallery;
mod glyphs;
mod gradient;
mod grid;
mod hiding;
mod html;
mod icons;
mod keys;
mod labels;
mod late;
mod layer;
mod live;
mod logins;
mod media;
mod net;
mod overlays;
mod page;
mod paint;
mod palette;
mod panes;
mod paper;
mod pdf;
mod peers;
mod picker;
mod picture;
mod pins;
mod player;
mod policy;
mod ports;
mod prints;
mod prompt;
mod proxy;
mod raised;
mod reach;
mod reading;
mod refresh;
mod sandbox;
mod saved;
mod screen;
mod script;
mod select;
mod session;
mod settings;
mod shapes;
mod sheets;
mod sliders;
mod slots;
mod sockets;
mod states;
mod storage;
mod suggest;
mod terminal;
#[cfg(test)]
mod tests;
mod times;
mod toggles;
mod typefaces;
mod unfold;
mod uploads;
mod vector;
mod viewer;
mod visited;
mod wash;
mod wire;

use std::future::poll_fn;
use std::io::{IsTerminal, Write};
use std::pin::pin;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use blitz_traits::net::Request;
use tokio::runtime::Runtime;
use tokio::time::{sleep, timeout};
use url::Url;

use address::readable;
use page::frames::{Goal, News};
use page::{Allow, MAX_FORWARDS, Manner, Page};
use wire::{FromPage, Reuse, ToPage};

/// Some pages never stop changing, so they are printed as they are after this time.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(25);

/// How often to look for pictures that arrive late.
const LATE_PARTS: Duration = Duration::from_millis(50);
/// An article is no wider than this. In more columns it would have empty space on both sides.
const ARTICLE_COLS: usize = 80;
/// How many rows a page believes to be on screen when it is printed.
const PAGE_ROWS: usize = 40;

/// What `--help` says before and after the list of keys.
const USAGE: [&str; 2] = [
    "\
Usage: ocelot [URL or file]
       ocelot --dump [OPTIONS] <URL or file>

Browses the web in the terminal. Without an address, it starts with the tabs from the last time.
With --dump, prints one page as colored text instead.

Keys:
",
    "
While there are labels:
  Tab, arrows        Go from one label to the next, and see where it leads
  Enter              Pick the label that you have gone to

While a video or sound plays:
  Space              Stop it, or let it go on
  Left, Right        Go 5 seconds back or forward
  Up, Down           Make it louder or quieter
  m                  Turn the sound off or on
  f                  Show it on the whole screen, or in its place again
  w                  Go on in a window
  x                  End it
  Esc                Give the keys back to the page. The key for playing takes them again

With the mouse:
  Click              Pick a link, field, button, tab, or something that the status bar names
  Middle click       Open a link in a new tab behind the page, or close a tab
  Wheel              Scroll
  Rest on a link     See in the status bar where it leads
  Rest on a clip     Play this video without sound, until the mouse leaves it. \"motion = off\" stops that
  Shift              Hold it to select text. With \"mouse = off\" in the settings, you do not need it

In the address prompt and in the bookmarks:
  Alt+Enter          Open the page in a new tab

In a text field:
  Enter              Send the form, or start a new line in a large field
  Tab, Shift+Tab     Go to the next or previous field
  Esc                Go back to the page and keep the text

In the list of files that a page can get from you:
  Tab                Complete the name of the file or folder
  Enter              Open the folder, or choose the file
  Esc                Cancel, or finish if the page takes several files

Options for --dump:
  --article    Print only the article of the page, at most 80 columns wide. Without colors, that
               is only its text, because nobody could tell what is on the pictures. Of a PDF,
               only the text is printed in any case
  --cols <N>   Page width in columns (default: the terminal's width, or 120)
  --color      Print colors even if the output is not a terminal
  --js         Run the page's scripts
  --stats      Report requests, timings, layout problems and what scripts log on stderr. If a page
               does not finish in time, this also says what it is still waiting for",
];

/// Everything about how to use Ocelot, with the keys that the user has chosen.
fn usage() -> String {
    let file = files::config_dir().ok().map(|dir| dir.join("settings"));
    let keys = settings::Settings::read(file.as_deref()).map(|settings| settings.keys);
    let [before, after] = USAGE;
    format!("{before}{}{after}", keys.unwrap_or_default().help())
}

struct Args {
    url: Option<Url>,
    dump: bool,
    article: bool,
    cols: usize,
    color: bool,
    js: bool,
    stats: bool,
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some(live::PROCESS_FLAG) => return live::run_page(),
        Some(avif::PROCESS_FLAG) => return avif::run(),
        _ => {}
    }
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{}", usage());
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    if let Err(message) = go_through_proxy() {
        eprintln!("ocelot: {message}");
        return ExitCode::FAILURE;
    }
    net::warm_up();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("ocelot: could not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let result = if args.dump {
        dump(&runtime, args)
    } else {
        runtime.block_on(viewer::run(args.url))
    };
    // Requests that are still running should not hold up quitting.
    runtime.shutdown_background();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ocelot: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Uses the proxy from the settings. Without knowing it, it is better not to ask any server for anything.
fn go_through_proxy() -> Result<(), String> {
    let file = files::config_dir().ok().map(|dir| dir.join("settings"));
    if let Some(proxy) = settings::Settings::proxy(file.as_deref())? {
        proxy::choose(proxy);
    }
    Ok(())
}

/// Gives nothing if the user asked for help.
fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let is_terminal = std::io::stdout().is_terminal();
    let (terminal_cols, _) = crossterm::terminal::size().unwrap_or((120, 40));
    let mut parsed = Args {
        url: None,
        dump: false,
        article: false,
        cols: usize::from(terminal_cols).max(1),
        color: is_terminal,
        js: false,
        stats: false,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--dump" => parsed.dump = true,
            "--article" => parsed.article = true,
            "--color" => parsed.color = true,
            "--js" => parsed.js = true,
            "--stats" => parsed.stats = true,
            "--cols" => {
                parsed.cols = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .filter(|cols| (1..=1000).contains(cols))
                    .ok_or("--cols needs a number from 1 to 1000")?;
            }
            _ if arg.starts_with('-') || parsed.url.is_some() => return Err(usage()),
            _ => parsed.url = Some(address::parse(&arg)?),
        }
    }
    if parsed.dump && parsed.url.is_none() {
        return Err(usage());
    }
    if !parsed.dump && !(is_terminal && std::io::stdin().is_terminal()) {
        return Err("Ocelot needs a terminal. Use --dump to print a page instead.".into());
    }
    Ok(Some(parsed))
}

/// How to show a page that is printed.
fn printed(args: &Args) -> Manner {
    Manner {
        cols: if args.article {
            args.cols.min(ARTICLE_COLS)
        } else {
            args.cols
        },
        rows: PAGE_ROWS,
        patience: page::RESOURCE_TIMEOUT,
        scripts: if args.js { Allow::All } else { Allow::None },
        reuse: Reuse::Allowed,
        has_pictures: args.color || !args.article,
        // Without colors, they would only be odd characters around the text.
        has_backdrops: args.color,
        is_dark: false,
        density: None,
        cell: None,
        has_large_titles: false,
        has_panes: false,
        darkens: false,
    }
}

fn dump(runtime: &Runtime, args: Args) -> Result<(), String> {
    let manner = printed(&args);
    let url = args.url.ok_or_else(usage)?;
    let start = Instant::now();
    let loader = page::Loader::open(args.stats)?;
    let load = async {
        let mut request = Request::get(url);
        let mut turns = 0;
        let mut limit = pin!(sleep(SCRIPT_TIMEOUT));
        loop {
            let mut page = loader.clone().load(request, manner).await?;
            if args.article {
                page.open_article(0);
                // If this fails, there is still the whole page.
                let _ = page.show_refit(0, None);
            }
            tokio::select! {
                next = finish(&mut page) => match next? {
                    Some(next) => request = next,
                    None => match goes_on(&page).filter(|_| turns < MAX_FORWARDS) {
                        Some(next) => {
                            eprintln!("ocelot: the page goes on to {}", readable(&next.url));
                            (request, turns) = (next, turns + 1);
                        }
                        None => return Ok::<_, String>(page),
                    },
                },
                () = &mut limit => {
                    eprintln!("ocelot: the page was not finished yet");
                    if args.stats {
                        explain(&mut page).await;
                    }
                    if page.is_stale() {
                        let cols = page.painting.grid.cols;
                        page.refit(cols, PAGE_ROWS, 0)?;
                    }
                    return Ok(page);
                }
            }
        }
    };
    let mut page = runtime.block_on(load)?;
    let loaded = start.elapsed();
    let memory = page.as_live().and_then(|live| live.memory());
    for problem in [&page.problem, &loader.problem()].into_iter().flatten() {
        eprintln!("ocelot: {problem}");
    }
    if args.article && !page.shows_article() && page.paper.is_none() {
        eprintln!("ocelot: found no article, so this is the whole page");
    }
    let grid = &page.painting.grid;

    let text = if args.color {
        grid.to_ansi()
    } else if args.article {
        grid.to_close_text()
    } else {
        grid.to_text()
    };
    // Closing the pipe early, as `head` does, is not an error.
    let _ = std::io::stdout().write_all(text.as_bytes());
    if args.stats {
        eprintln!(
            "loaded in {loaded:.1?}, {}x{} cells, {} collisions",
            grid.cols,
            grid.height(),
            grid.collisions
        );
        if let Some(memory) = memory {
            eprintln!("the page's process used {memory} MB");
        }
    }
    Ok(())
}

/// The request for another page that this one goes to after a while.
fn goes_on(page: &Page) -> Option<Request> {
    page.next.as_ref().filter(|next| !next.is_same)?;
    page.next_request()
}

/// Tells people who write pages what a page and those in its frames are waiting for.
async fn explain(page: &mut Page) {
    /// A page that takes longer to answer is running a script.
    const PATIENCE: Duration = Duration::from_secs(1);
    for url in page.frames_on_their_way() {
        eprintln!("waits for the page of a frame, {}", readable(url));
    }
    let parts = page.parts().into_iter();
    let mut parts: Vec<_> = parts.map(|(frame, url)| (frame, readable(url))).collect();
    for (frame, _) in &parts {
        page.tell(*frame, ToPage::Explain);
    }
    let mut limit = pin!(sleep(PATIENCE));
    while !parts.is_empty() {
        let (frame, news) = tokio::select! {
            news = poll_fn(|cx| page.poll_news(cx)) => news,
            () = &mut limit => break,
        };
        if let Some(News::Message(FromPage::Waits(waits))) = page.take_news(frame, news)
            && let Some(index) = parts.iter().position(|(part, _)| *part == frame)
        {
            let (_, url) = parts.swap_remove(index);
            for wait in waits {
                eprintln!("{url} waits: {wait}");
            }
        }
    }
    for (_, url) in parts {
        eprintln!("{url} did not say what it waits for");
    }
}

/// Waits until a page and everything in its frames has stopped changing. Gives a request if it goes to
/// another page instead.
async fn finish(page: &mut Page) -> Result<Option<Request>, String> {
    page.load_all_frames();
    loop {
        if page.is_finished() && !page.is_waiting() {
            if !page.is_stale() {
                return Ok(None);
            }
            // Frames take as much room as they need.
            let (cols, rows) = (page.painting.grid.cols, PAGE_ROWS);
            page.refit(cols, rows, 0)?;
            continue;
        }
        let news = timeout(LATE_PARTS, poll_fn(|cx| page.poll_news(cx)));
        let Ok((frame, news)) = news.await else {
            continue;
        };
        match page.take_news(frame, news) {
            Some(News::Message(message)) => match message {
                FromPage::View(view) => {
                    page.show_in(frame, *view, 0);
                }
                FromPage::Open(open) => match page.goal(frame, open)? {
                    Some((Goal::Frame(0), request)) => return Ok(Some(request)),
                    Some((Goal::Frame(to), request)) => page.send_frame(frame, to, request, false),
                    _ => {}
                },
                FromPage::Ask { .. } => page.tell(frame, ToPage::Reply(None)),
                FromPage::Say(message) | FromPage::Report(message) => eprintln!("js: {message}"),
                _ => {}
            },
            Some(News::Crashed) => return Err("the page has crashed".into()),
            _ => {}
        }
    }
}
