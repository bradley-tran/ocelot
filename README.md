# Ocelot

A terminal-based web browser with images, CSS and Javascript support.

## Status

Early development. Pages are laid out with their own CSS and shown with their images. Links and forms
work, including searches and logins. JavaScript does not run, and files cannot be uploaded.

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
| `f` | Label the links, fields and buttons on screen, then type a label to pick one |
| `Tab` | Type in the next text field |
| `i` | Label the images on screen, then type a label to open one in another program |
| `H` `L` | Go back or forward |
| `o` `O` | Open an address, or edit the current one |
| `r` | Load the page again |
| `Esc` | Stop loading |
| `q` | Quit |

While you type in a field, `Enter` sends the form, `Tab` and `Shift+Tab` go to the next or previous
field, and `Esc` goes back to the page and keeps the text. In a menu, type to search, use the arrows
to move, and press `Enter` to choose.

To print a page as colored text instead:

```sh
cargo run -- --dump --color news.ycombinator.com | less -R
```

Logins are remembered in `~/.local/share/ocelot/cookies.json`, or in `$XDG_DATA_HOME/ocelot` if that
is set. Delete the file to forget them all.

## How it works

[Blitz](https://github.com/DioxusLabs/blitz) parses and lays out the page. Ocelot gives it a
generated font whose characters are exactly one or two terminal cells wide, so the layout lines up
with the terminal's grid.

Icons that a page draws with CSS are replaced by their name, where there is room for it, or by `◆`.

Images are drawn with block characters, six blocks to a cell, so they work in terminals without an
image protocol. The terminal needs 24-bit color and a font with sextant characters, unless it draws
those itself as Alacritty and Kitty do.
