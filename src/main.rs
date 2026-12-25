mod cell_font;
mod fixes;
mod grid;
mod page;
mod paint;
#[cfg(test)]
mod tests;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::time::Instant;

use url::Url;

const USAGE: &str = "\
Usage: ocelot --dump [OPTIONS] <URL or file>

Prints a web page as colored text.

Options:
  --cols <N>   Page width in columns (default: the terminal's width, or 120)
  --color      Print colors even if the output is not a terminal
  --stats      Report timings and layout problems on stderr";

struct Args {
    url: Url,
    cols: usize,
    color: bool,
    stats: bool,
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    match dump(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ocelot: {message}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (terminal_cols, _) = crossterm::terminal::size().unwrap_or((120, 40));
    let (mut dump, mut target) = (false, None);
    let mut cols = usize::from(terminal_cols);
    let mut color = std::io::stdout().is_terminal();
    let mut stats = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dump" => dump = true,
            "--color" => color = true,
            "--stats" => stats = true,
            "--cols" => {
                cols = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .filter(|cols| (1..=1000).contains(cols))
                    .ok_or("--cols needs a number from 1 to 1000")?;
            }
            _ if arg.starts_with('-') || target.is_some() => return Err(USAGE.into()),
            _ => target = Some(arg),
        }
    }
    let target = target.filter(|_| dump).ok_or(USAGE)?;
    Ok(Args {
        url: parse_target(&target)?,
        cols,
        color,
        stats,
    })
}

/// Accepts a full URL, a local file, or an address without `https://`.
fn parse_target(target: &str) -> Result<Url, String> {
    if let Ok(path) = std::fs::canonicalize(target) {
        return Url::from_file_path(path).map_err(|()| format!("not a usable path: {target}"));
    }
    let full = if target.contains("://") {
        target.into()
    } else {
        format!("https://{target}")
    };
    Url::parse(&full).map_err(|error| format!("{target} is not a valid address: {error}"))
}

fn dump(args: Args) -> Result<(), String> {
    const ROWS: usize = 40;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;

    let start = Instant::now();
    let doc = runtime.block_on(page::load(args.url, args.cols, ROWS))?;
    let loaded = start.elapsed();
    let grid = paint::paint(&doc, args.cols);
    let painted = start.elapsed() - loaded;

    let text = if args.color {
        grid.to_ansi()
    } else {
        grid.to_text()
    };
    // Closing the pipe early, as `head` does, is not an error.
    let _ = std::io::stdout().write_all(text.as_bytes());
    if args.stats {
        eprintln!(
            "loaded in {loaded:.1?}, painted in {painted:.1?}, {}x{} cells, {} collisions",
            grid.cols,
            grid.height(),
            grid.collisions
        );
    }
    Ok(())
}
