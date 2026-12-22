---
name: add-stacked-animations
description: Animate related elements in sequence as they scroll into view, safe for reduced motion and without JavaScript. Use for staggered reveals of cards, list rows, feature grids or hero lines, storyboarded on a FastPencil canvas.
---

# Stacked reveal on scroll

Sequence should explain hierarchy, not make people wait. Content is **visible by default**; motion is an enhancement that may only hide what has not been seen yet.

Use it for one-time entrances of 3 to 7 related items, not for dashboards, long lists or anything used all day. The durations and easing below are all it needs. Recipes for other motion (menus, dialogs, page changes) come from transitions.dev, installed from https://transitions.dev. For CLI syntax, [fastpencil](../fastpencil/SKILL.md).

## Storyboard on the canvas

The canvas does not animate. Show the states side by side and write the timing in a note.

```text
[Features · start]   [Features]        Note: 400ms, 60ms step,
 cards at 0          cards at rest     rise 12px, ease-out, once
```

```bash
fastpencil -f motion.fig tree "Features" -d 2
fastpencil -f motion.fig edit 'dup "Features" name="Features · start" x=1600'
fastpencil -f motion.fig edit 'set "Features · start/Card 1" opacity=0; set "Features · start/Card 2" opacity=0'
fastpencil -f motion.fig shot "Features · start" -o /tmp/start.png
fastpencil -f motion.fig export "Features" --to html -o build
```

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
- Only `opacity` and `translate`: no layout shift. The last item starts within 360ms.
- Plays once; no replay on scroll back.
- Tested: scroll in, jump to an anchor below, tab into a hidden group, resize, reduced motion.

## Failure cases

- **Content stuck invisible**: caused by hiding in CSS before a script runs. Here only the script arms a group.
- **Group at the very bottom never triggers**: do not add a negative `rootMargin` or a high `threshold`.
- **Children with their own `transition`, `opacity` or `translate`**: wrap them, or the reveal overrides their hover.
- **Framework re-render** drops the attributes: run it from the component's mount hook and disconnect on unmount.
