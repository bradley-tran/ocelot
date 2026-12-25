# Ocelot

A terminal-based web browser with images, CSS and Javascript support.

## Status

Early development. Pages are laid out with their own CSS and shown with their images. Links and forms
work, including searches and logins. JavaScript runs on the sites where you turn it on, which so far
only works on Linux. Files cannot be uploaded.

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
| `s` | Turn scripts on or off for this site, and load the page again |
| `Esc` | Stop loading |
| `q` | Quit |

While you type in a field, `Enter` sends the form, `Tab` and `Shift+Tab` go to the next or previous
field, and `Esc` goes back to the page and keeps the text. In a menu, type to search, use the arrows
to move, and press `Enter` to choose.

To print a page as colored text instead, with `--js` to run its scripts first:

```sh
cargo run -- --dump --color news.ycombinator.com | less -R
```

### Scripts

Scripts are off until you press `s` on a site. Ocelot then remembers that for the whole site, such as
`example.com` with all its subdomains. The status bar shows `JS` on pages that run scripts, and tells
you when a page seems to need them.

A page with scripts reacts to every key you type in a field, and decides itself what `Enter` does.
Pages can ask you something in the status bar: answer with `y` or `n`, or type an answer and press
`Enter`. `Esc` says no.

### Your data

Ocelot keeps its files in `~/.local/share/ocelot`, or in `$XDG_DATA_HOME/ocelot` if that is set. Only
you can read them, and you can delete them at any time while Ocelot is not running.

| File | Content |
|---|---|
| `cookies.json` | Logins and other cookies |
| `script-sites` | The sites where scripts are on, one per line |
| `storage/` | What the scripts of each site have stored |

## How it works

[Blitz](https://github.com/DioxusLabs/blitz) parses and lays out the page. Ocelot gives it a
generated font whose characters are exactly one or two terminal cells wide, so the layout lines up
with the terminal's grid.

Icons that a page draws with CSS are replaced by their name, where there is room for it, or by `◆`.

Images are drawn with block characters, six blocks to a cell, so they work in terminals without an
image protocol. The terminal needs 24-bit color and a font with sextant characters, unless it draws
those itself as Alacritty and Kitty do.

Scripts run in [QuickJS](https://github.com/quickjs-ng/quickjs), and Ocelot provides what browsers
offer to them, such as the document, events, timers and requests. Each page with scripts has a process
of its own, which cannot open files, connect to servers or start programs. It can only ask Ocelot, which
follows the same rules between sites as other browsers do, and keeps pages on the internet away from
your own network. A script is stopped after 10 seconds without a break, and a page can use up to 1 GB
of memory for its scripts.

What scripts cannot use yet includes workers, WebSockets, canvas, video and WebAssembly. Databases
(IndexedDB) only last as long as the page is open.
