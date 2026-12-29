"""The designs the tests of the page run on, made with the CLI, and packed:

  python3 -I designs.py <folder> <fastpencil> <the program of examples/pack.rs> [more.fig ...]

`fx` has every blend, glass, blur, gradient, fit and program there is; `moves` what a pointer and
time change; `live` eight versions; `empty` nothing and `big` ten thousand layers. The .fig files go
in <folder>/figs and what `serve.py` gives in <folder>. HOME should be a folder of its own.
"""

import math
import pathlib
import struct
import subprocess
import sys
import zlib

FOLDER, CLI, PACK = [pathlib.Path(value).resolve() for value in sys.argv[1:4]]
FIGS = FOLDER / "figs"
BLENDS = "multiply screen overlay darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity plus-lighter"
SHADERS = "aurora beams border-beam caustics chromatic dither dots fire frost glass glitch grain grid halftone holographic lens liquid matrix mesh metaballs orb pixelate plasma ripple shine smoke stars waves wobble"


def png(path, wide, high):
    """Rings, cells and a round alpha: fine enough that any wrong sample shows."""
    rows = bytearray()
    for y in range(high):
        rows.append(0)
        for x in range(wide):
            far = math.hypot(x - wide / 2, y - high / 2)
            rows += bytes([int(127 + 127 * math.sin(far / 6)), 255 * ((x // 7 + y // 7) % 2), (x * y // 40) % 256, max(0, min(255, int(wide * 0.6 - far)))])
    chunk = lambda name, data: struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))
    header = chunk(b"IHDR", struct.pack(">IIBBBBB", wide, high, 8, 6, 0, 0, 0))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + header + chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b""))


class Script:
    def __init__(self):
        self.ops, self.made = [], 0

    def new(self, op):
        self.ops.append("new " + op)
        self.made += 1
        return f"@{self.made}"


def run(*args):
    subprocess.run([CLI, *map(str, args)], check=True, stdout=subprocess.DEVNULL)


def design(name, *scripts):
    """A design as each script leaves it: one version for each."""
    file = FIGS / f"{name}.fig"
    file.unlink(missing_ok=True)
    run("new", file)
    for script in scripts or [""]:
        if script:
            run("-f", file, "edit", script)
        subprocess.run([PACK, FOLDER, file], check=True)


def effects(picture, large):
    s = Script()
    new = s.new
    new('page "Blends"')
    board = new('frame "Blends" in "Blends" x=0 y=0 w=1000 h=1000 fill="linear 135 #1144CC #FFCC33 #22AA66"')
    for at, blend in enumerate(BLENDS.split()):
        cell = new(f'frame "{blend}" in {board} x={20 + at % 4 * 245} y={20 + at // 4 * 245} w=225 h=225 fill=#00000000 radius=24 clip=true')
        new(f'rect "solid" in {cell} x=10 y=10 w=90 h=90 fill=#E0522DCC blend={blend} radius=12')
        new(f'ellipse "round" in {cell} x=70 y=50 w=120 h=120 fill="linear 90 #FF3366 #33CCFF88" blend={blend}')
        new(f'text "words" in {cell} x=16 y=170 text="Blend {blend}" fontSize=22 fill=#FFFFFF blend={blend}')
        group = new(f'frame "group" in {cell} x=130 y=10 w=80 h=60 fill=#88DD2299 blend={blend} opacity=0.8 radius=8 shadow="0 4 10 #00000066"')
        new(f'rect "within" in {group} x=10 y=10 w=30 h=60 fill=#5522AA blend={blend}')

    new('page "Glass"')
    board = new('frame "Glass" in "Glass" x=0 y=0 w=1000 h=800 fill="conic from 45 #222244 #EE8855 #33AACC #222244"')
    for at in range(14):
        new(f'rect "bar {at}" in {board} x={at * 72} y={at * 30} w=36 h=360 fill=#{at * 37 % 256:02X}{at * 91 % 256:02X}{255 - at * 17:02X}')
    new(f'text "words" in {board} x=40 y=420 text="Behind the glass 🎨🔥👩‍🚀 ñandú" fontSize=48 fontWeight=700 fill=#FFFFFF')
    for at, blur in enumerate([2, 8, 20, 60]):
        glass = new(f'frame "glass {blur}" in {board} x={30 + at * 240} y=60 w=210 h=300 fill=#FFFFFF22 backdrop={blur} radius=30 stroke=#FFFFFF66 strokeWidth=1.5 shadow="0 10 30 #00000055, inset 0 2 4 #FFFFFF88, inset 0 -6 12 4 #00000066"')
        new(f'rect "soft" in {glass} x=30 y=30 w=80 h=80 fill=#FF4466 blur={blur / 2} radius=10')
        new(f'frame "deep" in {glass} x=30 y=170 w=150 h=100 fill=#0000FF22 backdrop=6 radius=16')
    soft = new(f'frame "soft" in {board} x=40 y=520 w=300 h=220 fill=#101820 blur=12 radius=20 opacity=0.7')
    new(f'text "words" in {soft} x=20 y=20 text="Blurred whole 🎨" fontSize=32 fill=#C6F432')
    new(f'frame "both" in {board} x=380 y=520 w=300 h=220 fill=#FFFFFF33 backdrop=14 blur=3 radius=60 stroke="linear 90 #FF0000 #0000FF" strokeWidth=6')
    clip = new(f'frame "clip" in {board} x=720 y=520 w=240 h=220 fill=#FFFFFF radius=60 clip=true')
    new(f'ellipse "ball" in {clip} x=120 y=80 w=200 h=200 fill="radial 80% at 30% 20% #FFFFFF #3355FF #00000000" shadow="0 0 40 10 #FF0000"')
    new(f'rect "both ways" in {clip} x=-20 y=20 w=120 h=60 fill="linear in oklch 20 #FF0000 #00FF88 + conic #111111 #33333300 #111111" radius=20 shadow="inset 4 4 12 #000000"')

    new('page "Shaders"')
    board = new('frame "Shaders" in "Shaders" x=0 y=0 w=1260 h=1060 fill="linear 160 #123048 #D06030 #E8E4D0"')
    new(f'text "words" in {board} x=20 y=20 w=1220 text="{"All the shaders over a text that bends. " * 60}" fontSize=20 fill=#FFFFFF')
    for at, shader in enumerate(SHADERS.split()):
        cell = new(f'frame "{shader}" in {board} x={20 + at % 6 * 205} y={20 + at // 6 * 205} w=195 h=195 radius=28 fill=#FFFFFF22 shader="{shader} #0B1026 #3355FF #FF5588 #FFE0A0"')
        new(f'text "name" in {cell} x=16 y=80 text="{shader} 🎨" fontSize=22 fontWeight=700 fill=#FFFFFF')
    new(f'frame "blends" in {board} x=1045 y=840 w=195 h=195 radius=98 fill=#FFFFFF blend=overlay shader="plasma #FF0000 #00FF00 #0000FF"')

    new('page "Images"')
    board = new('frame "Images" in "Images" x=0 y=0 w=1000 h=760 fill=#F4F1EA')
    for at, fit in enumerate("cover contain stretch tile".split()):
        new(f'rect "{fit}" in {board} x={20 + at * 245} y=20 w=225 h=300 radius=20 src="{picture}" fit={fit}')
        new(f'ellipse "{fit} round" in {board} x={20 + at * 245} y=340 w=225 h=140 src="{picture}" fit={fit} opacity=0.7')
    new(f'rect "small" in {board} x=360 y=500 w=60 h=40 src="{picture}"')
    new(f'rect "large" in {board} x=440 y=500 w=540 h=240 src="{large}" blend=multiply shadow="0 10 30 #00000099"')

    new('page "Turned"')
    board = new('frame "Turned" in "Turned" x=0 y=0 w=900 h=600 fill=#101418')
    # A loop whose steps are the same holds still: after 3.5 s both renderers show the same moment.
    card = new(f'frame "turned" in {board} x=80 y=80 w=260 h=200 radius=30 fill=#223344 clip=true loop="rotate=20 > rotate=20 4s linear"')
    new(f'ellipse "ball" in {card} x=140 y=60 w=200 h=200 fill=#C6F432 blur=6')
    new(f'rect "picture" in {card} x=-40 y=100 w=160 h=140 src="{picture}"')
    new(f'text "words" in {card} x=20 y=20 text="Turned 🎨 clip" fontSize=28 fill=#FFFFFF')
    away = "rotateY=35 rotateX=20 opacity=0.6"
    card = new(f'frame "away" in {board} x=460 y=80 w=260 h=200 radius=30 fill="linear 90 #334455 #FF8844" clip=true loop="{away} > {away} 4s linear" shadow="0 20 40 #C6F43266"')
    new(f'rect "glass" in {card} x=40 y=40 w=300 h=80 fill=#FFFFFF44 backdrop=8 loop="x=10 blur=2 > x=10 blur=2 2s"')
    return "\n".join(s.ops)


MOVES = """
new frame "Moves" in "Page 1" x=0 y=0 w=900 h=600 fill=#101418
new frame "card" in @1 x=80 y=80 w=260 h=200 radius=30 fill=#223344 clip=true hover="scale=1.1 fill=#FF0000 radius=60 rotate=8 200ms" enter="opacity=0 y=40 blur=12 rotate=-10 600ms out"
new ellipse "e" in @2 x=140 y=60 w=200 h=200 fill=#C6F432 hover="fill=#0000FF x=-40 blur=8 group"
new text "t" in @2 x=20 y=20 text="Turned 🎨 clip" fontSize=28 fill=#FFFFFF
new rect "tilt" in @1 x=80 y=360 w=300 h=180 radius=20 fill=#FFFFFF hover="tilt=12 y=-6 200ms spring" press="scale=0.96 80ms" shader="orb #0B1026 #3355FF #FF5588"
new rect "ripple" in @1 x=460 y=360 w=300 h=180 radius=20 fill="linear 90 #FF8844 #224488" shader="ripple"
new rect "lit" in @1 x=460 y=80 w=300 h=180 radius=20 fill=#444444 stroke=#888888 strokeWidth=2 hover="shadow=0_12_32_#C6F432 stroke=#FFFFFF opacity=0.8 200ms"
"""

LIVE = [
    'new frame "A" in "Page 1" x=0 y=0 w=400 h=300 fill=#334455; new rect "B" in @1 x=40 y=40 w=100 h=100 fill=#C6F432; new page "Second"; new frame "Other" in "Second" x=0 y=0 w=300 h=300 fill=#884422',
    'set B fill=#FF7A3D x=120; new text "T" in A x=40 y=200 text="Version two" fill=#FFFFFF fontSize=24',
    'new rect "O2" in Other x=30 y=30 w=50 h=50 fill=#FFFFFF',
    *[f"set B x={x}" for x in (200, 10, 30, 50, 90)],
]

FIGS.mkdir(parents=True, exist_ok=True)
png(FOLDER / "picture.png", 700, 460)
png(FOLDER / "large.png", 1800, 800)
design("fx", effects(FOLDER / "picture.png", FOLDER / "large.png"))
design("moves", MOVES.strip())
design("live", *LIVE)
design("empty")
cells = "\n".join(f'new rect "Cell {at}" in @1 x={at % 100 * 24} y={at // 100 * 24} w=20 h=20 radius=4 fill=#{at * 7919 % 0xFFFFFF:06X}' for at in range(9999))
design("big", f'new frame "Big" in "Page 1" x=0 y=0 w=2400 h=2400 fill=#FFFFFF\n{cells}')
for file in sys.argv[4:]:
    copied = FIGS / pathlib.Path(file).name
    copied.write_bytes(pathlib.Path(file).read_bytes())
    subprocess.run([PACK, FOLDER, copied], check=True)
