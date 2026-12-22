#!/usr/bin/env python3
"""Times the same job in FastPencil and stock OpenPencil, whole process, warm disk cache.

Usage: python3 -I scripts/bench.py <file.fig> [node id to edit]. Works on copies.
       python3 -I scripts/bench.py cards        draws 1,000 layers in both and saves them.
Runs alternate in blocks, and the first run of each command is thrown away.
"""
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FAST = str(ROOT / "target/release/fastpencil")
RUNS = {"fast": 40, "stock": 10}


# The same 200 cards of five layers for both, each in its own words.
CARDS_FAST = "\n".join(
    f"""new frame "Card {i}" in "Page 1" x={240 * (i % 20)} y={300 * (i // 20)} w=220 h=280 fill=#FFFFFF radius=8
new rect "Cover" in "Card {i}" x=10 y=10 w=200 h=150 fill=#3355FF
new text "Title" in "Card {i}" x=10 y=170 text="Card number {i}" fontSize=16 fill=#111111
new text "Say" in "Card {i}" x=10 y=196 text="A short line about it" fontSize=12 fill=#666666
new text "Price" in "Card {i}" x=10 y=240 text="$ {i}.00" fontSize=14 fill=#111111"""
    for i in range(200)
)
CARDS_STOCK = """
const paint = (r, g, b) => [{ type: 'SOLID', color: { r, g, b } }]
for (let i = 0; i < 200; i++) {
  const card = figma.createFrame()
  card.name = 'Card ' + i; card.x = 240 * (i % 20); card.y = 300 * Math.floor(i / 20)
  card.resize(220, 280); card.cornerRadius = 8; card.fills = paint(1, 1, 1)
  const cover = figma.createRectangle()
  cover.name = 'Cover'; cover.x = 10; cover.y = 10; cover.resize(200, 150); cover.fills = paint(0.2, 0.33, 1)
  card.appendChild(cover)
  for (const [name, y, text, size] of [['Title', 170, 'Card number ' + i, 16], ['Say', 196, 'A short line about it', 12], ['Price', 240, '$ ' + i + '.00', 14]]) {
    const line = figma.createText()
    line.name = name; line.fontSize = size; line.characters = text
    card.appendChild(line); line.x = 10; line.y = y
  }
}"""


def draw_cards(folder, runs=8):
    """1,000 layers drawn and saved in an empty design, a new one each time."""
    empty = f"{folder}/empty.fig"
    timed([FAST, "new", empty])
    took = {"fast": [], "stock": []}
    for _ in range(runs):
        for kind, tail, script in (("fast", ["edit", "-"], CARDS_FAST), ("stock", ["--stdin", "-w"], CARDS_STOCK)):
            design = f"{folder}/{kind}-cards.fig"
            shutil.copy(empty, design)
            command = [FAST, "-f", design, *tail] if kind == "fast" else ["openpencil", "eval", design, *tail]
            took[kind].append(timed(command, script.encode()))
    print(f"1,000 layers, n={runs}: " + "   ".join(f"{kind} {statistics.median(t):.1f} [{min(t):.1f}-{max(t):.1f}]" for kind, t in took.items()))


def timed(command, script=None):
    start = time.perf_counter()
    done = subprocess.run(command, input=script, capture_output=True)
    took = (time.perf_counter() - start) * 1e3
    if done.returncode:
        sys.exit(f"{' '.join(command)}: {done.stderr.decode()[-300:]}")
    return took


def memory(command):
    text = subprocess.run(["/usr/bin/time", "-l", *command], capture_output=True, text=True).stderr
    return int(re.search(r"(\d+)\s+maximum resident", text)[1]) / 1e6


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    with tempfile.TemporaryDirectory() as folder:
        if sys.argv[1] == "cards":
            return draw_cards(folder)
        a, b = f"{folder}/fast.fig", f"{folder}/stock.fig"
        shutil.copy(sys.argv[1], a)
        shutil.copy(sys.argv[1], b)
        jobs = {
            "pages": ([FAST, "-f", a, "pages"], ["openpencil", "pages", b]),
            "components": ([FAST, "-f", a, "components"], ["openpencil", "find", b, "--type", "COMPONENT"]),
            "tree": ([FAST, "-f", a, "tree"], ["openpencil", "tree", b]),
            "tokens": ([FAST, "-f", a, "tokens"], ["openpencil", "variables", b]),
        }
        if len(sys.argv) > 2:
            node = sys.argv[2]
            fill = json.dumps({"id": node, "color": "#112233"})
            jobs["edit + save"] = ([FAST, "-f", a, "edit", f"set {node} fill=#112233"], ["openpencil", "tool", "call", "set_fill", b, "--args", fill, "-w"])
        print(f"load {os.getloadavg()[0]:.1f}   ms: median [min-max], n={RUNS['fast']} and {RUNS['stock']}")
        for name, (fast, stock) in jobs.items():
            row = []
            for kind, command in (("fast", fast), ("stock", stock)):
                timed(command)
                times = [timed(command) for _ in range(RUNS[kind])]
                row.append((statistics.median(times), min(times), max(times), memory(command)))
            (f, f0, f1, fm), (s, s0, s1, sm) = row
            print(f"{name:12} {f:6.1f} [{f0:.1f}-{f1:.1f}] {fm:5.1f} MB   stock {s:6.0f} [{s0:.0f}-{s1:.0f}] {sm:4.0f} MB   x{s / f:.0f} time, x{sm / fm:.0f} memory")


if __name__ == "__main__":
    main()
