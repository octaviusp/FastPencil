# FastPencil for agents

A CLI with which agents design in `.fig` files, and a native viewer where a person watches them. To design, read
`plugin/fastpencil/skills/fastpencil/SKILL.md`. This page is for changing FastPencil itself.

- A new ability goes in the CLI. The app only gets what helps a person watch, find and take things.
- Change `crates/cli/src/help.txt` with the command it describes, then the skills that use it.
- Never stop a FastPencil window you did not open: a person is using it.

## The Zen of FastPencil

- Agent first.
- Canvas first.
- Few menus.
- Understood without a manual.
- Ultra fast.
- Made for many agents at once.
- The person sees the work as it happens.
- 120 fps.
- Low memory, CPU and disk.

## Where things are

| Path | Holds |
|---|---|
| `crates/fig`, `crates/scene-graph` | Upstream's reader. Keep it mergeable: no changes here, but for `parse_canvas`, which unpacks its two chunks at once |
| `crates/core/src/file.rs`, `kiwi.rs` | Open, patch and save a `.fig` |
| `crates/core/src/edit.rs`, `edit/` | The edit language, auto layout, instances that follow components. `edit/ops/`: a file for each kind of op. `edit/ops/follow.rs`: saved values that follow a token |
| `crates/core/src/page.rs`, `scene.rs` | A page resolved, then as GPU primitives |
| `crates/core/src/gradient.rs`, `acts.rs` | What fills, `hover`, `press`, `enter` and `loop` say, read and written |
| `crates/core/src/rig.rs` | Where each layer lies and how it looks at a moment: pure, the same in the window, a shot and a film |
| `crates/core/src/shader.rs`, `shaders/` | GLSL turned into Metal line by line, and the 29 programs that come with it |
| `crates/core/src/workspace.rs` | Named folders of designs, for the CLI and the app |
| `crates/core/src/lint.rs`, `edit/ops/meant.rs` | What shows wrong in a design, and the words of other tools that errors translate |
| `crates/core/src/media.rs` | What a picture, GIF or video is and how large, by its first bytes; downloads |
| `crates/core/src/edit/merge.rs` | Two versions of a design made from one, brought together by record and field |
| `crates/core/src/pack.rs`, `life.rs` | A page ready to draw elsewhere, as the browser gets it, and how far what moves in it has gone |
| `crates/core/src/online.rs` | Which designs here are also on a server, and the keys: files of this Mac |
| `crates/cli/src/online.rs`, `cloud.rs` | Push, pull, live, share and keys; HTTP by the system's curl |
| `crates/cli/src/sync.rs`, `server.txt` | `setup`, which asks a person's name once, and `sync`, which brings the workspaces. The file has the server this copy of FastPencil is for: empty in one for everybody |
| `crates/cli/src/clash.rs` | Conflicts of a push: said, decided, and remembered until they are |
| `crates/server` | The server: one program, one folder. `PROTOCOL.md` is the contract with the CLI and the browser |
| `crates/web` | The viewer in the browser: WebGL2, and the core's life and poses as WASM |
| `crates/app/src/online.rs` | The button that pushes, by the CLI, and what follows a live design |
| `crates/core/src/variants.rs`, `edit/ops/variants.rs` | The versions of a layer and which one shows; `vary` and `pick` |
| `crates/core/src/project.rs`, `project/` | `AGENTS.md` and the skill that keeps it, written beside the first design of a workspace |
| `crates/core/src/live.rs` | Tells the viewer who works where |
| `crates/core/src/highlight.rs`, `cli/src/marked.rs` | What the person highlighted: a list the window writes and `--highlight` reads |
| `crates/core/src/{components,tokens,select,ascii,code}*` | What the CLI reads and generates. `code/tailwind.rs` turns declarations into classes, `code/cascade.rs` sees that the right one wins; `code/motion.rs`, `paints.rs` and `shaders.rs` take the effects along, with `runtime.js` in the browser |
| `crates/cli` | Arguments, teams, output. `src/help.txt` is the contract |
| `crates/app` | The Metal viewer. `viewer.rs` is state, `paint.rs` a frame, `window.rs` AppKit |
| `crates/app/src/stage.rs`, `program.metal` | Draws a page: layers drawn apart, what is behind glass, blends, and programs compiled off the main thread |
| `crates/app/src/life.rs` | What moves on the page shown: how far each hover, press, entrance and loop has gone |
| `crates/app/src/crew.rs`, `motion.rs`, `bell.rs` | The agents on screen, edits animated as they land, and what wakes the app when an agent works |
| `crates/app/src/agent/` | Claude Code and Codex in the panel. `claude.rs` and `codex.rs` turn what each prints into one `Said`; `run.rs` is a turn as a process, `chat.rs` what was said and is kept, `prose.rs` its text in lines, `draw.rs` the panel |
| `crates/app/src/viewer/talk.rs`, `options.rs`, `variants.rs` | What the person does in the panel, and with the list of variants |
| `crates/app/src/reader.rs`, `doc.rs` | Changed files read on a thread of their own, and the page a tab shows |
| `crates/app/src/intake.rs`, `carry.rs`, `viewer/hands.rs`, `over.rs` | What the person does by hand: things dropped and pasted, and layers moved. A layer in the hand has a pose of its own (`Doc::lift`) and the file is written once, when it is let go |
| `crates/app/src/play.rs` | GIFs and videos that play while in view, each on a thread of its own |
| `crates/app/src/work.rs` | The agents on the canvas: marks, the front that uncovers a layer, tags and cursors |
| `crates/app/src/away.rs` | What tells of work on another page than the one shown, until the person sees it |
| `crates/app/src/start.rs`, `hero.rs`, `hero.metal` | The start screen, and its pencil and land: compiled when first shown, let go of off that screen, at rest after 2 s |
| `crates/app/src/home.rs`, `thumbs.rs` | The designs of the start screen, and their pictures, drawn on a thread of their own |
| `plugin/fastpencil` | Skills. Their commands are checked against `help.txt` |
| `fixtures` | Designs the tests run on |
| `docs` | The web page, served by GitHub Pages from `main`. `assets/icon.svg` is the icon; `FastPencil.icns` and `docs/favicon.svg` follow it |
| `scripts` | `install.sh` for a person, `bundle.sh` makes the app, `bench.py` compares with OpenPencil |

## Invariants

- An edit changes only the fields it names. Unknown fields and other entries are copied as bytes.
- Every op of a script applies or none does. Saves write beside the file, then rename.
- The app changes a design only for what a person drops, pastes, picks among variants or takes back, through the core's own edit and under the
  same lock. Else it makes empty ones, under a name that is free, and workspaces. The CLI holds the folder's lock from its read to its write. `edit --all` runs the script in every file before it saves any, and locks folders in
  sorted order. The workspace list has its own lock.
- An edit that would leave a component inside itself, or remove one still shown, fails.
- `edit --in <area>` changes nothing outside the area, whatever the script names.
- A token or mode change saves again only the bound layers whose value changed: records outside copies hold the resolved value, copies resolve colors on read.
- What a command prints as an id names one layer. Inside a copy that is `Page::address`, never the bare record id.
- A change of looks (fill, opacity, name) moves nothing. A test checks it in every fixture.
- A pan or zoom changes a uniform and the marks; it never rebuilds the page or the panels.
- Nothing is drawn while nothing changes.
- The page is the file's last version the moment it is read; only its showing is paced (`crew::plan`, at most 8 s an
  edit). What is left when the next edit comes is hurried, so the window never falls behind.
- The CLI links only libSystem and libiconv. `coretext.rs` loads CoreText at its first call.
- A script that fails leaves the file byte for byte as it was, and its error names each op at fault and what to write instead.
- Work in a temporary folder is shown in the app only when a person opens it.
- `live.rs` writes who works where to one small file on this Mac, and the app reads it. It is news, not data: a
  design is whole without it.
- What is highlighted is not in the design: it is a list on this Mac, 100 layers a file at most. Only a person clears it, or
  `highlighted clear`.
- A picture is stored as it came, once per design, by the SHA-1 of its bytes. Nothing is decoded in the CLI.
- Nothing a frame under way reads is written again: buffers and the table of textures are new when they change. Else the
  GPU faults, and macOS then ignores every later frame of the window. `--bench` tells the frames refused.
- What moves (videos, lights) stops when nobody sees the window, and with Reduce Motion on.
- An act changes a pose, a few numbers a layer: a frame of motion rebuilds no scene, and at rest nothing is drawn.
- A shader is compiled and drawn once, in a process of its own, before its design is saved. In the window, one that
  stops the GPU is let go of and the page goes on without it.
- Effects are kept as they were written, in plugin data of the layer, beside what other editors read of them: a file
  still opens in OpenPencil.
- White is the person, color is an agent, and each agent has marks of its own (dots, lines, cells, rings), so that who draws
  is seen without reading. What still shows marks is not drawn yet. The signal lime means that something is live.
- No AI or telemetry in the app or the CLI. The panel starts the person's own `claude` or `codex`, only when they send something,
  in the folder of the design. What they write goes by standard input: never in a command line or a log.
- An agent of the panel is a process group: stop, closing its chat and quitting end all it started, and `run::guard`
  does when the app crashes. In tests it is a stand-in,
  never the real one (`Talk::default`). `FASTPENCIL_CLAUDE` and `FASTPENCIL_CODEX` name other programs, for `--ui`.
- A line of an agent's stream that nobody knows is passed over: their formats grow. A new agent is a variant of `Host` and a file.
- What was said is kept in `chats/` of the config folder, for this person alone (0600), and never beside the design.
- Variants are layers: one shows and the rest are hidden, with a mark in plugin data. Any other editor opens the file. `AGENTS.md` of a
  project is written once and never over one that is there.
- With no server, neither the app nor `setup` speaks of being online.
- The network is used only for an address given in `src=` or pasted, and for the
  server the person logged in to: by `push`, `pull`, `share`, `online`, `keys`, and by `live` for a design they made live.
- An edit never waits for the network. Offline all goes on, and the next push takes it.
- The server never reads a design: it keeps blobs by their SHA-256 and which make each version. It runs on Linux, where
  there is no CoreText, so the CLI sends every page ready to draw.
- A push that is not based on the latest version is refused, merged here and sent again. Where both
  changed the same property, or one removed what the other changed, nothing changes until `--mine` or `--theirs` says
  which stays; only a live design takes the later one. The base of a design is written after it, never before.
- Who made something online is the name given in `setup`. The CLI sends it by itself: an agent never has to know it, and
  no other command asks for it.
- `sync` writes over no design that was changed here: that is for `push`.
- An open server (`FASTPENCIL_OPEN=1`) takes the word of whoever reaches it. It answers only under its own address, and a
  write from another page is refused.
- A key is never in a command line, a log or an error. It goes over https, or http to this Mac alone.
- New layers of a design that is online are numbered in a range of its copy, so two copies never give one id.

## Checks

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
cargo build --release
python3 -I plugin/fastpencil/scripts/check.py
python3 -I plugin/fastpencil/scripts/try.py target/release/fastpencil
python3 -I scripts/try-online.py target/release                  # two people and a real server, 10 s
crates/web/build.sh && node crates/web/tests/online.mjs target/release a.fig                     # the page on it
node crates/web/tests/before.mjs target/release                    # a browser that still has OpenPencil
node crates/web/tests/page.mjs                                   # every state of the page; it says how to start
target/release/fastpencil-app --ui file.fig out.png "click 600 400; key cmd+k; type button"   # no window
target/release/fastpencil-app --bench file.fig 8                                                # a window
```

`scripts/install.sh` is tested with `HOME` set to an empty folder (keep `RUSTUP_HOME` and `CARGO_HOME`): twice, then
`--uninstall`. `scripts/bundle.sh` writes `dist/`, or the folder given.

Look at the PNG of any change to the interface. Steps are listed in `crates/app/src/script.rs`.

## Aprendizajes del proyecto

Skill [`aprendizajes`](.agents/skills/aprendizajes/SKILL.md). Leer la referencia que corresponda antes de trabajar:

- [Patrones](.agents/skills/aprendizajes/references/PATRONES.md): al diseñar o reestructurar código, o repartir trabajo entre agentes
- [Errores](.agents/skills/aprendizajes/references/ERRORES.md): al depurar o tocar edición, guardado o variables
- [Optimización](.agents/skills/aprendizajes/references/OPTIMIZACION.md): al mejorar velocidad, memoria o costo
- [Técnicas](.agents/skills/aprendizajes/references/TECNICAS.md): al implementar, probar o medir
