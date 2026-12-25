mod address;
mod cell_font;
mod dom;
mod external;
mod fixes;
mod forms;
mod grid;
mod icons;
mod net;
mod page;
mod paint;
mod picture;
mod prompt;
mod screen;
#[cfg(test)]
mod tests;
mod viewer;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::time::Instant;

use blitz_traits::net::Request;
use tokio::runtime::Runtime;
use url::Url;

const USAGE: &str = "\
Usage: ocelot [URL or file]
       ocelot --dump [OPTIONS] <URL or file>

Browses the web in the terminal. With --dump, prints one page as colored text instead.

Keys:
  j k, arrows        Scroll by a line
  d u, space b       Scroll by half a screen, or by a screen
  g G                Go to the top or bottom
  f                  Label the links, fields and buttons on screen, then type a label to pick one
  Tab                Type in the next text field
  i                  Label the images on screen, then type a label to open one in another program
  H L                Go back or forward
  o O                Open an address, or edit the current one
  r                  Load the page again
  Esc                Stop loading
  q                  Quit

In a text field:
  Enter              Send the form, or start a new line in a large field
  Tab, Shift+Tab     Go to the next or previous field
  Esc                Go back to the page and keep the text

Options for --dump:
  --cols <N>   Page width in columns (default: the terminal's width, or 120)
  --color      Print colors even if the output is not a terminal
  --stats      Report timings and layout problems on stderr";

struct Args {
    url: Option<Url>,
    dump: bool,
    cols: usize,
    color: bool,
    stats: bool,
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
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

/// Gives nothing if the user asked for help.
fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let is_terminal = std::io::stdout().is_terminal();
    let (terminal_cols, _) = crossterm::terminal::size().unwrap_or((120, 40));
    let mut parsed = Args {
        url: None,
        dump: false,
        cols: usize::from(terminal_cols).max(1),
        color: is_terminal,
        stats: false,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--dump" => parsed.dump = true,
            "--color" => parsed.color = true,
            "--stats" => parsed.stats = true,
            "--cols" => {
                parsed.cols = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .filter(|cols| (1..=1000).contains(cols))
                    .ok_or("--cols needs a number from 1 to 1000")?;
            }
            _ if arg.starts_with('-') || parsed.url.is_some() => return Err(USAGE.into()),
            _ => parsed.url = Some(address::parse(&arg)?),
        }
    }
    if parsed.dump && parsed.url.is_none() {
        return Err(USAGE.into());
    }
    if !parsed.dump && !(is_terminal && std::io::stdin().is_terminal()) {
        return Err("Ocelot needs a terminal. Use --dump to print a page instead.".into());
    }
    Ok(Some(parsed))
}

fn dump(runtime: &Runtime, args: Args) -> Result<(), String> {
    const ROWS: usize = 40;
    let url = args.url.ok_or(USAGE)?;
    let start = Instant::now();
    let request = Request::get(url);
    let loader = page::Loader::new(net::Jar::open_default())?;
    let load = loader
        .clone()
        .load(request, args.cols, ROWS, page::RESOURCE_TIMEOUT);
    let page = runtime.block_on(load)?;
    let loaded = start.elapsed();
    for problem in [&page.problem, &loader.cookie_problem()]
        .into_iter()
        .flatten()
    {
        eprintln!("ocelot: {problem}");
    }
    let grid = &page.painting.grid;

    let text = if args.color {
        grid.to_ansi()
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
    }
    Ok(())
}
