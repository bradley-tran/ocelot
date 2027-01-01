#!/usr/bin/env python3
"""starts.py [-n TIMES] [-f FILES] <program>… [-- names…]

How long it takes to start Ocelot, in turns for each program. All data is made up. Prints the middle of all times in
milliseconds until there are words of the page on the screen:

  file      with a short file, and no data at all
  lists     with a short file, and the lists of ads
  full      with a short file, the lists, and a cache of 270 MB in 3000 files. -f changes their number
  <name>    with six tabs from the last time. In front is a site of sites.txt or a page of pages.py. Its scripts run"""
import os, statistics, sys, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import pages
from speed import site_of
from term import Home, Terminal


def until_text(term, start, limit=20):
    while time.monotonic() - start < limit:
        if term.read(0.005) and len(term.words()) >= 12:
            return (time.monotonic() - start) * 1000
    return None


def once(program, home, address=""):
    start = time.monotonic()
    term = Terminal(program, home, address)
    try:
        found = until_text(term, start)
        # The program waits for this long until the terminal has its size.
        return found and found - 50
    finally:
        term.close()


def prepare(program, kind, address, files):
    home = Home([site_of(address)] if address else ["127.0.0.1"])
    (home.dir / "start.html").write_text("<title>Start</title><p>" + "margay ocelot kodkod " * 4)
    if kind == "file":
        import shutil
        shutil.rmtree(home.dir / "cache", ignore_errors=True)
    if kind == "full":
        folder = home.dir / "cache/ocelot/files"
        folder.mkdir(parents=True)
        for number in range(files):
            (folder / f"{number:064x}").write_bytes(os.urandom(270_000_000 // files))
    if address:
        tabs = home.dir / "data/ocelot/tabs"
        tabs.mkdir()
        others = "".join(f"tab {number}\nhere 0 https://example.com/{number}\n" for number in range(5))
        (tabs / "1-1.tabs").write_text(f"{others}front 6\nhere 0 {address}\n")
        # This fills the cache.
        once(program, home, "")
        once(program, home, "")
    return home


def main():
    args, names = sys.argv[1:], []
    if "--" in args:
        names, args = args[args.index("--") + 1:], args[:args.index("--")]
    numbers = {"-n": 8, "-f": 3000}
    for name in numbers:
        if name in args:
            at = args.index(name)
            numbers[name] = int(args[at + 1])
            del args[at:at + 2]
    programs = [str(Path(arg).resolve()) for arg in args]
    sites = dict(line.split() for line in (Path(__file__).parent / "sites.txt").read_text().splitlines())
    local = pages.serve()
    sites |= {name: local + name for name in pages.PAGES}
    for name in names or ["file", "lists", "full", "cards500"]:
        address = sites.get(name, "")
        homes = [prepare(program, name, address, numbers["-f"]) for program in programs]
        times = [[] for _ in programs]
        for _ in range(numbers["-n"]):
            for program, home, found in zip(programs, homes, times):
                found.append(once(program, home, None if not address else ""))
        for home in homes:
            home.close()
        row = [[time for time in found if time] for found in times]
        print(f"{name:10} " + " | ".join(f"{statistics.median(r):5.0f} ({min(r):.0f}–{max(r):.0f})" if r else "nothing" for r in row), flush=True)


if __name__ == "__main__":
    main()
