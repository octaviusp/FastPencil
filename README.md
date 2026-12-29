<p align="center"><img src="assets/banner.png" alt="FastPencil: the design app your agents draw in" width="100%"></p>

**Free, open-source, blazingly fast, agentic-first, parallelizable design app for Mac.** Your agents design in `.fig` files from the command line, as many at once as you like. You watch every layer land, live, on an infinite canvas.

[![Four agents draw FastPencil's own landing page in FastPencil](assets/promo.gif)](https://octaviusp.github.io/FastPencil/#parallel)

*FastPencil designing itself: four AI agents drew the design of [its web page](https://octaviusp.github.io/FastPencil/) at the same time, in 1 min 41 s. Recorded live and sped up, with the real time on the clock. [Watch it with sound](https://octaviusp.github.io/FastPencil/#parallel).*

```bash
git clone --depth 1 https://github.com/octaviusp/FastPencil ~/.fastpencil && ~/.fastpencil/scripts/install.sh
```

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

The file is all they share. Agents change it through the CLI, and so does the app when you drop or paste something. FastPencil sends no design anywhere unless you push it to [a server of your own](#online): there is no account. The app has no AI of its own either: the panel runs the Claude Code or Codex you have, which sends what it reads to its maker, as it does in a terminal. Else the network is used only to fetch a picture whose address you or your agent gave.

## In the window

- **Watch.** White is you, color is an agent. Each has an artist's name, a color, and marks of its own: dots, lines, cells or rings. A layer lands as its agent's marks and turns into the drawing, so you see who draws and how far it is without reading. An edit is drawn layer by layer, even when the agent sent a whole screen at once. **Follow** keeps the work in view, and goes close when one agent works alone. When they work on another page than yours, a line runs around the way there and a note says where, until you go and see. With Reduce Motion on in macOS, nothing moves.
- **Start.** The start screen shows every design of your workspaces, which are named folders, as it looks now. The one an agent is working on comes first, with a bright edge, who it is and what it does. `↵` goes on with the one in the headline; `⌘N` or **New canvas** makes an empty one, ready for your agent.
- **Move.** Scroll or pinch, or hold the space bar and drag. `⇧1` fits everything, `⇧2` what you picked.
- **Find.** `⌘K` searches pages, components, layers and files. Files open in tabs (`⌘1` to `⌘9`).
- **Pick.** Click a screen, and double-click to go inside it. `⇧` click or drag a box for several; `⌘A` picks all.
- **Move.** Drag what is picked, by any of it or by its name, and all of it goes along. `esc` puts it back while you hold it, `⌘Z` after. What auto layout places stays, and says so.
- **Drop and paste.** Drag pictures, GIFs and videos onto the canvas, or paste them, a file or the address of one with `⌘V`. You see where each will go before you let go: in a frame, or as the fill of a shape (`⌥` puts it on top instead). GIFs and videos play in place, muted. `⌘Z` takes back the last thing you did.
- **Highlight.** `H`, or **Highlight** under what you picked, marks up to 100 layers for your agent, as a marker pen would. Then say "round the corners of what I highlighted": no names of pages or layers needed.
- **Play.** Designs are alive: shaders and loops move, and what you point at or press answers as it will in the product. `P` plays a screen alone, from its entrance; `P` again replays it, `Esc` goes back.
- **Take it.** `⌘C` copies a PNG, `⌥⌘C` its React code, and `⇧⌘C` a reference that tells an agent which layer you mean. `⌘E` exports a PNG of each thing you picked.

The agent reads your highlights with `fastpencil highlighted` and works on them with `--highlight`:

```bash
fastpencil edit --highlight 'radius=12'        # every highlighted layer, in whatever file it is
```

It also takes things out from the command line: `fastpencil export` writes React, Tailwind 4, HTML or PNG, one layer or every component at once.

## Claude Code and Codex, beside the canvas

Click the logo of either at the top right (`⌘L`) and say what you want. It opens in the folder of that design, as if you had started it there in a terminal, and you watch it draw.

- **Each design has its own chats**, as tabs: one with Claude Code, one with Codex, or several of each. They are there the next time you open it.
- **It knows what you see**: the page, what you picked, what you highlighted and which variant shows. "Make this calmer" is enough.
- **You see how it goes**: its plan as a list, what it is doing, its hand on the canvas. A layer it names is a link to it. Write while it works and that goes next; `⌘.` stops it.
- Drop a file on the panel or paste a picture to show it something. The terminal button copies the line that goes on with the same conversation there.

**It runs without asking for permission**, with `--dangerously-skip-permissions` or its like in Codex: it can change any file you can. It uses your own program, account and settings. Agents in your own terminal work as always, at the same time.

## Variants

Ask for "three versions of this title". They land in the same place, and a list at the left switches between them: click one, or `↑` `↓`, and the screen changes in place. `Tab` goes to the next list, `V` hides it, `⌘Z` goes back. Exports, pictures and the page online show the one you picked.

```bash
fastpencil -f shop.fig edit 'vary "Home/Hero" "Longer title" note="Recommended"'
fastpencil -f shop.fig variants
```

## A project learns

```text
shop/
  shop.fig
  AGENTS.md              what it is for, its taste, what works, what not to repeat
  .agents/skills/learn   when a task teaches something, how to write it down
```

`fastpencil ws new shop` makes it, and so does your first message in the panel in a workspace that has none, unless its folder is a git repository. Agents read `AGENTS.md` before they design, and add a line when you correct them or pick a variant. It is yours to edit. One that is there already is never touched.

## Online

**Optional**: skip it and your designs stay on your Mac. With a server of your own, press **Push online** or run `fastpencil push`, and the design opens in any browser, drawn on the GPU as on your Mac. Your agent knows how: `/fastpencil:cloud`.

```bash
fastpencil login https://design.example.com     # your server, once; it asks for a key
fastpencil -f shop.fig push                     # prints the address
fastpencil -f shop.fig live                     # or: every edit goes up as it is made
fastpencil -f shop.fig share                    # a link to look, for whoever has no key
fastpencil pull shop                            # a teammate gets the file, and pushes back
```

Two people, or their agents, can change the same design at once. What each changed is brought together layer by layer and property by property. Where both changed the very same thing, `push` stops, shows what each did, and changes nothing until you or your agent say which stays: `push --mine 1:606 --theirs 1:610`. In a `live` design the later one wins.

The server is one program and one folder, for you to run:

```bash
export FASTPENCIL_URL=https://design.example.com FASTPENCIL_ADMIN_KEY=$(openssl rand -hex 32)
docker compose up -d                            # keep the key: you log in with it
fastpencil keys new ana                         # a key for each person or agent: view, edit or admin
```

It speaks plain HTTP on port 8080, for a proxy with a certificate in front. Behind a VPN, `FASTPENCIL_OPEN=1` takes no keys, and `fastpencil setup "Ana" https://design.example.com` is all each person runs. Put your address in `crates/cli/src/server.txt` before you build, and `fastpencil setup` alone will do. `docker compose exec fastpencil fastpencil-server backup /data/backup` copies all it keeps while it runs; take that copy to another machine. What it stores and answers is in [PROTOCOL.md](crates/server/PROTOCOL.md).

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

One MacBook with an M5 Pro, medians:

| | FastPencil | OpenPencil 0.17.0 | |
|---|---|---|---|
| Draw 1,000 layers and save | 62 ms | 950 ms | x15 |
| Change one of them and save | 7.3 ms, 11 MB | 729 ms, 362 MB | x100 |
| List the components of a file | 4.8 ms, 6 MB | 654 ms, 304 MB | x137 |
| Frames a second while moving | 120 | 60, the limit of its web view | x2 |
| Memory of the window while moving | 243 to 262 MB | 1065 to 1190 MB | x4 |

And what you get, next to [pen.dev](https://www.pen.dev/pricing) too, on 2026-12-22:

| | FastPencil | OpenPencil | pen.dev |
|---|---|---|---|
| Price | Free | Free | Free, or from $16 a month |
| Source | Open, MIT | Open, MIT | Closed |
| Days you can design with agents | All | All | 5 a month, all from $16 |
| Agents at once | No set limit | Not stated | 1, 3 or 6, by plan |
| App on disk | 14 MB | 28 MB | 1.2 GB |
| Runs on | Mac, Apple silicon | Mac, Windows, Linux, web | Mac, Windows, Linux |
| Vector paths | No | Yes | Yes |

We did not time pen.dev. Method, spread and limits: [BENCHMARKS.md](BENCHMARKS.md).

## Skills

`/fastpencil` is the playbook. 19 more cover working online, components, layout, type, color, accessibility, writing, review and the web. Claude Code gets them all; in Codex, `fastpencil` leads to the others. See [the plugin](plugin/fastpencil/README.md).

## What it does not do

Editing by hand or in the browser, prototypes, SVG import, vector paths, and variants or properties of a component. The same file opens in OpenPencil for those. It runs on macOS with Apple silicon only.

## Credits and licenses

A fork of [OpenPencil](https://github.com/open-pencil/open-pencil), whose Rust reader of the format it keeps. [MIT](LICENSE), as OpenPencil is. Skills made by others keep their own license, listed in [the plugin](plugin/fastpencil/README.md#licenses). To work on FastPencil, start at [AGENTS.md](AGENTS.md).
