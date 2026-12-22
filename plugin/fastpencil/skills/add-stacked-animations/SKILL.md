---
name: add-stacked-animations
description: Animate related elements in sequence as they scroll into view, safe for reduced motion and without JavaScript. Use for staggered reveals of cards, list rows, feature grids or hero lines, played first on a FastPencil canvas.
---

# Stacked reveal on scroll

Sequence should explain hierarchy, not make people wait. Content is **visible by default**; motion is an enhancement that may only hide what has not been seen yet.

Use it for one-time entrances of 3 to 7 related items, not for dashboards, long lists or anything used all day. The rise, times and curve below are one sober example: what arrives, from where and in what order should come from what the content is (a turn, a wipe, a change of weight or color do as well). Recipes for other motion (menus, dialogs, page changes) come from transitions.dev, installed from https://transitions.dev. For CLI syntax, [fastpencil](../fastpencil/SKILL.md).

## Play it on the canvas

`enter` with a `stagger` on the group gives the motion to its children, one after another. The person presses `P` on it in the viewer; `--film` shows you all of it in one picture. Agree on the timing here, then write the code with the same numbers.

```bash
fastpencil -f motion.fig tree "Features" -d 2
fastpencil -f motion.fig edit -o /tmp/reveal.png --film 6 'set "Features" enter="opacity=0 y=12 400ms bezier(.22,1,.36,1) stagger=60ms"'
fastpencil -f motion.fig export "Features" --to html -o build
```

The export plays it when the page loads. For what lies further down, the code below plays it when it is scrolled to: use it in place of the exported `animation`, not on top.

## Code

Mark the group with `data-stack`; its direct children animate. Run the script after the markup (module script or end of body).

```css
@media screen and (prefers-reduced-motion: no-preference) {
  [data-stack="armed"] > * { opacity: 0; translate: 0 12px; }
  [data-stack="in"] > * {
    transition: opacity 400ms cubic-bezier(.22, 1, .36, 1), translate 400ms cubic-bezier(.22, 1, .36, 1);
    transition-delay: calc(var(--i) * 60ms);
  }
  [data-stack="armed"]:focus-within > * { opacity: 1; translate: none; }
}
```

```js
if (matchMedia('(prefers-reduced-motion: no-preference)').matches && 'IntersectionObserver' in window) {
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue
      target.dataset.stack = 'in'
      seen.unobserve(target)
    }
  })
  for (const group of document.querySelectorAll('[data-stack]')) {
    if (group.getBoundingClientRect().top < innerHeight) continue // already on screen or above: never hide it
    ;[...group.children].forEach((child, i) => child.style.setProperty('--i', Math.min(i, 6)))
    group.dataset.stack = 'armed'
    seen.observe(group)
  }
}
```

## Quality bar

- Readable with JavaScript off, with reduced motion and when printed.
- Nothing that shifts the layout: `opacity`, `translate`, `rotate`, `scale`, `clip-path` do not. The last item starts within 360ms.
- Plays once; no replay on scroll back.
- Tested: scroll in, jump to an anchor below, tab into a hidden group, resize, reduced motion.

## Failure cases

- **Content stuck invisible**: caused by hiding in CSS before a script runs. Here only the script arms a group.
- **Group at the very bottom never triggers**: do not add a negative `rootMargin` or a high `threshold`.
- **Children with their own `transition`, `opacity` or `translate`**: wrap them, or the reveal overrides their hover.
- **Framework re-render** drops the attributes: run it from the component's mount hook and disconnect on unmount.
