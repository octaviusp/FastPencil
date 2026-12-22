//! Over the page, what the person is at: things on their way into it, and what is highlighted.

use fastpencil_core::page::Kind;
use kurbo::{Rect, Vec2};

use crate::carry::{Carry, Phase, REFUSED};
use crate::doc::{Doc, bounds};
use crate::gpu::Upload;
use crate::icons::Icon;
use crate::motion::{ease, spring};
use crate::paint::corners;
use crate::ui::{ALL, BONE, Box4, DIM, INK, INNER, Marks, OVER, RAISED, SIGNAL, TEXT, Ui, WRONG, faded, without};
use crate::viewer::{Action, Viewer};

/// How long the word stays beside the number of what was just highlighted.
const SAID: f32 = 2.4;

/// What a carried thing's picture goes by among the images of the marks.
fn name(number: u64, at: usize) -> String {
    format!("carry:{number}:{at}")
}

/// Layers in the hand: points where they were, lines along the top and the left of where they are
/// by now, and how far that is.
pub fn lifted(viewer: &Viewer, doc: &Doc, nodes: &[u32], by: Vec2, ui: &mut Ui<Action>) {
    let boxes: Vec<Rect> = nodes.iter().map(|&node| bounds(&doc.page, node)).collect();
    let Some(whole) = boxes.iter().copied().reduce(|a, b| a.union(b)) else { return };
    // What is in the hand lies over where it was.
    let held: Vec<Box4> = boxes.iter().map(|&rect| corners(viewer.to_screen(rect).inset(4.0))).collect();
    let points = Marks { kind: 0, done: 0.0, down: false, runs: false, least: 0.8, hides: 0.0 };
    for &rect in boxes.iter().filter(|_| by != Vec2::ZERO) {
        let was = corners(viewer.to_screen(rect - by));
        for part in without(was, &held) {
            let clip = ui.clip(part, 0.0);
            ui.marks(was, points, BONE, clip);
        }
    }
    let ([x, y, ..], [left, top, right, bottom]) = (corners(viewer.to_screen(whole)).map(|value| ui.whole(value)), corners(viewer.view()));
    let line = faded(BONE, 0.33);
    ui.fill([left, y, right, y + 1.0], 0.0, line, ALL);
    ui.fill([x, top, x + 1.0, bottom], 0.0, line, ALL);
    let says = far(by);
    let wide = ui.value_width(&says, 11.0) + 16.0;
    // Over the names of the boards, and inside where the window ends.
    let (tag_x, tag_y) = ((x + 12.0).clamp(left + 8.0, right - wide - 8.0), (y - 62.0).clamp(top + 8.0, bottom - 90.0));
    ui.fill([tag_x, tag_y, tag_x + wide, tag_y + 22.0], INNER, BONE, ALL);
    ui.value(&says, tag_x + 8.0, tag_y + 11.0, 11.0, INK, wide, ALL);
}

/// How far something went, across and down.
fn far(by: Vec2) -> String {
    let part = |value: f64| format!("{}{}", if value < 0.0 { '−' } else { '+' }, value.abs());
    format!("{}  {}", part(by.x), part(by.y))
}

/// Puts the pictures of what is carried in their places.
pub fn hang(viewer: &Viewer, names: &[String], upload: &mut Upload) {
    for (place, name) in names.iter().enumerate() {
        let mut parts = name.strip_prefix("carry:").into_iter().flat_map(|rest| rest.split(':'));
        let (Some(number), Some(at)) = (parts.next().and_then(|part| part.parse::<u64>().ok()), parts.next().and_then(|part| part.parse::<usize>().ok())) else { continue };
        let carry = viewer.carries.iter().find(|carry| carry.number == number);
        if let Some(texture) = carry.and_then(|carry| carry.seen.get(at)?.texture.as_ref()) {
            upload.renew_image(place, texture);
        }
    }
}

fn mix(a: Rect, b: Rect, t: f64) -> Rect {
    let one = |a: f64, b: f64| a + (b - a) * t;
    Rect::new(one(a.x0, b.x0), one(a.y0, b.y0), one(a.x1, b.x1), one(a.y1, b.y1))
}

/// What is carried over the page: where it goes, the things themselves and a word on both.
pub fn carried(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>, view: Rect) {
    for carry in viewer.carries.iter().filter(|carry| carry.file == doc.path && carry.page == doc.page.guid) {
        let fade = carry.fade();
        let held = carry.phase == Phase::Held;
        target(viewer, carry, ui, view, fade);
        let spots: Vec<Rect> = carry.spots().into_iter().map(|rect| viewer.to_screen(rect)).collect();
        let Some(row) = spots.iter().copied().reduce(|a, b| a.union(b)) else { continue };
        // In the hand it is as large as it will be, but for what would hide all there is.
        let (view_wide, view_tall) = (view.width() * 0.26, view.height() * 0.26);
        let small = (view_wide / row.width()).min(view_tall / row.height()).min(1.0).max(if carry.place.fills { 0.0 } else { 36.0 / row.width().max(row.height()) });
        let grown = if viewer.calm || carry.phase != Phase::Held { 1.0 } else { f64::from(0.6 + 0.4 * spring(carry.age() / 0.26)) };
        let mut lowest = view.y0;
        // What fills a shape takes its corners.
        let round = carry.place.fills.then(|| doc.place(carry.place.into)).flatten().map_or(2.0, |node| {
            let layer = &doc.page.nodes[node as usize];
            let radius = if layer.kind == Kind::Ellipse { layer.w.min(layer.h) / 2.0 } else { layer.radii[0] };
            radius * viewer.camera().zoom as f32
        });
        for (at, spot) in spots.iter().enumerate().rev() {
            let from = (spot.center() - row.center()) * small + carry.shown.to_vec2();
            let hand = Rect::from_center_size(from.to_point(), (spot.width() * small * grown, spot.height() * small * grown));
            let gone = if viewer.calm { 1.0 } else { f64::from(ease(carry.age() / 0.32)) };
            let rect = match carry.phase {
                Phase::Held | Phase::Left => hand,
                Phase::Landing => mix(hand, *spot, gone),
                Phase::Landed => *spot,
                Phase::Refused => {
                    // It says no with its head.
                    let shake = if viewer.calm { 0.0 } else { (carry.age() * 46.0).sin() * 9.0 * (1.0 - carry.age() / REFUSED).max(0.0) };
                    *spot + Vec2::new(shake.into(), 0.0)
                }
            };
            let radius = if held { 5.0 } else { 5.0 + (round - 5.0) * gone as f32 };
            thing(viewer, carry, at, rect, (radius, fade), ui);
            lowest = lowest.max(rect.y1);
        }
        if held {
            let hand = Rect::from_center_size(carry.shown, (row.width() * small, row.height() * small));
            word(viewer, carry, hand, view, ui);
            if carry.items.len() > 1 {
                badge(ui, (hand.x1 as f32, hand.y0 as f32), &carry.items.len().to_string());
            }
        }
        if carry.phase == Phase::Landing && carry.age() > 0.6 {
            let says = if carry.downloads() { "Downloading" } else { "Placing" };
            pill(ui, (row.center().x as f32, lowest as f32 + 18.0), says, ease((carry.age() - 0.6) / 0.2), view);
        }
    }
}

/// The frame it goes in, or the shape it fills.
fn target(viewer: &Viewer, carry: &Carry, ui: &mut Ui<Action>, view: Rect, fade: f32) {
    let Some(rect) = carry.around.map(|around| viewer.to_screen(around)).filter(|rect| rect.overlaps(view)) else { return };
    if !matches!(carry.phase, Phase::Held | Phase::Left) {
        return;
    }
    let came = if viewer.calm { 1.0 } else { ease(carry.aimed.elapsed().as_secs_f32() / 0.22) };
    let edge = corners(rect.inset(f64::from(2.0 + 9.0 * (1.0 - came))));
    ui.fill(corners(rect), 2.0, faded(BONE, if carry.place.fills { 0.22 } else { 0.07 } * came * fade), ALL);
    ui.ring(edge, 0.0, 1.5, faded(BONE, came * fade), ALL);
}

fn thing(viewer: &Viewer, carry: &Carry, at: usize, rect: Rect, (radius, fade): (f32, f32), ui: &mut Ui<Action>) {
    let area = corners(rect);
    if matches!(carry.phase, Phase::Held | Phase::Landing) {
        ui.shadow([area[0], area[1] + 10.0, area[2], area[3] + 10.0], radius, 26.0, [0.0, 0.0, 0.0, 0.34 * fade]);
    }
    if carry.seen[at].texture.is_some() {
        ui.picture_at(&name(carry.number, at), area, radius, fade * if carry.phase == Phase::Held { 0.92 } else { 1.0 });
    } else {
        ui.fill(area, radius, faded(RAISED, 0.96 * fade), ALL);
        let size = ((rect.width().min(rect.height()) * 0.3) as f32).clamp(10.0, 26.0);
        ui.icon(Icon::Image, (rect.center().x as f32, rect.center().y as f32), size, faded(DIM, fade), ALL);
    }
    let line = if carry.phase == Phase::Refused { WRONG } else { BONE };
    ui.ring(area, radius, 1.5, faded(line, 0.9 * fade), ALL);
    if carry.phase == Phase::Landing && !viewer.calm {
        ui.hatch(area, faded(line, ease((carry.age() - 0.1) / 0.3)), true);
    }
}

/// Where it goes and how large it is, under the things.
fn word(viewer: &Viewer, carry: &Carry, hand: Rect, view: Rect, ui: &mut Ui<Action>) {
    let place = if carry.place.name.is_empty() { "the page" } else { carry.place.name.as_str() };
    let short: String = if place.chars().count() > 28 { place.chars().take(27).chain(['…']).collect() } else { place.to_owned() };
    let size = carry.size().map(|(w, h)| format!("   {w} × {h}")).unwrap_or_default();
    let says = match carry.place.fills {
        true if carry.items.len() == 1 => format!("{} {short}   ⌥ on top", if carry.place.replaces { "Replace" } else { "Fill" }),
        _ => format!("Place in {short}{size}"),
    };
    let come = if viewer.calm { 1.0 } else { ease(carry.age() / 0.2) };
    pill(ui, (hand.center().x as f32, hand.y1 as f32 + 20.0), &says, come, view);
}

fn pill(ui: &mut Ui<Action>, (middle, y): (f32, f32), text: &str, fade: f32, view: Rect) {
    let wide = ui.width(text, 12.0, true) + 20.0;
    let x = (middle - wide / 2.0).clamp(view.x0 as f32 + 8.0, (view.x1 as f32 - wide - 8.0).max(view.x0 as f32 + 8.0));
    let y = y.clamp(view.y0 as f32 + 16.0, view.y1 as f32 - 74.0);
    ui.fill([x, y - 12.0, x + wide, y + 12.0], INNER, faded(BONE, fade), ALL);
    ui.text(text, x + 10.0, y, 12.0, true, faded(INK, fade), wide, ALL);
}

fn badge(ui: &mut Ui<Action>, (x, y): (f32, f32), text: &str) {
    let half = (ui.value_width(text, 12.0) / 2.0 + 6.0).max(11.0);
    ui.fill([x - half - 2.0, y - 13.0, x + half + 2.0, y + 13.0], INNER, INK, ALL);
    ui.fill([x - half, y - 11.0, x + half, y + 11.0], INNER, BONE, ALL);
    let took = ui.value_width(text, 12.0);
    ui.value(text, x - took / 2.0, y, 12.0, INK, took + 1.0, ALL);
}

/// Over what is highlighted: a marker, its strokes, and the name a script can call it by.
pub fn highlighted(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>, view: Rect) {
    let runs = viewer.glows();
    for light in &viewer.lights {
        let rect = viewer.to_screen(bounds(&doc.page, light.node)).inset(6.0);
        if !rect.overlaps(view) {
            continue;
        }
        let since = light.since.map_or(f32::MAX, |since| since.elapsed().as_secs_f32());
        // It is drawn from the left, as a hand would.
        let come = if viewer.calm { 1.0 } else { ease(since / 0.34) };
        let [x0, y0, x1, y1] = corners(rect);
        let area = [x0, y0, x0 + (x1 - x0) * come, y1];
        ui.marker(area, SIGNAL);
        ui.hatch(area, SIGNAL, runs);
        ui.ring(area, 0.0, 2.0, SIGNAL, ALL);
        let near = doc.selection.contains(&light.node) || viewer.hover == Some(light.node);
        number(viewer, light.number, rect, since, near, ui);
    }
}

/// Over the left of its upper edge: its number and, while there is a reason to, the word.
fn number(viewer: &Viewer, number: usize, rect: Rect, since: f32, near: bool, ui: &mut Ui<Action>) {
    let star = format!("*{number}");
    let starred = ui.value_width(&star, 11.0);
    let word = ui.width("Highlighted", 11.0, true) + 8.0;
    let roomy = rect.width() as f32 > word + starred + 24.0;
    let open = match () {
        () if !roomy => 0.0,
        () if near => 1.0,
        () if viewer.calm => f32::from(u8::from(since < SAID)),
        // It says it, and draws back to its number.
        () => 1.0 - ease((since - SAID) / 0.3),
    };
    let (x, y) = (rect.x0 as f32, rect.y0 as f32);
    // Inside where there is no more window over it.
    let y = if f64::from(y) - 22.0 < viewer.view().y0 { y } else { y - 22.0 };
    let wide = starred + 14.0 + word * open;
    ui.fill([x, y, x + wide, y + 22.0], 0.0, SIGNAL, ALL);
    ui.value(&star, x + 7.0, y + 11.0, 11.0, INK, starred + 1.0, ALL);
    if open > 0.5 {
        ui.text("Highlighted", x + 15.0 + starred, y + 11.0, 11.0, true, faded(INK, (open - 0.5) * 2.0), word, ALL);
    }
}

/// How to leave a board that plays, which goes once the pointer rests.
pub fn playing(viewer: &Viewer, ui: &mut Ui<Action>) {
    let shown = viewer.telling();
    if shown <= 0.0 {
        return;
    }
    let parts = [("P", "Replay", Action::Play), ("Esc", "Done", Action::Rest)];
    let widths = parts.each_ref().map(|(key, text, _)| (ui.value_width(key, 11.0), ui.width(text, 12.5, false)));
    let total: f32 = widths.iter().map(|(key, text)| key + text + 34.0).sum::<f32>() + 8.0;
    let view = viewer.view();
    let (left, top) = (view.center().x as f32 - total / 2.0, view.y1 as f32 - 56.0 + 8.0 * (1.0 - shown));
    let rect = [left, top, left + total, top + 36.0];
    if shown > 0.5 {
        ui.float(rect);
        ui.hit(rect, Action::Nothing);
    }
    let mut x = left + 4.0;
    for ((key, text, action), (key_wide, text_wide)) in parts.into_iter().zip(widths) {
        let area = [x, top + 4.0, x + key_wide + text_wide + 34.0, top + 32.0];
        if ui.hovered(area) {
            ui.fill(area, INNER, faded(OVER, shown), ALL);
        }
        ui.value(key, x + 12.0, top + 18.0, 11.0, faded(DIM, shown), key_wide, ALL);
        ui.text(text, x + 20.0 + key_wide, top + 18.0, 12.5, false, faded(TEXT, shown), text_wide, ALL);
        ui.hit(area, action);
        x = area[2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_far_it_went_says_which_way() {
        assert_eq!(far(Vec2::new(54.0, 64.0)), "+54  +64");
        assert_eq!(far(Vec2::new(-0.5, 0.0)), "−0.5  +0");
    }
}
