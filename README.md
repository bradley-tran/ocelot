# Ocelot

A terminal-based web browser with images, CSS and Javascript support.

## Status

Early development. Pages are laid out with their own CSS and shown with their images. Links and forms
work, including searches, logins and uploads. PDFs look as printed, and other files can be saved. JavaScript runs
on the sites where you turn it on, which so far only works on Linux.

## Usage

Install Ocelot as a command, with [Rust](https://rustup.rs) and from the folder with this file:

```sh
cargo install --path .
ocelot news.ycombinator.com
```

Do the same again after an update. `cargo run` is only for working on Ocelot itself: it makes a build that loads pages
many times slower.

| Key | Action | [Name in the settings](#your-own-keys-and-colors) |
|---|---|---|
| `j` `k`, arrows | Scroll by a line | `line down`, `line up` |
| `d` `u` | Scroll by half a screen | `half screen down`, `half screen up` |
| `space` `b` | Scroll by a screen | `screen down`, `screen up` |
| `g` `G` | Go to the top or bottom | `top`, `bottom` |
| `e` | Let the keys scroll the next [area](#areas-that-scroll) on screen. `Esc` goes back to the page | `next area` |
| `W` | Show code or a table that wraps in its [original width](#wide-code-and-tables), or as before. If there are several on screen, type a label | `width` |
| `<` `>` | Scroll what has its original width sideways, and [PDFs](#pdfs) that are wider than the screen | `left`, `right` |
| `+` `-` `=` | Make the pages of a [PDF](#pdfs) larger or smaller, or as they were | `zoom in`, `zoom out`, `zoom off` |
| `/` | Search for text on the page | `find` |
| `n` `N` | Go to the next or previous place that has the text | `find next`, `find previous` |
| `a` | Show [only the article](#reading-view) of the page or [the text of a PDF](#pdfs), or all of it again | `article` |
| `f` | Label the links, fields and buttons on screen, then type a label to pick one | `pick` |
| `Tab` | Type in the next text field, or with `Shift` in the one before | `next field`, `previous field` |
| `i` | Label the images on screen, then type a label to open one in another program. Opens a [PDF](#pdfs) at once | `image` |
| `v` | Play the [video or sound](#videos-and-sounds) on screen, or stop the pictures that move. If there are several, type a label | `play` |
| `c` | Copy the address of the page | `copy address` |
| `C` | Label the links and videos, then type a label to copy the address of one | `copy link` |
| `V` | [Select text](#selecting-text) to copy it | `select` |
| `y` | Save the picture or [PDF](#pdfs) that you have opened by itself | `save picture` |
| `S` | Open the file that you have saved last in another program | `open file` |
| `H` `L` | Go back or forward | `back`, `forward` |
| `F` | Label the links, then type a label to open one in a new tab behind the page | `pick in tab` |
| `T` | Open an address or search the web in a new tab | `open in tab` |
| `J` `K` | Go to the next or previous tab | `next tab`, `previous tab` |
| `1` to `9` | Go to the tab with this number | |
| `x` `X` | Close the tab, or bring back the one that you closed last | `close tab`, `reopen tab` |
| `o` `O` | Open an address or search the web, or edit the current address | `open`, `edit address` |
| `r` | Load the page again | `reload` |
| `R` | Load the page and all of its files again, without reusing any | `reload all` |
| `s` | Turn scripts on or off for this site, and load the page again | `scripts` |
| `t` | Allow or block ads and trackers on this site, and load the page again | `trackers` |
| `w` | Show this site in light or in [dark colors](#dark-pages), and load the page again | `light` |
| `m` | Save the page as a bookmark, or remove its bookmark | `bookmark` |
| `M` | Show the bookmarks | `bookmarks` |
| `h` | Show the [pages that you have been to](#pages-you-have-been-to) | `history` |
| `l` | Show the [files that you have saved](#files-you-have-saved) | `files` |
| `p` | Show the [table of contents](#pdfs) of a PDF | `contents` |
| `P` | Show the [notes](#pdfs) that people have put on a PDF | `notes` |
| `D` | Forget which pages you have been to, and which files you have saved | `forget` |
| `Esc` | Stop loading, stay on a page that wants to go on by itself, end the search, or stop saving files | |
| `q` | Quit. Your tabs come back the next time | `quit` |
| `Q` | Quit and forget the tabs | `quit and forget` |

A search starts while you type. `Enter` keeps it, and `Esc` goes back to where you were. Capital letters
make no difference, and accents only count if you type them: `ha noi` finds `Hà Nội`, but `hà` does not
find `ha`. After you open another page, `n` searches there for the same text.

To see where the links lead before you open one, press `Tab` or the arrow keys while there are labels. They
go from one label to the next, and the status bar shows the address. `Enter` opens it. A link to another
part of the same page only shows the name of that part, such as `→ #History`.

A label is at the start of what it belongs to. Where links are too close together for that, the labels move
a little to the side, and they are yellow and cyan in turn if there is no space between them.

Ocelot asks the terminal to put what you copy on the clipboard. Kitty and Alacritty do that. Other terminals
may have to be told to allow it (OSC 52), and `tmux` needs `set -g set-clipboard on`. For a link that writes a
mail or calls somebody, only the mail address or the number is copied.

While you type in a field, `Enter` sends the form, `Tab` and `Shift+Tab` go to the next or previous
field, and `Esc` goes back to the page and keeps the text. In a menu, type to search, use the arrows
to move, and press `Enter` to choose.

While you type an address, Ocelot [suggests pages](#pages-you-have-been-to) that you know. `Enter` still goes
to what you have typed.

In the lists of bookmarks, pages and files, type to search, use the arrows to move, press `Enter` to open one
and `Delete` to remove it. `Esc` goes back to the page.

To print a page as colored text instead, with `--js` to run its scripts first:

```sh
ocelot --dump --color news.ycombinator.com | less -R
```

`--article` prints only the article of the page, as in the [reading view](#reading-view). Without `--color`
that is plain text, which you can also save:

```sh
ocelot --dump --article en.wikipedia.org/wiki/Margay > margay.txt
```

The text is at most 80 columns wide. It has the captions of pictures but not the pictures, and Ocelot only
downloads those if the page's scripts run. If it finds no article, it says so and prints the whole page.

With `--js`, Ocelot prints the page once it has come to rest. Some pages never do, such as those with a clock or a moving
picture, so it does not wait for changes that go on for more than 5 seconds while nothing new arrives. After 25 seconds it
prints what is there. `--stats` then says what the page was still waiting for: an answer from a server, a timer, or an
element that kept changing.

### Mouse

| Mouse | Action |
|---|---|
| Click | Follow a link, use a button or menu, or type in a field from there on. The keys scroll the area that you click in |
| Middle click, `Ctrl` and click | Open a link in a new tab behind the page |
| Click on a tab | Go to it. A middle click closes it |
| Click on the status bar | Change the address, or do what it says there, such as `H:back` or `y: yes` |
| Click on a suggested page | Open it. A middle click opens it in a new tab behind the page |
| Wheel | Scroll what is under the mouse, or move in a list |
| Drag | [Select text](#selecting-text). At the edge of the page or of an area, that scrolls |
| Rest on a link | See in the status bar where it leads |
| Rest on a video without sound | [Play it](#clips) as long as the mouse is there |

On sites with [scripts](#scripts), a page learns where the mouse is once it has rested there for a moment. So menus that
open like this in other browsers also do so here. Without scripts, nothing on a page changes because of the mouse, except
for videos without sound.

If you hold `Shift`, the terminal selects text itself, as in any program that uses the mouse. That takes whole
rows, also what is beside the text. You can also turn the mouse off in the [settings](#settings).

### Terminals

Ocelot works in every terminal with 24-bit color. These can show more, because they know how to draw pictures
([Kitty's protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/)):

| | [Kitty](https://sw.kovidgoyal.net/kitty/) | [Ghostty](https://ghostty.org) | [Rio](https://rioterm.com) | Others |
|---|---|---|---|---|
| From version | 0.28 | 1.4 | 0.6 | |
| Pictures and icons | with all of their pixels | with all of their pixels | with all of their pixels | as blocks, and icons as names |
| A picture behind a text | as sharp | as sharp | as blocks around the letters | as blocks |
| [PDFs](#pdfs) | as printed | as printed | as printed | as text |
| GIFs | move | move | stand still | stand still |
| [Videos](#videos-and-sounds) | on the page | on the page | on the page | in a window |
| Large titles | from version 0.40 on | no | no | no |

Where this file says that something needs a terminal with pictures, it means the first three.

### Areas that scroll

A list of chapters beside the text, or everything between a header and a footer, often scrolls by itself. The wheel
scrolls the area under the mouse, and once that is at its end, what is around it. `e` lets the keys scroll the next area
on screen, and a click does the same for the one that you click in. The status bar tells you when they do, and `Esc`
gives them back to the page. If a page has nothing to scroll but one area, the keys do that right away.

A thin mark at the right edge of an area shows how far you are, unless there is text. Searching, selecting text and links
to a part of the page look into all areas, also at what is out of sight, and scroll them as needed. When you go back, load
the page again, or open Ocelot the next time, the main area of the page is where it was.

These areas scroll by themselves: those beside the text, the main part of a page, and those that would be longer than the
screen otherwise. All others show everything that is in them, and so do dialogs, menus, the [reading view](#reading-view)
and `--dump`.

Boxes that stay in the window in other browsers do so here too: lists beside the text, the names of columns above a long
table, and the names of sections. A header that is there for all of the page only comes when you scroll up, and leaves
again when you scroll down, so that there is more room for the text. All that is at the top takes at most a quarter of the
screen, and the rest scrolls away. What you search for and where links lead is never behind any of it.

If you would rather have all areas open and nothing that stays, write `areas = open` into the [settings](#settings).

### Wide code and tables

Lines of code that are too long go on in the next line, and tables that are too wide are split into parts below each other.
If you would rather see them as they are, press `W`. The box on screen gets the width that it has in other browsers, and `<`
and `>` scroll it sideways, like a touchpad does for the box under the mouse. If several boxes are too wide, each gets a
label, and you type the one of the box that you want.

`…` at the edge of the box means that a line goes on there. A search also finds what is out of sight there, and scrolls the
box to it. Selecting text and labels only know what you see. The box stays like this until you press `W` again or leave the
page. What is in frames always wraps.

### Selecting text

`V` shows a cursor on the page. It starts at the place that you have searched for, or else at the first word on
the screen. These keys are those of `vim`:

| Key | Action |
|---|---|
| `h` `j` `k` `l`, arrows | Move by a letter or a line |
| `w` `b` `e` | Go to the next word, back to the one before, or to the end of the word |
| `0` `$` | Go to the start or end of the line |
| `{` `}` | Go to the start of this paragraph, or of the next one |
| `g` `G` | Go to the start or end of the page |
| `Ctrl-d` `Ctrl-u`, `PageDown` `PageUp` | Move by half a screen or by a screen |
| `v` | Select from here on |
| `V` | Select the whole paragraph, or all lines of a box with code |
| `o` | Go to the other end of what is selected |
| `y`, `Enter` | Copy it |
| `Esc` | Stop |

With the mouse, just drag over the text. A middle click then pastes it, as usual in a terminal. What you have
copied before stays on the clipboard until you press `y` or `Enter`. All other keys work as before, and `V`
lets you change the selection with the keys.

The selection follows the text and not the rows of the screen. It stays in a column and leaves out what is beside
it. A paragraph becomes one line, without the line breaks that are only there because the window is not wider. Code
keeps its lines and its indentation, and there are tabs between the cells of a table, so that you can paste it into
a spreadsheet. Empty cells are missing there. At most 64 KB can be copied at once.

### Reading view

`a` shows only the article of a page, in a column of 80 characters. Menus, sidebars, comments, lists of other
pages and everything that stays on screen while you scroll are gone. `a` brings the whole page back, at the
same place in the text. The status bar says `Article` while you see only that.

Links, the search, pictures and videos work as before. The page's scripts do not notice the change, and
pictures that wait until you come near still load. A link to a part of the page that is not in the article
shows the whole page again.

Every page has its own setting. It stays when you load the page again, go back to it, or start Ocelot the
next time.

No page says for sure what its article is, so Ocelot guesses from where the long paragraphs are and from the
names that the page gives to its parts. Press `a` again if something is missing. Pages that mostly consist of
links have no article, and Ocelot says so. If the scripts of a page have not brought its article yet, Ocelot
waits for it for up to 10 seconds.

### Tabs

Press `F` instead of `f` to open a link in a tab of its own, while you stay where you are. That way you can
pick several links from a list and then read one after the other with `J`. As soon as there are two tabs, a
bar above the status bar shows their names. `…` means that a page is still loading.

`T` asks for an address and opens it in a new tab in front of you. In the address prompt, the
bookmarks and the history, `Alt+Enter` does the same. When you close such a tab with `x`, you get back to where you came
from. `X` brings back up to ten closed tabs, one after the other, each with the pages that you can go back
to.

Some links, forms and scripts ask for a window of their own. What they lead to opens in a new tab in front of
you, and `H` takes you back as usual: at the first page of such a tab, it closes the tab. If you are typing in
a text field, the tab opens behind the page instead.

Pages in the other tabs load while you read, and pause for a moment whenever you do something. When they have
loaded, they stand still until you go there. Only a page and a tab that one of its scripts has opened keep
running together, because they may have [something to say to each other](#logins-in-another-tab). If more than
eight tabs that you do not see have pages with
scripts, Ocelot ends the one that you have not visited for the longest time, and loads it again when you go
there. It never does that to a page where you have entered something.

### Your tabs the next time

When you start Ocelot without an address, your tabs from the last time are back, each with the pages that you
can go back to and the place where you were reading. Ocelot loads a page when you go to its tab, so many tabs
do not cost anything. It does not matter how the last time ended: you can also just close the terminal.

```sh
ocelot
```

`Q` quits and forgets the tabs of this window. To forget only some of them, close them with `x`. What you have
typed on a page does not come back, so `q` asks if there is any in one of several tabs. The answer to a form
does not come back either, because Ocelot would have to send the form again.

If you start Ocelot with an address, that is a quick look: it leaves your other tabs alone, and it is only
remembered while it has more than one tab. If several windows are open, each remembers its own tabs. The next
one that you start without an address gets the tabs of all windows that are closed by then.

To turn all of this off, write `remember = off` into the [settings](#settings).

### Pages you have been to

While you type after `o`, `O` or `T`, up to eight bookmarks and pages that you have been to show up above the
prompt, if their title or address has all of your words. The best ones are at the top: first those whose
address starts with what you type, and then those where you have been often and not long ago. `★` marks a
bookmark.

| Key | Action |
|---|---|
| `Down` `Up` | Pick a page, or go back to what you have typed |
| `Enter` | Open the page, or what you have typed if you have not picked one |
| `Alt+Enter` | The same in a new tab |
| `Tab` | Put its address into the prompt, so that you can change it. Without a pick, this takes the first one |
| `Delete` | Forget that you have been to the page |

`h` shows all of these pages, with the latest ones first, and when you were there last. Type to search their
titles and addresses, `Enter` opens a page, `Alt+Enter` opens it in a new tab, and `Delete` forgets it.

`D` forgets all pages after a question, and the list of the [files that you have saved](#files-you-have-saved)
with them. Your bookmarks, your tabs and the files themselves stay as they are.

For this, Ocelot keeps a list of the last 5000 pages on your computer: their titles and addresses, when you
were there last, and how often. It leaves out pages with errors, answers to forms, and names and passwords in
addresses.

If you write `history = off` into the [settings](#settings), Ocelot only remembers pages and saved files until
you quit. That does not delete the lists from before, so press `D` first.

### Searching the web

Press `o` and type words instead of an address. When you press `Enter`, Ocelot sends them to
[DuckDuckGo](https://duckduckgo.com). Its results need scripts, so the first time you have to press `s`
to turn them on for that site.

Words that could be an address, such as `readme.md`, need a question mark before them: `?readme.md`. A
computer in your own network needs a slash or a port after its name: `nas/`. Paths of files are never
sent to a search engine.

To use another search engine, write its address into the [settings](#settings).

### Settings

You can write what you want to be different into the file `~/.config/ocelot/settings`, or
`$XDG_CONFIG_HOME/ocelot/settings` if that is set. You have to make this file yourself:

```
# The address of a search, with %s in place of the words. This one works without scripts, but blocks you
# for a while after many searches in a short time.
search = https://search.brave.com/search?q=%s

# Leaves the mouse to the terminal.
mouse = off

# Forgets the tabs when you quit.
remember = off

# Forgets which pages you have been to and which files you have saved when you quit.
history = off

# Asks for light pages even if the terminal is dark. The other way around, this is "dark".
colors = light

# Draws pictures with blocks even if the terminal can do better.
pictures = blocks

# Plays videos and sounds in a window instead of the page.
videos = window

# Gives titles the size of all other text.
titles = small

# Has GIFs and other pictures that move stand still until you press v, and no videos play because of the mouse.
motion = off

# Shows all that is in the areas of a page, instead of letting them scroll by themselves.
areas = open

# Everything goes through this proxy.
proxy = socks5h://127.0.0.1:9050
```

Another search engine is used at once. The rest changes the next time you start Ocelot.

### Your own keys and colors

Any key can do something else. Write it into the [settings](#settings) with the name of what it should do, from the
[table above](#usage):

```
# Ctrl-x closes the tab as well, and x does nothing anymore.
key ctrl-x = close tab
key x = none

# The field or menu that you are working in, the labels, and the text that you select.
color active = #a6e3a1
color label = #f9e2af
color selected = #89b4fa
```

The other keys for the same thing stay unless you change them, too. Ocelot names your keys in its messages, in the
status bar and in `ocelot --help`.

- Capital letters are keys of their own: `X` is not `x`.
- These keys have names: `space`, `tab`, `shift-tab`, `backspace`, `delete`, `insert`, `up`, `down`, `left`, `right`,
  `home`, `end`, `pageup`, `pagedown` and `f1` to `f12`.
- `ctrl-` and `alt-` can stand before all of them. Some terminals do not tell all of these apart, such as `ctrl-i`
  and `tab`.
- `Esc`, `Enter`, `1` to `9` and `Ctrl-c` always do the same.
- What you type into fields and menus stays as it is. This is only about the keys for looking at a page.

These colors can change. The text on them becomes black or white, whichever is easier to read:

| Name | Where |
|---|---|
| `active` | The field or menu that you are working in |
| `menu` | The rest of a menu |
| `found` | The text that you search for |
| `current` | The place with this text that you have got to |
| `selected` | The text that you have [selected](#selecting-text) |
| `label` | The labels for picking something |

### Proxies

Ocelot uses the proxies that programs find in `http_proxy`, `https_proxy`, `all_proxy` and `no_proxy`. The proxy in the
[settings](#settings) counts more than these. It can start with `http://`, `https://`, `socks5h://`, `socks5://`,
`socks4a://` or `socks4://`, and have a login, such as `http://name:password@proxy.example:3128`.

- With `socks5h` and `socks4a`, the proxy looks up the names of servers, and nobody else learns them. Proxies with
  `http` always do that.
- With `socks5` and `socks4`, Ocelot looks up the names itself. Only then can it notice that a name on the internet leads
  into your own network. Otherwise, you have to trust the proxy not to go there.
- Your own computer is never behind the proxy: `localhost` and `127.0.0.1` are asked directly.
- If the line in the settings has a mistake, Ocelot does not start, because it would go around your proxy otherwise.
- `mpv` only knows proxies with `http`. If you have another one, Ocelot does not play videos, or their servers would
  see where you are.

### Dark pages

If your terminal has a dark background, Ocelot tells pages that you prefer dark ones. Many have a dark design for
that. To decide this yourself, write `colors = dark` or `colors = light` into the [settings](#settings).

Ocelot gives all other pages dark colors itself. Light backgrounds become dark, and the texts on them light. What is
dark already or has a strong color stays as it is, and so do pictures. Dark icons become light, if they are vectors. A
dark logo that one can see through keeps a light area behind it, because it would disappear otherwise. If pictures
consist of blocks, all such logos do.

What a script draws on a light canvas, such as a chart or a sketch, becomes dark as a whole. Black lines are light then,
and strong colors stay almost the same. A canvas with a photo or with many colors keeps all of them, and so does a QR
code, because many phones could not read it otherwise.

If a site looks wrong like that, press `w`. Ocelot remembers this for the whole site, and tells it that you prefer light
pages.

### Formulas

Formulas are a line of text, because fractions and roots cannot be drawn with letters. Parentheses show
what belongs together:

| Text | Meaning |
|---|---|
| `(a + b)/2` | A fraction with `a + b` above the line and 2 below it |
| `x^2`, `e^(iπ)` | Powers |
| `x_1`, `a_(i,j)` | Indices |
| `√(x + 1)`, `∛x` | Roots |
| `∑_(n=1)^∞ 1/n^2` | A sum with `n=1` below the sign and `∞` above it |
| `(n; k)`, `(1 0; 0 1)` | Things above each other, as in a matrix. `;` starts the next row |

Equations below each other line up as the author wanted it, mostly at the `=`:

```
(x + 1)^2 = (x + 1)(x + 1)
          = x^2 + 2x + 1
```

If the terminal is too narrow for that, each equation starts a line of its own instead. Equations that are
only a part of a formula, such as the cases after a `{`, stay in one line with `;` between them.

Some sites only have pictures of their formulas, and TeX as the text for them. Others have the TeX in their
text, such as `$\frac{a}{b}$`, and draw it with a script (MathJax or KaTeX). Ocelot writes both the same way,
and needs no scripts for it. It also knows the commands that a page defines itself. If it does not know a
command in a formula, you see all of its TeX, such as `\foo{a}{b}`.

If you let a site run its scripts, its MathJax or KaTeX draws the formulas instead. That can take 20 seconds on
a page with many of them, and you see how Ocelot writes them until then. Where a site has version 2 of MathJax,
Ocelot always writes them itself, which is faster, and MathJax only draws those that Ocelot does not know.

A single dollar sign can also be an amount of money. Ocelot takes `$x$` for a formula only if the page loads
MathJax or KaTeX or has other formulas in TeX, and if it does not look like text: `$5 to $10` stays as it is.

MathJax can also count the equations of a page. Without scripts you see the name that the author gave to an
equation instead of its number, such as `(eq:area)`, both beside it and where the text refers to it.

Raised and lowered text elsewhere on a page gets the same marks where it would say something else without
them: `3 × 10^2`, `km^2`, `1010_2`. Text such as `17th`, `H2O` and `[1]` stays as it is. Numbers of footnotes
without brackets look like powers: `in 2019^3`.

### PDFs

A link to a PDF opens it in Ocelot, and so does `ocelot paper.pdf`. In a [terminal with pictures](#terminals), each
page looks as printed and is as wide as the screen. Pages that are wider than high, such as slides, are as high as the
screen instead. The status bar says `page 3 of 15`, and an address that ends with `#page=3` goes there.

| Key | Action |
|---|---|
| `a` | Show only the text, or the pages again |
| `p` | Show the table of contents. `Enter` goes to a chapter, and typing searches for one |
| `P` | Show the notes that people have put on the pages. `Enter` goes to one and opens it |
| `+` `-` `=` | Make the pages larger or smaller, from 50% to 400%, or as they were |
| `<` `>` | Scroll sideways in large pages. A touchpad does the same |
| `/` | Search. This also finds words that are split at the end of a line |
| `V` | [Select text](#selecting-text) to copy it, letter by letter. Dragging the mouse does the same |
| `f` `F` `C` | Pick a link to a site or to another page of the file. `f` and the mouse also open notes |
| `y` | Save it |
| `i` | Open it in another program |
| `w` | Show it in light or in dark colors |

In a dark terminal the paper is dark and the letters are light. Photos stay as they are.

What is in the middle of the screen stays there when you zoom, and the status bar says `page 3 of 15, 150%`. Searching and
selecting text scroll sideways by themselves. Ocelot forgets the size when you leave the file. The text that `a` shows
always has the size of your terminal.

A note opens above the status bar, with the answers to it. `j` and `k` scroll a long one, and `Esc` closes it. In the text
that `a` and `--dump` show, the notes of a page follow after its text. You cannot write notes yourself.

A PDF only says which letter goes where on the paper. What belongs together is a guess: Ocelot makes paragraphs for the
width of your window out of the lines, one column after the other. So the text that `a` shows can be wrong in tables and
formulas. `ocelot --dump paper.pdf` prints the same text, and terminals that cannot show sharp pictures have nothing
else. Scans consist of pictures without any text, and Ocelot says so.

If a file has a password, Ocelot asks for it in the status bar. It keeps the password until you quit, so that you can come
back to the file, and never writes it down. `Esc` offers to save the file as it is.

If a server wants a PDF to be saved, Ocelot asks for that. `v` shows it here instead. Files over 64 MB can only be saved.
If a file is broken or takes too long, only its page stops working.

#### Forms

You can fill in the forms of PDFs like those of web pages: `Tab` goes to the next field, `f` and the mouse pick one, and
`Enter` is done with it. Then the page shows exactly what the saved file will contain. Check boxes, choices, lists, menus
and the button that empties a form work too.

`y` saves the form as a new file, such as `form-filled.pdf`, which other programs can read and change as well. `i` opens
the filled copy. The original file never changes. The status bar says `not saved` as long as you would lose something, and
Ocelot asks before you quit, close the tab or load the file again, which `w` also does. If you go back from a form and
follow another link, the form gets a tab of its own.

- **Letters that are not in the file:** Many forms only contain fonts for English. Ocelot adds the letters that are
  missing, such as the `ễ` of Nguyễn, from a font of your computer, which it finds with `fc-match` (fontconfig). Letters
  that change their shape with their neighbors, as in Arabic, look wrong.
- **What does not work:** signing, buttons that send the form or run a script, forms in Adobe's old format XFA, and sums
  that a script in the file would calculate. Ocelot says so. In menus where you could also type something
  else, you can only pick.
- **Signed files:** Ocelot warns you that a change can make the signature invalid.
- **Forbidden:** Some authors do not allow anybody to fill in their file. Ocelot keeps to that and tells you.

The library [hayro](https://github.com/LaurenzV/hayro) draws the pages, in a process that can neither read files nor
use the network, just like the [scripts](#scripts) of a page.

### Pictures and other files

A link to a picture shows it as large as the screen allows. The status bar says how large it really is.
Press `y` to save it, or `i` to open it in another program. Pictures that are very high and narrow, such
as comics, use the width of the screen, and you can scroll down.

When a link leads to something that Ocelot does not show, such as an archive, it asks in the
status bar whether to save it. `y` or `Enter` says yes, `n` or `Esc` says no. The page you are on stays,
and you can go on reading while the status bar shows how much has arrived.

Files go to your downloads folder, which is the one in `~/.config/user-dirs.dirs`, or `~/Downloads` if
that names none. A file never replaces another one: the second `report.pdf` becomes `report (1).pdf`.
Until a file is complete, `.part` is added to its name. If you stop it with `Esc`, Ocelot deletes what is
there.

When a file is complete, press `S` to open it in the program that your desktop uses for such files. Ocelot
does not do this with files that can run commands, such as scripts, programs and `.desktop` files, whatever
they are called.

If the connection breaks, the status bar says `waiting`, and Ocelot asks the server for the rest for several
minutes. After that, or if you quit in between, the incomplete file stays. The next time you start Ocelot, it
asks whether to go on: `y` gets the rest, `n` asks again another time, and `D` deletes the file. Opening the
same link again also goes on where it stopped.

This needs a server that can send a part of a file, and that says which version of the file it has. If it
cannot, or if the file has changed, Ocelot gets the whole file again. Very small files and answers to forms
are not kept. The addresses of incomplete files are in `~/.local/share/ocelot/downloads`.

### Files you have saved

`l` shows your files: first those that are on their way and how far they are, then the incomplete ones, and then
the last 500 that you have saved, with the latest ones first. You can search for their names, folders and servers.

| File | `Enter` | `Delete` |
|---|---|---|
| On its way | | Stops saving it, and deletes what is there |
| Incomplete | Gets the rest | Deletes what is there |
| Complete | Opens it in another program, as `S` does | Takes it off the list. The file itself stays |

Files that you have moved or deleted since are faint, and say `gone`.

### Videos and sounds

A video shows its preview picture and `▶ Video`, and a sound `▶ Audio`. Press `v` to play what is on screen, or click
on the player, unless that is part of a link. This needs [mpv](https://mpv.io). In a [terminal with
pictures](#terminals), the video plays in its place on the page. It moves along when you scroll, and menus and headers
stay in front of it. While it plays, these keys belong to the player:

| Key | Action |
|---|---|
| `space`, click on the video | Stop it, or let it go on. If it is over, it starts again |
| `←` `→` | Go 5 seconds back or forward |
| Click on the time bar | Go to this part of it |
| `↑` `↓` | Make it louder or quieter |
| `m` | Turn the sound off or on |
| `f` | Show it on the whole screen, or in its place again |
| `w` | Go on in a window of its own |
| `x` | End it |
| `Esc` | Give the keys back to the page. The video goes on, and `v` takes them again |

All other keys do what they always do on the page. Those in the table are always the same, also if you have
[keys of your own](#your-own-keys-and-colors).

Once you have scrolled away from a video, you still hear it, but no more pictures are worked out for it. The status bar
goes on to show how far it is, also in other tabs. It ends when you leave its page, close the tab or quit Ocelot, and
when you play something else. Sounds only need the status bar. A video that has no place on its page fills the screen
until you press `Esc`.

If a page has several versions of a video, Ocelot plays the smallest one that fills its place, which starts sooner and
needs less of your computer. With `f` and `w`, it goes on with a larger one if there is any. A video that its page wants to
repeat (`loop`) starts again each time that it is over.

Other terminals cannot show videos, and no terminal can do so over SSH, because Ocelot hands them over in the memory
of the computer. A window opens for them instead, which stays when you go on browsing or quit Ocelot. If you like that
better, write `videos = window` into the [settings](#settings). `pictures = blocks` has the same effect on videos.

If nothing on screen can be played, `v` takes the only video of the page, or the one that the page tells
search engines about. This also works for many sites whose own players need scripts. When a link leads to a
video, the question whether to save it has `v` as a third answer.

Some sites, such as YouTube, only give their videos to their own scripts. If you have
[yt-dlp](https://github.com/yt-dlp/yt-dlp), `v` hands the address of the page to `mpv`, which can then find
the video on most of them. A page can never start a video with sound itself, and does not learn that you play one, so its
site does not remember how much of it you have seen. If you press its play button, the status bar tells you to press
`v`. YouTube's player is told that it could play something, because it shows the preview of the video only then.

`mpv` does not get your logins, so it cannot play videos that a site only shows to its members.

#### Clips

Lists of films or of photos to buy often have short videos without sound (`muted`), which play while the mouse is on
them. In a [terminal with pictures](#terminals), they also do so here, with or without the scripts of the page. The
mouse has to rest on one for 0.3 seconds, and there is only one at a time. It ends when the mouse goes somewhere else,
when it has scrolled away, or when you go to another window. The keys still belong to the page, a click does what the
page says, and a video that you have started yourself is never stopped for a clip.

`v` makes the clip under the mouse a video like any other, with its sound if it has one. `mpv` stays for 30 seconds
after a clip, so that the next one starts at once. If you do not want clips to play, write `motion = off` into the
[settings](#settings). They also do not play with `mouse = off`, `videos = window` or `pictures = blocks`.

### Uploading files

Pick a file field, or a button that a page has for this, to see a list of your files. Type to search the
folder, or type a path such as `~/Pictures/`. Capital letters and accents work as in a search on a page.
`Tab` completes the name, and `Enter` opens a folder or chooses a file. You can also drop a file on the
terminal, if it then inserts the path as Alacritty does.

Files that the page does not ask for are faint, but you can still choose them. Hidden files only appear
when you type a dot. If a page takes several files, each `Enter` adds one or takes it back, and `Esc`
finishes. To empty a field, delete the whole path and press `Enter`.

A page learns the name, type, date and content of the files that you choose, and never where they are.
All files that you choose at once can have up to 50 MB.

While something large is on its way to a server, the status bar shows how much has been sent, such as
`↑ 45%`. It stays at `↑ 100%` until the server answers. `Esc` stops sending a form, and `q` asks before it
cuts anything off.

### Scripts

Scripts are off until you press `s` on a site. Ocelot then remembers that for the whole site, such as
`example.com` with all its subdomains. The status bar shows `JS` on pages that run scripts, and tells
you when a page seems to need them.

You can read a page while its scripts are still loading, if its text does not depend on them. Once they have run, the
page can look different.

A page with scripts reacts to every key you type in a field, and decides itself what `Enter` does.
Pages can ask you something in the status bar: answer with `y` or `n`, or type an answer and press
`Enter`. `Esc` says no.

### Pages that go on by themselves

Pages that have moved often send you to their new address. Ocelot goes there right away if the page wants
that within a second. If it gives you more time, you see the page first, and the status bar says where it
goes and when. `Esc` keeps you there. `H` skips the pages in between.

Some pages load themselves again after a while, for example until a result is ready. Ocelot does that too,
and you stay where you are on the page. Press `Esc` to stop it. Pages wait while you search or type, and
they stay if you have entered something, since that would be lost.

Nothing happens by itself after more than 30 seconds, so news sites do not change while you read. Press `r`
to load them again.

Some sites lead you to another page because their scripts are off. The status bar says so, and `s` then
opens the page that you wanted, with scripts.

### Names and passwords

Some servers ask for a name and a password with HTTP itself, and not on a page. Many routers and test servers do. Ocelot
asks you for both in the status bar, which names the server and says if others could read what you type, because the
connection is not encrypted. `Esc` shows what the server has for everyone else.

- Your login goes to this server only, and only for pages that you open there and what they load from the same server.
  Another port of the same computer is another server. Pictures and scripts never make Ocelot ask.
- Ocelot forgets it when you quit, and never writes it to a file.
- An address can have a login in it, such as `https://name:password@example.com`. Ocelot takes it out before it shows or
  remembers the address.
- If a form makes the server ask, Ocelot does not send it again by itself. Go back and send it once more.
- Servers that only take other kinds of logins, such as `Digest`, do not work.

### Logins in another tab

Many sites let you log in with an account that you have elsewhere. The page for that opens in a new tab. When
you are done, the tab closes by itself, and the site knows you. Scripts are off on sites that you have not
used before, so you may have to press `s` on the login page. If you change your mind, press `H` or `x`.

For this, a page and a tab that one of its scripts has opened can send each other messages, and they notice
when the other one is gone. They do not see more than that: if they belong to different sites, not even each
other's address. Questions and notes from the page that you do not see wait until you are back there.

A page can send you elsewhere in the tabs that it has opened, but only pages of the same site can do that the
other way around. Otherwise, a login page that looks real could wait for you where you have left your shop.
When you open an address or a bookmark in one of the two tabs, they no longer have anything to do with each
other. Servers can ask for the same (`Cross-Origin-Opener-Policy`). Links never connect two pages.

Some logins use what [the pages of a site share](#pages-of-a-site-in-several-tabs) instead of messages between
two pages. That works too.

### Pages of a site in several tabs

If pages of the same site are open in several tabs, they share what they have stored (`localStorage`), and
they can say something to all others (`BroadcastChannel`). So if you log out in one tab, the others notice,
and settings change everywhere. A tab that stands still gets all of this when you go there.

What a site stores for a single tab (`sessionStorage`) stays there, also when you load the page again or go
to another one, but it is gone when you quit. Only a tab that a script opens starts with a copy.

Pages in frames take part if they belong to the same site as the page around them. All others are on their
own, so that nobody can follow you from site to site like this. In several windows of Ocelot, pages find what
was stored in another window when they load.

### Pages in frames

Many pages show another page in a part of themselves, such as the result of an example, a chart, or the
boxes of older documentation. You can read, search and use these like everything else. When you pick a link
that changes something further away, the screen moves there, and `H` goes back.

Some frames have nothing to show in a terminal, such as the players of video sites and most maps, and some
sites do not allow others to show their pages. You then see a link with a title and an address, which opens
the page by itself.

A frame is loaded when it is less than two screens away. Until then there is an empty space. When you
search, the others are loaded as well. The status bar says `Still loading` as long as one of them can have
what you search for.

### Ads and trackers

Ocelot blocks what [EasyList and EasyPrivacy](https://easylist.to) name as ads and trackers. It gets
these lists from `easylist.to` when you open the first page, and looks for new ones after four days.
Until they have arrived, nothing is blocked. If a site does not work, press `t` to turn blocking off
for the whole site.

The lists also say which parts of a page only hold ads, and Ocelot hides these, so that most ads leave
no empty space. Some remains where the lists only name an ad and not the box around it. Rules that
need more than CSS, such as looking for a certain text, have no effect.

### Your data

Ocelot keeps its files in `~/.local/share/ocelot`, or in `$XDG_DATA_HOME/ocelot` if that is set. Only
you can read them, and you can delete them at any time while Ocelot is not running.

| File | Content |
|---|---|
| `bookmarks` | Your bookmarks, one per line: the address, a space and the title |
| `cookies.json` | Logins and other cookies |
| `history` | The pages that you have been to, one per line: when you were there last in seconds since 1970, how often, the address and the title |
| `saved` | The files that you have saved, one per line: when that was in seconds since 1970, the size in bytes, where it came from, and where it is |
| `databases/` | The databases of each site (IndexedDB), up to 100 MB per site, and a `secret` that locks up the keys in them |
| `light-sites` | The sites that are light although others are dark, one per line |
| `script-sites` | The sites where scripts are on, one per line |
| `tracker-sites` | The sites where ads and trackers are allowed, one per line |
| `storage/` | What the scripts of each site have stored |
| `tabs/` | The tabs of each window: titles, addresses, and how far you have scrolled |

What Ocelot can get again is in `~/.cache/ocelot`, or in `$XDG_CACHE_HOME/ocelot`:

| File | Content |
|---|---|
| `files/` | Images, scripts and other files of pages, up to 300 MB |
| `lists/` | The lists of ads and trackers, and what Ocelot has made from them so that it starts sooner |

## How it works

[Blitz](https://github.com/DioxusLabs/blitz) parses and lays out the page. Ocelot gives it a
generated font whose characters are exactly one or two terminal cells wide, so the layout lines up
with the terminal's grid.

All text has the size of a cell, whatever size a page gives it. Text that a page hides by giving it no size at all
stays hidden. Only [Kitty](#terminals) can do more, from version 0.40 on: what a page makes 28 pixels large or larger
has letters that are two rows high and twice as wide. These are mostly titles, and also prices or the first letter of
a story. All other headings are bold. A title that is only partly on screen, or under a label or menu, has small
letters there. You can search and copy it like any other text. If you like small titles better, write `titles = small`
into the [settings](#settings).

Icons that Ocelot cannot draw are replaced by their name, where there is room for it, or by `◆`. A name can have up to
three rows if the icon is that high. If a page hides a text behind a small picture, such as the stars of a rating,
Ocelot shows the text, such as “4 of 5”. A [terminal with pictures](#terminals) shows stars without such a text as
they are, also half ones. Icons from Google's icon fonts become a character that looks like them, such as `▾` or `★`.
Terminals with pictures show all other icons from the fonts of pages as they are, in the color of the text around
them. They are one or two cells wide, and there is room for them before their font arrives. Other terminals, `--dump`
and pages whose font is missing have nothing in their place.

Terminals with pictures can show what icons and low logos look like, even if they are only one or two cells large. It
does not matter whether they are pictures of their own, lie behind something empty, or are cut out of a color. Blocks
are too coarse for that, so other terminals show the name of what they are in. An icon goes away if the page writes
over half of it or more.

Letters are wider here than in the small print that maps and drawings use for their labels. A label
that would cover other text moves to the nearest free place.

Pages often have only a few pixels between two words, such as a label and the title that it belongs to. Where that would
round to nothing, the second word moves on by one column.

Pages space things in pixels, which rarely add up to whole rows of a terminal. The leftovers would
show as empty rows in the middle of a list, so vertical spacing is rounded to whole rows before the
layout. This needs a changed copy of a small part of Blitz, which is in
[vendor/stylo_taffy](vendor/stylo_taffy).

The library that places the boxes of a page is also a changed copy, in [vendor/taffy](vendor/taffy). It
has a few corrections, without which some boxes would cover the text above them or be too tall, and knows grids that use the
columns of the grid around them (`subgrid`).

Blitz leaves out the captions of tables, and whatever is in a table but not in a cell. Many sites frame
their pictures that way, so the part of Blitz that keeps the page is a changed copy as well, in
[vendor/blitz-dom](vendor/blitz-dom). It also draws the charts in a page with the styles of that page, and
goes to the end of animations.

Very long pages, such as a whole book, take a few seconds to lay out again when pictures arrive, when the
terminal gets another size, or when you press `a`. You can go on reading and searching in the meantime, and see
the page as it was until then.

Only pictures such as GIFs move on a page, and only in Kitty and Ghostty. An animation that ends is shown the way it
ends, so text that would fade in is there from the start, and scripts that wait for the end go on at once. The same
goes for changes that a page wants to be gradual, such as a dialog that fades out before it is closed. An animation
that never ends, such as a ticker, stays at its start. Ocelot also tells pages that you prefer less motion, and many
then leave such effects out.

Some sites hide all of a page for up to five seconds, while a service picks a variant of it or fonts load.
Ocelot shows the page right away. If a script changes the text later, you see that as well.

Many sites have [areas that scroll by themselves](#areas-that-scroll). A short one in the text, such as a box with
code, is as long as all that is in it instead, so that you can read on without a stop. What comes after it moves down.
Scripts still measure what other browsers show, and they notice how far you have got in an area, so lists that load more
as you go on work.

Some boxes that stay in the window hide what is behind them, and those are only at one place here. A
dialog, menu or message that opens because of something you did is drawn where you are, and stays there until it
closes. You can scroll through a dialog that is taller than the screen, and get back to where you were when it
closes. What opens by itself later on, such as a question about cookies, is on the first screen of the page. A
sheet that waits below the window until it is needed is not shown before that.

Nothing scrolls sideways either, unless you [want it to](#wide-code-and-tables). Long lines of code go on in the next
line, rows of boxes go on below, and wide pictures get smaller. Tables that are too wide get less space between their
columns. If that is not enough, they are split into parts below each other, like on paper, each with the names of the
rows. What a page cuts off on purpose stays cut off, with `…` at the end of a line if the page wants that. Scripts do
not notice any of this.

A page in a frame is as long as everything on it, and what comes after it moves down. If a page consists
of nothing but frames, they are below each other. Each of them is a page of its own, with a process of its
own if it runs scripts. If it comes from another site than the page around it, it starts without cookies
and stored data, and it forgets everything afterwards. So nobody can see on which pages you meet their ads
and buttons, but you are not logged in there either. Such a frame can only send you to another page after
you have used it, and it cannot ask you anything in the status bar. Up to 16 frames are loaded. Tiny or
hidden ones are only loaded if they ask whether you are logged in (`prompt=none` in their address), because some shops
show nothing until they have an answer. Scripts can send messages to the pages in other frames, but not look into them, even
if they belong to the same site. If such a page is not loaded yet, it gets its messages later. Pages can also
give each other direct lines (message channels), which embedded logins and payment forms often use.

In a [terminal with pictures](#terminals), these have all of their pixels. Ocelot sends it only what is on screen, and you
see blocks until that is there. This also goes for pictures behind a text, for those that
a page has in the background, and for those with a see-through color or gradient in front of them. The terminal cannot mix
colors like that, so Ocelot does it before it sends the picture. If a script changes such a color, the picture follows a
moment later. The lines of a chart are faint behind its words, because these are larger here than in the chart.

What lies on a picture is sharp as well, such as play signs and hearts. A picture still consists of blocks at the
edges of masks, and where it lies on one that moves or that becomes dark with the page. What scripts draw consists of
blocks as long as it moves. If you like blocks better, write `pictures = blocks` into the [settings](#settings).

GIFs move in Kitty and Ghostty, and so do WebP and PNG files with several frames. Ocelot works out the frames once a
picture has been on screen for a moment, and the terminal then plays them by itself. Press `v` to stop all that are on
screen, and again to have them go on. If there are videos too, each of them gets a label. A picture that is over
starts again. If you want pictures to stand still until you press `v`, write `motion = off` into the settings.

A picture stands still if the page has a text or a color over it, cuts off its corners, or has it in the background. The
same goes for one with more than 500 frames, with more than 64 MB of pixels that change, or with more than 256 columns or
rows. If those on screen need more than 256 MB together, the last ones stand still. Ghostty has less room, so there it is
144 MB, and every frame counts as a whole picture.

In other terminals, images are drawn with block characters, six blocks to a cell, so they work without an
image protocol. The terminal needs 24-bit color and a font with sextant characters, unless it draws
those itself as Alacritty does.

The texts in vector pictures (SVG) become real text of the terminal, so that you can read and search the
numbers beside a chart, the names in a diagram, or the badges of a software project. If two of them need
the same place, the one that was drawn last gets it. Small pictures get a little larger if their words need
the room. Thin lines are made stronger, because they would hardly be visible in blocks of this size.

What a page needs to work comes before its pictures: stylesheets and scripts are loaded first, and then a few
pictures at a time. Ocelot asks for the first ones while the page itself is still arriving. So you can read a
page early on a slow connection too, and its pictures appear one after the other. Ocelot only waits a tenth of a
second for them before it shows the page. A picture is only given up if its server sends nothing at all for 10
seconds.

If a picture cannot be loaded, you see its description on a gray background instead, as a part of the text or
the link that the picture belongs to. Ocelot leaves the description out if the same words are beside the picture
anyway, such as the title of an article, and if it blocks the picture as an ad. With `i` you can still try to
open such a picture, for example if its server works again later.

The color gradients that pages have behind their headers, buttons and cards are drawn, each cell with the mean of the
colors in it. Titles whose letters are colored by a gradient have a color for each letter. Lines made of a gradient
are left out, and fine patterns become a single color.

Boxes, buttons, fields and pictures have round corners if the page asks for them, so photos of people are circles and
labels look like pills. A radius of up to about 5 pixels makes no difference, because a block is almost as large as
that. A text in a corner is always shown completely.

Pages can also cut a shape out of an element with `clip-path`, such as a circle, a triangle or a header with a slanted
end. Where pictures have all of their pixels, their edges are as exact as those. Texts stay whole here too, except for
what is outside of the smallest box around the shape. What a page hides with an empty shape is left out. Shapes from an
SVG picture (`clip-path: url(#id)`) are not cut out yet.

A terminal cannot turn letters. So texts and pictures that a page has turned stay upright, in the middle of the place
where they would be, and keep their size. Boxes that consist only of colors are turned and scaled, such as the slices
of the charts on Wikipedia, a slanted band behind a title or the bar that shows how far something is. The direction of
a gradient does not change with its box. Without `--color`, `--dump` leaves such boxes out.
Triangles that pages make out of thick borders are drawn if they are at least 3 cells wide and 2 cells high.

Borders and lines are drawn where there is an empty cell for them: the frame around a box or a button, the bar beside
a quote, the lines in a table, below a heading or between two parts of a page. They take no room of their own, so a page
does not get longer. Where texts are so close to each other that nothing is free, such as between the rows of a dense
table, a line is left out. A link that has a line below it as its border is underlined. Fields have a shade instead of
a border.

Pages also make frames, lines and bands with `box-shadow`, and these are drawn the same way. What fills whole cells
beyond a box, or at its edges, is filled with its color. A soft shadow is a faint line around its box, as a terminal
has no smooth shades. A wide glow inside of a box is left out.

Parts of a sentence such as keys, code and tags also have their frames and their color as far as it goes, down to half
a cell. Their frame needs a free row above and below them, and otherwise only has its left and right side. One that
goes over several rows is left out, but its color is not.

A border can also consist of a picture or a gradient (`border-image`). It is drawn if it is at least half a cell thick
on all sides that it has. Pages also use these to give a text a color that goes from one side of the window to the
other. `--dump` only shows borders, lines and round corners with `--color`.

The pictures that pages have behind their text are drawn as well. A text keeps its color, and the picture gets as much
darker or lighter behind it as you need to read it. If the picture is missing, Ocelot makes the text black or white
where it could not be read otherwise. What a page hides on purpose, such as white text in a white box, stays hidden.
In other browsers, some of them stay in place while the page moves. Here, they are repeated on each screen instead.
A small one that says less than words, such as a logo in a link, is replaced by the name of the link, and even smaller
ones are left out. Without colors, these pictures would only be in the way, so `--dump` leaves them out unless you add
`--color`. You cannot open them with `i`.

Pages can make an element see-through, such as a dark layer in front of a photo, a button that does not work yet or
the next slide of a show. Ocelot draws all of it first, and then mixes it with what is behind it. If the element is at
most half opaque, the text behind it stays readable, except in the rows in which it has text itself. Its own texts get
fainter too, but only so far that you can still read them. One that cannot be seen at all is left out, also if it is
only a part of a line, and so is one that a page has shrunk to nothing (`scale(0)`). Pictures stay recognizable behind
a see-through color.

Color filters (`filter`) work for texts, boxes and pictures: a logo that is made white for a dark bar, a gray photo, or
a page that turns its colors around for a dark design. A blur and the shadows of a filter are not drawn, and neither
are filters from an SVG picture. What a page does to the colors behind an element (`backdrop-filter`) is left out.

Pages can also show only a part of an element with a mask. Ocelot draws the icons and logos that are cut out of a
color like this under the same conditions as the pictures behind texts, and in terminals with pictures also those that
are smaller. It gives photos their shape. Ends that fade do so here too, but their texts stay readable. The same goes
for a text behind an empty layer that fades, because you see the whole list that goes on there. Until its picture has
arrived, a mask only hides the color of its element.

Pictures that a page adds before or after a text, or in the place of an element, with its styles (`content`) are drawn
like all others. Until such a picture has arrived, you see what the element has in it.

The same goes for the numbers and quotation marks that styles add, such as those of chapters, figures, lines of code
and footnotes. Lists have the numbers and signs that the page asks for, in all systems that browsers know and in those
that a page defines itself. Quotations get the marks of the language around them. The numbers that KaTeX gives to
equations are missing, because Ocelot writes the equations itself.

If a page has more than 200,000 cells with gradients and such pictures, the later ones only change from row to row.

If a page offers a picture in several sizes, Ocelot loads the smallest one that has enough detail for your terminal.
Where pictures have all of their pixels, that is a larger one. When you open the picture, you get the largest. Many
pages have a script that loads their pictures when you come near them. Ocelot also finds most of these pictures if
scripts are off.

Some servers send pictures in the AVIF format to every browser, even if it does not ask for them. Ocelot
decodes each of them in a process of its own, which is locked in like the process of a page with scripts. A
broken or malicious picture can only end that process, and then it is missing on the page. If you save such a
picture, you get the file that the server has sent. Animated ones stand still.

Images, stylesheets and scripts are kept for as long as their servers allow, so that pages load faster
the next time. Each site has its own copies, because otherwise a page could find out where else you
have been from how fast a file arrives. Pages themselves are always loaded again. Ocelot
always writes with your own font, so it only loads the fonts of a page that have icons in them, once there is an icon to
show. Other sites have to allow that, as in other browsers. Cookies only go along with what a page loads from
its own site, and pages on the internet cannot reach your own network. When you click on a link to
another site, that site is not told where you came from.

Scripts run in [QuickJS](https://github.com/quickjs-ng/quickjs), and Ocelot provides what browsers
offer to them, such as the document, events, timers and requests. Each page with scripts has a
process of its own, which cannot open files, connect to servers or start programs. It can only ask
Ocelot, which follows the same rules between sites as other browsers do. A script is stopped after
10 seconds without a break, and a page can use up to 1 GB of memory for its scripts.

QuickJS is a changed copy too, in [vendor/rquickjs-sys](vendor/rquickjs-sys). If Clang is installed when you build Ocelot,
it makes those parts of QuickJS faster that pages use most. Scripts then run about a quarter faster.

On newer sites, how something looks can depend on the room that it has, and not only on the size of the window
(container queries). Ocelot follows that, so cards are beside each other where there is room for it, for example.

Many sites are built from their own components (custom elements with shadow trees and slots). If a component is
written out in the HTML of a page, Ocelot also shows it without scripts. Others only appear when a script makes
them. Their content appears where the component has its place for it, and their styles only apply inside of them.
If a site lets its scripts run, components can also be fields of a form. Ocelot sends what is in them, and first asks
them if it is right.

Check boxes, radio buttons and switches are shown as `□`, `■`, `○` and `●`, and as `◪` if only some of what they stand
for is on. Many pages draw their own, which tell on and off apart by a color or a tiny picture. Ocelot writes the same
marks in those, as long as the page says what they are. If a page shows no text beside one, its name for people who
use a screen reader appears there.

Scripts can write dates for any time zone. They can also write dates, numbers, prices and plurals like
people do in about 80 languages and in the countries where those are spoken, sort texts like in these
languages, and look up what countries, languages and currencies are called in them. Without a wish from the
page, all of this is American English.

Scripts can read an answer while it is still arriving, which chats with an AI use to show text word by
word. If they do not keep up, the server has to wait. They can also pack and unpack data (gzip, deflate and
Brotli), piece by piece, so that a small file that becomes a huge one does not fill the memory.

Pages can also have connections that stay open (WebSockets and EventSource), which chats and live
scores use to update themselves. Ocelot checks and blocks them like any other request, and closes them when you go to
another page. Most pages connect again when you come back.

Pages can have long work done next to them, so that they still react to you (web workers). Sites use
this to search documentation or to check code while you type, for example. Workers run in the locked-in
process of their page, up to 64 at once with up to 512 MB each. They may take as long as they like, but
they stand still while you look at another page.

Programs in WebAssembly work too, such as the databases, compilers and code checkers that some sites
run in the page. [wasmi](https://github.com/wasmi-labs/wasmi) carries them out step by step in the
locked-in process of the page, without ever turning them into machine code. That is safer, but slower
than in other browsers: small programs take 2 to 7 times as long, large ones up to 15 times. A page can
use up to 1 GB for them. Programs that need threads, shared memory or WebAssembly's own exceptions do
not start.

Databases (IndexedDB) stay when you close a page, so sites can keep a login or a draft there. If you
have the same site open in several windows, they take turns when they change something. Pages that you
open from your own disk only have their databases until they are closed.

Scripts can encrypt, sign and derive keys (WebCrypto), which many logins, password managers and shops need.
[AWS-LC](https://github.com/aws/aws-lc-rs) does the calculations, as it does for Ocelot's own connections. If a
site makes a key that no script may read, Ocelot keeps to that, even if a harmful script gets into the page.
In a database, such a key is unreadable without the file `secret`. RSA keys with less than 2048 bits are too
weak, so pages can only use them to check old signatures.

What scripts draw (canvas) is shown like a vector picture, such as charts, maps and small games, with texts
that you can read. As in other browsers, a page cannot read what it has drawn with the pictures of another
site, unless that site allows it. Shadows, blurring and 3D (WebGL) are left out, and so are the texts when
a page saves its drawing as a file.

Scripts can open a page in a new tab, but only once each time that you click or type something, so pages
cannot flood you with ads.

Scripts can only play videos without sound, and only the one that the mouse is on, see [Clips](#clips). Ocelot tells
them which formats `mpv` knows, so that their players choose a file that `v` can play.

Pages cannot install programs that go on without them (service workers), as in the private windows of other
browsers. Sites work without these, but not if you are offline.
