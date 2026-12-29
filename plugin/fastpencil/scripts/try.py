#!/usr/bin/env python3
"""Runs the skills' own example scripts with the real CLI, each on a new file.

check.py proves the commands parse; this proves they work. A block is run when it builds what it
uses, which is when it starts from `edit -`. The skills in WALKS are walks through: their bash
blocks run in order in one folder, as written, with a list of workspaces of their own. Usage: python3 -I scripts/try.py <fastpencil> [folder for the images]
"""
import os
import re
import shutil
import subprocess
import sys
import struct
import tempfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WALKS = [ROOT / "skills" / name for name in ("fastpencil/SKILL.md", "fastpencil/effects.md", "fastpencil/tailwind.md", "component-reuse/SKILL.md")]
BLOCK = re.compile(r"```(?:bash|sh)\n(.*?)```", re.S)


def apart(folder: str) -> dict:
    """What is made here is told to nobody: a viewer that is open would show it in a tab."""
    return {**os.environ, "XDG_CONFIG_HOME": f"{folder}/.config"}


def measure(cli: str, folder: str) -> None:
    """The file the examples call "beside this page", which finds the CLI that is tried by its name."""
    shutil.copy(ROOT / "skills/fastpencil/measure.py", folder)
    (Path(folder) / "bin").mkdir()
    (Path(folder) / "bin/fastpencil").symlink_to(cli)


# Highlighting is the person's, in the viewer: the walk finds three cards already highlighted.
CARDS = "\n".join(
    f'new frame "Card {n}" in "Page 1" x={n * 300} w=200 h=100 layout=column fill=#FFFFFF\nnew text "Title" in "Card {n}" text="Card" fill=#18181B' for n in range(3)) + '\ntoken "color/accent" #4F46E5'


def highlight(cli: str, folder: str) -> None:
    design, listed = Path(folder).resolve() / "cards.fig", Path(folder) / ".config/fastpencil/highlighted"
    for args in (["new", str(design)], ["-f", str(design), "edit", CARDS]):
        subprocess.run([cli, *args], check=True, capture_output=True, env=apart(folder))
    listed.parent.mkdir(parents=True, exist_ok=True)
    listed.write_text("".join(f"{layer}\t{design}\n" for layer in ("1:1", "1:3", "1:5")), encoding="utf-8")


def picture(folder: str) -> str:
    """A small PNG, in place of the pictures the examples name."""
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = b"".join(b"\0" + b"\x4f\x46\xe5" * 60 for _ in range(40))
    to = Path(folder) / ".picture"
    to.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 60, 40, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
    return str(to)


def run(cli: str, script: str, folder: str) -> subprocess.CompletedProcess:
    script = re.sub(r'src="[^"]*"', f'src="{picture(folder)}"', script.replace("/tmp/", f"{folder}/"))
    # `open` would put a window in front of whoever is at this Mac: only its file is looked at.
    # What is online needs a server, and scripts/try-online.py has one.
    script = f'set -e\nPATH="{folder}/bin:$PATH"\nfastpencil() {{ for word in "$@"; do case "$word" in setup|sync|push|pull|live|share|online) return 0;; esac; done; if [ "$1" = open ]; then test -f "$2"; else "{cli}" "$@"; fi; }}\n{script}'
    return subprocess.run(["bash", "-c", script], cwd=folder, env=apart(folder), capture_output=True, text=True, timeout=60)


def main() -> int:
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    cli = str(Path(sys.argv[1]).resolve())
    ran = failed = 0
    keep = Path(sys.argv[2]) if len(sys.argv) == 3 else None

    def told(skill: Path, script: str, folder: str) -> None:
        nonlocal ran, failed
        done = run(cli, script, folder)
        ran += 1
        if done.returncode:
            failed += 1
            print(f"FAIL {skill.relative_to(ROOT)}: {done.stderr.strip()}")
        images = sorted(Path(folder).rglob("*.png"))
        print(f"{skill.parent.name + "/" + skill.stem:32} {'FAILED' if done.returncode else 'ok':7} {len(images)} images")
        for image in images if keep else []:
            (keep / f"{skill.parent.name}-{skill.stem}-{image.name}").write_bytes(image.read_bytes())

    for skill in sorted(ROOT.glob("skills/**/*.md")):
        blocks = BLOCK.findall(skill.read_text(encoding="utf-8"))
        if skill in WALKS:
            with tempfile.TemporaryDirectory() as folder:
                highlight(cli, folder)
                measure(cli, folder)
                told(skill, "\n".join(blocks), folder)
            continue
        for block in blocks:
            named = re.search(r"-f (\S+\.fig) edit - <<", block)
            if not named:
                continue
            with tempfile.TemporaryDirectory() as folder:
                subprocess.run([cli, "new", f"{folder}/{Path(named[1]).name}"], check=True, capture_output=True, env=apart(folder))
                told(skill, re.sub(r"\bfastpencil new .*", "", block), folder)
    print(f"{ran} scripts, {failed} failed")
    return 1 if failed or not ran else 0


if __name__ == "__main__":
    sys.exit(main())
