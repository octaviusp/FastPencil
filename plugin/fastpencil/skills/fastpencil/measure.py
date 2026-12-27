#!/usr/bin/env python3
"""Measure a board: edges, gaps, insets, corners and values that nearly agree but do not.

It reads with `fastpencil show` and changes nothing. A line is a question, not a verdict:
an optical correction is also a small difference, and that one is meant.
Usage: python3 -I measure.py <file.fig> "<board or area>" [--near 4]
"""
import argparse
import json
import re
import subprocess
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from itertools import combinations

SMALL = 32  # an instance this small is an icon: what is inside it is its own business


def show(file, node):
    run = subprocess.run(["fastpencil", "-f", file, "show", node, "--json"], capture_output=True, text=True)
    if run.returncode:
        raise SystemExit(run.stderr.strip() or f"cannot read {node!r}")
    return json.loads(run.stdout)


def numbers(text):
    return [float(n) for n in re.findall(r"-?\d+(?:\.\d+)?", text or "")]


def walk(file, board):
    """Every visible layer with its place on the board, a level at a time."""
    level, layers = [(board, None)], []
    with ThreadPoolExecutor(8) as pool:
        while level:
            found = pool.map(lambda item: show(file, item[0]), level)
            following = []
            for (_, parent), raw in zip(level, list(found)):
                props = raw["properties"]
                if props.get("opacity") == "0":
                    continue
                w, h = numbers(props.get("size"))[:2]
                x, y = numbers(props.get("at"))[:2] if parent and props.get("at") else (0, 0)
                node = {"id": raw["id"], "name": raw["name"], "type": raw["type"], "p": props, "w": w, "h": h,
                        "up": parent, "kids": [], "x": x + (parent["x"] if parent else 0),
                        "y": y + (parent["y"] if parent else 0)}
                corner = numbers(props.get("radius"))
                node["r"] = corner[0] if len(corner) == 1 else None
                pad = re.search(r"padding ([\d. ]+)", props.get("layout", ""))
                sides = numbers(pad.group(1)) if pad else []
                node["pad"] = {1: sides * 4, 2: sides * 2, 4: sides}.get(len(sides))
                layers.append(node)
                if parent:
                    parent["kids"].append(node)
                if raw["type"] != "instance" or max(w, h) > SMALL:
                    following += [(kid["id"], node) for kid in raw["children"] if not kid["hidden"]]
            level = following
    return layers


def tag(node):
    return f'"{node["name"]}" {node["id"]}'


def n(value):
    return f"{value:g}" if value == int(value) else f"{value:.1f}"


def near(a, b, limit):
    return 0.5 < abs(a - b) <= limit


def edges(layers, limit):
    """Left edges a few pixels apart, the most used first."""
    columns = defaultdict(list)
    for node in layers[1:]:
        columns[round(node["x"], 1)].append(node)
    by_use = sorted(combinations(sorted(columns), 2), key=lambda ab: -len(columns[ab[0]]) - len(columns[ab[1]]))
    for a, b in by_use:
        if near(a, b, limit):
            pairs = [(p, q) for p in columns[a] for q in columns[b] if p["up"] is not q and q["up"] is not p]
            if pairs:
                p, q = pairs[0]
                yield f"left {n(a)} and {n(b)}: {tag(p)}, {tag(q)}" + (f" and {len(columns[a]) + len(columns[b]) - 2} more" if len(pairs) > 1 else "")


def rows(layers, limit):
    """Neighbors in a row that share neither top, center nor bottom, by little."""
    for parent in layers:
        for a, b in combinations(parent["kids"], 2):
            beside = a["x"] + a["w"] <= b["x"] or b["x"] + b["w"] <= a["x"]
            off = [b["y"] - a["y"], b["y"] + b["h"] / 2 - a["y"] - a["h"] / 2, b["y"] + b["h"] - a["y"] - a["h"]]
            if beside and min(map(abs, off)) > 1 and abs(off[1]) <= limit:
                yield f"centers {n(abs(off[1]))} apart: {tag(a)}, {tag(b)}"


def gaps(layers, limit):
    """The vertical rhythm of each group, read from top to bottom."""
    for parent in layers:
        kids = sorted(parent["kids"], key=lambda k: k["y"])
        steps = []
        for a, b in zip(kids, kids[1:]):
            if min(a["x"] + a["w"], b["x"] + b["w"]) > max(a["x"], b["x"]) and b["y"] >= a["y"] + a["h"]:
                steps.append(round(b["y"] - a["y"] - a["h"], 1))
        close = sorted({(a, b) for a, b in combinations(sorted(set(steps)), 2) if near(a, b, limit)})
        if close:
            yield (f"{tag(parent)}: {' '.join(map(n, steps))}   nearly equal: "
                   + ", ".join(f"{n(a)}/{n(b)}" for a, b in close))


def insets(layers):
    for node in layers:
        if node["pad"]:
            top, right, bottom, left = node["pad"]
            if left != right or top != bottom:
                yield f"{tag(node)}: top {n(top)} right {n(right)} bottom {n(bottom)} left {n(left)}"


def corners(layers):
    """Nested corners share a center when inner = outer - the space between them."""
    for node in layers:
        up = node["up"]
        if not up or not up["r"] or not node["r"] or node["r"] >= min(node["w"], node["h"]) / 2:
            continue
        dx, dy = node["x"] - up["x"], node["y"] - up["y"]
        if 0 <= dx < up["r"] and 0 <= dy < up["r"] and abs(dx - dy) <= 2:
            want = max(up["r"] - (dx + dy) / 2, 0)
            if abs(want - node["r"]) > 1:
                yield f"{tag(node)} radius {n(node['r'])} in {tag(up)} {n(up['r'])}, {n(dx)} away: concentric is {n(want)}"


def peers(layers):
    """Siblings of about the same size are read as the same thing: what differs in them?"""
    for parent in layers:
        for a, b in combinations(parent["kids"], 2):
            if a["type"] == "text" or b["type"] == "text" or min(a["w"], a["h"]) <= SMALL:
                continue
            if abs(a["w"] - b["w"]) > 0.05 * a["w"] or abs(a["h"] - b["h"]) > 0.05 * a["h"]:
                continue
            differ = [f"{key} {a['p'].get(key)} / {b['p'].get(key)}" for key in ("size", "radius", "layout")
                      if a["p"].get(key) != b["p"].get(key)]
            names = {k["name"]: k for k in b["kids"]}
            differ += [f'"{k["name"]}" {k["p"].get("font")} / {names[k["name"]]["p"].get("font")}' for k in a["kids"]
                       if k["name"] in names and k["p"].get("font") != names[k["name"]]["p"].get("font")]
            level = abs(a["y"] - b["y"]) <= max(a["h"], b["h"]) / 2  # side by side: their rows should agree
            differ += [f'"{k["name"]}" is {n(abs(off))} lower in the {"second" if off > 0 else "first"}' for k in a["kids"]
                       if level and k["name"] in names
                       and abs(off := names[k["name"]]["y"] - b["y"] - k["y"] + a["y"]) > 0.5]
            if differ:
                yield f"{tag(a)}, {tag(b)}: " + "; ".join(differ)


def values(layers):
    fonts = Counter(node["p"]["font"] for node in layers if node["p"].get("font"))
    sizes = sorted({numbers(font)[-1] for font in fonts})
    radii = Counter(n(node["r"]) for node in layers if node["r"])
    colors = Counter(node["p"]["fill"] for node in layers if node["p"].get("fill", "").startswith("#"))
    raw = [color for color in colors if "(" not in color]
    yield f"type: {len(sizes)} sizes ({' '.join(map(n, sizes))}), {len(fonts)} styles"
    close = [f"{n(a)}/{n(b)}" for a, b in zip(sizes, sizes[1:]) if b - a <= 1]
    if close:
        yield "type sizes too close to tell apart: " + ", ".join(close)
    yield "radii: " + (", ".join(f"{r} ×{count}" for r, count in radii.most_common()) or "none")
    yield f"fills: {len(colors)}, of which {len(raw)} have no token"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("file")
    parser.add_argument("board")
    parser.add_argument("--near", type=float, default=4, help="how many pixels still look like a mistake (4)")
    args = parser.parse_args()
    layers = walk(args.file, args.board)
    print(f"{layers[0]['name']}: {len(layers)} layers")
    for title, found in (("COLUMNS that nearly line up", edges(layers, args.near)),
                         ("ROWS that nearly line up", rows(layers, args.near)),
                         ("RHYTHM, gaps from top to bottom", gaps(layers, args.near)),
                         ("INSETS not equal on facing sides", insets(layers)),
                         ("CORNERS not concentric", corners(layers)),
                         ("TWINS that differ", peers(layers)),
                         ("VALUES in use", values(layers))):
        lines = list(dict.fromkeys(found))
        if lines:
            print(f"\n{title}")
            print("\n".join(f"  {line}" for line in lines[:12]))
            if len(lines) > 12:
                print(f"  … and {len(lines) - 12} more")


if __name__ == "__main__":
    main()
