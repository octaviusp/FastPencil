# Tailwind CSS 4

FastPencil writes for Tailwind 4, checked with 4.3.5 (December 2026). Look at the project's version first: version 3 has no `@theme`, and most of this page is wrong for it.

```bash
fastpencil new app.fig
fastpencil -f app.fig edit - <<'END'
token "color/accent" #222222 Dark=#555555
new frame "Button" in "Page 1" layout=row padding="12 20" radius=8 fill=$color/accent hover="y=-2 200ms out"
new text "Label" in "Button" text="Save" fontSize=14 fontWeight=600 fill=#FFFFFF
component "Button"
END
fastpencil -f app.fig export "Button" --to tailwind -o ui      # Button.tsx, and theme.css to import
fastpencil -f app.fig tokens --tailwind > theme.css            # only the theme
```

`theme.css` goes after `@import "tailwindcss"`. Its tokens are variables with a block for each mode, given to Tailwind with `@theme inline`: `bg-accent` follows the mode by itself and needs no `dark:` twin.

## Write it as version 4 does

| Not | But |
| --- | --- |
| `tailwind.config.js`, `@tailwind base` | `@import "tailwindcss"` and `@theme { --color-accent: … }` |
| `bg-gradient-to-r` | `bg-linear-to-r`, `bg-linear-135`, `bg-radial-[at_50%_0%]`, `bg-conic-180`; `/oklch` keeps them vivid |
| `bg-[var(--accent)]` | `bg-accent` from the theme, or `bg-(--accent)` |
| `bg-black bg-opacity-50` | `bg-black/50` |
| `flex-shrink-0`, `overflow-ellipsis` | `shrink-0`, `text-ellipsis` |
| `shadow-sm`, `rounded-sm`, `blur-sm` of version 3 | `shadow-xs`, `rounded-xs`, `blur-xs`: those scales moved by one |
| `ring` for 3 px | `ring-3`: `ring` is 1 px now |
| `!p-4` | `p-4!` |
| `w-[68px]` | `w-17`: any multiple of `--spacing` (4 px) |
| a plugin for container queries | `@container`, `@md:flex`, `@max-md:hidden` |
| a script for an entrance | `starting:opacity-0 transition-opacity` |
| `@layer utilities { .x {} }` | `@utility x { … }` |

- Built in: `perspective-distant` with `transform-3d` and `rotate-x-12`, `inset-shadow-xs`, `inset-ring`, `mask-b-from-60%`, `field-sizing-content`, `not-hover:`, `in-[.open]:`, `**:`, `nth-3:`.
- New in 4.3: utilities for scrollbars, `zoom` and tab size, `@container-size`, and several variants in one `@variant`.
- `hover:` applies only where the device can hover. What must work by touch also needs `active:` or `focus-visible:`.
- `translate`, `scale` and `rotate` are properties of their own. Name what changes: `transition-[translate,box-shadow]`.
- Never build a class from pieces (`bg-${color}`): Tailwind reads the source as text. Map whole names.
- Motion goes under `motion-safe:`, or is undone with `motion-reduce:`.
