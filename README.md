# Ocelot

A terminal-based web browser with images, CSS and Javascript support.

## Status

Early development. Pages are laid out with their own CSS and can be read and navigated. Images are
shown as gray boxes for now, forms cannot be filled in, and JavaScript does not run.

## Usage

```sh
cargo run -- news.ycombinator.com
```

| Key | Action |
|---|---|
| `j` `k`, arrows | Scroll by a line |
| `d` `u` | Scroll by half a screen |
| `space` `b` | Scroll by a screen |
| `g` `G` | Go to the top or bottom |
| `f` | Label the links on screen, then type a label to follow it |
| `H` `L` | Go back or forward |
| `o` `O` | Open an address, or edit the current one |
| `r` | Load the page again |
| `Esc` | Stop loading |
| `q` | Quit |

To print a page as colored text instead:

```sh
cargo run -- --dump --color news.ycombinator.com | less -R
```

## How it works

[Blitz](https://github.com/DioxusLabs/blitz) parses and lays out the page. Ocelot gives it a
generated font whose characters are exactly one or two terminal cells wide, so the layout lines up
with the terminal's grid.
