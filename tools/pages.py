"""Pages that are only in memory, for measuring Ocelot without the network. Their names say how many cards they have."""
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

STYLE = ".card{border:1px solid #ccc;padding:8px;margin:8px;display:flex;gap:8px}.top{position:sticky;top:0;background:#eee}"
SCRIPT = """let n=0;document.getElementById('b').onclick=()=>{n++;document.getElementById('o').textContent='counter'+String(n).padStart(4,'0')}"""


def page(cards, has_box):
    """A button that changes one word, above many cards. The box scrolls elsewhere, so Ocelot opens it."""
    box = "<pre style='overflow:auto;height:90px'>" + "a line of code\n" * 12 + "</pre>" if has_box else ""
    cards = "".join(f"<div class=card><h3>Title {i}</h3><p>Some words that fill row {i} of this list.</p>"
                    f"<a href='#x{i}'>Link {i}</a></div>" for i in range(cards))
    return (f"<!doctype html><title>Cards</title><style>{STYLE}</style><button id=b>ZEROBUTTON</button>"
            f"<p id=o>counter0000</p>{box}{cards}<script>{SCRIPT}</script>")


PAGES = {f"cards{count}{'box' if has_box else ''}": (count, has_box)
         for count in (5, 500, 3000) for has_box in (False, True)}


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        found = PAGES.get(self.path.strip("/"))
        body = page(*found).encode() if found else b""
        self.send_response(200 if found else 404)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def serve():
    """Gives the address that the names come after."""
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_address[1]}/"
