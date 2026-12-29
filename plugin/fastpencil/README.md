# fastpencil

Design expertise for agents working on `.fig` files with FastPencil, a minimal native fork of OpenPencil.

```text
request ─> fastpencil ────────┬─> fastpencil CLI ─> .fig ─> shot (verify)
                              ├─> specialist skill (review, motion, research, design)
                              └─> stock openpencil CLI (what FastPencil does not do)
```

## Inside

| Group | Skills |
| --- | --- |
| Playbook | `fastpencil`, with its pages on craft (four passes that turn a draft into a design, and `measure.py`), effects and Tailwind 4; `component-reuse`; `cloud`, for designs online |
| Review | `better-interface`, `interface-review`, `better-accessibility`, `better-colors`, `better-layout`, `better-typography`, `better-ui`, `better-writing` |
| Motion | `add-stacked-animations` |
| Design and web | `make-website-responsive`, `web-performance`, `sitemap`, `logo-design` |
| Boards | `pr-review`, `competitive-research`, `recruiting-profiles`, `travel-plan` |

Recipes for other motion are not included: they come from transitions.dev, installed from https://transitions.dev.

## Use

`scripts/install.sh`, at the root of the repository, installs it for Claude Code and Codex with the `fastpencil` CLI it needs. `openpencil` is optional, for the variants and properties of components, and vectors.

To try it in Claude Code without installing:

```bash
claude --plugin-dir /path/to/plugin/fastpencil
```

Then ask: "Review the Checkout frame in design.fig".

Check the plugin (inside this repository, or pass `--help-file`):

```bash
python3 -I scripts/check.py
```

## Licenses

| Skills | Source | License |
| --- | --- | --- |
| `better-*`, `interface-review` | [jakubkrehel/skills](https://github.com/jakubkrehel/skills) | MIT, `LICENSE` in each folder |
| All other skills and scripts | This plugin | MIT, the [license of FastPencil](https://github.com/octaviusp/FastPencil/blob/HEAD/LICENSE) |

Changes to third-party text are recorded in each `ATTRIBUTION.md`.
