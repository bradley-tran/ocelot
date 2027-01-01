#!/usr/bin/env python3
"""speed.py [-n TIMES] [-j] [-p] <program>… [-- names…]

How long people wait for a page in the real viewer. Each program opens each site in turns: once to fill its folders, which
does not count, and then as often as -n says. Prints the middle of all times in seconds:

  first   until there is text of the page on the screen
  full    until at least 90% of the words are there that are on the screen in the end

-j and -p only do this with or without scripts."""
import statistics, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).parent))
from term import Home, Terminal

NAMES = "guardian spiegel wikipedia github mdn discourse bsky youtube react mslearn pypi amazon".split()
ENOUGH = 15


def site_of(address):
    return ".".join(urlsplit(address).hostname.split(".")[-2:])


def load(program, home, address):
    term = Terminal(program, home)
    try:
        term.rest_for(0.5, 5)
        before = set(term.words())
        start = term.open(address)
        seen, first = [], None
        last = start
        # Scripts can take a long time, but not without anything to see.
        while time.monotonic() - start < 20 and (first is None or time.monotonic() - last < 2.5):
            if not term.read(0.02):
                continue
            words = [word for word in term.words() if word not in before]
            if not seen or words != seen[-1][1]:
                last = time.monotonic()
                seen.append((last - start, words))
            if first is None and len(words) >= ENOUGH:
                first = last - start
        if first is None:
            return None
        end = set(seen[-1][1])
        full = next(t for t, words in seen if len(end & set(words)) >= 0.9 * len(end))
        return first, full
    except EOFError:
        return None
    finally:
        term.close()


def measure(name, address, programs, scripts, times):
    # Without a history, no suggestions with the titles of the sites cover the page.
    homes = [Home([site_of(address)] if scripts else [], "history = off\n") for _ in programs]
    try:
        found = [[] for _ in programs]
        for turn in range(times + 1):
            for at, program in enumerate(programs):
                result = load(program, homes[at], address)
                if turn:
                    found[at].append(result)
        row = f"{name:10} {'js' if scripts else 'plain':5}"
        for results in found:
            good = [result for result in results if result]
            if good:
                first, full = (sorted(part) for part in zip(*good))
                row += f" | {statistics.median(first):5.2f} ({first[0]:.2f}–{first[-1]:.2f}) {statistics.median(full):5.2f} ({full[0]:.2f}–{full[-1]:.2f}) {len(good)}/{times}"
            else:
                row += " | nothing" + " " * 32
        print(row, flush=True)
    finally:
        for home in homes:
            home.close()


def main():
    args, names = sys.argv[1:], []
    if "--" in args:
        names = args[args.index("--") + 1:]
        args = args[:args.index("--")]
    times = 3
    if "-n" in args:
        at = args.index("-n")
        times = int(args[at + 1])
        del args[at:at + 2]
    kinds = [True] if "-j" in args else [False] if "-p" in args else [True, False]
    programs = [str(Path(arg).resolve()) for arg in args if not arg.startswith("-")]
    sites = dict(line.split() for line in (Path(__file__).parent / "sites.txt").read_text().splitlines())
    print("site       kind  | first (least–most)  full (least–most) valid, for each program")
    with ThreadPoolExecutor(4) as pool:
        for name in names or NAMES:
            for scripts in kinds:
                pool.submit(measure, name, sites.get(name, name), programs, scripts, times)


if __name__ == "__main__":
    main()
