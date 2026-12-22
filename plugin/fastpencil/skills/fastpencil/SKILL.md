---
name: fastpencil
description: "Design in .fig files with the fastpencil CLI, fast and in parallel: workspaces, several at once, subagents that cannot step on each other, components and tokens that update every copy, edit and see in one call, export to React, HTML or PNG. Use when the user types /fastpencil, mentions FastPencil, OpenPencil or a .fig file, or asks to design, edit, theme or export screens."
---

# FastPencil

You design, `fastpencil` edits a `.fig`, a PNG shows you the result. Commands answer in milliseconds: **your turns are the slow part.** So write many ops in one script, edit and look in one call (`edit -o`), send independent calls together, and make shared things once.

`fastpencil help` has every key and value, and wins if it disagrees with this page. If the command is missing, say so; do not draw by other means.

## Start

```bash
fastpencil ws                          # is there a workspace for this product? go on with it
fastpencil ws new shop                 # only if there is none: ./shop with shop.fig in it
fastpencil open shop/shop.fig          # once a session, so the person can watch
```

Designs that are there are the starting point: look at their pages, components and tokens, and keep their style. `fastpencil ws add <name> <dir>` names a folder of `.fig` files you have. The person sees each edit land, so work in 3 or 4 edits a screen: structure, content, detail. When a screen or area is finished: `fastpencil done <area>`. `--as "<your name and model>"` with `edit`, `brief`, `team` or `done` is optional: what you go by in the viewer.

## Workspaces

A named folder of `.fig` files, reached from any directory. One product is one file, with a page per flow: components and tokens reach every page of their file and no other file.

```bash
fastpencil -w shop components; fastpencil -w shop tokens; fastpencil -w shop tree -d 2
```

`-w shop` reads every file in it, `-w shop -f shop` is one of them, `-f path.fig` needs no workspace. `edit` and `team` need one file. Write the flags out each time: zsh does not split a `$VAR`. A file that is not yours: `cp` it and work on the copy, unless they asked you to change it.

## Edit and see

```bash
fastpencil -w shop -f shop edit -o /tmp/kit.png --bg '#FFFFFF' - <<'END'
token "color/accent" #4F46E5 Dark=#A5B4FC
token "color/on-accent" #FFFFFF Dark=#1E1B4B
token "color/surface" #FFFFFF Dark=#18181B
token "color/text" #18181B Dark=#FAFAFA
new page "Components"
new frame "Button" in @1 layout=row padding="12 20" align=center justify=center fill=$color/accent radius=8
new text "Label" in @2 text="Button" fontSize=14 fontWeight=600 fill=$color/on-accent
component @2
END
fastpencil -w shop -f shop edit -o /tmp/home.png - <<'END'
new page "Screens"
new frame "Home" in "Screens" layout=column gap=24 padding=48 w=1440 h=900 fill=$color/surface
new text "Title" in "Home" text="Good morning" fontSize=32 fontWeight=600 fill=$color/text w=fill
use "Button" in "Home" "Label"="New order"
END
```

- All ops apply or none does: after an error, fix it and send the whole script again. Quote the heredoc.
- `@1` is the first layer or page made by `new`, `use` or `dup` in that call. Names work at once and are safer; in later calls use the ids printed.
- A node is an id (`12:34`), a name or a path (`Home/Title`). Inside a copy go through it: `12:34/Label`.
- Lay out with `layout gap padding align justify` and `w`/`h` as `hug` or `fill`. Only a page's own frames take `x` and `y`: keep them apart.
- Depth: `fill="linear 135 #4F46E5 #EC4899"` or `"radial #FFFFFF #4F46E5"`, and `shadow="0 8 24 #00000033"`, several with commas between.
- `h=fill` inside a parent with `h=hug` has no room to fill: give one of them a size.
- Run `fastpencil fonts <name>` before choosing a family: one that is not here is drawn as Inter.
- Pages: `new page "<name>"`, `mv "<page>" at=0`, `set "<page>" name="<new name>"`, `rm "<page>"`, which deletes all in it.
- There is no undo. Before deleting or changing much, `cp` the file somewhere outside the workspace.
- **Open the picture.** Look for clipped or overflowing text, spacing, alignment, contrast and a long name. `shot "Screens" -o page.png` draws a page. A page has no color of its own: `--bg '#FFFFFF'` goes behind the picture of a kit, so dark text can be read.

## Change once, everywhere follows

```bash
fastpencil -w shop -f shop edit 'set "Components/Button" radius=999; token "color/accent" #0F766E Dark=#5EEAD4'
```

Every copy on every page follows, and the reply counts them. Edit the component by its path, never its copies one by one. To delete a dark copy, `rm` the id that `dup` printed: both can have one name. States, dark mode, kits across files: [component-reuse](../component-reuse/SKILL.md).

## Subagents

For two or more separable parts; one small screen is faster alone.

1. **Prepare alone.** Walk each screen's goal and make all it needs that is shared: tokens (an error color too), buttons, inputs with an error, switches, the logo, the navbar. What is missing, each agent invents. Look at the kit first.
2. **Split**, an area each: `team` places them and prints the line to start each agent with. Run again with the same names, it prints the same areas.
3. **Start them all in one message.** If the host caps how many run at once, add one as each finishes. A cheaper, faster model does well with a concrete prompt.
4. **Join.** Reports are not proof: `shot` the page and look for one thing drawn two ways, uneven margins, invented colors. Make a component of what two agents drew alike.

The page that `--in` names has to be there first: here "Screens", made above with `new page "Screens"`.

```bash
fastpencil -w shop -f shop team "Cart=1440x900" "Sign in=1440x900" --in "Screens"
```

```text
Design "Cart". Run this first and follow it: fastpencil -f /…/shop.fig brief 1:40     <- the line printed
Goal: a shopper reviews 3 items and pays. Items on the left, a summary with the total on the right.
Look: calm and roomy; 32/18/14 type; only the kit's colors.
Hardest case: a product name of 60 characters. Show it.
Do not start agents of your own.
```

`brief` gives the agent its id, the ops, the rules, the components with their texts and the tokens: leave those out. `edit --in <area>` refuses anything outside the area, and edits to one file take turns, so nothing is lost or merged. You may improve the kit meanwhile. If an agent stops half way, what it saved is whole: start another with the same line, and tell it to look at `tree <area>` first.

To split one screen, give its frame a layout: `team "Top=fillx72" "Body=fillxfill" --in "Dashboard"`. **If you were started for one area,** run your `brief` line, always pass `--in`, and stay in it.

## Several workspaces at once

Folders never wait for each other. Prepare them all in one call, then start the agents of every workspace **in the same message**; their lines carry full paths.

```bash
fastpencil ws new blog --from shop/shop.fig      # a copy of the whole file: do it while it is only a kit
fastpencil -w blog -f blog edit 'rm "Cart"; rm "Sign in"; rm "Home"; token "color/accent" #BE123C Dark=#FDA4AF'
fastpencil -w blog -f blog team "Article=1440x1600" "Archive=1440x900" --in "Screens"
fastpencil -w shop -w blog components button     # both, read at once
fastpencil -w shop -w blog edit --all 'set "Components/Button" radius=6'   # all files change or none does
```

Join and report each workspace on its own.

## Export

```bash
fastpencil -w shop -f shop export "Button" "Home" --to react -o ui      # or html, png; --all for every component
fastpencil -w shop -f shop tokens --css > tokens.css
```

Name the screens too: what their copies vary becomes props. The code is a start: map it to the project's own components, then [web-performance](../web-performance/SKILL.md).

## When it says no

| It says | Do |
| --- | --- |
| `"X" names 3 layers` | Use an id it lists; in `team --in`, a path |
| `set by the parent's auto layout` | Change `gap`, `padding` or `align`, or `mv` it `at=` |
| `outside your area`, `belong to the whole file` | Leave it and put it in your report |
| `would be inside component` | Place a copy with `use` |
| `instances use this component` | Remove those copies first |
| `copies on other pages` | The page holds components in use: `mv` them to another page, or remove those copies |
| `is not installed` | Pick a family that `fastpencil fonts` lists |
| `no property or text layer in the component is` | Use a layer it lists: its name, not its text |
| `no file was changed` | One file could not take it: leave it out with `-f`, or fix it |
| `changed on disk`, a missing layer | Someone else edited: read again, send again |

**Not in FastPencil:** making variants and properties, images, vector paths, per-side strokes, ellipsis. The stock `openpencil` CLI does most, with no agent on that file; or tell the user. Do not fake them.

**Specialists**, when the task is theirs: [better-layout](../better-layout/SKILL.md), [better-typography](../better-typography/SKILL.md), [better-colors](../better-colors/SKILL.md), [better-ui](../better-ui/SKILL.md), [better-accessibility](../better-accessibility/SKILL.md), [better-writing](../better-writing/SKILL.md), [make-website-responsive](../make-website-responsive/SKILL.md), or all of them as a review with [better-interface](../better-interface/SKILL.md).

**Close out:** open a last picture of every screen that changed, then say which files changed, what you made by name, and what is left.
