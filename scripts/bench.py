#!/usr/bin/env python3
"""Times the same job in FastPencil and stock OpenPencil, whole process, warm disk cache.

Usage: python3 -I scripts/bench.py <file.fig> [node id to edit]. Works on copies.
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


def timed(command):
    start = time.perf_counter()
    done = subprocess.run(command, capture_output=True)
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
