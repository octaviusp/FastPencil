# Measure, then refine

A first draft is made of defaults: the same gap everywhere, a card around everything, a pill for every label, five things in bold. Each is harmless alone; together they are what people call AI slop. It is not cured with a prettier style. It is cured by **looking at what stands between things, giving each distance a reason, and deciding what matters**, one kind of problem at a time.

This is a method, not a look. No number, color or font here is a target: they come from the product.

## Four passes, in this order

Each rests on the one before. Color and type put on a crooked structure have to be done again, and hide what is wrong with it. Finish a pass, look, then start the next.

| Pass | Ask | Leave alone until later |
| --- | --- | --- |
| **1. Space** | Does all fit in what holds it? Which distance belongs to which relation? | Color, icons, words |
| **2. Surface** | What holds what? Do corners, borders and shadows say so? | Icons, type |
| **3. Rails** | On which vertical lines do icons, labels, children and numbers stand? | Type, words |
| **4. Meaning** | What is read first, second, last? What can go? | |

### Measure first

```bash
python3 -I measure.py app.fig "Home"        # this file is beside this page: give its full path
fastpencil -f app.fig shot "Home" -o /tmp/before.png
```

A pass moves much, and there is no undo: `cp` the file outside its workspace too.

`measure.py` changes nothing. It lists the columns and rows that *nearly* line up, the rhythm of each group, facing insets that differ, nested corners that do not share a center, twins that differ, and how many sizes, radii and raw colors are in use. **Two values almost equal are the mark of an accident:** make them equal, or make them clearly different. The list has questions, not orders: an icon moved a pixel to look centered is right.

### 1. Space

- **First what is broken.** Text over a border, a last line with no room under it, a footer that collides. No style repairs these.
- **Measure the empty space, not the boxes.** Name each gap by what it joins: icon and label, title and its text, heading and its content, twin and twin, section and section, content and the edge.
- **The nearer the relation, the smaller the gap**, and each level a clear step from the next. The commonest fault is one gap for all: a heading as far from its own list as from the section above.
- **Tighten inside, open outside.** To calm a crowded panel, its margin often grows while the gaps in its rows shrink. Scaling all by one factor keeps the fault.
- **The frame of the app is not the content.** Logo, header, selected row and page title tend to be too large: what they give back goes to what people came for.
- **One pitch for rows of one kind**, in every group they appear in, from center to center.
- Take the few distances that come out and make tokens of them. Take the scale the product has before you bring one.

### 2. Surface

- **A surface says "these belong together".** A heading and its cards can share a quiet ground, with the cards inset by the same amount on both sides; loose cards on white say nothing. If space already says it, add no surface.
- **Corners tell the level.** The outer one is the largest, and what sits close inside follows it: inner = outer − the space between. A badge, a button, a card and a panel with one radius have no order.
- **A pill is a choice.** Count, status, filter and button as four pills are one shape for four meanings. A count can be a plain number.
- **Shadow is for what floats or can be pressed.** Large resting cards take a border or a ground, not both and a shadow.
- **A line parts what differs in kind** (content and its footer, one section and the next), and sits centered in the gap it parts.
- The selected item has to be seen at a glance beside its neighbors: a clearer ground, not a larger box.

### 3. Rails

- **Give each role its own vertical line**: edge, icon, label, child, number at the far side. All on one line is as wrong as all on different ones.
- **An icon stands in a slot** of one width for all, centered by eye; labels start after the slot. Then icons of any shape leave the text straight.
- **A child starts after its parent's label or icon, never before it.** Say it with more than one sign when it matters: indent, a quiet branch line, an icon.
- **Numbers in a list end on one line.** Actions and marks at the far side share it.
- **Across a row, one center**: logo, title, tabs, buttons and breadcrumb, whatever their height.
- **Twins agree row by row**: in cards side by side, title, value, line and footer are at the same height, also when one has more to say. Keep the room or pin the footer; do not delete the content to get there. Cards that are not equals should look it, clearly wider or taller, and still share their top and their first rows.
- **An icon says the thing**, not the category "app". If two items could swap icons and nobody would notice, neither works. Color on icons is for telling a few apart: on all of them it tells nothing.

### 4. Meaning

- **One thing wins in each region.** Name it, then see that it does: the figure people open the screen for should beat the title that only names the page, by a step nobody can miss.
- **Quiet the rest before you raise the winner.** Two bold lines in a card cancel each other: let the description go regular and the amount stay. Use size, weight, tone, case and place together, and few of each.
- **What must be read is not pale.** Inactive items are told by what they lack (the ground of the selected one), not by gray that is hard to read.
- **Say it in the words of the reader.** What a thing is comes before its internal code, which can wait in the detail. No spaced capitals by habit, no dash that joins two scraps, one case for one kind of label.
- **Say it once.** A figure, its comparison and three more figures compete: keep what serves the decision, make the comparison small, move the rest to where it is asked for.
- **A mark of its own**, in the logo, one icon family, a texture or a way to draw data, and only where it helps to recognize or understand. This is where the taste goes, once the rest is quiet.

## What must not be lost

Refining is not rewriting. Compare with `before.png` and the brief:

- Figures, signs, dates, periods, states and names are as they were. A changed status is a changed fact.
- Whatever goes, a metric, a menu, a count, a "vs last month", is named to the person with the reason. When it could be missed, ask first.
- A chart says what it shows: what is measured, over what time, and what the color means. Dots that only look like data are decoration, and they mislead.
- One place has one name, in the menu, the title and the breadcrumb. When they disagree, take one of the names it has, and tell the person which. No heading appears twice.
- It holds with the longest name, the largest figure, no data and many rows.

## Look again

1. Run `measure.py` once more. Each line left is a choice you can explain.
2. Open the picture beside the first one, at the size it is used. Guides make a design look more orderly than it is, so judge it without them.
3. Make it small, or blur your eyes: is the first thing you see the one you named?
4. Put another product's name on it. If it still fits, the second pass is right and the idea is missing: go back to what this product is.

Any guide drawn on the canvas is scaffolding: remove it before `done`.
