//! The list of variants over the canvas: each group with its versions, and a dashed line around
//! what is being chosen.

use fastpencil_core::page::NONE;
use kurbo::Rect;

use crate::doc::{Doc, bounds};
use crate::motion::spring;
use crate::paint::dashes;
use crate::ui::{ALL, BONE, DIM, FAINT, INK, INNER, LINE, OVER, RAISED, TEXT, Ui, faded};
use crate::viewer::{Action, BAR, Viewer};

/// The room it takes of the view, with what is around it.
pub const WIDE: f64 = 268.0;
const LEFT: f32 = 12.0;
const ROW: f32 = 30.0;
const HEAD: f32 = 36.0;
const GAP: f32 = 9.0;

/// The groups that fit in a height, around the one being chosen.
fn seen(heights: &[f32], at: usize, room: f32) -> std::ops::Range<usize> {
    let mut run = at..(at + 1).min(heights.len());
    let takes = |run: &std::ops::Range<usize>| heights[run.clone()].iter().sum::<f32>();
    loop {
        let wider = [run.start..(run.end + 1).min(heights.len()), run.start.saturating_sub(1)..run.end];
        match wider.into_iter().find(|wider| *wider != run && takes(wider) <= room) {
            Some(wider) => run = wider,
            None => return run,
        }
    }
}

pub fn draw(viewer: &Viewer, ui: &mut Ui<Action>, h: f32) {
    let groups = &viewer.options.groups;
    let at = viewer.option_group();
    let heights: Vec<f32> = groups.iter().map(|group| HEAD + ROW * group.choices.len() as f32 + GAP).collect();
    let top = BAR as f32 + 12.0;
    let run = seen(&heights, at, h - top - 90.0);
    let hidden = groups.len() - run.len();
    let tall = heights[run.clone()].iter().sum::<f32>() + if hidden > 0 { 28.0 } else { 0.0 };
    let rect = [LEFT, top, WIDE as f32 - 4.0, (top + tall).min(h - 76.0)];
    ui.float(rect);
    ui.hit(rect, Action::Nothing);
    let clip = ui.clip(rect, 0.0);
    let room = rect[2] - rect[0];
    let mut y = top;
    for (number, group) in groups.iter().enumerate().skip(run.start).take(run.len()) {
        if number > run.start {
            ui.fill([rect[0] + 1.0, y, rect[2] - 1.0, y + 1.0], 0.0, LINE, clip);
        }
        ui.text(&group.title, LEFT + 14.0, y + 20.0, 13.0, true, if number == at { TEXT } else { DIM }, room - 28.0, clip);
        y += HEAD;
        let shown = viewer.option_shown(number);
        for (place, choice) in group.choices.iter().enumerate() {
            let row = [rect[0] + 5.0, y, rect[2] - 5.0, y + ROW - 2.0];
            let (on, middle) = (place == shown, y + ROW / 2.0 - 1.0);
            if on || ui.hovered(row) {
                ui.fill(row, INNER, if on { OVER } else { RAISED }, clip);
            }
            let dot = [row[0] + 10.0, middle - 6.0, row[0] + 22.0, middle + 6.0];
            if on {
                ui.fill(dot, 6.0, BONE, clip);
                ui.fill([dot[0] + 4.0, dot[1] + 4.0, dot[2] - 4.0, dot[3] - 4.0], 2.0, INK, clip);
            } else {
                ui.ring(dot, 6.0, 1.0, FAINT, clip);
            }
            let noted = ui.width(&choice.note, 11.5, false).min(90.0);
            let left = if noted > 0.0 { noted + 10.0 } else { 0.0 };
            ui.text(&choice.option, row[0] + 32.0, middle, 13.0, false, if on { TEXT } else { DIM }, row[2] - row[0] - 42.0 - left, clip);
            ui.text(&choice.note, row[2] - 10.0 - noted, middle, 11.5, false, if on { DIM } else { FAINT }, noted + 1.0, clip);
            ui.hit(row, Action::Variant(number, place));
            y += ROW;
        }
        y += GAP;
    }
    if hidden > 0 {
        ui.text(&format!("{hidden} more: Tab goes through them"), LEFT + 14.0, y + 10.0, 11.5, false, FAINT, room - 28.0, clip);
    }
}

/// The dashed line around the version that shows, of the group being chosen.
pub fn around(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>, view: Rect) {
    let Some(group) = viewer.options.groups.get(viewer.option_group()).filter(|_| viewer.optional()) else { return };
    let node = group.now().node;
    let page = &doc.page;
    let seen = page.nodes.get(node as usize).is_some_and(|layer| layer.visible) && (group.parent == NONE || page.ancestry(node).iter().all(|&above| page.nodes[above as usize].visible));
    if seen {
        // It closes in on what has just been put there.
        let age = viewer.option_age();
        let away = if viewer.calm { 0.0 } else { 14.0 * (1.0 - f64::from(spring(age / 0.32))) };
        let rect = viewer.to_screen(bounds(page, node)).inset(7.0 + away);
        // Bone alone would be lost on a light board, and ink alone on a dark one.
        let under = [rect.x0, rect.y0, rect.x1, rect.y1].map(|at| at as f32);
        ui.ring([under[0] - 1.0, under[1] - 1.0, under[2] + 1.0, under[3] + 1.0], 0.0, 2.0, faded(INK, 0.6), ALL);
        dashes(ui, rect, view, BONE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_group_being_chosen_is_always_there() {
        assert_eq!(seen(&[100.0; 3], 1, 400.0), 0..3);
        assert_eq!(seen(&[100.0; 9], 8, 250.0), 7..9);
        assert_eq!(seen(&[900.0; 2], 1, 100.0), 1..2);
        assert_eq!(seen(&[], 0, 100.0), 0..0);
    }
}
