//! Auto layout, run only where something changed: a layer's parent arranges its children, and
//! the change climbs while it alters a size.

use std::collections::HashMap;

use kurbo::{Affine, Rect};

use super::{Fields, transform, vector};
use crate::page::{Kind, Layout, NONE, Page, Pin, Place, Sizing};
use crate::scene::lay_out;

/// Differences below this are rounding.
const SAME: f32 = 0.01;

pub fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= SAME
}

pub fn sizes(page: &Page) -> Vec<(Affine, f32, f32)> {
    page.nodes.iter().map(|node| (node.local, node.w, node.h)).collect()
}

/// The layers whose place or size differs from `before`, and the fields that say so.
pub fn changed(page: &Page, before: &[(Affine, f32, f32)]) -> Vec<(u32, Fields)> {
    let mut found = Vec::new();
    for (at, (node, &(local, w, h))) in page.nodes.iter().zip(before).enumerate() {
        let mut fields = Fields::new();
        if (node.w - w).abs() > SAME || (node.h - h).abs() > SAME {
            fields.push(("size", Some(vector(node.w, node.h))));
            if node.kind == Kind::Vector {
                // Saved outlines are of the old size; the vector network scales.
                fields.extend([("fillGeometry", None), ("strokeGeometry", None)]);
            }
            if node.kind == Kind::Text {
                fields.push(("derivedTextData", None));
            }
        }
        let moved = (node.local.translation() - local.translation()).hypot();
        if moved > f64::from(SAME) {
            fields.push(("transform", Some(transform(node.local))));
        }
        if !fields.is_empty() {
            found.push((at as u32, fields));
        }
    }
    found
}

/// Lays out what a change to `node` can move: the layer itself, then each parent in turn.
/// `held` is what each group held when its box was last right.
pub fn settle(page: &mut Page, node: u32, held: &mut HashMap<u32, Rect>) {
    let whole = page.nodes[node as usize].kind == Kind::Instance;
    if whole {
        // Its component changed, or was swapped: every layer in it may have.
        for at in (node + 1..page.nodes[node as usize].end).rev() {
            fit(page, at);
            arrange(page, at);
        }
    }
    fit(page, node);
    arrange(page, node);
    if page.nodes[node as usize].kind == Kind::Group {
        regroup(page, node, held);
    }
    let mut at = page.nodes[node as usize].parent;
    let mut first = true;
    while at != NONE {
        let size = (page.nodes[at as usize].w, page.nodes[at as usize].h);
        match page.nodes[at as usize].kind {
            Kind::Group => regroup(page, at, held),
            _ if page.nodes[at as usize].layout.is_some() => arrange(page, at),
            _ => break,
        }
        let same = size == (page.nodes[at as usize].w, page.nodes[at as usize].h);
        if same && !first {
            break;
        }
        first = false;
        at = page.nodes[at as usize].parent;
    }
}

/// Measures a text unless the file still holds the size and letters it was saved with: those
/// come from the program that made it, and a change elsewhere must not replace them.
fn fit(page: &mut Page, node: u32) {
    if page.nodes[node as usize].text.as_ref().is_some_and(|text| text.saved.is_empty()) {
        measure(page, node);
    }
}

/// Fits a text's box to its letters along the sides that hug them.
fn measure(page: &mut Page, node: u32) {
    let node = &mut page.nodes[node as usize];
    let Some(text) = node.text.as_mut().filter(|text| text.hug_height) else { return };
    let laid = lay_out(text, node.w);
    if text.hug_width {
        node.w = (laid.width.ceil() as f32).max(1.0);
    }
    node.h = laid.height.ceil() as f32;
}

fn side(page: &Page, node: u32, axis: usize) -> f32 {
    let node = &page.nodes[node as usize];
    if axis == 0 { node.w } else { node.h }
}

fn set_side(page: &mut Page, node: u32, axis: usize, value: f32) {
    let node = &mut page.nodes[node as usize];
    *(if axis == 0 { &mut node.w } else { &mut node.h }) = value;
}

/// Gives a layer a size from outside and lets what is in it respond.
pub fn resize(page: &mut Page, node: u32, axis: usize, value: f32) {
    let old = side(page, node, axis);
    if same(old, value) {
        return;
    }
    set_side(page, node, axis, value.max(0.0));
    if page.nodes[node as usize].text.is_some() {
        if axis == 0 {
            measure(page, node);
        }
    } else if page.nodes[node as usize].layout.is_some() {
        arrange(page, node);
        pinned(page, node, axis, old, true);
    } else {
        pinned(page, node, axis, old, false);
    }
}

/// Moves and stretches children by their constraints after the parent's side changed.
fn pinned(page: &mut Page, node: u32, axis: usize, old: f32, only_absolute: bool) {
    let new = side(page, node, axis);
    let children: Vec<u32> = page.children(node).collect();
    for child in children {
        let layer = &page.nodes[child as usize];
        if only_absolute && !layer.absolute {
            continue;
        }
        let pin = if page.nodes[node as usize].kind == Kind::Group { Pin::Scale } else { layer.pins[axis] };
        let start = if axis == 0 { layer.x() } else { layer.y() };
        let length = side(page, child, axis);
        let ratio = if old > 0.0 { new / old } else { 1.0 };
        let (to, size) = match pin {
            Pin::Start => continue,
            Pin::End => (start + new - old, length),
            Pin::Center => (start + (new - old) / 2.0, length),
            Pin::Both => (start, (length + new - old).max(0.0)),
            Pin::Scale => (start * ratio, length * ratio),
        };
        move_to(page, child, axis, to);
        resize(page, child, axis, size);
    }
}

fn move_to(page: &mut Page, node: u32, axis: usize, to: f32) {
    let node = &mut page.nodes[node as usize];
    let mut coefficients = node.local.as_coeffs();
    coefficients[4 + axis] = to.into();
    node.local = Affine::new(coefficients);
}

/// The box around a layer's children, in the layer's own space.
pub fn union(page: &Page, node: u32) -> Option<Rect> {
    page.children(node).map(|child| page.nodes[child as usize].bounds()).reduce(|a, b| a.union(b))
}

/// A group's edges move as far as those of what it holds. They need not touch: what a layer
/// draws can pass its own box, and the program that saved the group may have counted that.
fn regroup(page: &mut Page, node: u32, held: &mut HashMap<u32, Rect>) {
    let Some(now) = union(page, node) else { return };
    let was = held.get(&node).copied().unwrap_or(now);
    let (w, h) = (page.nodes[node as usize].w, page.nodes[node as usize].h);
    let all = Rect::new(now.x0 - was.x0, now.y0 - was.y0, f64::from(w) + now.x1 - was.x1, f64::from(h) + now.y1 - was.y1);
    let shift = all.origin().to_vec2();
    held.insert(node, now - shift);
    for child in page.children(node).collect::<Vec<_>>() {
        let child = &mut page.nodes[child as usize];
        child.local = Affine::translate(-shift) * child.local;
    }
    let group = &mut page.nodes[node as usize];
    group.local *= Affine::translate(shift);
    (group.w, group.h) = (all.width() as f32, all.height() as f32);
}

/// Places a container's children as its auto layout says and, where it hugs them, sizes it.
fn arrange(page: &mut Page, node: u32) {
    let Some(layout) = page.nodes[node as usize].layout.as_deref().cloned() else { return };
    let children: Vec<u32> = page.children(node).filter(|&child| page.nodes[child as usize].visible && !page.nodes[child as usize].absolute).collect();
    if children.is_empty() {
        return;
    }
    let main = usize::from(layout.column);
    let mut rows = vec![children.clone()];
    // Widths come first, whichever way the children run: a text's height follows its width.
    for axis in 0..2 {
        if axis == main {
            rows = size_along(page, node, &layout, &children);
        } else {
            size_across(page, node, &layout, &rows);
        }
    }
    put_in_rows(page, node, &layout, &rows);
}

/// The padding before and after the children on each axis.
fn padding(layout: &Layout) -> [(f32, f32); 2] {
    let [top, right, bottom, left] = layout.padding;
    [(left, right), (top, bottom)]
}

/// Sizes what fills, and a container that hugs, along the way its children run. The rows they
/// take, of which there are several only where they wrap.
fn size_along(page: &mut Page, node: u32, layout: &Layout, children: &[u32]) -> Vec<Vec<u32>> {
    let axis = usize::from(layout.column);
    let (before, after) = padding(layout)[axis];
    let hugs = page.nodes[node as usize].sizing[axis] == Sizing::Hug;
    let room = side(page, node, axis) - before - after;
    let rows = if layout.wrap && !hugs { wrapped(page, children, axis, room, layout.gap) } else { vec![children.to_vec()] };
    let mut longest = 0.0f32;
    for row in &rows {
        let gaps = layout.gap * (row.len() - 1) as f32;
        let (filling, fixed): (Vec<u32>, Vec<u32>) = row.iter().partition(|&&child| page.nodes[child as usize].sizing[axis] == Sizing::Fill);
        if !hugs && !filling.is_empty() {
            let used: f32 = fixed.iter().map(|&child| side(page, child, axis)).sum();
            let share = ((room - used - gaps) / filling.len() as f32).max(0.0);
            filling.iter().for_each(|&child| resize(page, child, axis, share));
        }
        longest = longest.max(row.iter().map(|&child| side(page, child, axis)).sum::<f32>() + gaps);
    }
    if hugs {
        set_side(page, node, axis, longest + before + after);
    }
    rows
}

/// The same across the way they run. Children of a single row may fill its height.
fn size_across(page: &mut Page, node: u32, layout: &Layout, rows: &[Vec<u32>]) {
    let axis = 1 - usize::from(layout.column);
    let (before, after) = padding(layout)[axis];
    let hugs = page.nodes[node as usize].sizing[axis] == Sizing::Hug;
    let fills = |page: &Page, child: u32| page.nodes[child as usize].sizing[axis] == Sizing::Fill;
    let tallest = |page: &Page, row: &[u32]| across(page, layout, row).0;
    let content = if let [row] = rows {
        // Those that fill take the size of those that do not, unless all of them do.
        let fixed: Vec<u32> = row.iter().copied().filter(|&child| !fills(page, child)).collect();
        let room = if hugs { tallest(page, if fixed.is_empty() { row } else { &fixed }) } else { side(page, node, axis) - before - after };
        for &child in row {
            if fills(page, child) {
                resize(page, child, axis, room);
            }
        }
        room
    } else {
        rows.iter().map(|row| tallest(page, row)).sum::<f32>() + layout.cross_gap * (rows.len() - 1) as f32
    };
    if hugs {
        set_side(page, node, axis, content + before + after);
    }
}

/// How much room a row takes across, and how far down the line its texts stand on is: that of the
/// layer whose first line is lowest, where the row aligns them by it.
fn across(page: &Page, layout: &Layout, row: &[u32]) -> (f32, f32) {
    let axis = 1 - usize::from(layout.column);
    let tallest = row.iter().map(|&child| side(page, child, axis)).fold(0.0, f32::max);
    if !by_baseline(layout) {
        return (tallest, 0.0);
    }
    // One that fills the row's height stays where that starts.
    let stands = row.iter().filter(|&&child| page.nodes[child as usize].sizing[axis] != Sizing::Fill);
    let lines: Vec<(f32, f32)> = stands.map(|&child| (baseline(page, child), side(page, child, axis))).collect();
    let line = lines.iter().map(|(line, _)| *line).fold(0.0, f32::max);
    (lines.iter().map(|(own, height)| line - own + height).fold(tallest, f32::max), line)
}

/// Only what runs in a row can stand on one line.
fn by_baseline(layout: &Layout) -> bool {
    layout.align == Place::Baseline && !layout.column
}

/// How far under a layer's top its first line of text stands, or its bottom edge without one, as
/// in CSS: a container's is that of the first layer in it.
fn baseline(page: &Page, node: u32) -> f32 {
    let layer = &page.nodes[node as usize];
    if let Some(text) = &layer.text {
        let laid = lay_out(text, layer.w);
        let extra = match text.vertical {
            Place::Center => (f64::from(layer.h) - laid.height) / 2.0,
            Place::End => f64::from(layer.h) - laid.height,
            _ => 0.0,
        };
        return laid.lines.first().map_or(layer.h, |line| (line.baseline + extra) as f32);
    }
    let first = layer.layout.as_ref().and_then(|_| page.children(node).find(|&child| page.nodes[child as usize].visible && !page.nodes[child as usize].absolute));
    first.map_or(layer.h, |child| page.nodes[child as usize].y() + baseline(page, child))
}

/// Puts the children, sized already, where the alignment has them.
fn put_in_rows(page: &mut Page, node: u32, layout: &Layout, rows: &[Vec<u32>]) {
    let main = usize::from(layout.column);
    let cross = 1 - main;
    let padding = padding(layout);
    let mut edge = padding[cross].0;
    for row in rows {
        let inner = side(page, node, main) - padding[main].0 - padding[main].1;
        let used: f32 = row.iter().map(|&child| side(page, child, main)).sum();
        let mut gap = layout.gap;
        let free = inner - used - gap * (row.len() - 1) as f32;
        let mut along = padding[main].0;
        match layout.justify {
            Place::Center => along += free / 2.0,
            Place::End => along += free,
            Place::Between if row.len() > 1 => gap = ((inner - used) / (row.len() - 1) as f32).max(0.0),
            _ => {}
        }
        let (tallest, line) = across(page, layout, row);
        let height = if rows.len() == 1 { side(page, node, cross) - padding[cross].0 - padding[cross].1 } else { tallest };
        for &child in row {
            let spare = height - side(page, child, cross);
            let offset = match layout.align {
                Place::Center => spare / 2.0,
                Place::End => spare,
                Place::Baseline if by_baseline(layout) && page.nodes[child as usize].sizing[cross] != Sizing::Fill => line - baseline(page, child),
                _ => 0.0,
            };
            // Rotated children keep the place they have: their box is not their size.
            let [a, b, c, d, ..] = page.nodes[child as usize].local.as_coeffs();
            if [a - 1.0, b, c, d - 1.0].iter().all(|value| value.abs() < 1e-4) {
                move_to(page, child, main, along);
                move_to(page, child, cross, edge + offset);
            }
            along += side(page, child, main) + gap;
        }
        edge += height + layout.cross_gap;
    }
}

fn wrapped(page: &Page, children: &[u32], axis: usize, room: f32, gap: f32) -> Vec<Vec<u32>> {
    let mut rows: Vec<Vec<u32>> = vec![Vec::new()];
    let mut used = 0.0;
    for &child in children {
        let length = side(page, child, axis);
        if used > 0.0 && used + length > room + SAME {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += length + gap;
        rows.last_mut().expect("a row was just added").push(child);
    }
    rows
}
