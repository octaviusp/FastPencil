//! The agents at work on the page shown: their marks over what is not there yet, the front that
//! uncovers it, how the work goes, and a pointer for each with its name.

use std::collections::HashSet;

use fastpencil_core::live::State;
use fastpencil_core::page::{Kind, Paint, Rgba};
use kurbo::Rect;

use crate::crew::{Agent, NAMED, SHOWS, TURN};
use crate::doc::{Doc, bounds};
use crate::icons::Icon;
use crate::motion::ease;
use crate::paint::{corners, dashes};
use crate::panels;
use crate::ui::{ALL, Box4, DIM, INK, INNER, Marks, PALE_INK, ROUND, TEXT, Ui, WRONG, faded};
use crate::viewer::{Action, Viewer};

/// A waiting board's marks over what is dark, and those of a layer on its way.
const LEAST: f32 = 0.4;

pub fn work(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>) {
    let view = viewer.view();
    let place = |guid: u64| doc.place(guid).map(|node| (node, viewer.to_screen(bounds(&doc.page, node))));
    if let Some((at, agent)) = viewer.arriving() {
        arrival(viewer, ui, at, agent);
    }
    if let Some(motion) = &doc.motion {
        let left = 1.0 - ease(motion.age() / 0.6);
        for rect in &motion.gone {
            dashes(ui, viewer.to_screen(*rect).inset(-4.0 * f64::from(1.0 - left)), view, faded(WRONG, left));
        }
    }
    let here = || viewer.crew.iter().enumerate().filter(|(_, agent)| agent.file == doc.path && agent.page == doc.page.guid);
    // A board that was given to an agent shows that one only.
    let given = |agent: &Agent| agent.area.is_none() && agent.board.is_some() && here().any(|(_, other)| other.area.is_some() && other.board == agent.board);
    // One with no area of its own is where its hand is.
    let board_of = |agent: &Agent| {
        let at_hand = agent.at_layer().filter(|_| agent.area.is_none() && agent.building()).and_then(|layer| doc.board_of(layer));
        at_hand.or(agent.board)
    };
    let coming: HashSet<u64> = here().flat_map(|(_, agent)| agent.pending()).map(|(layer, _)| layer).collect();
    let mut taken: Vec<Box4> = Vec::new();
    for (_, agent) in here() {
        let board = board_of(agent).and_then(place);
        let rest = board.filter(|_| !given(agent)).and_then(|(node, rect)| rest_of(ui, doc, agent, node, rect, view, viewer.calm, &coming));
        appear(viewer, doc, ui, agent, view, rest);
        if let Some((node, rect)) = board.filter(|_| !given(agent)) {
            status(ui, doc, agent, node, rect, view, viewer.calm, &mut taken);
        }
        if let Some((node, since)) = agent.drawing().and_then(|(layer, since)| Some((doc.place(layer)?, since))).filter(|_| !viewer.calm) {
            let layer = &doc.page.nodes[node as usize];
            measure(ui, &layer.name, (layer.w, layer.h), viewer.to_screen(bounds(&doc.page, node)), view, since, agent.color());
        }
    }
    for (at, agent) in here().filter(|(_, agent)| (agent.works() || agent.done() && agent.turned() < TURN && !viewer.calm) && !given(agent) && agent.placed == agent.page) {
        cursor(viewer, ui, at, agent, view);
    }
}

/// The part of a board its agent has not come to: all of it while it waits, and then what is
/// under the lowest layer. Once it is done there is none. Returns where it is.
#[allow(clippy::too_many_arguments)]
fn rest_of(ui: &mut Ui<Action>, doc: &Doc, agent: &Agent, node: u32, board: Rect, view: Rect, calm: bool, coming: &HashSet<u64>) -> Option<Rect> {
    if !board.overlaps(view) {
        return None;
    }
    let whole = Marks { kind: agent.marks(), done: 0.0, down: true, runs: false, least: LEAST, hides: 1.0 };
    let came = ease(agent.turned() / TURN);
    match agent.state {
        State::Waiting => ui.marks(corners(board), whole, agent.color(), ALL),
        _ if agent.quiet() => dashes(ui, board.inset(3.0), view, faded(agent.color(), 0.5)),
        _ if agent.done() && (calm || came >= 1.0) => {}
        _ => {
            let reached = reached(doc, agent, node, coming);
            let done = if agent.done() { reached + (1.0 - reached) * came } else { reached };
            if done < 1.0 {
                // It is only told, not hidden: the board is there already.
                ui.marks(corners(board), Marks { done, runs: !calm, hides: if done > 0.0 { 0.86 } else { 1.0 }, ..whole }, agent.color(), ALL);
                return Some(Rect { y0: board.y0 + board.height() * f64::from(done), ..board });
            }
        }
    }
    None
}

/// How far down a board there is something by now, from 0 to 1.
fn reached(doc: &Doc, agent: &Agent, board: u32, coming: &HashSet<u64>) -> f32 {
    /// So near the end there is nothing left to draw.
    const ENOUGH: f64 = 0.88;
    let area = bounds(&doc.page, board);
    let (mut there, mut next, mut look) = (0.0f64, (0.0f64, 1.0f32), vec![board]);
    let age = agent.age();
    while let Some(node) = look.pop() {
        for child in doc.page.children(node) {
            let layer = &doc.page.nodes[child as usize];
            if !layer.visible || coming.contains(&layer.guid) {
                continue;
            }
            let rect = bounds(&doc.page, child);
            if rect.height() > area.height() * ENOUGH {
                // What holds the rest says nothing itself, and neither does a plain background.
                look.push(child);
                if !matches!(layer.kind, Kind::Rect) && doc.page.children(child).next().is_some() || layer.kind == Kind::Rect && !layer.fills.iter().any(|fill| matches!(fill, Paint::Image { .. } | Paint::Shader(_))) {
                    continue;
                }
            }
            let share = ((rect.y1 - area.y0) / area.height().max(1.0)).clamp(0.0, 1.0);
            // The front goes over to a layer that was just reached.
            let since = agent.touched.iter().find(|(id, _)| *id == layer.guid).map_or(1.0, |(_, at)| ease((age - at) / SHOWS));
            if since < 1.0 && share > next.0 { next = (share, since) } else if since >= 1.0 { there = there.max(share) }
        }
    }
    let share = there + (next.0 - there).max(0.0) * f64::from(next.1);
    if share > ENOUGH { 1.0 } else { share as f32 }
}

/// The layers an agent just made come out of its marks; those it changed get a line that fades.
/// Where the rest of the board is under marks, those uncover them.
fn appear(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>, agent: &Agent, view: Rect, rest: Option<Rect>) {
    /// How far over its line the front of the rest comes.
    const WAVES: f64 = 24.0;
    let age = agent.age();
    for &(layer, start) in agent.touched.iter().filter(|(_, start)| age >= *start && age < start + SHOWS) {
        let Some(node) = doc.place(layer) else { continue };
        let rect = viewer.to_screen(bounds(&doc.page, node));
        if !rect.overlaps(view) {
            continue;
        }
        let (t, new) = ((age - start) / SHOWS, doc.motion.as_ref().is_some_and(|motion| motion.enters(node)));
        if new && !viewer.calm {
            let marks = Marks { kind: agent.marks(), done: (t * 1.04).max(0.001), down: false, runs: true, least: LEAST, hides: 1.0 };
            let clip = match rest.filter(|rest| rect.x1 > rest.x0 && rect.x0 < rest.x1 && rect.y1 > rest.y0 - WAVES) {
                Some(rest) => ui.clip(corners(Rect { y1: rest.y0 - WAVES, ..view }), 0.0),
                None => ALL,
            };
            ui.marks(corners(rect), marks, agent.color(), clip);
        } else {
            let left = if viewer.calm { 1.0 } else { 1.0 - ease(t) };
            ui.ring(corners(rect.inset(1.0)), 0.0, 1.5, faded(agent.color(), left), ALL);
        }
    }
}

/// The name and size of the layer an agent is drawing, under it: what is over it is the name of
/// its board, and the status.
fn measure(ui: &mut Ui<Action>, name: &str, (w, h): (f32, f32), rect: Rect, view: Rect, since: f32, color: Rgba) {
    if !rect.overlaps(view) {
        return;
    }
    let come = ease(since / (NAMED * 0.45));
    let size = format!("{} × {}", w.round(), h.round());
    let (named, sized) = (ui.width(name, 11.0, true).min(150.0), ui.value_width(&size, 10.5));
    let wide = named + sized + 24.0;
    let x = (rect.x0 as f32).clamp(view.x0 as f32 + 6.0, (view.x1 as f32 - wide - 6.0).max(view.x0 as f32 + 6.0));
    let y = (rect.y1 as f32 + 15.0).clamp(view.y0 as f32 + 14.0, view.y1 as f32 - 70.0) + 4.0 * (1.0 - come);
    ui.fill([x - 2.0, y - 12.0, x + wide + 2.0, y + 12.0], INNER, faded(INK, come), ALL);
    ui.fill([x, y - 10.0, x + wide, y + 10.0], INNER, faded(color, come), ALL);
    ui.text(name, x + 8.0, y, 11.0, true, faded(INK, come), named, ALL);
    ui.value(&size, x + 16.0 + named, y, 10.5, faded(PALE_INK, come), sized + 1.0, ALL);
}

/// An agent at an empty page, before the first layer is there: points that grow from one, and
/// who it is.
fn arrival(viewer: &Viewer, ui: &mut Ui<Action>, at: usize, agent: &Agent) {
    const GROWS: f32 = 5.0;
    let Some([x0, y0, x1, y1]) = panels::easel(viewer) else { return };
    let color = agent.color();
    let grown = if viewer.calm { 1.0 } else { 0.12 + 0.88 * ease(agent.turned() / GROWS) };
    ui.seed([x0 + 10.0, y0 + 10.0, x1 - 10.0, y1 - 10.0], 11.0, grown, color, !viewer.calm);
    for (x, toward) in [(x0, 1.0), (x1, -1.0f32)] {
        for (y, down) in [(y0, 1.0), (y1, -1.0f32)] {
            let part = |to_x: f32, to_y: f32| [x.min(x + to_x), y.min(y + to_y), x.max(x + to_x), y.max(y + to_y)];
            ui.fill(part(20.0 * toward, 2.0 * down), 0.0, color, ALL);
            ui.fill(part(2.0 * toward, 20.0 * down), 0.0, color, ALL);
        }
    }
    let wide = tag_width(ui, &agent.name);
    let area = tag(ui, agent, ((x0 + x1 - wide) / 2.0, y1 + 44.0), 1.0, !viewer.calm, ALL);
    ui.hit(area, Action::Agent(at));
}

/// How wide the tag of an agent by this name is.
pub fn tag_width(ui: &mut Ui<Action>, name: &str) -> f32 {
    ui.width(name, 12.0, true).min(180.0) + 38.0
}

/// An agent's sign and name on its color, and the box they take.
pub fn tag(ui: &mut Ui<Action>, agent: &Agent, (x, y): (f32, f32), fade: f32, runs: bool, clip: u32) -> Box4 {
    let (x, y) = (ui.whole(x), ui.whole(y));
    let rect = [x, y, x + tag_width(ui, &agent.name), y + 24.0];
    // Its marks have its color too.
    ui.fill([rect[0] - 2.0, rect[1] - 2.0, rect[2] + 2.0, rect[3] + 2.0], ROUND, faded(INK, fade), clip);
    ui.fill(rect, INNER, faded(agent.color(), fade), clip);
    ui.sign(agent.marks(), (x + 12.0, y + 12.0), 18.0, faded(agent.color(), fade), runs, clip);
    ui.text(&agent.name, x + 28.0, y + 12.0, 12.0, true, faded(INK, fade), 181.0, clip);
    rect
}

/// An agent's cursor and its name.
fn cursor(viewer: &Viewer, ui: &mut Ui<Action>, at: usize, agent: &Agent, view: Rect) {
    let done = agent.done();
    let fade = if done { 1.0 - ease(agent.turned() / TURN) } else if agent.quiet() { 0.6 } else { 1.0 };
    let (mut spot, camera) = (agent.at(), viewer.camera());
    let runs = agent.busy() && !viewer.calm;
    if runs {
        // A hand is never quite still.
        let t = f64::from(agent.turned());
        spot += kurbo::Vec2::new((t * 1.3).sin() * 2.0, (t * 1.9).cos() * 1.6) / camera.zoom;
    }
    let at_page = ((spot.x * camera.zoom + camera.x) as f32, (spot.y * camera.zoom + camera.y) as f32);
    if let Some(since) = agent.looked().filter(|since| *since < 0.8 && !viewer.calm) {
        // It looks at what it came to.
        let half = 6.0 + 20.0 * ease(since / 0.8);
        ui.ring([at_page.0 - half, at_page.1 - half, at_page.0 + half, at_page.1 + half], 0.0, 1.5, faded(agent.color(), 0.7 * (1.0 - ease(since / 0.8))), ALL);
    }
    let area = pointer(ui, at_page, agent, fade, runs, view);
    if !done {
        ui.hit(area, Action::Agent(at));
    }
}

/// A cursor with a name, and the box they take.
fn pointer(ui: &mut Ui<Action>, (x, y): (f32, f32), agent: &Agent, fade: f32, runs: bool, view: Rect) -> Box4 {
    const SIZE: f32 = 21.0;
    let took = tag_width(ui, &agent.name);
    let [x0, y0, x1, y1] = corners(view);
    // One that works out of view waits at the edge.
    let x = x.clamp(x0 + 8.0, (x1 - took - 28.0).max(x0 + 8.0));
    let y = y.clamp(y0 + 8.0, (y1 - 52.0).max(y0 + 8.0));
    let middle = (x + SIZE / 2.0, y + SIZE / 2.0);
    ui.icon(Icon::CursorEdge, middle, SIZE, faded(INK, fade), ALL);
    ui.icon(Icon::Cursor, middle, SIZE, faded(agent.color(), fade), ALL);
    let [.., right, bottom] = tag(ui, agent, (x + 18.0, y + 20.0), fade, runs, ALL);
    [x, y, right, bottom]
}

/// Room for the longest words of a status, so that the name of its board stays as it is while
/// they change.
pub const WORDS: f64 = 172.0;
/// How wide a board is that has its status beside its name.
pub const BESIDE: f64 = WORDS + 60.0;

/// How the work goes, over the right corner of its board, or over its name where there is no room
/// beside it. Where another's is in the way, it moves over or keeps to its sign.
#[allow(clippy::too_many_arguments)]
fn status(ui: &mut Ui<Action>, doc: &Doc, agent: &Agent, node: u32, board: Rect, view: Rect, calm: bool, taken: &mut Vec<Box4>) {
    const SIGN: f32 = 14.0;
    const SAYS: f32 = SIGN + 7.0;
    let status = agent.status();
    let count = if status.ago.is_empty() && !agent.building() && agent.state != State::Waiting { layers(doc, node) } else { status.ago };
    let took = ui.width(&status.text, 12.0, false);
    let counted = if count.is_empty() { 0.0 } else { ui.value_width(&count, 11.0) + 7.0 };
    let beside = board.width() > BESIDE;
    let (left, right) = (board.x0 as f32, board.x1 as f32);
    let y = board.y0 as f32 - if beside { 19.0 } else { 37.0 };
    let name = if beside { ui.width(&doc.page.nodes[node as usize].name, 12.0, false).min(right - left - WORDS as f32) } else { 0.0 };
    let edge = |wide: f32| if beside { right - wide } else { left };
    // The first place that is free, from the outer end in.
    let place = |wide: f32| {
        let mut x = edge(wide);
        // It moves by more than what counts as in the way, so no rounding keeps it there; and
        // past each of them once at most.
        for _ in 0..taken.len() {
            let Some(other) = taken.iter().find(|other| x < other[2] + 5.0 && x + wide + 5.0 > other[0] && y < other[3] && y > other[1]) else { break };
            x = if beside { other[0] - 6.0 - wide } else { other[2] + 6.0 };
        }
        let fits = if beside { x > left + name + 8.0 } else { x < right.max(left + 1.0) };
        fits.then_some(x)
    };
    let words = |wide: f32| place(wide).filter(|x| *x == edge(wide)).map(|x| (x, wide));
    let whole = SAYS + took;
    let Some((x, wide)) = words(whole + counted).or_else(|| words(whole)).or_else(|| Some((place(SIGN)?, SIGN))) else { return };
    taken.push([x, y - 10.0, x + wide, y + 10.0]);
    if f64::from(y) < view.y0 || f64::from(y) > view.y1 || f64::from(x + wide) < view.x0 || f64::from(x) > view.x1 {
        return;
    }
    let fade = if agent.quiet() { 0.6 } else { 1.0 };
    ui.sign(agent.marks(), (x + SIGN / 2.0, y), SIGN, faded(agent.color(), fade), agent.busy() && !calm, ALL);
    if wide <= SIGN {
        return;
    }
    let come = if calm { 1.0 } else { ease(status.age / 0.35) };
    // A new word rises into place.
    ui.text_at(&status.text, x + SAYS, y + 5.0 * (1.0 - come), 12.0, faded(if agent.quiet() { DIM } else { TEXT }, come), ALL);
    if wide > whole {
        ui.value(&count, x + whole + 7.0, y, 11.0, DIM, counted, ALL);
    }
}

/// `31 layers`, as many as a board has of its own.
fn layers(doc: &Doc, board: u32) -> String {
    let nodes = &doc.page.nodes;
    match nodes[board as usize + 1..nodes[board as usize].end as usize].iter().filter(|layer| !layer.inside).count() {
        0 => String::new(),
        1 => "1 layer".into(),
        count => format!("{count} layers"),
    }
}
