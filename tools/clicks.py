#!/usr/bin/env python3
"""clicks.py [-n TIMES] <program>… [-- names…]

How long people wait after a click or a key on pages with scripts, in the real viewer. Each program opens the site once and
does the same things in turns. Prints the middle of all times in milliseconds:

  first   until something changes on the screen
  full    until the screen has its new words, or the new letter

Names like cards500 and cards500box are pages from pages.py, which need no network. "local" stands for all of them."""
import statistics, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import pages
from speed import site_of
from term import Home, Terminal

# What is done in turns: a click on a text, of which the page can have several, or a letter after a click on a text.
STEPS = {
    "github": [("click", "Products", 0), ("click", "Resources", 0)],
    "bsky": [("click", "Media", 0), ("click", "Posts", 0)],
    "discourse": [("click", " Hot", 0), ("click", " Latest", 0)],
    "react": [("click", "Tutorial: Tic", 0), ("click", "Quick Start", 0)],
    "mdn": [("click", "Theme", 0)],
    "youtube": [("key", "Tìm ki", 0)],
    "regex101": [("click", "Python", 0), ("click", "PCRE2", 0)],
}


STEPS |= {name: [("click", "ZEROBUTTON", 0)] for name in pages.PAGES}


def look(term):
    return ["".join(row) for row in term.cells[:-1]]


def after(term, act, quiet=1.5, limit=8):
    """Times until the first change, and until nearly all of what is new is there."""
    old, start = look(term), time.monotonic()
    act()
    seen, last = [], start
    while time.monotonic() - start < limit and time.monotonic() - last < (quiet if seen else 4):
        if term.read(0.01):
            new = look(term)
            if new != (seen[-1][1] if seen else old):
                last = time.monotonic()
                seen.append((last - start, new))
    if not seen:
        return None
    end = seen[-1][1]
    changed = [at for at, pair in enumerate(zip(old, end)) if pair[0] != pair[1]] or [0]
    full = next(t for t, screen in seen if sum(screen[at] == end[at] for at in changed) >= 0.9 * len(changed))
    return seen[0][0] * 1000, full * 1000


def measure(name, address, programs, times):
    row = f"{name:12}"
    for program in programs:
        home = Home(["127.0.0.1" if name in pages.PAGES else site_of(address)], "history = off\n")
        term = Terminal(program, home)
        found, missing = [], ""
        try:
            term.rest_for(0.5, 5)
            start = term.open(address)
            while not term.find(*STEPS[name][0][1:]) and time.monotonic() - start < 25:
                term.read(0.05)
            term.rest_for(3, 8)
            for turn in range(times):
                kind, text, skip = STEPS[name][turn % len(STEPS[name])]
                if kind == "click" or turn == 0:
                    place = term.find(text, skip)
                    if not place:
                        missing = f" ({text.strip()} not found)"
                        break
                    row_, col = place[0], place[1] + 2
                    # What only depends on the mouse does not count.
                    term.mouse(row_, col)
                    term.rest_for(0.5, 3)
                if kind == "key" and turn == 0:
                    term.click(row_, col)
                    term.rest_for(1, 5)
                letter = "margay ocelot kodkod"[turn % 20]
                result = after(term, (lambda: term.click(row_, col)) if kind == "click" else lambda: term.send(letter))
                if result:
                    found.append(result)
        except EOFError:
            missing = " (ended)"
        finally:
            term.close()
            home.close()
        if found:
            first, full = (sorted(part) for part in zip(*found))
            row += (f" | {statistics.median(first):5.0f} ({first[0]:.0f}–{first[-1]:.0f})"
                    f" {statistics.median(full):5.0f} ({full[0]:.0f}–{full[-1]:.0f}) {len(found)}/{times}{missing}")
        else:
            row += f" | nothing{missing}"
    print(row, flush=True)


def main():
    args, names = sys.argv[1:], []
    if "--" in args:
        names = args[args.index("--") + 1:]
        args = args[:args.index("--")]
    times = 6
    if "-n" in args:
        at = args.index("-n")
        times = int(args[at + 1])
        del args[at:at + 2]
    programs = [str(Path(arg).resolve()) for arg in args]
    sites = dict(line.split() for line in (Path(__file__).parent / "sites.txt").read_text().splitlines())
    local = pages.serve()
    sites |= {name: local + name for name in pages.PAGES}
    names = [name for given in names for name in (pages.PAGES if given == "local" else [given])]
    print("site       | first (least–most)  full (least–most) valid, in ms, for each program")
    # Few at once, since this is about how long the computing takes.
    with ThreadPoolExecutor(3) as pool:
        for name in names or [name for name in STEPS if name not in pages.PAGES]:
            pool.submit(measure, name, sites[name], programs, times).add_done_callback(lambda done: done.result())


if __name__ == "__main__":
    main()
