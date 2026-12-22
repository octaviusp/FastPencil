# Light, motion and code

How far the tool goes, and how to push it there. **What to make with it is yours.** The examples are gray and bare on purpose: take the technique, never the look. `fastpencil help` has every word of the syntax.

## Start from the thing, not from the effect

Before you look at the means, say in a sentence what this product is like, as a place, a material or a machine, and what a person should feel or understand at this moment. Then ask what would have to happen on the screen for that to be true.

- The first idea is the one everybody has. Find three that differ in **what happens**, not in color, and build them side by side: it costs milliseconds.
- Put another product's name on it. If it still fits, it is decoration: go on looking.
- Look away from screens: printing, optics, weather, cloth, instruments, maps, stage light, toys, handwriting, whatever the product touches.
- Loud, still, ugly on purpose, almost nothing: all are valid when they are meant. Restraint is a choice too, not the default.

## Light and matter

Every value stacks, and layers stack on layers. That is where the unexpected comes from.

| With | You can also |
| --- | --- |
| Gradients: `linear` `radial` `conic` `diamond`, any number of stops | Give two stops the same place for a hard edge: stripes, dials, charts, rays, a horizon. Put them on text and strokes. Lay many with `+`, each with its own blend |
| `shadow`, several, outside and `inset` | With no blur it is another copy of the shape: thickness, print out of register, outlines. In color it is light |
| `blur` and `backdrop` | Distance, attention, breath on a window |
| `blend`, 17 of them | Ink that mixes, light that adds up, type that inverts whatever it crosses (`difference`) |

```bash
fastpencil new fx.fig
fastpencil -f fx.fig edit -o /tmp/light.png - <<'END'
new frame "Light" in "Page 1" w=960 h=300 fill=#E6E6E6
new ellipse "Dial" in "Light" x=80 y=40 w=220 h=220 fill="conic from 0 #222222 62% #CCCCCC 62%"
new rect "Block" in "Light" x=440 y=60 w=140 h=140 fill=#FFFFFF shadow="6 6 0 #999999, 12 12 0 #666666, 18 18 0 #333333"
new text "Word" in "Light" x=540 y=70 text="INK" fontSize=140 fontWeight=800 fill=#FFFFFF blend=difference
END
```

## Motion

`hover`, `press`, `enter` and `loop` go on any layer, and each says how it is then and the way there. The language is small; what it can say is not:

- **One gesture can conduct many layers.** `group` makes a layer answer when what is around it is hovered, with its own delay and curve. What is touched need not be what moves.
- **Motions add up.** A layer carries what is inside it: a turn inside a turn is an orbit. Two loops of different lengths take long to repeat, and feel alive.
- **`>` writes a score**: steps, each with its place. `times=` ends it. `stagger` and `delay` decide who speaks first.
- **What changes can be what it is**, not only where: `fill`, `stroke`, `radius`, `shadow`, `blur`, `rotateX`, `scaleX` from 0, `tilt` toward the hand.
- **The curve is the character.** A spring has weight, `linear` is a machine, `steps(6)` is a hand-cranked film. Ask what the thing weighs. What answers a hand feels right when it is quick; what sets a mood may take all the time it wants.

```bash
fastpencil -f fx.fig edit -o /tmp/moves.png --hover "Box" --film 6 - <<'END'
new frame "Moves" in "Page 1" y=340 w=960 h=300 fill=#E6E6E6
new frame "Box" in "Moves" x=360 y=100 w=240 h=160 clip=false fill=#BBBBBB
new rect "Note" in "Box" x=20 y=20 w=200 h=120 fill=#FFFFFF hover="y=-90 rotate=-4 500ms spring(0.5) delay=120ms group"
new rect "Lid" in "Box" x=0 y=0 w=240 h=160 fill=#444444 hover="rotateX=70 y=60 350ms in-out group"
new text "Hint" in "Box" x=88 y=66 text="Open" fontSize=24 fontWeight=600 fill=#FFFFFF hover="opacity=0 blur=6 120ms group"
new frame "Orbit" in "Moves" x=720 y=70 w=160 h=160 clip=false loop="rotate=360 9s linear"
new rect "Moon" in "Orbit" x=140 y=70 w=20 h=20 fill=#222222 loop="rotate=-360 7s linear"
END
```

## Shaders: write your own

A shader is a function that gives each point a color, sixty times a second or more. **If you can say it in GLSL, it is a material**: a fill for any shape or text, in place of a picture, a chart, an icon or a whole scene. This is the least explored part of the tool, and where a design stops looking like others.

`fastpencil shaders` prints the contract. Some come ready: read them as source, to learn how something is done, and then make another thing. With one of them as it comes, the design looks like every other that has it.

Three places to stand:

| | The program | For |
| --- | --- | --- |
| **Paint** | returns its own color | fields, patterns, solids, light, data |
| **Work on the layer** | reads `content(uv)`, the layer and all in it | type that melts, tears, prints badly, echoes |
| **Look through it** | reads `behind(uv, blur)`, what lies under | glass, water, heat, a loupe |

A way to think one up, in four questions:

1. **What space is it in?** Bend `uv` before you use it: polar, folded, repeated with `fract`, turned with `rot`, pushed by the pointer or by `noise` of `noise`.
2. **What is measured there?** A distance (`sdBox`, `length`, `shape(uv)` to the layer's own edge), a wave, a sum of waves, a count.
3. **How is it read?** `smoothstep` cuts a shape, `fract` draws contours, `floor` makes cells, the slope gives light, `fwidth` keeps a line one pixel wide.
4. **What do time and the hand do to it?** `hover` and `press` go from 0 to 1: mix two whole behaviors with them. `mouse` can be a force, a lamp, a wind.

A `uniform float` is a knob: later you set `name=2` without touching the program. Loops are allowed, so you can march rays through a solid, or sum many samples of the layer.

```bash
fastpencil -f fx.fig edit -o /tmp/shaders.png - <<'END'
new rect "Land" in "Page 1" x=1000 w=460 h=300 radius=40 shader="uniform float lines = 3.0; vec4 paint(vec2 uv) { float h = lines * (shape(uv) / 60.0 + 2.0 * fbm(uv * size / 90.0 + time * 0.05)); float d = abs(fract(h) - 0.5) / fwidth(h); return vec4(ramp(smoothstep(1.5, 0.5, d)), 1.0); } #EEEEEE #222222"
new frame "Wind" in "Page 1" x=1500 w=460 h=300 layout=row justify=center align=center shader="vec4 paint(vec2 uv) { vec4 sum = vec4(0.0); float pull = 0.03 + 0.25 * hover; for (int i = 0; i < 24; i++) { float t = float(i) / 23.0; sum += content(uv - vec2(t * t * pull * noise(vec2(uv.y * 30.0, time)), 0.0)); } return sum / 24.0; }"
new text "Said" in "Wind" text="gone" fontSize=140 fontWeight=800 fill=#CCCCCC
new rect "Solid" in "Page 1" x=1000 y=340 w=460 h=300 shader="float solid(vec3 p) { p.xz = rot(time * 0.4 + 3.0 * mouse.x) * p.xz; p.xy = rot(0.6) * p.xy; vec2 q = vec2(length(p.xz) - 0.8, p.y); return length(q) - 0.3 + 0.03 * sin(atan(p.z, p.x) * 24.0); } vec4 paint(vec2 uv) { vec3 eye = vec3((uv - 0.5) * size / size.y * 3.0, -3.0); float far = 0.0; for (int i = 0; i < 60; i++) far += 0.7 * solid(eye + vec3(0.0, 0.0, far)); vec3 p = eye + vec3(0.0, 0.0, far); vec2 e = vec2(0.002, 0.0); vec3 n = normalize(vec3(solid(p + e.xyy), solid(p + e.yxy), solid(p + e.yyx)) - solid(p)); return vec4(far > 5.0 ? colors[0].rgb : ramp(0.5 + 0.5 * dot(n, normalize(vec3(-0.5, -0.8, -0.6)))), 1.0); } #EEEEEE #222222 #FFFFFF"
new frame "Pane" in "Page 1" x=1500 y=340 w=460 h=300 fill=#EEEEEE
new text "Far" in "Pane" x=40 y=80 text="through" fontSize=100 fontWeight=700 fill=#222222
new rect "Reeds" in "Pane" x=130 y=0 w=200 h=300 shader="vec4 paint(vec2 uv) { float reed = fract(uv.x * 9.0) - 0.5; return behind(uv + vec2(reed * 0.35, 0.0), 1.0) * (0.92 + 0.16 * reed); }"
END
```

- A long one goes in a file: `shader="my.glsl"`, then its colors and knobs. A program from Shadertoy works as it is; keep its author's license.
- Give it your colors. With none it paints with stand-in ones.
- It is compiled and tried before anything is saved. A mistake names its line and changes nothing: try freely.
- It has no memory of the last frame and no other pictures. What seems to grow or fall has to be a function of `time`.
- Shaders, acts, blends and gradients work on each other: a program on a layer that enters, inside a frame that tilts, under type that inverts it.

## Look, choose, push

```bash
fastpencil -f fx.fig shot "Wind" -o /tmp/wind.png --hover "Wind" --film 6      # the way there
fastpencil -f fx.fig shot "Land" -o /tmp/later.png --at 9s                     # a later moment
```

Lay your versions out on one page and look at them together. Take the one that surprises you and still says the sentence you began with, exaggerate it until it breaks, then come back a step. The person can hover it in the viewer, and press `P` to play a screen.

## What does hold

These are facts, not taste. The rest is open.

- **It is read at its worst moment.** Film it, and check the text in the frame where it is hardest to see.
- **Nothing needed lives only in a hover**: a finger has none. The screen at rest has to stand, since that is what people who ask for less motion get.
- Nothing flashes more than three times a second: it can cause seizures.
- `x y scale rotate opacity` are nearly free. A wide `blur` or `backdrop` that moves, and long loops in a large shader, are what cost. 29 shaders moving on one page ran at 120 frames a second on an M5 Pro.
- Put a hover on the **component** and every copy has it; `hover=none` takes it from one.

## In code

`export` writes all of this to React, Tailwind and HTML: gradients, on type and strokes too, blends, glass, `hover`, `press`, `enter`, `loop`, `group`, `tilt` and shaders. A shader comes with a small runtime, `shader.ts`, which rests off screen. Motion stops for people who ask for less of it. What a page cannot do in the same way:

- **It cannot read its own pixels.** A program with `content` leaves the layer as it is, without the effect. One with `behind` turns into a blur of what lies under it, without its bend or tint. `export` names each of these layers. If the screen is to become a page, think of it early: a program that draws everything itself goes along whole.
- When a hover and a loop change the same thing, as opacity, the loop wins.
- `enter` plays when the page loads. For what is further down, start it when it is scrolled to.
- `tilt` belongs on the component: put on one copy alone, it does not follow the pointer.

It was compared with Chromium only: open it in the browsers you serve.
