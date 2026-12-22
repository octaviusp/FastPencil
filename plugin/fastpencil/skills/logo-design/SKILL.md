---
name: logo-design
description: Design a logo around what makes a brand recognizable, exploring directions and stress-testing them on a FastPencil canvas. Use for logos, marks, wordmarks, app icons or a logo refresh.
---

# Logo design

A logo is remembered as **one distinctive shape or move**. Find it, then delete everything else. Read [fastpencil](../fastpencil/SKILL.md) for the CLI.

## Brief first

One sentence each: what the brand does, for whom, the trait to be remembered by, where it appears smallest, and what competitors look like (so you can leave that territory). For a refresh, name what people already recognize and keep it.

## Canvas layout

```text
1 Directions   [A: initial]   [B: object or idea]   [C: wordmark move]   each on white, 320x320
2 Stress       16  32  64  256  ·  one color  ·  reversed                per surviving direction
3 In context   app icon · site header · favicon tab · avatar circle
4 Spec         clear space, minimum size, colors, misuse
```

The three directions must differ in idea, not color. Design in black first; color comes after the silhouette works.

```bash
fastpencil -f logo.fig edit - <<'EOF'
new frame "A · mark" in "Page 1" x=0 y=0 w=320 h=320 fill=#FFFFFF;
new ellipse "Sun" in @1 x=80 y=56 w=160 h=160 fill=#111111;
new rect "Horizon" in @1 x=64 y=148 w=192 h=20 fill=#FFFFFF;
new text "Name" in @1 x=80 y=240 w=160 text="solstice" fontSize=36 fontWeight=700
EOF
fastpencil -f logo.fig shot "A · mark" -o /tmp/logo-a.png
fastpencil -f logo.fig shot "A · mark" -o /tmp/logo-a-small.png --scale 0.1
```

The small shot is the recognition test (320px at 0.1 is 32px): if the idea is gone, simplify or draw a separate small version.

FastPencil draws rects, ellipses and text. Curves, custom letterforms and booleans need stock OpenPencil: draft the path as SVG and import it, or combine shapes with `boolean`.

```bash
openpencil tool call import_svg logo.fig --args '{"svg":"<svg viewBox=\"0 0 64 64\"><path d=\"M8 48 32 8l24 40Z\"/></svg>","name":"B · mark"}' -w
openpencil export logo.fig --node "<node id>" -f svg -o mark.svg
```

## Quality bar

- Describable from memory in one sentence, drawable by hand.
- Works in one color, reversed, at 16px and in a circle crop.
- Optical centering and spacing judged in the shot, not by coordinates.
- Delivered as vectors with text converted to paths, plus the font's name and license.

## Failure cases

- **Generic** (globe, spark, swoosh, gradient blob): if a competitor could use it, restart from the brief.
- **Resembles an existing mark**: flag it. You cannot clear trademarks: tell the user to run a search before adopting.
- **Depends on a gradient, thin line or fine detail**: it dies small.
- **Live text in the final**: a missing font changes the logo; outline it in a vector tool and verify the SVG.
