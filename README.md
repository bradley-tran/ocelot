# Ocelot

A terminal-based web browser with images, CSS and Javascript support.

## Status

Early development. Ocelot can print a page as colored text, laid out with the page's own CSS:

```sh
cargo run -- --dump news.ycombinator.com
cargo run -- --dump --color --cols 100 page.html | less -R
```

Add `--color` to keep colors when piping, and `--stats` to see timings and layout problems.

Images are shown as gray boxes for now, and JavaScript does not run.

## How it works

[Blitz](https://github.com/DioxusLabs/blitz) parses and lays out the page. Ocelot gives it a
generated font whose characters are exactly one or two terminal cells wide, so the layout lines up
with the terminal's grid.
