---
name: make-website-responsive
description: Adapt a website, HTML export or desktop design to desktop, tablet and phone on a FastPencil canvas and in code. Use when a page breaks on small screens or needs mobile and tablet layouts.
---

# Make it responsive

Responsive is not shrinking: it is **deciding what each width keeps first**. Read [fastpencil](../fastpencil/SKILL.md) for the CLI and [better-layout](../better-layout/SKILL.md) for layout rules.

## Start from the real page

Have the source? Edit it; the canvas is for deciding layouts. Have only a static HTML export? Import it with stock OpenPencil (FastPencil has no import). Script-rendered pages need their rendered DOM saved first.

```bash
openpencil import export.html -o site.fig --pageName Screens
fastpencil -f site.fig tree -d 3
fastpencil -f site.fig components
```

Write the content priority list and the primary action before touching a width.

## Canvas layout

Side by side, top aligned, 80 apart. Heights grow as content stacks.

```text
[Home · 1440]          [Home · 834]          [Home · 390]
nav inline             nav inline            menu button
hero 2 columns         hero 2 columns        hero stacked, action on first screen
cards 3 across         cards 2 across        cards 1 across
```

Use the frame and layer names that `tree` printed; these are from an example page:

```bash
fastpencil -f site.fig edit 'dup "Home" name="Home · 390" x=2434 w=390 h=hug layout=column'
fastpencil -f site.fig edit 'set "Home · 390/Hero" layout=column gap=16 padding=16 w=fill h=hug; set "Home · 390/Hero/Title" w=fill fontSize=32; set "Home · 390/Cards" layout=column gap=12 w=fill h=hug'
fastpencil -f site.fig shot "Home · 390" -o /tmp/phone.png --scale 2
```

`w=fill` needs a parent with `layout`: give the frame one, then set `w=fill` on every child that had a fixed width. An imported frame with no auto-layout keeps absolute positions; turning on `layout` orders children by layer order, so check reading order with `tree`.

## Translate to code

Break where content breaks, not at device names. 390, 834 and 1440 are test widths.

```css
.cards { display: grid; gap: 1rem; grid-template-columns: repeat(auto-fit, minmax(min(18rem, 100%), 1fr)); }
.hero  { display: flex; flex-wrap: wrap; gap: 2rem; }
.hero > * { flex: 1 1 22rem; min-inline-size: 0; }
img, video { max-inline-size: 100%; block-size: auto; }
h1 { font-size: clamp(2rem, 1.2rem + 3vw, 3.5rem); }
```

Keep `<meta name="viewport" content="width=device-width, initial-scale=1">` and never block zoom.

## Quality bar

- No horizontal scroll at 320px or 200% zoom; same content and actions at every width.
- Primary action visible early on the phone; targets 44px; inputs 16px text.
- Verified in a browser at each width; canvas shots do not verify code.

## Failure cases

- **Wide tables**: let the table scroll inside its own labeled region, or restack by row.
- **Hover-only menus**: they need a tap and a keyboard path.
- **Long words, URLs, translations**: `min-inline-size: 0` plus `overflow-wrap: anywhere`.
- **Full-height sections**: use `100dvh` and test landscape.
- **Flat import of hundreds of layers**: rebuild the structure with components instead of nudging coordinates.
