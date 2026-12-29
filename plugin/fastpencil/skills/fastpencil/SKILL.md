---
name: fastpencil
description: "Design in .fig files with the fastpencil CLI while the person watches it drawn live: workspaces, subagents in parallel, components and tokens that update every copy, variants to compare, edit and see in one call, gradients, glass, GLSL shaders, hovers and animations that play, export to React, Tailwind 4, HTML or PNG. Use when the user types /fastpencil, mentions FastPencil, OpenPencil or a .fig file, or asks to design, edit, theme, animate or export screens."
---

# FastPencil

`fastpencil` edits a `.fig`, a PNG shows you the result. Commands take milliseconds: **your turns are the slow part.** Many ops in one script, edit and look in one call (`edit -o`), independent calls together, shared things made once.

**The design is yours.** This page teaches the tool, not a style. Its examples are gray and ordinary on purpose: read them for the syntax. Color, type, layout, tone and motion come from the product, the person and your own idea of both. A look you could give to any product is a first draft.

`fastpencil help` has every key and value, and wins over this page. If the command is missing, follow the `setup` skill beside this one, or say so if there is none; do not draw by other means.

## Start

First of all, once a session, run `fastpencil setup`. It answers `setup already done` or `nothing to set up`: go on, and do not mention it. If it says `no name yet`, their team has a server: ask the person which name others should see on their designs, and run `fastpencil setup "<name>"` with the answer. Never make one up.

Then read `AGENTS.md` beside the `.fig`, if it is there: what the product is for, its taste, and what the person corrected before.

| You were given | Do |
| --- | --- |
| A `.fig` path, maybe an empty canvas | Work in it: `-f <path>`. `open` it, and make no workspace |
| "What I highlighted", "lo marcado", "these" | `fastpencil highlighted`, then `--highlight`: see below |
| `"Button" 12:34 in /…/shop.fig` | The layer they picked in the window: use that id, `-f` that file |
| Neither | Go on with the product's workspace, or make one |

```bash
fastpencil ws                          # is there one for this product?
fastpencil ws new shop                 # only if there is none: ./shop with shop.fig in it
fastpencil open shop/shop.fig          # once a session, so the person can watch
```

Pages, components and tokens that are there are the starting point: keep their style, unless a new one is what they ask for.

## They watch you draw

The viewer draws each edit layer by layer, **in the order of your script**, with names and sizes.

- Send a whole section or screen in one edit: it is paced for them, 8 s at most. Cutting it up only costs you turns.
- Write it as a hand draws: frame, header, content from top to bottom, details. Finish a board, then the next.
- Name layers by role (`Header`, `Total`). They are read.
- Get the kit on the page soon: 90 s without an edit looks idle.
- A screen or area is finished: `fastpencil done <area>`. `--as "<name>"`, optional, is what you go by.

## Workspaces

A named folder of `.fig` files, reached from anywhere. One product is one file, with a page per flow: components and tokens reach all of their file and no other.

```bash
fastpencil -w shop components; fastpencil -w shop tokens; fastpencil -w shop tree -d 2
```

`-w shop` is every file in it, `-w shop -f shop` one of them, `-f path.fig` needs no workspace. `edit` and `team` need one file. `fastpencil ws add <name> <dir>` names a folder you have.

`ws new` also writes `AGENTS.md` in it, for what agents learn of the project, and `.agents/skills/learn/SKILL.md`, which says what is worth a line. Follow it when a task ends.

 Write the flags out: zsh does not split a `$VAR`. A file nobody asked you to change: work on a `cp`.

## Edit and see

```bash
fastpencil -w shop -f shop edit -o /tmp/kit.png --bg '#FFFFFF' - <<'END'
token "color/accent" #222222 Dark=#EEEEEE
token "color/on-accent" #FFFFFF Dark=#111111
token "color/surface" #FFFFFF Dark=#111111
token "color/text" #111111 Dark=#EEEEEE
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

- All ops apply or none does. An error lists **every** op to fix, with what to write instead: fix them all, send the whole script again. Quote the heredoc.
- What the reply adds after the layers (cut text, faint text, one screen over another) is wrong on the page: fix it now. `fastpencil lint` looks at the whole file.
- `@1` is the first layer or page made by `new`, `use` or `dup` in that call. Names work at once and are safer; in later calls use the ids printed.
- A node is an id (`12:34`), a name or a path (`Home/Title`); `use` takes a page and a name too (`Components/Button`). Inside a copy go through it: `12:34/Label`.
- Lay out with `layout gap padding align justify` and `w`/`h` as `hug` or `fill`. Only a page's own frames take `x` and `y`: keep them apart. `h=fill` in a parent with `h=hug` has no room: give one a size. `layout=` on a frame that had none makes it hug: say its `w` and `h` again in the same op. `justify=between` spreads.
- `fastpencil fonts <name>` before choosing a family: one that is not here is drawn as Inter.
- Pages: `new page "<name>"`, `mv "<page>" at=0`, `set "<page>" name="<new name>"`, `rm "<page>"`, which deletes all in it.
- There is no undo. Before deleting or changing much, `cp` the file outside the workspace.
- **Open the picture.** Look for clipped text, spacing, alignment, contrast and a long name. `shot "Screens" -o page.png` draws a page. `--bg '#FFFFFF'` goes behind a kit, so dark text can be read.

## Refine every screen

A first draft is made of defaults. Before a screen is `done`, take it through four passes, in this order, since each rests on the one before:

1. **Space.** Nothing touches or leaves what holds it. Each gap has a reason: the nearer the relation, the smaller. Rows of one kind have one pitch.
2. **Surface.** Corners, grounds, lines and shadows say what holds what, and no more than that.
3. **Rails.** Icons in slots of one width; labels, children and numbers each on a line of their own; twins agree row by row.
4. **Meaning.** One thing wins in each region, the rest goes quiet, and words are the reader's.

```bash
python3 -I measure.py shop/shop.fig "Home"    # beside this page: give its full path. What nearly lines up, and does not
```

Two values almost equal are an accident: make them equal, or clearly different. Keep every figure, state and name, and tell the person what you took out. How each pass is done, and what gives a default away: [craft.md](craft.md). Read it when you design or improve a screen. For one small edit, check only what it touched.

## Variants

When a choice is one of taste (a title, a layout, a mood), do not ask in words and do not pick alone: make 2 to 4 versions in place. The person switches between them in the window, with a click or `↑` `↓`.

```bash
fastpencil -w shop -f shop edit -o /tmp/titles.png - <<'END'
vary "Home/Title" "Invites" title="Greeting" now="Greets" text="What are we cooking today?"
vary "Home/Title" "Counts" note="Recommended" text="Nine orders before noon" fontSize=40
END
fastpencil -w shop variants                                  # each group, * on what shows
fastpencil -w shop -f shop edit 'pick "Home/Title" "Greets"'
```

- `vary` copies the layer as it shows now, puts the copy in its place and hides the others. To change what is in a copy, `set "@1/Label"` in the same script. From then on use the ids it prints: every version has layers of the same names.
- Make them differ in one idea each, and name them by that idea: "Shorter form", not "Option B". Recommend one at most.
- A screen, a section or a card can have versions. A component cannot: vary a copy of it.
- What is not shown stays out of `lint`, of what is around it, of exports and of pictures, unless you name it: `shot "Greeting: Counts"`.
- They chose: ask before you `rm` the rest, and write why it won in `AGENTS.md`.

## Effects and motion

Light, matter, motion and programs are values like any other. They are drawn live at 120 fps, and the person hovers them in the viewer or presses `P` to play the screen.

```bash
fastpencil -w shop -f shop edit - <<'END'
set "Components/Button" hover="y=-2 200ms spring" press="scale=0.96 80ms"
new frame "Closing" in "Screens" x=1520 w=1440 h=600 layout=column padding=96 justify=end enter="opacity=0 y=24 600ms out stagger=90ms" shader="vec4 paint(vec2 uv) { float slat = fract(uv.y * 14.0); float shut = 0.5 + 0.5 * sin(time * 0.3); return vec4(ramp(smoothstep(shut, shut + 0.02, slat)), 1.0); } #222222 #2E2E2E"
new text "Sign" in "Closing" text="Back at nine" fontSize=72 fontWeight=700 fill=#FFFFFF
END
fastpencil -w shop -f shop shot "Closing" -o /tmp/closing.png --film 6
```

`--film 6` is all that moves, in one picture; `--hover <node>` a state, `--at 200ms` a moment. Any GLSL you can write is a fill, a filter over a layer, or glass over what is behind. When a design asks for more than color and type, read [effects.md](effects.md): how far each thing goes, and how to come up with one of your own.

## What they highlighted

In the viewer the person highlights up to 100 layers for you. No names, ids or `-f` needed: `--highlight` finds the file and works on those layers and no others.

```bash
fastpencil highlighted                                   # *1, *2 ... with id, name, page and size
fastpencil shot --highlight -o /tmp/marked.png           # look at them first
fastpencil edit --highlight 'radius=12 fill=$color/accent'         # the same change on each
fastpencil edit --highlight 'set * gap=16; set *2/Title text="New"; rm *3' -o /tmp/after.png
```

`*` is each of them, `*2` the second, `*/Title` the layer Title in each. `tree`, `show`, `lint` and `export` take `--highlight` too. Leave the highlights on: they are the person's to clear.

## Pictures, GIFs and videos

```bash
fastpencil -w shop -f shop edit 'new image "Hero" in "Home" src="/path/hero.jpg" w=fill; new ellipse "Avatar" in "Home" w=48 h=48 src="https://example.com/ana.png"'
```

`src` is a file or an https address of a PNG, JPEG, GIF, WebP, MP4 or MOV, 100 MB at most, and is kept inside the design. `new image` takes its own size, or keeps its proportions with one side given; on a frame, rect or ellipse it is the fill, with `fit=cover|contain|stretch|tile`. GIFs and videos play in the viewer and export as they are. Use files the person gave you or that you may use. With none, a plain fill named by what goes there, and say so.

## Change once, everywhere follows

```bash
fastpencil -w shop -f shop edit 'set "Components/Button" radius=999; token "color/accent" #555555 Dark=#BBBBBB'
```

The reply counts the copies that follow, on every page. Edit the component by its path, never its copies one by one. To delete a dark copy, `rm` the id that `dup` printed: both can have one name. States, dark mode, kits across files: [component-reuse](../component-reuse/SKILL.md).

## Subagents

For two or more separable parts; one small screen is faster alone.

1. **Prepare alone.** Find the idea that holds it all together, and say it in a sentence. Walk each screen's goal and make all that is shared: tokens (an error color too), buttons, inputs with an error, switches, logo, navbar. What is missing, each agent invents. Look at the kit first.
2. **Split:** `team` places an area each, on a page that exists, and prints the line to start each agent with. The same names again print the same areas.
3. **Start them all in one message.** If the host caps them, add one as each finishes. A cheaper, faster model does well with a concrete prompt.
4. **Join.** Reports are not proof: `shot` the page and look for one thing drawn two ways, uneven margins, invented colors. Make a component of what two drew alike.

```bash
fastpencil -w shop -f shop team "Cart=1440x900" "Sign in=1440x900" --in "Screens"
```

```text
Design "Cart". Run this first and follow it: fastpencil -f /…/shop.fig brief 1:40     <- the line printed
Goal: a shopper reviews 3 items and pays. Items on the left, a summary with the total on the right.
Idea: <the sentence that holds the product together>. Colors and type are the kit's; how this screen says it is yours.
Hardest case: a product name of 60 characters. Show it.
Do not start agents of your own.
```

`brief` gives the agent its id, ops, rules, components and tokens: leave those out. `edit --in <area>` refuses anything outside it, and edits to one file take turns, so none is lost. You may improve the kit meanwhile. If an agent stops half way, what it saved is whole: start another with the same line, and have it look at `tree <area>` first.

To split one screen, give its frame a layout: `team "Top=fillx72" "Body=fillxfill" --in "Dashboard"`. **If you were started for one area,** run your `brief` line, always pass `--in`, and stay in it.

## Several workspaces at once

Folders never wait for each other. Prepare them all in one call, start the agents of all **in the same message**, then join and report each on its own.

```bash
fastpencil ws new blog --from shop/shop.fig      # a copy of the whole file: do it while it is only a kit
fastpencil -w blog -f blog edit 'rm "Cart"; rm "Sign in"; rm "Home"; token "color/accent" #333333 Dark=#DDDDDD'
fastpencil -w blog -f blog team "Article=1440x1600" "Archive=1440x900" --in "Screens"
fastpencil -w shop -w blog components button     # both, read at once
fastpencil -w shop -w blog edit --all 'set "Components/Button" radius=6'   # all files change or none does
```

## Export

```bash
fastpencil -w shop -f shop export "Button" "Home" --to react -o ui      # or tailwind, html, png; --all for every component
fastpencil -w shop -f shop tokens --css > tokens.css
```

Name the screens too: what their copies vary becomes props. Effects, motion and shaders go along; the few that a page cannot do are in [effects.md](effects.md#in-code). For a project with Tailwind use `--to tailwind` and read [tailwind.md](tailwind.md). Map the code to the project's own components, then [web-performance](../web-performance/SKILL.md).

## Online

Optional: it needs a server of theirs, and leaves this Mac. When the person asks to publish, share, sync or work with others, or `push` speaks of a conflict: [cloud](../cloud/SKILL.md).

## When it says no

| It says | Do |
| --- | --- |
| `"X" names 3 layers` | Use an id it lists; in `team --in`, a path |
| `set by the parent's auto layout` | Change `gap`, `padding` or `align`, or `mv` it `at=` |
| `outside your area`, `belong to the whole file` | Leave it and put it in your report |
| `would be inside component` | Place a copy with `use` |
| `instances use this component` | Remove those copies first |
| `a shader is a function` | Write `vec4 paint(vec2 uv) { … }`, or give the name of one |
| `copies on other pages` | `mv` the components to another page, or remove those copies |
| `line 3: …` of a shader | Fix that line; `fastpencil shaders` begins with the contract |
| `is not installed` | Pick a family that `fastpencil fonts` lists |
| `no property or text layer in the component is` | Use a layer it lists: its name, not its text |
| `no file was changed` | Leave out the file that could not take it, or fix it |
| `that is a web page, not a picture` | Use the address of the picture itself |
| `changed on disk`, a missing layer | Someone else edited: read again, send again |

**Not in FastPencil:** variants and properties *of a component*, vector paths, SVG, per-side strokes, ellipsis. The stock `openpencil` CLI does most, with no agent on that file; or say so. Do not fake them.

**Specialists** check the work, they do not style it: their numbers are defaults, and a deliberate choice that works wins. When the task is theirs, each in `../<name>/SKILL.md`: `better-layout`, `better-typography`, `better-colors`, `better-ui`, `better-accessibility`, `better-writing`, `make-website-responsive`. All of them as a review: [better-interface](../better-interface/SKILL.md).

**Close out:** what this task taught in `AGENTS.md`, `lint`, `measure.py`, open a last picture of every screen that changed, `done` each, then say which files changed, what you made and what is left.
