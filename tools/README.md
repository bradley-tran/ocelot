# Tools for measuring Ocelot

None of these are needed to use Ocelot. They compare two builds on real sites, or show how a build looks in real terminals. They
never touch your own data: each run has folders of its own, which are gone afterwards. Only your lists of ads are copied.

| Tool | What it does |
|---|---|
| `tests.sh` | Builds the tests and runs all of them in four parts at once, and those of pictures also as if in Ghostty and Rio. With names, only those |
| `speed.py` | How long it takes until the first text, on 12 sites with and without scripts |
| `clicks.py` | How long it takes until something changes after a click or a key, on 7 sites with scripts, and with `local` on the pages of `pages.py` |
| `starts.py` | How long it takes from the start until there are words of the page, with made-up data |
| `papers.py` | How long it takes until PDFs are sharp at the start, after scrolling and zooming, and after filling in a field |
| `pages.py` | The pages with 5 to 3000 cards for that, which are only in memory |
| `profile.sh` | What the process of a page computes during clicks, by kind of work |
| `survey.mjs` | Shows 40 sites with two builds, and counts the words that Chromium shows too |
| `compare.sh` | Which words only one of two builds shows, without Chromium |
| `show.sh` | Prints one page |
| `kitty.sh` | Uses a build in a real Kitty, Ghostty or Rio on a screen that nobody sees, and takes pictures of it |
| `chromium.mjs` | Takes pictures of pages in Chromium |
| `term.py` | The terminal that `speed.py`, `clicks.py`, `starts.py` and `papers.py` use |

- The sites are in `sites.txt`, and the results of the last survey in `survey-7.md`. Those of iteration 8, which was
  about PDFs and terminals, are in `results-8.md`.
- `survey.mjs` and `chromium.mjs` need the Chromium of Playwright, `kitty.sh` needs Kitty, Xvfb, xdotool and ImageMagick.
  For Rio, it needs KWin and Xwayland instead of Xvfb.
- **Programs that talk to the desktop must not see your session.** `kitty.sh` starts everything with an empty environment and its own
  `XDG_RUNTIME_DIR`. Without that, a test can replace services of your desktop.
- Sites change, and so does the network. Compare two builds right after each other, several times, and only count what is clearly
  larger than the difference between two runs of the same build.
- Where the time goes inside of Ocelot: `perf record -B -F 499 -m 32 -o data ocelot --dump --js <address>`, and then
  `perf report -i data --no-children --sort symbol --stdio`.
