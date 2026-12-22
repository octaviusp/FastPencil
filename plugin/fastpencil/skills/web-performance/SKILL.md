---
name: web-performance
description: Make a web page load, respond and scroll fast, from the design to the shipped code. Use when turning a FastPencil export into a real page, or for slow pages, Core Web Vitals, LCP, INP, CLS, images, fonts, bundle size, layout shift, jank or web optimization.
---

# Web performance

Measure, fix the largest cost, measure again the same way. A change with no before and after is a guess.

## Targets

At the 75th percentile of real visits, phone and desktop apart: **LCP ≤ 2.5 s** (main content shown), **INP ≤ 200 ms** (answers to input), **CLS ≤ 0.1** (nothing jumps). Field data decides; Lighthouse on a throttled phone profile, median of 5 runs, is for finding causes. Lab tools do not measure INP: interact with the page while recording a performance trace.

## Decide it in the design

- One main thing in the first screen of the phone, and text rather than a picture where text will do.
- Two font families and the weights you use. Few large blurs and shadows.
- Draw loading, empty and error states at the size of the final content: a skeleton of another height is a layout shift.

```bash
fastpencil -f app.fig find "Title" --type TEXT
fastpencil -f app.fig export "Home" --to html -o out
```

## Fix by symptom

| Symptom | Look at, in order |
| --- | --- |
| Slow first byte | Cache the HTML or render it ahead, a CDN, redirects, slow queries |
| Late LCP | Is the LCP image or text in the HTML, not added by script? Then its priority, its bytes, render-blocking CSS and scripts |
| Things jump | `width` and `height` on images and embeds, space reserved for late content, fallback font metrics |
| Slow to answer | Long tasks on click, too much rendered again, third-party scripts, huge DOM |
| Scroll stutters | Layout read after write in a loop, animating anything but `transform` and `opacity`, big filters |

## Patterns

```html
<!-- The LCP image: found early, never lazy -->
<img src="hero-1200.avif" srcset="hero-600.avif 600w, hero-1200.avif 1200w" sizes="100vw"
     width="1200" height="640" fetchpriority="high" alt="Oak desk by a window">
<!-- Everything below the first screen -->
<img src="lamp.avif" width="400" height="400" loading="lazy" decoding="async" alt="Desk lamp">
<link rel="preload" href="/inter.woff2" as="font" type="font/woff2" crossorigin>
```

```css
@font-face { font-family: Inter; src: url(/inter.woff2) format("woff2"); font-weight: 100 900; font-display: swap; }
.below-fold { content-visibility: auto; contain-intrinsic-size: auto 600px; }
```

- **Images**: AVIF or WebP at the size shown, times the pixel density. Usually the largest saving.
- **Fonts**: self-hosted WOFF2, subset, one preloaded. More on faces and fallbacks in [better-typography](../better-typography/SKILL.md).
- **JavaScript**: send none for what HTML and CSS do. Split by route, import heavy parts on use, `defer` the rest. Check what a dependency weighs before adding it.
- **Input**: paint the response first, then do the work: split long tasks, `await scheduler.yield()` where supported, or a worker.
- **Lists**: page or virtualize long ones; keep find-in-page and keyboard paths working.
- **Caching**: `immutable` and a year for hashed files, revalidation for HTML.
- **Exported code**: replace repeated inline styles with the project's components and [tokens](../component-reuse/SKILL.md), and drop wrappers that do nothing.

## Do not

- Lazy-load the LCP image, preload many files, or hide the page until fonts load.
- Memoize everything before a trace shows wasted renders.
- Trade away focus styles, alt text or zoom for speed.

## Report

Metric, before, after, the number of runs and their spread, device and network, page. Say what you did not measure; a lab gain is not a field gain.
