//! A layer as text: a proportional box wireframe, and the facts that drew it.
//!
//! Terminal cells are about twice as tall as wide, so rows cover twice the distance of columns.
//! Columns are to scale; rows follow the design's own edges, so no two borders collide.

use crate::page::{Blend, Effect, Kind, Node, Page, Paint, Place, Rgba, Sizing};
use crate::tokens::number;

const MIN_WIDTH: usize = 24;
const MAX_ROWS: usize = 60;
/// Heights closer than this, in design units, share a row.
const EDGE_SLACK: f64 = 3.0;
/// The most rows an empty stretch takes.
const LONGEST_GAP: usize = 3;
/// A layer shorter than this is a rule or a dot, drawn on one row.
const SHAPE_HEIGHT: f64 = 6.0;
/// Width over height of a terminal cell, inverted.
const CELL_ASPECT: f64 = 2.1;

struct Grid {
    cells: Vec<char>,
    width: usize,
    rows: usize,
}

/// A rectangle in cells, both corners inside it.
#[derive(Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Grid {
    fn new(width: usize, rows: usize) -> Self {
        Self { cells: vec![' '; width * rows], width, rows }
    }

    fn put(&mut self, x: usize, y: usize, glyph: char) {
        if x < self.width && y < self.rows {
            self.cells[y * self.width + x] = glyph;
        }
    }

    fn get(&self, x: usize, y: usize) -> char {
        self.cells.get(y * self.width + x).copied().unwrap_or(' ')
    }

    /// Writes `text` from `x`, cut with an ellipsis where it would pass `end`.
    fn write(&mut self, x: usize, y: usize, end: usize, text: &str) {
        let room = end.min(self.width).saturating_sub(x);
        let cut = text.chars().count() > room;
        for (at, glyph) in text.chars().take(room).enumerate() {
            self.put(x + at, y, if cut && at + 1 == room { '…' } else { glyph });
        }
    }

    fn frame(&mut self, area: Area, rounded: bool) {
        let [top_left, top_right, bottom_right, bottom_left] = if rounded { ['╭', '╮', '╯', '╰'] } else { ['┌', '┐', '┘', '└'] };
        for x in area.left + 1..area.right {
            self.put(x, area.top, '─');
            self.put(x, area.bottom, '─');
        }
        for y in area.top + 1..area.bottom {
            self.put(area.left, y, '│');
            self.put(area.right, y, '│');
        }
        self.put(area.left, area.top, top_left);
        self.put(area.right, area.top, top_right);
        self.put(area.right, area.bottom, bottom_right);
        self.put(area.left, area.bottom, bottom_left);
    }

    fn render(&self) -> String {
        let mut out = String::with_capacity(self.cells.len() * 3);
        for row in self.cells.chunks(self.width) {
            let line: String = row.iter().collect();
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }
}

fn middle(area: Area) -> usize {
    (area.top + area.bottom) / 2
}

/// Whether a layer shows as a box of its own. Layout wrappers paint nothing: drawing them would
/// box every row twice.
fn outlined(node: &Node) -> bool {
    let painted = !node.fills.is_empty() || node.stroke.is_some() || !node.effects.is_empty();
    painted || matches!(node.kind, Kind::Instance | Kind::Component | Kind::ComponentSet)
}

/// A node's bounding box from the drawn node's top left, in design units.
fn bounds(page: &Page, at: u32, origin: (f64, f64)) -> (f64, f64, f64, f64) {
    let node = &page.nodes[at as usize];
    let rect = node.world.transform_rect_bbox(kurbo::Rect::new(0.0, 0.0, f64::from(node.w), f64::from(node.h)));
    (rect.x0 - origin.0, rect.y0 - origin.1, rect.width(), rect.height())
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to the grid before the cast")]
fn cell(value: f64, last: usize) -> usize {
    value.round().clamp(0.0, last as f64) as usize
}

/// One layer to draw, with its box from the drawn layer's top left.
struct Mark {
    at: u32,
    bounds: (f64, f64, f64, f64),
}

/// The visible layers down to `depth` levels below the root. A vector's parts are one drawing,
/// and layers outside the root are not part of its picture.
fn marks(page: &Page, root: u32, depth: u16) -> Vec<Mark> {
    let node = &page.nodes[root as usize];
    let frame = node.world.transform_rect_bbox(kurbo::Rect::new(0.0, 0.0, f64::from(node.w), f64::from(node.h)));
    let mut marks = Vec::new();
    let mut at = root;
    while at < node.end {
        let layer = &page.nodes[at as usize];
        if !layer.visible && at != root {
            at = layer.end;
            continue;
        }
        let bounds = bounds(page, at, (frame.x0, frame.y0));
        let (x, y, w, h) = bounds;
        if at == root || (x < frame.width() && y < frame.height() && x + w > 0.0 && y + h > 0.0) {
            marks.push(Mark { at, bounds });
        }
        at = if layer.kind == Kind::Vector || layer.depth - node.depth >= depth { layer.end } else { at + 1 };
    }
    marks
}

/// The design heights that need a row of their own.
fn edges(page: &Page, marks: &[Mark]) -> Vec<f64> {
    let mut edges = Vec::new();
    for mark in marks {
        let (_, y, _, h) = mark.bounds;
        match &page.nodes[mark.at as usize].text {
            Some(text) => {
                let lines = text.chars.lines().count().max(1);
                edges.extend((0..lines).map(|line| y + h * (line as f64 + 0.5) / lines as f64));
            }
            None if h < SHAPE_HEIGHT => edges.push(y + h / 2.0),
            None if mark.at == marks[0].at || outlined(&page.nodes[mark.at as usize]) => edges.extend([y, y + h]),
            None => {}
        }
    }
    edges.sort_by(f64::total_cmp);
    edges
}

/// Rows proportional to height, except that distinct edges never share a row and empty stretches
/// are cut short: a wireframe is read, not measured.
struct Rows(Vec<(f64, usize)>);

impl Rows {
    fn new(edges: &[f64], scale: f64) -> Self {
        let mut rows: Vec<(f64, usize)> = Vec::new();
        for &edge in edges {
            match rows.last() {
                None => rows.push((edge, 0)),
                Some(&(last, row)) if edge - last >= EDGE_SLACK => {
                    let apart = cell((edge - last) * scale, LONGEST_GAP).max(1);
                    rows.push((edge, row + apart));
                }
                Some(_) => {}
            }
        }
        Self(rows)
    }

    fn count(&self) -> usize {
        self.0.last().map_or(1, |&(_, row)| row + 1)
    }

    /// The row of the edge at or just before a height.
    fn of(&self, y: f64) -> usize {
        let after = self.0.partition_point(|&(edge, _)| edge <= y + 0.01);
        self.0.get(after.saturating_sub(1)).map_or(0, |&(_, row)| row)
    }
}

struct Scale {
    x: f64,
    width: usize,
    rows: Rows,
}

impl Scale {
    fn area(&self, (x, y, w, h): (f64, f64, f64, f64), flat: bool) -> Area {
        let (top, bottom) = if flat { (y + h / 2.0, y + h / 2.0) } else { (y, y + h) };
        Area {
            left: cell(x * self.x, self.width - 1),
            top: self.rows.of(top),
            right: cell((x + w) * self.x, self.width - 1),
            bottom: self.rows.of(bottom),
        }
    }
}

fn draw_text(grid: &mut Grid, area: Area, scale: &Scale, mark: &Mark, node: &Node, clip_right: usize) {
    let Some(text) = &node.text else { return };
    let (_, top, _, height) = mark.bounds;
    let lines = text.chars.lines().count().max(1);
    for (number, line) in text.chars.lines().enumerate() {
        let y = scale.rows.of(top + height * (number as f64 + 0.5) / lines as f64);
        let length = line.chars().count();
        let room = area.right - area.left + 1;
        let x = match text.align {
            crate::page::TextAlign::Center => area.left + room.saturating_sub(length) / 2,
            crate::page::TextAlign::Right => (area.right + 1).saturating_sub(length).max(area.left),
            crate::page::TextAlign::Left => area.left,
        };
        // Skip past a border drawn where the text would start.
        let x = if matches!(grid.get(x, y), '│') { x + 1 } else { x };
        // A label may run past its own narrow box, but not over a border or another label.
        let free = (x..clip_right).find(|&at| grid.get(at, y) != ' ').unwrap_or(clip_right);
        grid.write(x, y, free, line);
    }
}

/// The wireframe of a layer and everything visible inside it, at most `limit` columns wide.
pub fn wireframe(page: &Page, root: u32, limit: usize) -> String {
    let node = &page.nodes[root as usize];
    let limit = limit.max(MIN_WIDTH);
    let w = f64::from(node.w).max(1.0);
    // Columns follow the terminal but never stretch a small layer past one cell per 4 units.
    let width = cell((w / 4.0).clamp(MIN_WIDTH as f64, limit as f64), limit).max(MIN_WIDTH);
    let x = (width - 1) as f64 / w;
    // Detail is dropped, deepest first, until the drawing fits a screen or two.
    let mut depth = 8;
    let (marks, rows) = loop {
        let marks = marks(page, root, depth);
        let rows = Rows::new(&edges(page, &marks), x / CELL_ASPECT);
        if rows.count() <= MAX_ROWS || depth == 1 {
            break (marks, rows);
        }
        depth -= 1;
    };
    let scale = Scale { x, width, rows };
    let mut grid = Grid::new(width, scale.rows.count());
    // The right edge text may reach inside each box, by node.
    let mut limits = vec![width; (node.end - root) as usize];
    for mark in &marks {
        let at = mark.at;
        let layer = &page.nodes[at as usize];
        let clip = if at == root { width } else { limits[(layer.parent - root) as usize] };
        limits[(at - root) as usize] = clip;
        let flat = layer.text.is_none() && mark.bounds.3 < SHAPE_HEIGHT;
        let area = scale.area(mark.bounds, flat);
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        match layer.kind {
            Kind::Text => draw_text(&mut grid, area, &scale, mark, layer, clip),
            Kind::Vector | Kind::Ellipse if w < 6 || h < 2 => grid.put(area.left, middle(area), '●'),
            _ if at != root && !outlined(layer) => {}
            _ if w >= 3 && h >= 1 => {
                grid.frame(area, layer.radii.iter().any(|&r| r > 0.0));
                let labelled = at == root || matches!(layer.kind, Kind::Instance | Kind::Component | Kind::ComponentSet);
                if labelled && w >= 8 {
                    grid.write(area.left + 2, area.top, area.right - 1, &format!(" {} ", layer.name));
                }
                limits[(at - root) as usize] = area.right;
            }
            _ if w >= 3 => (area.left..=area.right).for_each(|x| grid.put(x, middle(area), '▭')),
            _ => grid.put(area.left, middle(area), '▪'),
        }
    }
    grid.render()
}

pub fn hex(color: Rgba) -> String {
    crate::tokens::color(&open_pencil_scene_graph::variables::Color {
        r: f64::from(color[0]),
        g: f64::from(color[1]),
        b: f64::from(color[2]),
        a: f64::from(color[3]),
    })
}

fn paint(paint: &Paint) -> String {
    match paint {
        Paint::Blend(blend, paint) => format!("{} {}", self::paint(paint), blend.css()),
        Paint::Shader(shader) => format!("shader {}", shader.name),
        Paint::Solid(color) => hex(*color),
        Paint::Gradient { kind, stops, .. } => {
            let colors: Vec<String> = stops.iter().map(|(_, color)| hex(*color)).collect();
            format!("{kind:?} gradient {}", colors.join(" → ")).to_lowercase()
        }
        Paint::Image { hash, fit, video, .. } => format!("{} {} ({fit:?})", if *video { "video" } else { "image" }, &hash[..hash.len().min(8)]),
    }
}

fn paint_list(node: &Node, paints: &[Paint], property: &str) -> String {
    let list: Vec<String> = paints.iter().map(paint).collect();
    match node.var(property) {
        Some(variable) => format!("{} ({variable})", list.join(", ")),
        None => list.join(", "),
    }
}

fn place(place: Place) -> &'static str {
    match place {
        Place::Start => "start",
        Place::Center => "center",
        Place::End => "end",
        Place::Between => "space-between",
        Place::Stretch => "stretch",
        Place::Baseline => "baseline",
    }
}

fn padding([top, right, bottom, left]: [f32; 4]) -> String {
    let n = |v: f32| number(f64::from(v));
    if top == bottom && left == right {
        if top == left { n(top) } else { format!("{} {}", n(top), n(left)) }
    } else {
        format!("{} {} {} {}", n(top), n(right), n(bottom), n(left))
    }
}

/// A layer's properties as `(name, value)` rows, only the ones it sets.
pub fn properties(node: &Node) -> Vec<(&'static str, String)> {
    let n = |v: f32| number(f64::from(v));
    let bound = |value: String, property: &str| match node.var(property) {
        Some(variable) => format!("{value} ({variable})"),
        None => value,
    };
    let mut rows = vec![("size", format!("{}×{}", n(node.w), n(node.h))), ("at", format!("{}, {}", n(node.x()), n(node.y())))];
    if let Some(layout) = &node.layout {
        let direction = if layout.column { "column" } else { "row" };
        let wrap = if layout.wrap { " wrap" } else { "" };
        let gap = bound(n(layout.gap), "itemSpacing");
        let pad = bound(padding(layout.padding), "paddingLeft");
        let line = format!("{direction}{wrap}  gap {gap}  padding {pad}  align {}  justify {}", place(layout.align), place(layout.justify));
        rows.push(("layout", line));
    }
    if node.sizing != [Sizing::Fixed; 2] {
        rows.push(("sizing", format!("{:?} × {:?}", node.sizing[0], node.sizing[1]).to_lowercase()));
    }
    if node.absolute {
        rows.push(("position", "absolute".into()));
    }
    if !node.fills.is_empty() {
        rows.push(("fill", paint_list(node, &node.fills, "fill")));
    }
    for effect in &node.effects {
        rows.push(match effect {
            Effect::Shadow { inner, color, x, y, blur, spread } => ("shadow", format!("{}{} {} {} {} {}", if *inner { "inset " } else { "" }, n(*x), n(*y), n(*blur), n(*spread), hex(*color))),
            Effect::Blur { backdrop, radius } => (if *backdrop { "backdrop" } else { "blur" }, n(*radius / 2.0)),
        });
    }
    if node.blend != Blend::Normal {
        rows.push(("blend", node.blend.css().into()));
    }
    rows.extend(node.said.iter().map(|(key, text)| (*key, text.clone())));
    rows.extend(node.variant.iter().map(|mark| ("variant", format!("{} of {}", mark.option, mark.title))));
    if let Some(stroke) = &node.stroke {
        let line = format!("{}  {}px {:?}", paint_list(node, &stroke.paints, "stroke"), n(stroke.weights[0]), stroke.align);
        rows.push(("stroke", line.to_lowercase()));
    }
    if node.radii.iter().any(|&r| r > 0.0) && node.kind != Kind::Ellipse {
        let [a, b, c, d] = node.radii;
        let value = if a == b && b == c && c == d { n(a) } else { format!("{} {} {} {}", n(a), n(b), n(c), n(d)) };
        rows.push(("radius", bound(bound(value, "cornerRadius"), "topLeftRadius")));
    }
    if let Some(text) = &node.text {
        rows.push(("text", format!("{:?}", text.chars)));
        let style = &text.style;
        let size = bound(n(style.size), "fontSize");
        let height = style.line_height.map_or_else(String::new, |h| format!(" / {}", n(h)));
        rows.push(("font", format!("{} {} {size}{height}", style.family, style.weight)));
    }
    if node.opacity < 1.0 {
        rows.push(("opacity", n(node.opacity)));
    }
    if !node.effects.is_empty() {
        rows.push(("effects", node.effects.len().to_string()));
    }
    if !node.visible {
        rows.push(("visible", "false".into()));
    }
    rows
}
