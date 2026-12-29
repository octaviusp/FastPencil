#!/usr/bin/env python3
"""Two people work on one design through a real server: python3 -I scripts/try-online.py <folder with both programs>.

Everything is in a temporary folder, with homes of its own. It takes about half a minute.
"""
import json
import os
import re
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BIN = Path(sys.argv[1]).resolve()
ADMIN = secrets.token_hex(24)


def port():
    with socket.socket() as own:
        own.bind(("127.0.0.1", 0))
        return own.getsockname()[1]


class Person:
    def __init__(self, folder, name):
        self.home = folder / name
        self.home.mkdir()
        self.env = {"HOME": str(self.home), "PATH": "/usr/bin:/bin", "FASTPENCIL_AS": name, "FASTPENCIL_SERVER": "", "TMPDIR": os.environ.get("TMPDIR", "/tmp")}

    def run(self, *args, given="", fails=False):
        done = subprocess.run([BIN / "fastpencil", *map(str, args)], input=given, text=True, capture_output=True, env=self.env, cwd=self.home, timeout=60)
        said = done.stdout + done.stderr
        assert (done.returncode != 0) == fails, f"{args}: {done.returncode}\n{said}"
        return said


def until(what, check, most=10):
    end = time.monotonic() + most
    while time.monotonic() < end:
        if check():
            return
        time.sleep(0.05)
    raise AssertionError(f"not in {most} s: {what}")


def main(folder):
    url = f"http://127.0.0.1:{port()}"
    (folder / "web").mkdir()
    (folder / "web/index.html").write_text("<!doctype html>")
    env = {"FASTPENCIL_URL": url, "FASTPENCIL_LISTEN": url.split("//")[1], "FASTPENCIL_DATA": str(folder / "data"), "FASTPENCIL_WEB": str(folder / "web"), "FASTPENCIL_ADMIN_KEY": ADMIN}
    start = lambda: subprocess.Popen([BIN / "fastpencil-server"], env=env, stdout=(folder / "log").open("a"), stderr=subprocess.STDOUT)

    def up():
        try:
            return urllib.request.urlopen(f"{url}/health", timeout=1).status == 200
        except OSError:
            return False

    server = start()
    follower = None
    try:
        until("the server is up", up)
        ana, leo = Person(folder, "ana"), Person(folder, "leo")

        # Keys.
        assert "does not know this key" in ana.run("login", url, given="wrong\n", fails=True)
        ana.run("login", url, given=ADMIN + "\n")
        key = ana.run("keys", "new", "leo").split()[0]
        assert key.startswith("fp_")
        leo.run("login", url, given=key + "\n")
        assert "leo" in ana.run("keys") and key not in ana.run("keys")
        leo.run("keys", fails=True)
        kept = leo.home / ".config/fastpencil/online/servers"
        assert kept.stat().st_mode & 0o077 == 0, "others can read the key"

        # One sends, the other gets it.
        mine, his = ana.home / "shop.fig", leo.home / "shop.fig"
        ana.run("new", mine)
        ana.run("-f", mine, "edit", 'new frame "Card" in "Page 1" w=200 layout=column gap=8 fill=#FFFFFF; new text "Title" in Card text="One"; new rect "Dot" in Card w=20 h=20 fill=#FF0000')
        address = ana.run("-f", mine, "push").split()[0]
        assert re.fullmatch(re.escape(url) + r"/d/[a-z2-7]{16}", address), address
        assert "nothing new" in ana.run("-f", mine, "push")
        leo.run("pull", "shop")
        assert "Title" in leo.run("-f", his, "tree")
        assert "there already" in leo.run("pull", address, fails=True)
        assert "did you mean" in leo.run("pull", "shpo", fails=True)

        # Both change it, and both changes stay.
        ana.run("-f", mine, "edit", 'set Dot fill=#0000FF; new rect "FromAna" in Card w=10 h=10')
        leo.run("-f", his, "edit", 'set Title text="Two"; new rect "FromLeo" in Card w=10 h=10')
        ana.run("-f", mine, "push")
        assert "changed here and there" in leo.run("online")
        assert "with what others changed" in leo.run("-f", his, "push")
        ana.run("-f", mine, "pull")
        for person, file in (ana, mine), (leo, his):
            tree = person.run("-f", file, "tree")
            assert all(name in tree for name in ("FromAna", "FromLeo", "Two")), tree
        assert "same" in ana.run("online") and "same" in leo.run("online")
        assert json.loads(ana.run("online", "--json"))[0]["version"] == 3

        # Many at once, with two files that never wait for each other.
        def burst(person, file, name):
            for number in range(6):
                person.run("-f", file, "edit", f'new rect "{name}{number}" in "Page 1" w=5 h=5')
                person.run("-f", file, "push")
        with ThreadPoolExecutor() as pool:
            for job in [pool.submit(burst, ana, mine, "A"), pool.submit(burst, leo, his, "L")]:
                job.result()
        ana.run("-f", mine, "pull"), leo.run("-f", his, "pull")
        trees = [ana.run("-f", mine, "tree"), leo.run("-f", his, "tree")]
        for tree in trees:
            assert all(f"{who}{number}" in tree for who in "AL" for number in range(6)), tree

        # The answer to a push is lost, twice: once with what was sent kept aside, once without.
        state = ana.home / ".config/fastpencil/online"
        for name, aside in ("Lost", True), ("Gone", False):
            shutil.copytree(state, folder / "before", dirs_exist_ok=True)
            ana.run("-f", mine, "edit", f'new rect "{name}" in "Page 1" w=30 h=5')
            ana.run("-f", mine, "push")
            sent = next((state / "base").glob("*.fig"))
            now = sent.read_bytes()
            for part in ("links", f"base/{sent.name}"):
                shutil.copy2(folder / "before" / part, state / part)
            if aside:
                sent.with_suffix(".pending").write_bytes(now)
            ana.run("-f", mine, "edit", f"set {name} w=31")
            ana.run("-f", mine, "push")
            assert ana.run("-f", mine, "tree").count(name) == 1 and "31" in ana.run("-f", mine, "tree", name)
        assert not list((state / "base").glob("*.pending"))
        leo.run("-f", his, "pull")

        # A layer goes and another comes: they never are one, whatever the other did to the first.
        ana.run("-f", mine, "edit", 'rm Lost; new text "Fresh" in "Page 1" text="fresh"')
        leo.run("-f", his, "edit", "set Lost fill=#123456")
        ana.run("-f", mine, "push")
        assert "mine    changed: fill" in leo.run("-f", his, "push", "--mine", "all", fails=True)
        leo.run("-f", his, "push", "--mine", "all"), ana.run("-f", mine, "pull")
        assert all(name in ana.run("-f", mine, "tree") for name in ("Lost", "Fresh"))

        # A picture no browser shows stays here when another version comes.
        with zipfile.ZipFile(mine, "a") as archive:
            archive.writestr("images/" + "ab" * 20, b"II*\0 a tiff")
        ana.run("-f", mine, "edit", "set Fresh x=9")
        assert "stay here" in ana.run("-f", mine, "push")
        leo.run("-f", his, "pull")
        leo.run("-f", his, "edit", "set Fresh y=9")
        leo.run("-f", his, "push"), ana.run("-f", mine, "pull")
        assert "images/" + "ab" * 20 in zipfile.ZipFile(mine).namelist()

        # Live: an edit goes up by itself and comes down by itself.
        ana.run("-f", mine, "live")
        leo.run("-f", his, "live")
        follower = subprocess.Popen([BIN / "fastpencil", "follow", "-f", his], env=leo.env, stdin=subprocess.DEVNULL)
        time.sleep(0.5)
        begun = time.monotonic()
        ana.run("-f", mine, "edit", 'new rect "Alive" in "Page 1" w=5 h=5')
        until("a live edit arrives", lambda: "Alive" in leo.run("-f", his, "tree"))
        print(f"a live edit is in the other file {(time.monotonic() - begun) * 1000:.0f} ms after its command began")

        # A link to look, and its end.
        class Stay(urllib.request.HTTPRedirectHandler):
            def redirect_request(self, *_):
                return None
        def opened(link):
            try:
                return urllib.request.build_opener(Stay).open(link, timeout=5).status
            except urllib.error.HTTPError as error:
                return error.code
        link = ana.run("-f", mine, "share").split()[0]
        assert opened(link) == 303
        asked = urllib.request.Request(link)
        try:
            urllib.request.build_opener(Stay).open(asked, timeout=5)
        except urllib.error.HTTPError as error:
            cookie = error.headers["Set-Cookie"].split(";")[0]
        as_guest = lambda path: urllib.request.urlopen(urllib.request.Request(f"{url}/api/designs/{address.split('/')[-1]}{path}", headers={"Cookie": cookie}), timeout=5)
        manifest = json.load(as_guest(""))["manifest"]
        assert as_guest(f"/blobs/{manifest['pages'][0]['pack']}").status == 200
        try:
            as_guest(f"/blobs/{manifest['fig']['hash']}")
            raise AssertionError("a guest took the design itself")
        except urllib.error.HTTPError as error:
            assert error.code == 404
        ana.run("-f", mine, "share", "off")
        assert opened(link) == 404

        # The server is away: work goes on, says so, and goes up later.
        server.terminate()
        assert server.wait(20) == 0
        ana.run("-f", mine, "edit", 'new rect "Offline" in "Page 1" w=5 h=5')
        assert "does not answer" in ana.run("-f", mine, "push", fails=True)
        assert "did not go online" in ana.run("-f", mine, "edit", 'set Offline w=6')
        # Many live edits with the server silent: one push waits for all of them.
        held = socket.create_server(("127.0.0.1", int(url.rsplit(":", 1)[1])), backlog=50)
        for number in range(12):
            ana.run("-f", mine, "edit", f"set Offline w={number + 7}")
        waiting = subprocess.run(["/bin/ps", "-axo", "command"], capture_output=True, text=True).stdout
        count = sum(f"push -f {mine}" in line for line in waiting.splitlines())
        assert 1 <= count <= 2, f"{count} wait to push"
        held.close()
        shutil.copytree(folder / "data", folder / "backup")
        server = start()
        until("the server is back", up)
        ana.run("-f", mine, "push")
        until("what was made offline arrives", lambda: "Offline" in leo.run("-f", his, "tree"), 40)

        # The server goes back to a backup, and another goes on from there: nothing is overwritten.
        ana.run("-f", mine, "live", "off"), leo.run("-f", his, "live", "off")
        follower.kill(), follower.wait()
        ana.run("-f", mine, "edit", "set Offline w=50"), ana.run("-f", mine, "push")
        server.terminate(), server.wait(20)
        shutil.rmtree(folder / "data")
        shutil.copytree(folder / "backup", folder / "data")
        server = start()
        until("the server is back", up)
        size = mine.read_bytes()
        assert "went back" in ana.run("-f", mine, "push", fails=True)
        assert mine.read_bytes() == size
        leo.run("pull", address, "again.fig")
        for width in 60, 61, 62, 63:
            leo.run("-f", "again.fig", "edit", f"set Dot w={width}"), leo.run("-f", "again.fig", "push")
        ana.run("-f", mine, "edit", "set Offline w=51")
        assert "went back" in ana.run("-f", mine, "push", fails=True)
        assert "went back" in ana.run("-f", mine, "pull", fails=True) and "Offline" in ana.run("-f", mine, "tree")

        # A key that ends opens nothing.
        found = re.search(r"(\S+)\s+leo", ana.run("keys")).group(1)
        ana.run("keys", "rm", found)
        leo.run("-f", "again.fig", "edit", "set Dot w=21")
        assert "does not know this key" in leo.run("-f", "again.fig", "push", fails=True)
        assert "Dot" in leo.run("-f", "again.fig", "tree")
        assert ADMIN not in (folder / "log").read_text() and key not in (folder / "log").read_text(), "a key is in the log"
        print("all well")
    finally:
        for child in filter(None, (follower, server)):
            child.kill()
            child.wait()


def team(folder):
    """An open server: a name asked once, workspaces that come by themselves, and conflicts that are decided."""
    url = f"http://127.0.0.1:{port()}"
    (folder / "web").mkdir()
    (folder / "web/index.html").write_text("<!doctype html>")
    env = {"FASTPENCIL_URL": url, "FASTPENCIL_LISTEN": url.split("//")[1], "FASTPENCIL_DATA": str(folder / "data"), "FASTPENCIL_WEB": str(folder / "web"), "FASTPENCIL_OPEN": "1"}
    server = subprocess.Popen([BIN / "fastpencil-server"], env=env, stdout=subprocess.DEVNULL)
    try:
        until("the server is up", lambda: subprocess.run(["/usr/bin/curl", "-sf", f"{url}/health"], capture_output=True).returncode == 0)
        ana, leo = Person(folder, "ana"), Person(folder, "leo")
        for person in ana, leo:
            person.env["FASTPENCIL_SERVER"] = url
            person.env["FASTPENCIL_AS"] = "Claude"
        listed = lambda: {one["name"]: one for one in json.load(urllib.request.urlopen(f"{url}/api/designs"))["designs"]}

        # With no server nobody is asked a thing.
        alone = Person(folder, "alone")
        alone.env["FASTPENCIL_SERVER"] = ""
        assert "nothing to set up" in alone.run("setup")

        # The name is asked once.
        assert "Ask the person" in ana.run("setup", fails=True)
        assert "setup done. Name: Ana Mu\u00f1oz" in ana.run("setup", "Ana", "Mu\u00f1oz")
        begun = time.monotonic()
        assert ana.run("setup") == "setup already done. Name: Ana Mu\u00f1oz\n"
        assert time.monotonic() - begun < 0.5
        assert "it stays" in ana.run("setup", "Eva") and "Ana" in ana.run("setup")

        # A workspace goes up whole, and is there for who comes later.
        ana.run("ws", "new", "shop")
        shop = ana.home / "shop"
        ana.run("-w", "shop", "-f", "shop", "edit", 'new frame "Card" in "Page 1" w=200 h=200 fill=#FFFFFF; new text "Title" in Card text="One"; new rect "Dot" in Card w=20 h=20 fill=#FF0000; new rect "Bar" in Card y=90 w=20 h=20')
        for name in "cart", "home":
            shutil.copy(shop / "shop.fig", shop / f"{name}.fig")
        assert ana.run("-w", "shop", "push").count("version 1") == 3
        assert {one["author"] for one in listed().values()} == {"Ana Mu\u00f1oz"} and listed()["cart"]["folder"] == "shop"
        assert "3 brought here" in leo.run("setup", "Leo")
        his = leo.home / "FastPencil/shop"
        assert sorted(path.name for path in his.glob("*.fig")) == ["cart.fig", "home.fig", "shop.fig"]
        assert "Title" in leo.run("-w", "shop", "-f", "cart", "tree")

        # What was changed offline goes in one push, and comes to the other by itself.
        for name in "cart", "home":
            leo.run("-w", "shop", "-f", name, "edit", 'set Title text="Two"')
        said = leo.run("push")
        assert said.count("version 2") == 2, said
        assert listed()["cart"]["by"] == "Leo" and listed()["cart"]["author"].startswith("Ana")
        assert "nothing changed" in leo.run("push")
        ana.run("setup")
        until("it came with setup", lambda: "Two" in ana.run("-w", "shop", "-f", "home", "tree"))
        leo.run("new", his / "new.fig")
        assert "never online" in leo.run("push")

        # Both change the same: it stops, says what each did, and touches nothing.
        ana.run("-w", "shop", "-f", "shop", "edit", 'set Title text="From Ana"; set Dot fill=#00FF00 opacity=0.5; set Bar fill=#111111; rm Bar')
        ana.run("push")
        leo.run("-w", "shop", "-f", "shop", "edit", 'set Title text="From Leo"; set Dot fill=#0000FF radius=4; set Bar fill=#222222')
        leo.run("-w", "shop", "-f", "home", "edit", "set Card w=300")
        file = his / "shop.fig"
        before, version = file.read_bytes(), listed()["shop"]["version"]
        said = leo.run("push", fails=True)
        for part in "3 conflicts in", "Ana Mu\u00f1oz changed the same", '"From Leo"', '"From Ana"', "#0000ff", "#00ff00", "theirs  removed", "push --mine":
            assert part in said, f"{part} in\n{said}"
        assert file.read_bytes() == before and listed()["shop"]["version"] == version
        assert listed()["home"]["by"] == "Leo", "the design with no conflict went"
        print(said)
        ids = dict(re.findall(r'(\d+:\d+)  "Card/(\w+)"', said))
        by = {name: layer for layer, name in ids.items()}
        # One left open is still in the way.
        assert "a conflict in" in leo.run("-f", file, "push", "--mine", by["Title"], "--theirs", by["Dot"], fails=True)
        # Ana goes on: what Leo decided was not about this.
        ana.run("-w", "shop", "-f", "shop", "edit", 'set Title text="Ana again"'), ana.run("push")
        assert "Ana again" in leo.run("-f", file, "push", "--mine", "all", fails=True)
        leo.run("-f", file, "push", "--mine", f"{by['Title']},{by['Bar']}", "--theirs", by["Dot"])
        ana.run("sync")
        for person, path in (ana, shop / "shop.fig"), (leo, file):
            assert "From Leo" in person.run("-f", path, "show", "Title")
            dot = person.run("-f", path, "show", "Dot")
            assert "#00ff00" in dot and "0.5" in dot and "radius" in dot, dot
            assert "#222222" in person.run("-f", path, "show", "Bar")

        # Inside a copy each layer is named and has both values; one bad design is in no other's way.
        ana.run("-f", shop / "cart.fig", "edit", 'component Card; use Card in "Page 1" x=400 name="Copy"'), ana.run("push"), leo.run("sync")
        ana.run("-f", shop / "cart.fig", "edit", 'set Copy/Title text="A"; set Copy/Dot fill=#010101'), ana.run("push")
        leo.run("-f", his / "cart.fig", "edit", 'set Copy/Title text="L"; set Copy/Dot fill=#020202')
        assert "2 conflicts" in leo.run("-f", his / "cart.fig", "push", "--theirs", "all", fails=True), "decided unseen"
        said = leo.run("-f", his / "cart.fig", "push", fails=True)
        assert all(part in said for part in ('"A"', '"L"', "#010101", "#020202", "Copy/Title")), said
        title = re.search(r'(\S+)  "Copy/Title"', said).group(1)
        leo.run("-f", his / "cart.fig", "push", "--mine", title, "--theirs", "all")
        assert '"L"' in leo.run("-f", his / "cart.fig", "show", title) and "#010101" in leo.run("-f", his / "cart.fig", "show", "Copy/Dot")
        # Each picks another version of the same: only one is seen in the end.
        ana.run("-f", shop / "home.fig", "edit", "vary Title A; vary Title B; pick Title Now"), ana.run("push"), leo.run("sync")
        ana.run("-f", shop / "home.fig", "edit", "pick Title A"), ana.run("push")
        leo.run("-f", his / "home.fig", "edit", "pick Title B")
        said = leo.run("-f", his / "home.fig", "push", fails=True)
        assert 'which variant shows: "B" here, "A" there' in said, said
        leo.run("-f", his / "home.fig", "push", "--mine", "all"), ana.run("sync")
        shown = re.findall(r"\* +(\w+)", ana.run("-f", shop / "home.fig", "variants"))
        tree = ana.run("-f", shop / "home.fig", "tree")
        assert shown == ["B"] and tree.count("hidden") == 2, tree
        ana.run("ws", "new", "later"), ana.run("-w", "later", "push")
        broken = json.load(urllib.request.urlopen(f"{url}/api/designs/{listed()['later']['id']}"))["manifest"]["fig"]["hash"]
        ana.run("ws", "new", "last"), ana.run("-w", "last", "-f", "last", "edit", 'new rect "Whole" in "Page 1" w=5 h=5'), ana.run("-w", "last", "push")
        next((folder / "data/blobs").rglob(broken)).unlink()
        leo.run("sync", fails=True)
        assert "Whole" in leo.run("-w", "last", "tree")
        print("a team: all well")
    finally:
        server.kill()
        server.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="fastpencil-team-") as where:
        team(Path(where).resolve())
    with tempfile.TemporaryDirectory(prefix="fastpencil-online-") as where:
        main(Path(where).resolve())
