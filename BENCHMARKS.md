# Benchmarks

FastPencil against OpenPencil 0.17.0 on one MacBook with an M5 Pro, 48 GB, macOS 26, on
2026-12-21, with other programs open (load 3.8 to 5.6). Medians, with the range in brackets.
What changed since, and its cost, is in [Watching agents](#watching-agents).

**Where x100 holds and where it does not.** On the command line, over
three rounds, reading was 103 to 151 times faster, and editing with its save 99 to 110 times. The window is not 100 times lighter, and cannot be: at 120 Hz on a Retina display
its three buffers alone take about 60 MB. There the gain is 4 to 10 times.

## Command line

`python3 -I scripts/bench.py <file.fig> <node>`: a whole process from launch to exit, warm disk
cache, 40 runs against 10. The file is a real design of 85 components.

| | FastPencil | OpenPencil CLI | Time | Memory |
|---|---|---|---|---|
| `components` | 4.8 ms [4.4–6.0], 6.0 MB | 654 ms [639–694], 304 MB | x137 | x51 |
| `pages` | 4.7 ms [4.3–12.5], 4.8 MB | 501 ms [479–551], 292 MB | x107 | x61 |
| `tokens` | 4.9 ms [4.4–5.5], 5.9 MB | 513 ms [474–537], 290 MB | x105 | x49 |
| `tree` | 4.5 ms [4.3–5.0], 5.2 MB | 519 ms [472–539], 291 MB | x116 | x55 |
| `edit` and save | 9.5 ms [9.1–15.3], 16 MB | 974 ms [954–1015], 384 MB | x103 | x24 |

Starting any process costs 1.6 ms of that. A save writes only the part of
the file that changed: the images stay where they are. The first save of a file OpenPencil or Figma
wrote moves the design to its end and writes it all, about 10 ms more. An edit whose text has to be measured loads
CoreText and takes about twice as long.

Two more rounds on 2026-12-22, with this version and a slower Mac (its screen was asleep, and
OpenPencil took 1.1 to 1.5 times as long too): reading 95 to 157 times faster, editing with its save 65 and
120 times. Against the version of the table, side by side, no command is slower.

One run each, nothing to compare with: 85 components to PNG at 2x in 0.40 s, and 40 `edit`
processes started at once on one file in 0.13 s, with all 40 edits in it.

Sixteen agents simulated by threads, each with its own area of one file: 160 edits and 160 attempts
to delete another's area took 1.49 s. Every edit landed and every attempt was refused.

Four real subagents (Claude Sonnet, medium effort) designed a navbar, a sidebar, a landing page and a
sign-in screen in one file at once. The slowest took 72 s; their times add up to 241 s, so x3.3. One
run, and the time is the model's: the CLI answers in milliseconds.

### 1,000 layers

`python3 -I scripts/bench.py cards`: 200 cards of five layers, three of them text, drawn in an empty design and
saved. On 2026-12-22, load 2, a whole process each time, eight runs of each in turns:

| | FastPencil | OpenPencil CLI 0.17.0 | |
|---|---|---|---|
| Draw 1,000 layers and save | 61.9 ms [60.9–69.8] | 950 ms [937–972] | x15 |
| Change one of them and save | 7.3 ms [7.1–8.6] | 729 ms [719–746] | x100 |
| Memory of that change | 11 MB | 362 MB | x32 |

Drawing is where FastPencil gains least: it lays out every text, and reads and checks a script of 1,000 lines.

**pen.dev was not timed.** Its free plan gives 5 days a month of designing with an agent, and ours were used up, so
its tools answered with that and nothing was drawn. What we do compare can be checked: its app 2.0.5 takes 1.2 GB on
disk, OpenPencil's 0.18.0 takes 28 MB and FastPencil 14 MB; and its [prices and limits](https://www.pen.dev/pricing), read
that day.

## Window

The same path in both, 1440 × 900 points at 2x: one second of panning, one of zooming, for seven
seconds. One run a file, so read small differences as noise. OpenPencil ran as its own web build
in a bare WebKit window, counting only WebKit's page and GPU processes. Its desktop app adds a
shell and a Node process, so this favors it.

| | FastPencil | OpenPencil | |
|---|---|---|---|
| Frames a second, file A / B | 119.7 / 119.7 | 60.0 / 59.3 | WebKit stops at 60 |
| Frames late | 1 of 839 / 1 of 839 | 0 of 481 / 1 of 475 | |
| Own work a frame | 0.12 / 0.17 ms | not measured | 8.3 ms are available |
| CPU while moving, ms a second | 79 / 99 | 401 / 392 | x5 / x4, at twice the frames |
| Memory while moving | 262 / 243 MB | 1065 / 1190 MB | x4 / x5 |
| Memory at rest | 115 / 96 MB | 713 / 930 MB | x6 / x10 |
| CPU at rest, ms a second | 0.5 / 0.4 | 10.3 / 42.1 | x21 / x105 |
| Launch to first frame of the file | 153 / 191 ms | 1307 / 1918 ms | x9 / x10 |

A is the design above; B has 2,679 layers.

## Watching agents

The window table is from before the viewer animated edits and showed agents. With that, on
2026-12-22, one run each:

| | |
|---|---|
| Panning a page of 2,900 layers while six agents edit it, twice a second each | 117.7 fps, 15 of 825 frames late, 25 ms the longest |
| The same when files were read on the window's own thread | 95.7 fps, 63 of 671 late, 73.5 ms the longest |
| CPU with three agents lit and nothing changing | 25 ms a second |
| CPU at rest | none that `ps` can count |
| Memory after 40, 80 and 120 edits | 228, 224 and 233 MB |

Three real subagents (Claude Opus, low effort) designed a landing page, a booking screen and a phone
screen in one file at once, from one kit: 84, 114 and 131 s, four edits each, and no command failed. One run.

## Effects

On 2026-12-22, `--bench` for 5 s with all that moves moving, on the same Mac with other programs open:

| | All 29 shaders on one page | A landing page: aurora, glass, gradients, loops |
|---|---|---|
| Frames a second | 120.0 and 119.6 (two runs) | 119.4 |
| Frames late | 0 of 601 and 2 of 599 | 3 of 598 |
| CPU a frame, median and p99 | 0.54 and 1.16 ms | 0.31 and 0.79 ms |
| GPU a frame, median and p99 | 4.63 and 6.53 ms | 1.75 and 3.75 ms |

8.33 ms are available. A page with no effects costs what it did: 119.5 to 120.0 fps before and after, two
runs each, taken in turns.

## Fidelity

Six nodes of file A against OpenPencil's own PNG export: mean difference of 0.55 to 0.93 out of
255, with 0.48 to 0.74% of pixels off by more than 40, along the edges of letters. A Figma file
with letter positions saved by Figma differs more: 6.81 and 4.24%.
