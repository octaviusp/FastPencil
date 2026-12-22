---
name: component-reuse
description: Build a design kit in FastPencil that updates everywhere at once - tokens with light and dark, components, states built around a component, copies with their own texts, one kit across several files. Use for reusable components, design systems, theming, rebrands, dark mode, or "change it in one place".
---

# Components and tokens

One value lives in one token, one piece of UI in one component, and screens are made of copies. Then one edit changes every place. The CLI itself is in [fastpencil](../fastpencil/SKILL.md).

**Reuse before you make.** Run `components` and `tokens` first. Used twice, it is a component.

## Build the kit

Tokens, then components that bind them with `$name`, on a page of their own. The values here are gray stand-ins: the kit's look, and which parts it needs, come from the product.

```bash
fastpencil new kit.fig
fastpencil -f kit.fig edit -o /tmp/kit.png - <<'END'
token "color/accent" #222222 Dark=#EEEEEE
token "color/on-accent" #FFFFFF Dark=#111111
token "color/danger" #B91C1C Dark=#FCA5A5
token "color/surface" #FFFFFF Dark=#111111
token "color/text" #111111 Dark=#EEEEEE
token "space/md" 16
token "radius/md" 8
new page "Components"
new frame "Button" in "Components" layout=row padding="12 20" align=center justify=center fill=$color/accent radius=$radius/md
new text "Label" in "Button" text="Button" fontSize=14 fontWeight=600 fill=$color/on-accent
component "Button"
new frame "Button danger" in "Components" x=160 layout=row w=hug h=hug
use "Button" in "Button danger" fill=$color/danger "Label"="Delete"
component "Button danger"
new frame "Product card" in "Components" x=340 layout=column gap=$space/md padding=$space/md w=280 h=hug fill=$color/surface radius=$radius/md
new text "Name" in "Product card" text="Product" fontSize=18 fontWeight=600 fill=$color/text w=fill
use "Button" in "Product card" w=fill "Label"="Add to cart"
component "Product card"
END
```

- Name tokens by role (`color/danger`), not by look (`red`).
- **A state or kind** (danger, error, selected) is a component made around a copy, like `Button danger`: it keeps following the first one. A `dup` of a component is separate and will not.
- Cover what screens will ask for: error, disabled, selected, on and off, filled as well as empty.

## Place copies

```bash
fastpencil -f kit.fig edit -o /tmp/home.png - <<'END'
new page "Screens"
new frame "Home" in "Screens" layout=row gap=$space/md padding=48 w=1440 h=600 fill=$color/surface
use "Product card" in "Home" "Name"="Desk lamp"
use "Product card" in "Home" "Name"="Oak chair"
END
```

`"Name"="…"` sets a text of that copy by its layer's name, or a property if the component has one (`"Size"="Large"`). Later: `set 12:34/Name text="…"`, with the copy's id. What a copy changed itself stays its own.

## Change it once

```bash
fastpencil -f kit.fig edit 'set "Components/Button" radius=999 padding="14 24"; token "color/accent" #555555 Dark=#BBBBBB'
fastpencil -f kit.fig edit -o /tmp/dark.png 'dup "Home" name="Home dark" y=700 mode=Dark'
```

- The first reaches every copy: on every page, inside `Button danger` and `Product card`, with the layout around them. The reply counts them; then look at one screen.
- When a name could mean a copy, give the component's path or its id from `components`.
- `mode=Dark` shows a frame and all in it with the dark values. Text that vanishes in dark has a raw color: bind it.
- To make a component of what exists: `component "Home/Header"`, then `use` it elsewhere.
- Never detach, redraw or edit copies one by one to get the same change everywhere.
- What is marked `(library)` belongs to another file and refuses changes: use it as it is, or make your own.

## One kit, several files

Files do not follow each other. Start each from the kit **before it has screens**, so they share names, then change them in one command. If one file cannot take it, none changes.

```bash
fastpencil new shop.fig --from kit.fig
fastpencil -f kit.fig -f shop.fig edit --all 'set "Components/Button" radius=6; token "color/accent" #333333'
fastpencil -f kit.fig tokens --css > tokens.css
```
