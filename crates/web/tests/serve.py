"""A server to try the page with: python3 -I serve.py <folder> [port]

It gives `dist/`, and out of the folder that `examples/pack.rs` fills it answers as
`crates/server/PROTOCOL.md` says, for one person at a time and with nothing kept. The keys are
`edit` and `view`; /s/<design> opens it as a guest. To see what the page does then:

  POST /test/step/<design>       goes to the next version there is of it, {"who","layers"}
  POST /test/people/<design>     says who else watches, {"people": [...]}
  POST /test/cut                 ends every live connection; {"for": s} refuses new ones meanwhile
  POST /test/fail                {"path": part, "times": n} and "status": n, "wait": s or "damage",
                                 for what is asked next; with "only": "media" packs are left alone
  GET  /test/log                 what was asked since the last time this was
"""

import gzip
import hashlib
import http.server
import json
import mimetypes
import pathlib
import queue
import sys
import threading
import time
import urllib.parse

FOLDER = pathlib.Path(sys.argv[1])
PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 8787
HERE = pathlib.Path(__file__).resolve().parent
DIST = HERE.parent / "dist"
POLICY = (
    "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; "
    "media-src 'self' blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"
)
mimetypes.add_type("text/javascript", ".js")
mimetypes.add_type("application/wasm", ".wasm")
mimetypes.add_type("font/woff2", ".woff2")

lock = threading.RLock()
streams: dict[str, list] = {}
people: dict[str, dict] = {}
latest: dict[str, int] = {}
told: dict[str, dict] = {}
shares: list = []
faults: list = []
log: list = []
silent_until = 0.0


def identity(name):
    digest = hashlib.sha256(name.encode()).digest()
    return "".join("abcdefghijklmnopqrstuvwxyz234567"[byte % 32] for byte in digest[:16])


def designs():
    found = {}
    root = FOLDER / "designs"
    for own in sorted(root.iterdir()) if root.is_dir() else []:
        files = sorted(int(file.stem) for file in own.glob("*.json"))
        if files:
            found[identity(own.name)] = (own, files)
    return found


def design(at, version=None):
    own, files = designs()[at]
    last = latest.setdefault(at, files[0])
    version = version or last
    updated = int((own / f"{version}.json").stat().st_mtime * 1000)
    by = told.get(at, {}).get("who") or "Ana"
    return {"id": at, "name": own.name, "folder": "" if own.name.startswith("big") else "shop", "version": last, "updated": updated, "by": by}


def send(at, event, data):
    for stream in streams.get(at, []):
        stream.put((event, data))


def here(at):
    return {"people": [person for person in people.get(at, {}).values()]}


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def answer(self, status, body=b"", kind="application/json", **headers):
        if not isinstance(body, bytes):
            body = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Security-Policy", POLICY)
        self.send_header("X-Content-Type-Options", "nosniff")
        if status != 204:
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
        for name, value in headers.items():
            self.send_header(name.replace("_", "-"), value)
        self.end_headers()
        if status != 204:
            self.wfile.write(body)

    def fail(self, status, text):
        self.answer(status, {"error": text})

    def role(self, at=None):
        cookies = dict(part.strip().split("=", 1) for part in self.headers.get("Cookie", "").split(";") if "=" in part)
        if cookies.get("fp_session") in ("edit", "view"):
            return cookies["fp_session"]
        return "share" if any(name.startswith("fp_share_") and (at is None or name == f"fp_share_{at}") for name in cookies) else None

    def body(self):
        return json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")

    def handle_one(self, method):
        path, _, query = self.path.partition("?")
        with lock:
            if not path.startswith("/test/"):
                log.append([round(time.time(), 3), method, self.path])
            fault = next((fault for fault in faults if fault["path"] in self.path and not path.startswith("/test/") and not (fault.get("only") and self.is_pack(path))), None)
            if fault:
                fault["times"] -= 1
                if fault["times"] <= 0:
                    faults.remove(fault)
        if fault:
            time.sleep(fault.get("wait", 0))
            if fault.get("damage"):
                return self.answer(200, gzip.compress(b"FPK1 and nothing that follows"), "application/octet-stream", Content_Encoding="gzip")
            if fault.get("status"):
                self.body()
                return self.fail(fault["status"], fault.get("error", "The server said no: try again"))
        parts = path.strip("/").split("/")
        if parts[0] == "test":
            return self.test(method, parts, query)
        if parts[0] == "s" and len(parts) == 2:
            at = identity(parts[1])
            return self.answer(303, Location=f"/d/{at}", Set_Cookie=f"fp_share_{at}=1; Path=/; HttpOnly")
        if parts[0] == "api":
            return self.api(method, parts[1:], query)
        if parts[0] == "assets":
            return self.file(DIST / path.lstrip("/"))
        if path == "/" or parts[0] == "d":
            return self.file(DIST / "index.html")
        self.fail(404, "Not found: check the address")

    def is_pack(self, path):
        digest = path.rpartition("/")[2]
        return any(page["pack"] == digest for own, files in designs().values() for version in files for page in json.loads((own / f"{version}.json").read_text())["pages"])

    def file(self, path):
        if not path.is_file():
            return self.fail(404, "There is no such file")
        body = path.read_bytes()
        kind = mimetypes.guess_type(path.name)[0] or "application/octet-stream"
        packed = {} if path.suffix in (".woff2", ".png") else {"Content_Encoding": "gzip"}
        self.answer(200, gzip.compress(body, 9) if packed else body, kind, Cache_Control="no-cache", **packed)

    def test(self, method, parts, query):
        global silent_until
        what = parts[1]
        if what == "file":
            return self.file(HERE / parts[2]) if parts[2] in ("pixels.html", "pixels.js") else self.file(FOLDER / urllib.parse.unquote(parts[2]))
        if what == "log":
            with lock:
                body = list(log)
                log.clear()
            return self.answer(200, body)
        given = self.body()
        if what == "step":
            at = identity(parts[2])
            own, files = designs()[at]
            latest[at] = next((version for version in files if version > latest.get(at, files[0])), files[0])
            told[at] = given
            send(at, "version", {"version": latest[at], "by": "Ana", "who": given.get("who", "Claude"), "layers": given.get("layers", [])})
        if what == "people":
            at = identity(parts[2])
            people[at] = {person["id"]: person for person in given["people"]}
            send(at, "here", here(at))
        if what == "cut":
            silent_until = time.time() + given.get("for", 0)
            for stream in [stream for some in streams.values() for stream in some]:
                stream.put(None)
        if what == "fail":
            faults.append({"times": 1, **given})
        self.answer(200, {})

    def api(self, method, parts, query):
        if parts == ["login"]:
            key = self.body().get("key")
            if key not in ("edit", "view"):
                return self.fail(401, "This key is not known here: check it, or ask for another")
            return self.answer(204, Set_Cookie=f"fp_session={key}; Path=/; HttpOnly")
        if parts == ["logout"]:
            self.body()
            return self.answer(204, Set_Cookie="fp_session=; Path=/; Max-Age=0")
        at = parts[1] if len(parts) > 1 else None
        role = self.role(at)
        if not role:
            return self.fail(401, "Sign in first")
        if parts == ["me"]:
            return self.answer(200, {"name": "Guest" if role == "share" else "Ana", "role": role})
        if parts == ["designs"]:
            if role == "share":
                return self.fail(401, "Sign in first")
            return self.answer(200, {"designs": sorted((design(at) for at in designs()), key=lambda one: -one["updated"])})
        if at not in designs():
            return self.fail(404, "This design is not here: it may have been deleted")
        rest = parts[2:]
        if not rest:
            wanted = int(query.partition("version=")[2] or 0) or latest.get(at) or design(at)["version"]
            made = design(at, wanted)
            made["version"] = wanted
            return self.answer(200, {**made, "manifest": json.loads((designs()[at][0] / f"{wanted}.json").read_text())}, Cache_Control="no-store")
        if rest[0] == "blobs":
            return self.blob(at, rest[1])
        if rest[0] == "shares":
            return self.share(method, at, rest)
        if rest == ["here"]:
            given = self.body()
            with lock:
                known = people.setdefault(at, {})
                if given.get("gone"):
                    known.pop(given["id"], None)
                else:
                    known[given["id"]] = {"id": given["id"], "name": given.get("name") or "Ana", "role": role, "page": given.get("page"), "x": given.get("x"), "y": given.get("y")}
            send(at, "here", here(at))
            return self.answer(204)
        if rest == ["live"]:
            return self.live(at)
        self.fail(404, "Not found")

    def blob(self, at, digest):
        for version in designs()[at][1]:
            manifest = json.loads((designs()[at][0] / f"{version}.json").read_text())
            kind = next((one["type"] for one in manifest["media"] if one["hash"] == digest), None)
            pack = any(page["pack"] == digest for page in manifest["pages"])
            path = FOLDER / "blobs" / digest
            if not (kind or pack) or not path.is_file():
                continue
            body = path.read_bytes()
            headers = {"Cache_Control": "private, max-age=31536000, immutable", "ETag": f'"{digest}"'}
            if pack:
                return self.answer(200, body, "application/octet-stream", Content_Encoding="gzip", **headers)
            asked = self.headers.get("Range", "").removeprefix("bytes=")
            if asked:
                start, _, end = asked.partition("-")
                start, end = int(start or 0), int(end) if end else len(body) - 1
                return self.answer(206, body[start : end + 1], kind, Content_Range=f"bytes {start}-{end}/{len(body)}", Accept_Ranges="bytes", **headers)
            return self.answer(200, body, kind, Accept_Ranges="bytes", **headers)
        self.fail(404, "There is no such blob")

    def share(self, method, at, rest):
        self.body()
        if self.role() != "edit":
            return self.fail(403, "Your key may look, and not share")
        if method == "GET":
            return self.answer(200, {"shares": [{key: one[key] for key in ("id", "at", "by")} for one in shares if one["design"] == at]})
        if method == "POST":
            one = {"id": f"share{len(shares) + 1}{int(time.time())}", "at": int(time.time() * 1000), "by": "Ana", "design": at}
            shares.append(one)
            return self.answer(201, {"id": one["id"], "url": f"http://127.0.0.1:{PORT}/s/{designs()[at][0].name}"})
        shares[:] = [one for one in shares if one["id"] != rest[1]]
        self.answer(204)

    def live(self, at):
        if time.time() < silent_until:
            return self.fail(503, "Starting again")
        stream = queue.Queue()
        with lock:
            streams.setdefault(at, []).append(stream)
        self.close_connection = True
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            self.wfile.write(b"retry: 300\n\n")
            stream.put(("version", {"version": design(at)["version"], "by": "Ana", "who": None, "layers": []}))
            stream.put(("here", here(at)))
            while (item := stream.get()) is not None:
                self.wfile.write(f"event: {item[0]}\ndata: {json.dumps(item[1])}\n\n".encode())
                self.wfile.flush()
        except OSError:
            pass
        finally:
            with lock:
                streams[at].remove(stream)

    def do_GET(self):
        self.handle_one("GET")

    def do_POST(self):
        self.handle_one("POST")

    def do_DELETE(self):
        self.handle_one("DELETE")


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 64

    def handle_error(self, request, client_address):
        if not isinstance(sys.exception(), OSError):
            super().handle_error(request, client_address)


if __name__ == "__main__":
    print(f"http://127.0.0.1:{PORT}", flush=True)
    Server(("127.0.0.1", PORT), Handler).serve_forever()
