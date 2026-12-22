<p align="center"><img src="assets/banner.png" alt="FastPencil" width="100%"></p>

FastPencil is a design tool for agents: they design in `.fig` files from the command line, and you watch them work, live, on an infinite canvas.

![A lead makes a kit of components, then four agents design a screen each at the same time](assets/demo.gif)

*A kit and four screens. The edits are an agent's own, replayed by five at once and without the pauses to think.*

## Send this prompt to your agent

```text
Install FastPencil on this Mac and design with me.

1. Check what it needs: macOS 14 or later on Apple silicon, Rust
   (`cargo --version`) and the Xcode command line tools (`xcode-select -p`).
   If one is missing, stop, tell me which one and how to install it
   (Rust: https://rustup.rs, tools: `xcode-select --install`), and wait for me.
2. Run: git clone --depth 1 https://github.com/octaviusp/FastPencil ~/.fastpencil
   If that folder is already there, run `git pull` in it instead. The skills
   live in it: keep it.
3. Run: ~/.fastpencil/scripts/install.sh
   The first build takes a few minutes. If it fails, show me its message and
   stop.
4. Check it: fastpencil help
   If the command is not found, use ~/.local/bin/fastpencil and tell me the
   line to add to PATH.
5. Read ~/.fastpencil/plugin/fastpencil/skills/fastpencil/SKILL.md and follow
   it. Open the viewer so I can watch, then ask me what to design.
```

It works in Claude Code and Codex. From your next session, start with `/fastpencil` in Claude Code or `$fastpencil` in Codex. To remove it: `~/.fastpencil/scripts/install.sh --uninstall`.

## How it works

```text
 agents ──► fastpencil (CLI) ──► design.fig ──► FastPencil.app ──► you
   ▲                                                                │
   └──────────── a picture, or "Button" 12:34 in design.fig ◄───────┘
```

The file is all they share. Agents change it through the CLI, and so does the app when you drop or paste something. Nothing leaves your Mac: there is no server, no account and no AI inside. The network is used only to fetch a picture whose address you or your agent gave.

## In the window

- **Watch.** Each agent has an artist's name, a color and a cursor that goes to the layers it changes. An edit is drawn layer by layer, with its lines, names and sizes, even when the agent sent a whole screen at once. A light runs around its screen while it works, and turns into a check when it is done. **Follow** keeps the work in view, and goes close when one agent works alone. With Reduce Motion on in macOS, nothing moves.
- **Start.** The start screen shows every design of your workspaces, which are named folders, as it looks now. A light runs around those an agent is working on, with who it is and what it does. `⌘N` or **New canvas** makes an empty one, ready for your agent.
- **Move.** Scroll or pinch, or hold the space bar and drag. `⇧1` fits everything, `⇧2` what you picked.
- **Find.** `⌘K` searches pages, components, layers and files. Files open in tabs (`⌘1` to `⌘9`).
- **Pick.** Click a screen, and double-click to go inside it. `⇧` click or drag a box for several; `⌘A` picks all.
- **Move.** Drag what is picked, by any of it or by its name, and all of it goes along. `esc` puts it back while you hold it, `⌘Z` after. What auto layout places stays, and says so.
- **Drop and paste.** Drag pictures, GIFs and videos onto the canvas, or paste them, a file or the address of one with `⌘V`. You see where each will go before you let go: in a frame, or as the fill of a shape (`⌥` puts it on top instead). GIFs and videos play in place, muted. `⌘Z` takes back the last thing you did.
- **Highlight.** `H`, or **Highlight** under what you picked, marks up to 100 layers for your agent, with a light running around each. Then say "round the corners of what I highlighted": no names of pages or layers needed.
- **Play.** Designs are alive: shaders and loops move, and what you point at or press answers as it will in the product. `P` plays a screen alone, from its entrance; `P` again replays it, `Esc` goes back.
- **Take it.** `⌘C` copies a PNG, `⌥⌘C` its React code, and `⇧⌘C` a reference that tells an agent which layer you mean. `⌘E` exports a PNG of each thing you picked.

The agent reads your highlights with `fastpencil highlighted` and works on them with `--highlight`:

```bash
fastpencil edit --highlight 'radius=12'        # every highlighted layer, in whatever file it is
```

It also takes things out from the command line: `fastpencil export` writes React, Tailwind 4, HTML or PNG, one layer or every component at once.

## Effects and motion

Gradients of any kind, glass, blend modes, shaders, hovers, entrances and loops are values an agent writes, like a color:

```bash
fastpencil -f shop.fig edit - <<'END'
set "Hero" shader="aurora #07060F #7C3AED #0EA5E9 #F472B6 speed=0.6" enter="opacity=0 y=24 blur=8 500ms out stagger=80ms"
set "Button" fill="linear 180 in oklch #A78BFA #7C3AED" hover="y=-2 scale=1.03 250ms spring" press="scale=0.96 80ms"
set "Card" fill=#FFFFFF0D backdrop=24 stroke="linear 135 #FFFFFF55 #FFFFFF08" hover="tilt=10 300ms spring"
END
fastpencil -f shop.fig shot "Hero" -o hero.png --film 8     # what moves, in one picture
```

![Fifteen of the shaders: beams, caustics, fire, liquid, matrix, metaballs, waves and more](assets/shaders.jpg)

There are 29 shaders, and any program in GLSL, or from Shadertoy, is one more. It runs on the GPU only after it compiles and draws in time: one that never ends is refused, and the design stays as it was. A page with all 29 moving at once keeps 120 frames a second.

`export` takes gradients, motion and shaders to React, Tailwind and HTML. Two kinds of shader stay behind, since a page cannot read its own pixels: those that bend their own layer or what is under it.

## Several agents, one design

```bash
fastpencil -f shop.fig team "Cart=1440x900" "Sign in=1440x900"
```

This makes an area for each agent and prints the line to start it with. An agent that keeps to its area (`edit --in`) cannot change anything outside it, and edits that arrive at once wait their turn, so none is lost.

## Numbers

One MacBook with an M5 Pro, against OpenPencil 0.17.0:

| | FastPencil | OpenPencil |
|---|---|---|
| List the components of a file | 4.8 ms, 6 MB | 654 ms, 304 MB |
| Edit and save | 9.5 ms, 16 MB | 974 ms, 384 MB |
| Frames a second while moving | 120 | 60, the limit of its web view |
| Memory of the window while moving | 243 to 262 MB | 1065 to 1190 MB |

The window's numbers are one run a file. With six agents editing a page of 2,900 layers, panning it kept 117.7 fps. Method and limits: [BENCHMARKS.md](BENCHMARKS.md).

## Skills

`/fastpencil` is the playbook. 18 more cover components, layout, type, color, accessibility, writing, review and the web. Claude Code gets them all; in Codex, `fastpencil` leads to the others. See [the plugin](plugin/fastpencil/README.md).

## What it does not do

Editing by hand, multiplayer over a network, prototypes, SVG import, and making variants or vector paths. The same file opens in OpenPencil for those. It runs on macOS with Apple silicon only.

## Credits and licenses

A fork of [OpenPencil](https://github.com/open-pencil/open-pencil), whose Rust reader of the format it keeps. [MIT](LICENSE), as OpenPencil is. Skills made by others keep their own license, listed in [the plugin](plugin/fastpencil/README.md#licenses). To work on FastPencil, start at [AGENTS.md](AGENTS.md).
