# Gradients, glass, shaders and motion

All of it is drawn live in the viewer, answers the person's pointer, and is a value of `edit`. Every example here runs. `fastpencil help` has every word.

**One idea a screen.** Pick what the eye goes to, spend the effect there, and keep the rest still. Text over an effect needs a calm place: a shade, glass, or the dark end of the gradient.

## Color and light

```bash
fastpencil new fx.fig
fastpencil -f fx.fig edit -o /tmp/light.png - <<'END'
new frame "Light" in "Page 1" w=960 h=360 fill="radial 90% at 50% 0% #312E81 #07060F 70%"
new text "Title" in "Light" x=48 y=48 text="Light" fontSize=72 fontWeight=700 letterSpacing=-3% fill="linear 100 in oklch #FFFFFF #C4B5FD #67E8F9"
new rect "Mesh" in "Light" x=48 y=176 w=420 h=136 radius=24 fill="#1E1B4B + radial 80% at 0% 0% #7C3AED #7C3AED00 + radial 80% at 100% 20% #06B6D4 #06B6D400 + radial 90% at 60% 100% #F472B6 #F472B600"
new frame "Glass" in "Light" x=340 y=200 w=300 h=136 radius=24 fill=#FFFFFF14 backdrop=20 stroke="linear 135 #FFFFFF66 #FFFFFF0A 60%" shadow="0 24 64 #00000055, inset 0 1 0 #FFFFFF22"
new ellipse "Metal" in "Light" x=744 y=176 w=136 h=136 fill="conic from 40 #3F3F46 #FAFAFA #52525B #E4E4E7 #3F3F46" shadow="0 16 40 #00000066"
END
```

- `in oklch` between two vivid colors keeps the middle clean, not gray. A fade ends in **its own color** with no alpha (`#7C3AED00`), never in black.
- A fine edge is three things: a stroke that fades, a light inside on top (`inset 0 1 0`), and a wide soft shadow.
- `blend=plus-lighter` or `screen` for light over dark, `multiply` for ink on paper, `overlay` for grain.

## Motion

```bash
fastpencil -f fx.fig edit -o /tmp/moves.png --film 6 - <<'END'
new frame "Moves" in "Page 1" y=440 w=960 h=400 layout=column gap=24 padding=48 fill=#07060F enter="opacity=0 y=24 blur=8 500ms out stagger=80ms"
new text "Head" in "Moves" text="It moves" fontSize=48 fontWeight=700 fill=#FFFFFF
new frame "Go" in "Moves" layout=row gap=8 padding="14 24" align=center radius=999 fill=#7C3AED hover="y=-2 fill=#8B5CF6 shadow=0_16_40_#7C3AED99 250ms spring" press="scale=0.96 80ms"
new text "Label" in "Go" text="Continue" fontSize=15 fontWeight=600 fill=#FFFFFF
new text "Arrow" in "Go" text="→" fontSize=15 fill=#FFFFFF hover="x=4 200ms out group"
new frame "Tilt" in "Moves" w=280 h=120 radius=20 fill="linear 135 #1E1B4B #312E81" hover="tilt=10 scale=1.02 300ms spring"
new ellipse "Pulse" in "Tilt" x=24 y=24 w=12 h=12 fill=#34D399 loop="scale=1.4 opacity=0.5 900ms in-out alternate"
END
fastpencil -f fx.fig shot "Go" -o /tmp/hover.png --hover "Go"
fastpencil -f fx.fig shot "Go" -o /tmp/lift.png --hover "Go" --film 6
```

| When | Time and curve |
| --- | --- |
| Press | 60 to 100 ms, `scale=0.96` |
| Hover | 150 to 250 ms, `out`, or `spring` for what lifts |
| Enter | 300 to 700 ms, `out`; `stagger` 40 to 90 ms, 8 children at most |
| Loop | slow and small, and never on what is read |

- Put `hover` and `press` on the **component**: every copy has them. In one copy, `hover=none` takes them away.
- `group` is for what is inside: it moves when the component around it is hovered.
- `x y scale rotate opacity` are nearly free. A wide `blur` or `backdrop` that moves costs the most.
- Look at it: `--film 8` is all of it in one picture, `--hover "Go"` a state, `--at 200ms` a moment. In the viewer the person hovers it, and presses `P` to play the screen.

## Shaders

```bash
fastpencil shaders                 # the ready ones
fastpencil shaders aurora          # one's program, to start your own from
fastpencil -f fx.fig edit -o /tmp/shaders.png - <<'END'
new rect "Sky" in "Page 1" x=1040 w=960 h=360 shader="aurora #07060F #7C3AED #0EA5E9 #F472B6 speed=0.6"
new rect "Rings" in "Page 1" x=1040 y=440 w=960 h=400 shader="uniform float rings = 9.0; vec4 paint(vec2 uv) { float d = length((uv - mouse) * size / size.y); return vec4(ramp(0.5 + 0.5 * sin(d * rings - time * 2.0)), 1.0); } #0B0B12 #7C3AED #67E8F9 rings=14"
END
```

| For | Try |
| --- | --- |
| The background of a hero | `aurora` `mesh` `waves` `liquid` `beams` `stars` `grain` `smoke` |
| A bold one, with little text | `plasma` `fire` `metaballs` `caustics` `matrix` |
| A quiet pattern that lights up near the pointer | `dots` `grid` |
| Glass over something | `glass` `frost` `lens` |
| A card, an edge, a call to act | `holographic` `border-beam` `shine` `orb` |
| A filter over a layer and all in it | `ripple` `chromatic` `glitch` `pixelate` `halftone` `dither` `wobble` |

- The first color is the ground: a dark one for a dark screen. Behind text, slow it down (`speed=0.4`).
- Your own is `vec4 paint(vec2 uv)` in GLSL, with `time size mouse hover press`, `ramp`, `noise`, `fbm`, `content(uv)` for the layer itself and `behind(uv, blur)` for what is under it. A Shadertoy program works as it is. Its colors and numbers go after it. A long one goes in a file: `shader="my.glsl #7C3AED"`.
- It is compiled before the design is saved. A mistake names its line and changes nothing.
- `hover` in the program goes from 0 to 1 as the pointer comes: use it to wake the effect up. `shine`, `ripple`, `pixelate`, `chromatic` and `wobble` rest until then: look at them with `--hover` or `--press`.

## In code

`export` writes linear gradients, glass, blur and shadows. **It leaves out** `hover`, `press`, `enter`, `loop`, shaders (a gray box stands in), blend modes, gradients on text and strokes, and where a radial or conic one starts. Say so, and write them by hand from the design's own values, which `fastpencil show "Go"` prints:

- `hover` and `press`: `:hover` and `:active`, with a `transition` that names each property.
- `enter` and `loop`: `@keyframes`; the stagger is an `animation-delay` for each child.
- Text with a gradient: `background-clip: text` and a transparent color. A blend: `mix-blend-mode`.
- A shader: the program that `fastpencil shaders <name>` prints, on a WebGL2 canvas. Or a still: export the layer `--to png`.
- All that moves goes under `@media (prefers-reduced-motion: no-preference)`.
