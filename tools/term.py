"""Runs Ocelot in a terminal that only keeps what is on the screen, and says that it is Kitty."""
import fcntl, os, pty, re, select, shutil, signal, struct, tempfile, termios, time, unicodedata
from pathlib import Path

CODES = re.compile(
    r"\x1b\[([?>=<]?)([0-9;:]*)([ -/]*)([@-~])|\x1b_([^\x1b]*)\x1b\\|\x1b\]([^\x07\x1b]*)(?:\x07|\x1b\\)|\x1bP([^\x1b]*)\x1b\\|\x1b([^\[\]_P])")
CELL = (10, 20)
WORD = re.compile(r"[^\W\d_]{3,}")


class Home:
    """Folders for Ocelot's data that are gone afterwards, with the user's lists of ads but nothing else of theirs."""
    def __init__(self, scripts=(), settings=""):
        self.dir = Path(tempfile.mkdtemp(prefix="ocelot-home-"))
        lists = Path(os.environ.get("LISTS", Path.home() / ".cache/ocelot/lists"))
        if lists.exists():
            shutil.copytree(lists, self.dir / "cache/ocelot/lists")
        (self.dir / "data/ocelot").mkdir(parents=True)
        (self.dir / "data/ocelot/script-sites").write_text("".join(site + "\n" for site in scripts))
        (self.dir / "config/ocelot").mkdir(parents=True)
        (self.dir / "config/ocelot/settings").write_text(settings)
        (self.dir / "start.html").write_text("<title>Start</title><p>x")

    def env(self):
        own = {"HOME": self.dir, "XDG_RUNTIME_DIR": self.dir, "XDG_DATA_HOME": self.dir / "data",
               "XDG_CACHE_HOME": self.dir / "cache", "XDG_CONFIG_HOME": self.dir / "config"}
        return dict(PATH="/usr/bin", LANG="C.UTF-8", TERM="xterm-kitty", **{k: str(v) for k, v in own.items()})

    def close(self):
        shutil.rmtree(self.dir, ignore_errors=True)


class Terminal:
    def __init__(self, program, home, address=None, size=(160, 45)):
        self.cols, self.rows = size
        self.cells = [[" "] * self.cols for _ in range(self.rows)]
        self.row = self.col = 0
        self.rest = ""
        self.raw = b""
        self.graphics = 0
        self.bytes = 0
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            time.sleep(0.05)  # Until the size is there.
            os.execve(program, ["ocelot", *([f"file://{home.dir}/start.html"] if address is None else [address] if address else [])], home.env())
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", self.rows, self.cols, self.cols * CELL[0], self.rows * CELL[1]))

    def send(self, text):
        os.write(self.fd, text.encode())

    def read(self, limit):
        """Takes what arrives within some seconds. Tells whether there was anything."""
        if not select.select([self.fd], [], [], limit)[0]:
            return False
        try:
            data = os.read(self.fd, 1 << 20)
        except OSError:
            raise EOFError
        self.bytes += len(data)
        self.raw += data
        text = self.raw.decode("utf-8", "ignore") if data[-1] < 0x80 else None
        if text is None:
            try:
                text = self.raw.decode()
            except UnicodeDecodeError:
                return True
        self.raw = b""
        self.take(self.rest + text)
        return True

    def take(self, text):
        at = 0
        self.rest = ""
        while True:
            next = text.find("\x1b", at)
            self.write(text[at:] if next < 0 else text[at:next])
            if next < 0:
                return
            code = CODES.match(text, next)
            if not code:
                self.rest = text[next:]
                return
            at = code.end()
            self.obey(code)

    def write(self, text):
        for c in text:
            if c == "\r":
                self.col = 0
            elif c == "\n":
                self.row = min(self.row + 1, self.rows - 1)
            elif c < " " or unicodedata.combining(c):
                pass
            else:
                wide = 2 if unicodedata.east_asian_width(c) in "WF" else 1
                if self.row < self.rows and self.col < self.cols:
                    self.cells[self.row][self.col] = c
                    if wide == 2 and self.col + 1 < self.cols:
                        self.cells[self.row][self.col + 1] = ""
                self.col += wide

    def obey(self, code):
        mark, numbers, _, kind, graphics, system, _, _ = code.groups()
        if graphics is not None:
            self.graphics += 1
        elif system is not None:
            if system.startswith("11;?"):
                self.send("\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\")
        elif kind == "q" and mark == ">":
            self.send("\x1bP>|kitty(0.51.1)\x1b\\")
        elif kind == "c" and not mark:
            self.send("\x1b[?62;52;c")
        elif mark:
            pass
        else:
            n = [int(part or 0) for part in re.split("[;:]", numbers)]
            if kind == "H":
                self.row, self.col = max(n[0], 1) - 1, max(n[1] if len(n) > 1 else 1, 1) - 1
            elif kind in "CD":
                self.col = max(0, self.col + (max(n[0], 1) if kind == "C" else -max(n[0], 1)))
            elif kind == "G":
                self.col = max(n[0], 1) - 1
            elif kind == "X" and self.row < self.rows:
                self.cells[self.row][self.col:self.col + max(n[0], 1)] = [" "] * min(max(n[0], 1), self.cols - self.col)
            elif kind == "K" and self.row < self.rows:
                self.cells[self.row][self.col:] = [" "] * (self.cols - self.col)
            elif kind == "J":
                self.cells = [[" "] * self.cols for _ in range(self.rows)]

    def lines(self):
        """The page, without the status bar."""
        return ["".join(row) for row in self.cells[:-1]]

    def status(self):
        return "".join(self.cells[-1])

    def words(self):
        return WORD.findall(" ".join(self.lines()))

    def find(self, text, skip=0):
        """Where a text starts, as a row and a column from 1."""
        for row, line in enumerate(self.cells[:-1]):
            line = "".join(c or "\0" for c in line)
            at = line.find(text)
            while at >= 0:
                if skip == 0:
                    return row + 1, at + 1
                skip, at = skip - 1, line.find(text, at + 1)

    def mouse(self, row, col, kind=35, end="M"):
        """35 moves, and 0 presses or lets go."""
        self.send(f"\x1b[<{kind};{col};{row}{end}")

    def click(self, row, col):
        self.mouse(row, col)
        self.mouse(row, col, 0)
        self.mouse(row, col, 0, "m")

    def rest_for(self, quiet, limit):
        """Waits until nothing has changed for a while. Gives the time of the last change and of the start."""
        start = last = time.monotonic()
        while time.monotonic() - last < quiet and time.monotonic() - start < limit:
            before = ["".join(row) for row in self.cells[:-1]]
            if self.read(0.05) and before != ["".join(row) for row in self.cells[:-1]]:
                last = time.monotonic()
        return last - start

    def open(self, address):
        self.send("o")
        self.rest_for(0.15, 1)
        self.send("\x1b[200~" + address + "\x1b[201~")
        self.rest_for(0.15, 1)
        self.send("\r")
        return time.monotonic()

    def close(self):
        try:
            os.kill(self.pid, signal.SIGTERM)
            for _ in range(40):
                if os.waitpid(self.pid, os.WNOHANG)[0]:
                    break
                time.sleep(0.05)
            else:
                os.kill(self.pid, signal.SIGKILL)
                os.waitpid(self.pid, 0)
        except (ProcessLookupError, ChildProcessError):
            pass
        os.close(self.fd)
