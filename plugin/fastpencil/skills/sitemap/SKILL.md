---
name: sitemap
description: Map a website's or app's pages and navigation as a tree on a FastPencil canvas. Use for sitemaps, information architecture, navigation audits, redesign planning, or finding orphan and dead-end pages.
---

# Sitemap

Show **how a person gets anywhere**, not every URL. Read [fastpencil](../fastpencil/SKILL.md) for the CLI.

## Collect

In order of trust: the app's router or CMS, `sitemap.xml`, then the rendered navigation (header, footer, in-page links). Record per page: title, path, clicks from home, which menu links it and status (ok, redirect, 404, auth).

```bash
curl -sfL https://example.com/sitemap.xml
```

Collapse repeated templates into one node (`/blog/:slug · 214 pages`). Respect robots rules, rate-limit, stay on the agreed domain, and never submit forms or follow logout or delete links.

## Canvas layout

Columns are depth: home at left, sections next, pages after. Nodes 240x72, column step 320, row step 96. A thin rect is a connector. Marks go in the label: `[auth]`, `[404]`, `[orphan]`.

```text
Home ─┬─ Products ─┬─ Product /p/:id · 86
      │            └─ Compare
      ├─ Pricing
      └─ Help [auth]                          Orphans: /old-promo
```

Draw one node, check it, then duplicate it for the rest.

```bash
fastpencil -f map.fig edit - <<'EOF'
new frame "Sitemap" in "Page 1" x=0 y=0 w=960 h=640 fill=#FFFFFF;
new frame "Home" in @1 x=40 y=40 w=240 h=72 radius=8 fill=#F1F5F9 stroke=#64748B strokeWidth=1 layout=column padding=12 gap=4;
new text "Title" in @2 w=216 text="Home" fontSize=16 fontWeight=600;
new text "Path" in @2 w=216 text="/" fontSize=12;
new rect "Link Home-Products" in @1 x=280 y=75 w=80 h=2 fill=#94A3B8
EOF
fastpencil -f map.fig edit 'dup "Sitemap/Home" name="Products" x=360 y=40'
fastpencil -f map.fig edit 'set "Sitemap/Products/Title" text="Products"; set "Sitemap/Products/Path" text="/products"'
fastpencil -f map.fig shot "Sitemap" -o /tmp/sitemap.png
```

A branch is several rects: a horizontal stub out of the parent, one vertical spine, one stub into each child.

## Quality bar

- Every node has a title and its real path; every page sits under exactly one parent; cross-links are listed, not drawn.
- Global navigation is distinguishable from in-page links.
- Ends with findings: orphans, depth over 3 for key tasks, duplicate labels, dead ends.
- A legend states source, date, crawl limit and what was not visited.

## Failure cases

- **Endless URL spaces** (filters, calendars, pagination): collapse by pattern and cap the crawl.
- **Client-rendered navigation**: raw HTML shows nothing; crawl in a real browser.
- **Auth areas**: draw the boundary; map behind it only with access the user grants.
- **Over 80 nodes**: one frame per section plus an overview, or the shot is unreadable.
