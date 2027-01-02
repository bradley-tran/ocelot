"""papers.py <times> <program>... -- <pdf>...: how long it takes until a PDF is sharp: first from the start of Ocelot, then for
each further screen, zoom and text in a field. Takes the builds in turns and prints the middle of all rounds.
Files with "form" in their name are filled in, and the others are read."""
import os, re, select, statistics, sys, time
from term import Home, Terminal

HOLDER = "\U0010eeee".encode()
# The color of the text in the cells of a picture is its number.
COLOR = rb"\x1b\[(?:0;)?38[;:](?:5[;:](\d+)|2[;:]+(\d+)[;:](\d+)[;:](\d+))[0-9;:]*m"
PARTS = re.compile(rb"\x1b_G([^;\x1b]*)(?:;[^\x1b]*)?\x1b\\|" + COLOR + rb"|" + HOLDER)
QUIET = 0.5
READING = [("next screen", "d"), ("next screen", "d"), ("next screen", "d"), ("150%", "++"), ("100%", "=")]
FILLING = [("to a field", "\t"), (None, "Margay"), ("new text", "\r")]


def sharp(terminal, start):
    """When the last picture that is on screen has arrived. Others are for later."""
    fd, asks = terminal.fd, True
    parts, size, times, last = [], 0, [], time.monotonic()
    while time.monotonic() < last + QUIET or not parts and time.monotonic() < start + 5:
        if select.select([fd], [], [], 0.01)[0]:
            parts.append(os.read(fd, 1 << 20))
            size += len(parts[-1])
            if asks:
                # The terminal answers the questions that Ocelot has before it sends pictures, which are too much for it.
                before = parts[-1].split(b"\x1b_Ga=T")[0]
                terminal.take(before.decode("utf-8", "ignore"))
                asks = len(before) == len(parts[-1])
            last = time.monotonic()
            times.append((size, last))
    data, at = b"".join(parts), 0
    came, shown, sending, color = {}, {}, None, None
    for part in PARTS.finditer(data):
        while times[at][0] < part.end():
            at += 1
        now = times[at][1]
        if part[1] is not None:
            keys = dict(key.split(b"=", 1) for key in part[1].split(b",") if b"=" in key)
            sending = int(keys[b"i"]) if b"i" in keys else sending
            if keys.get(b"a", b"T") in b"Tt" and sending is not None:
                came[sending] = now
        elif part[2] is not None:
            color = int(part[2])
        elif part[3] is not None:
            color = int.from_bytes(bytes(int(part[number]) for number in (3, 4, 5)), "big")
        else:
            # The same may be drawn again later.
            shown.setdefault(color, now)
    return (max([max(when, came.get(number, when)) for number, when in shown.items()], default=start) - start) * 1000


def run(program, pdf):
    home, times = Home(settings="history = off\n"), []
    start = time.monotonic()
    terminal = Terminal(program, home, f"file://{pdf}")
    try:
        times.append(("first screen", sharp(terminal, start)))
        for name, keys in FILLING if "form" in os.path.basename(pdf) else READING:
            time.sleep(0.3)
            start = time.monotonic()
            terminal.send(keys)
            if name:
                times.append((name, sharp(terminal, start)))
    finally:
        terminal.close()
        home.close()
    return times


if __name__ == "__main__":
    split = sys.argv.index("--")
    programs, pdfs = sys.argv[2:split], sys.argv[split + 1:]
    for pdf in pdfs:
        found = [{} for _ in programs]
        for _ in range(int(sys.argv[1])):
            for program, all_times in zip(programs, found):
                for name, took in run(program, os.path.abspath(pdf)):
                    all_times.setdefault(name, []).append(took)
        for name in found[-1]:
            middle = [f"{statistics.median(all_times[name]):5.0f}" if name in all_times else "    –" for all_times in found]
            print(f"{os.path.basename(pdf):20} {name:12} {' | '.join(middle)} ms", flush=True)
