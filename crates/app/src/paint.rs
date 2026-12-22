//! One frame: the page, the marks over it, the panels. Each is one draw call, and only what
//! changed is built again: a pan rebuilds the marks and nothing else.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use fastpencil_core::live::State;
use fastpencil_core::page::{Kind, NONE, Rgba};
use fastpencil_core::edit;
use kurbo::{Affine, Rect};
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandEncoder, MTLTexture};

use crate::crew::{Agent, GLOW, TURN};
use crate::doc::{Doc, bounds, is_component};
use crate::gpu::{Camera, Upload};
use crate::icons::Icon;
use crate::images::{self, Pixels};
use crate::motion::{ease, spring};
use crate::panels;
use crate::ui::{ACCENT, ALL, Box4, COMPONENT, DIM, GROUND, Kept, TEXT, Ui, white};
use crate::viewer::{Action, Viewer};

struct Wanted {
    file: PathBuf,
    hash: String,
    data: Vec<u8>,
    side: usize,
}

struct Decoded {
    file: PathBuf,
    hash: String,
    pixels: Pixels,
}

/// Decodes images off the main thread and wakes the window when one is ready.
pub struct Loader {
    ask: Sender<Wanted>,
    done: Receiver<Decoded>,
}

impl Loader {
    pub fn new(wake: impl Fn() + Send + Clone + 'static) -> Self {
        let (ask, asked) = channel::<Wanted>();
        let (give, done) = channel();
        let asked = Arc::new(Mutex::new(asked));
        for _ in 0..4 {
            let (asked, give, wake) = (Arc::clone(&asked), give.clone(), wake.clone());
            std::thread::spawn(move || {
                loop {
                    let next = asked.lock().ok().and_then(|asked| asked.recv().ok());
                    let Some(wanted) = next else { return };
                    if let Some(pixels) = images::decode(&wanted.data, wanted.side)
                        && give.send(Decoded { file: wanted.file, hash: wanted.hash, pixels }).is_ok()
                    {
                        wake();
                    }
                }
            });
        }
        Self { ask, done }
    }

    /// Asks for the images in view at the size they show, once per size.
    fn want(&self, viewer: &mut Viewer) {
        let view = viewer.view();
        let (from, to) = (viewer.to_page(view.x0, view.y0), viewer.to_page(view.x1, view.y1));
        let seen = Rect::from_points(from, to);
        let pixels = viewer.camera().zoom * viewer.scale;
        let Some(doc) = viewer.doc_mut() else { return };
        for image in &mut doc.images {
            // In steps, so a zoom in progress does not decode at every size on its way.
            let shown = ((f64::from(image.side) * pixels) as usize).clamp(128, 4096);
            let side = if shown <= 1024 { shown.next_power_of_two() } else { shown.next_multiple_of(512) };
            if side <= image.asked || !image.places.iter().any(|place| place.overlaps(seen)) {
                continue;
            }
            image.asked = side;
            if let Some(data) = doc.file.image(&image.hash) {
                let _ = self.ask.send(Wanted { file: doc.path.clone(), hash: image.hash.clone(), data: data.into_owned(), side });
            }
        }
    }

    pub fn take(&self, viewer: &mut Viewer) {
        while let Ok(decoded) = self.done.try_recv() {
            let Some(texture) = images::upload(&viewer.gpu, &decoded.pixels) else { continue };
            for doc in viewer.docs.iter_mut().filter(|doc| doc.path == decoded.file) {
                let at = doc.images.iter().position(|image| image.hash == decoded.hash);
                if let (Some(at), Some(upload)) = (at, doc.upload.as_mut()) {
                    upload.set_image(at, texture.clone());
                }
            }
            viewer.stale = true;
        }
    }
}

#[derive(Default)]
pub struct Painter {
    panels: Kept,
    marks: Kept,
    panels_upload: Option<Upload>,
    marks_upload: Option<Upload>,
}

/// The canvas behind the page: the file's own color, unless it is one of the usual grays.
fn ground(viewer: &Viewer) -> Rgba {
    let Some(doc) = viewer.doc() else { return GROUND };
    let [r, g, b, _] = doc.page.background;
    let gray = (r - g).abs() < 0.02 && (g - b).abs() < 0.02;
    if gray { GROUND } else { [r, g, b, 1.0] }
}

impl Painter {
    pub fn paint(&mut self, viewer: &mut Viewer, loader: &Loader, commands: &ProtocolObject<dyn MTLCommandBuffer>, target: &ProtocolObject<dyn MTLTexture>) {
        loader.want(viewer);
        if let Some(at) = viewer.active {
            viewer.docs[at].step(&viewer.gpu);
        }
        let mouse = viewer.mouse;
        if std::mem::take(&mut viewer.panels_stale) || self.panels_upload.is_none() {
            let mut ui = self.panels.begin(mouse);
            panels::draw(viewer, &mut ui);
            let (scene, hits) = ui.finish();
            viewer.hits = hits;
            viewer.gpu.refill(&mut self.panels_upload, self.panels.end(scene));
        }
        let mut ui = self.marks.begin(mouse);
        marks(viewer, &mut ui);
        let (scene, hits) = ui.finish();
        viewer.mark_hits = hits;
        viewer.gpu.refill(&mut self.marks_upload, self.marks.end(scene));
        viewer.stale = false;

        let (width, height) = (viewer.size.0 * viewer.scale, viewer.size.1 * viewer.scale);
        let Some(encoder) = viewer.gpu.begin(commands, target, ground(viewer)) else { return };
        let camera = viewer.camera();
        let page = Camera { x: camera.x * viewer.scale, y: camera.y * viewer.scale, zoom: camera.zoom * viewer.scale };
        if let Some(upload) = viewer.doc().and_then(|doc| doc.upload.as_ref()) {
            viewer.gpu.draw(&encoder, upload, 0..usize::MAX, page, width, height);
        }
        let points = Camera { x: 0.0, y: 0.0, zoom: viewer.scale };
        for upload in [&self.marks_upload, &self.panels_upload].into_iter().flatten() {
            viewer.gpu.draw(&encoder, upload, 0..usize::MAX, points, width, height);
        }
        encoder.endEncoding();
    }
}

/// Names over the boards, a line around what is hovered and picked, and what can be done with it.
fn marks(viewer: &Viewer, ui: &mut Ui<Action>) {
    let Some(doc) = viewer.doc() else { return };
    let camera = viewer.camera();
    let to_screen = Affine::translate((camera.x, camera.y)) * Affine::scale(camera.zoom);
    let view = viewer.view();
    let page = &doc.page;
    let tint = |node: u32| if is_component(page.nodes[node as usize].kind) { COMPONENT } else { ACCENT };
    for node in page.children(NONE) {
        let layer = &page.nodes[node as usize];
        if !layer.visible || !(layer.kind.holds_children() && layer.kind != Kind::Group) {
            continue;
        }
        let rect = viewer.to_screen(bounds(page, node));
        if rect.x1 < view.x0 || rect.x0 > view.x1 || rect.y0 < view.y0 || rect.y0 > view.y1 + 20.0 || rect.width() < 24.0 {
            continue;
        }
        let color = match () {
            () if is_component(layer.kind) || doc.selection.contains(&node) => tint(node),
            () if viewer.hover == Some(node) => white(0.85),
            () => DIM,
        };
        let (x, y) = (rect.x0 as f32, rect.y0 as f32 - 13.0);
        let shared = rect.width() > BESIDE && viewer.crew.iter().any(|agent| agent.board == Some(layer.guid) && agent.file == doc.path);
        let room = rect.width() - if shared { WORDS } else { 0.0 };
        let took = ui.text(&layer.name, x, y, 11.5, false, color, room as f32, ALL);
        ui.hit([x, y - 9.0, x + took, y + 10.0], Action::Layer(node));
    }
    let mut outline = |node: u32, width: f32| {
        let layer = &page.nodes[node as usize];
        ui.ring_at(to_screen * layer.world, [layer.w, layer.h], layer.radii[0], width / camera.zoom as f32, tint(node));
    };
    if let Some(node) = viewer.hover.filter(|&node| !doc.selection.contains(&node) && (node as usize) < page.nodes.len()) {
        outline(node, 1.5);
    }
    doc.selection.iter().for_each(|&node| outline(node, 2.0));
    if let Some(rect) = viewer.marquee() {
        let [r, g, b, _] = ACCENT;
        ui.fill(corners(rect), 0.0, [r, g, b, 0.10], ALL);
        ui.ring(corners(rect), 0.0, 1.0, [r, g, b, 0.9], ALL);
    } else if let Some(rect) = doc.selected() {
        let size = format!("{} × {}", tenth(rect.width()), tenth(rect.height()));
        let name = match doc.selection[..] {
            [node] => page.nodes[node as usize].name.clone(),
            _ => format!("{} selected", doc.selection.len()),
        };
        actions(ui, &name, &size, viewer.to_screen(rect), view);
    }
    work(viewer, doc, ui);
    if doc.whole().is_some_and(|whole| !viewer.to_screen(whole).overlaps(view)) {
        let text = "Nothing here. Show everything";
        let took = ui.width(text, 13.0, false) + 36.0;
        let (x, y) = (view.center().x as f32 - took / 2.0, view.center().y as f32);
        let rect = [x, y - 17.0, x + took, y + 17.0];
        ui.float(rect, 10.0);
        ui.text(text, x + 18.0, y, 13.0, false, TEXT, took, ALL);
        ui.hit(rect, Action::ZoomFit);
    }
}

/// The agents at work: lights around what each one works on, a glow on what it just touched, and
/// its cursor with its name.
fn work(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>) {
    let view = viewer.view();
    let place = |guid: u64| edit::locate(&doc.file, &doc.page, &guid.into()).map(|node| viewer.to_screen(bounds(&doc.page, node)));
    if let Some(motion) = &doc.motion {
        let left = 1.0 - ease(motion.age() / 0.6);
        for rect in &motion.gone {
            dashes(ui, viewer.to_screen(*rect).inset(-4.0 * f64::from(1.0 - left)), view, [1.0, 0.42, 0.42, left]);
        }
    }
    let here = || viewer.crew.iter().enumerate().filter(|(_, agent)| agent.file == doc.path && agent.page == doc.page.guid);
    // A board that was given to an agent shows that one only.
    let given = |agent: &Agent| agent.area.is_none() && agent.board.is_some() && here().any(|(_, other)| other.area.is_some() && other.board == agent.board);
    let mut pills: Vec<Box4> = Vec::new();
    for (_, agent) in here() {
        if let Some(board) = agent.board.filter(|_| !given(agent)).and_then(place) {
            frame(ui, agent, board, view, viewer.calm);
            status(ui, agent, board, view, viewer.calm, &mut pills);
        }
        let [r, g, b, _] = agent.color();
        let age = agent.age();
        for &(layer, start) in agent.touched.iter().filter(|(_, start)| age >= *start && age < start + GLOW) {
            let Some(rect) = place(layer) else { continue };
            let t = (age - start) / GLOW;
            // It closes in on the layer, then fades.
            let rect = rect.inset(if viewer.calm { 2.0 } else { f64::from(2.0 + 9.0 * (1.0 - ease(t * 3.0))) });
            ui.ring(corners(rect), 4.0, 1.75, [r, g, b, (1.0 - t).powf(1.5)], ALL);
        }
    }
    for (at, agent) in here().filter(|(_, agent)| (agent.works() || agent.state == State::Done && agent.turned() < TURN && !viewer.calm) && !given(agent) && agent.placed == agent.page) {
        cursor(viewer, ui, at, agent, view);
    }
}

fn corners(rect: Rect) -> Box4 {
    [rect.x0, rect.y0, rect.x1, rect.y1].map(|value| value as f32)
}

/// The line around what an agent works on: dashed until one comes, lit while it works, whole when
/// it is done.
fn frame(ui: &mut Ui<Action>, agent: &Agent, board: Rect, view: Rect, calm: bool) {
    let edge = board.inset(3.0);
    if !edge.overlaps(view) {
        return;
    }
    let [r, g, b, _] = agent.color();
    let came = ease(agent.turned() / TURN);
    match agent.state {
        State::Waiting => dashes(ui, edge, view, [r, g, b, 0.45 * came]),
        State::Done => {
            ui.ring(corners(edge), 3.0, 1.5, [r, g, b, 0.6], ALL);
            if !calm {
                // It lets go of the board.
                ui.ring(corners(edge.inset(16.0 * f64::from(came))), 3.0 + 16.0 * came, 1.5, [r, g, b, 0.8 * (1.0 - came)], ALL);
            }
        }
        _ if agent.quiet() => dashes(ui, edge, view, [r, g, b, 0.35]),
        _ => {
            ui.ring(corners(edge), 3.0, 1.25, [r, g, b, if calm { 0.8 } else { 0.32 }], ALL);
            if !calm {
                ui.light(corners(edge), 3.0, agent.turn(), 9.0, [r, g, b, came]);
            }
        }
    }
}

/// An agent's cursor and its name.
fn cursor(viewer: &Viewer, ui: &mut Ui<Action>, at: usize, agent: &Agent, view: Rect) {
    let done = agent.state == State::Done;
    let fade = if done { 1.0 - ease(agent.turned() / TURN) } else if agent.quiet() { 0.45 } else { 1.0 };
    let [r, g, b, _] = agent.color();
    let color = [r, g, b, fade];
    let (mut spot, camera) = (agent.at(), viewer.camera());
    if agent.busy() && !viewer.calm {
        // A hand is never quite still.
        let t = f64::from(agent.turned());
        spot += kurbo::Vec2::new((t * 1.3).sin() * 2.0, (t * 1.9).cos() * 1.6) / camera.zoom;
    }
    let took = ui.width(&agent.name, 12.5, true).min(180.0);
    // One that works out of view waits at the edge.
    let x = (spot.x * camera.zoom + camera.x).clamp(view.x0 + 8.0, (view.x1 - f64::from(took) - 48.0).max(view.x0 + 8.0)) as f32;
    let y = (spot.y * camera.zoom + camera.y).clamp(view.y0 + 8.0, (view.y1 - 52.0).max(view.y0 + 8.0)) as f32;
    let tag = [x + 16.0, y + 18.0, x + 34.0 + took, y + 42.0];
    ui.shadow([tag[0], tag[1] + 2.0, tag[2], tag[3] + 2.0], 6.0, 8.0, [0.0, 0.0, 0.0, 0.3 * fade]);
    ui.icon(Icon::CursorEdge, (x + 9.0, y + 9.0), 22.0, white(fade), ALL);
    ui.icon(Icon::Cursor, (x + 9.0, y + 9.0), 22.0, color, ALL);
    ui.fill(tag, 6.0, color, ALL);
    ui.text(&agent.name, tag[0] + 9.0, y + 30.0, 12.5, true, [0.07, 0.07, 0.09, fade], took + 1.0, ALL);
    if !done {
        ui.hit([x, y, tag[2], tag[3]], Action::Agent(at));
    }
}

/// Room for the longest words of a status, so that it stays where it is as they change.
const WORDS: f64 = 172.0;
/// How wide a board is that has its status beside its name.
const BESIDE: f64 = WORDS + 60.0;

/// How the work goes, over the right corner of its board, or over its name where there is no room
/// beside it. Where another's is in the way, it moves over or keeps to its sign.
fn status(ui: &mut Ui<Action>, agent: &Agent, board: Rect, view: Rect, calm: bool, pills: &mut Vec<Box4>) {
    const DOTS: f32 = 17.0;
    const SIGN: f32 = 24.0;
    let status = agent.status();
    let busy = agent.busy();
    let took = ui.width(&status.text, 11.5, false);
    let ago = if status.ago.is_empty() { 0.0 } else { ui.width(&status.ago, 11.5, false) + 6.0 };
    let wide = took + ago + 28.0 + if busy { DOTS } else { 0.0 };
    let beside = board.width() > BESIDE;
    let (left, right) = (board.x0 as f32, board.x1 as f32);
    let y = board.y0 as f32 - if beside { 17.0 } else { 36.0 };
    // The first place that is free, from the outer end in.
    let place = |wide: f32| {
        let mut x = if beside { right - wide } else { left };
        // It moves by more than what counts as in the way, so no rounding keeps it there; and
        // past each of them once at most.
        for _ in 0..pills.len() {
            let Some(other) = pills.iter().find(|other| x < other[2] + 3.0 && x + wide + 3.0 > other[0] && y < other[3] && y > other[1]) else { break };
            x = if beside { other[0] - 4.0 - wide } else { other[2] + 4.0 };
        }
        let fits = if beside { x > left + 60.0 } else { x < right.max(left + 1.0) };
        fits.then_some(x)
    };
    let whole = place(wide).filter(|x| *x == if beside { right - wide } else { left });
    let Some(x) = whole.or_else(|| place(SIGN)) else { return };
    let (wide, brief) = if whole.is_some() { (wide, false) } else { (SIGN, true) };
    pills.push([x, y - 10.0, x + wide, y + 10.0]);
    if f64::from(y) < view.y0 || f64::from(y) > view.y1 || f64::from(x + wide) < view.x0 || f64::from(x) > view.x1 {
        return;
    }
    let [r, g, b, _] = agent.color();
    ui.fill([x, y - 10.0, x + wide, y + 10.0], 10.0, [r, g, b, 0.17], ALL);
    if agent.state == State::Done {
        ui.icon(Icon::Check, (x + 12.0, y), 13.0 * if calm { 1.0 } else { spring(agent.turned() / 0.45) }, [r, g, b, 1.0], ALL);
    } else {
        // It breathes while there is work.
        let breath = if busy && !calm { 0.5 + 0.5 * (agent.turned() * 3.4).sin() } else { 0.5 };
        let half = 2.6 + 0.8 * breath;
        ui.fill([x + 11.0 - half, y - half, x + 11.0 + half, y + half], half, [r, g, b, if busy { 0.65 + 0.35 * breath } else { 0.45 }], ALL);
    }
    if brief {
        return;
    }
    let come = if calm { 1.0 } else { ease(status.age / 0.35) };
    let [tr, tg, tb, ta] = if agent.quiet() { DIM } else { TEXT };
    // A new word rises into place.
    ui.text_at(&status.text, x + 20.0, y + 5.0 * (1.0 - come), 11.5, [tr, tg, tb, ta * come]);
    if busy {
        for dot in 0..3u8 {
            let wave = if calm { 1.0 } else { 0.5 + 0.5 * (agent.turned() * 5.0 - f32::from(dot) * 0.9).sin() };
            let left = x + 23.0 + took + f32::from(dot) * 4.5;
            ui.fill([left, y + 2.0 - wave, left + 2.0, y + 4.0 - wave], 1.0, [tr, tg, tb, 0.35 + 0.6 * wave], ALL);
        }
        if ago > 0.0 {
            ui.text(&status.ago, x + 20.0 + took + DOTS + 4.0, y, 11.5, false, DIM, ago, ALL);
        }
    }
}

/// A dashed box, as much of it as is in view.
fn dashes(ui: &mut Ui<Action>, rect: Rect, view: Rect, color: Rgba) {
    const DASH: f64 = 7.0;
    const STEP: f64 = 12.0;
    let line = |ui: &mut Ui<Action>, from: f64, to: f64, seen: (f64, f64), across: f64, lying: bool| {
        // From where the box starts, so a pan does not make them crawl.
        let mut at = from + ((seen.0 - from) / STEP).floor().max(0.0) * STEP;
        while at < to.min(seen.1) {
            let end = (at + DASH).min(to);
            let dash = if lying { [at, across - 0.75, end, across + 0.75] } else { [across - 0.75, at, across + 0.75, end] };
            ui.fill(dash.map(|value| value as f32), 0.75, color, ALL);
            at += STEP;
        }
    };
    for y in [rect.y0, rect.y1].into_iter().filter(|y| (view.y0..view.y1).contains(y)) {
        line(ui, rect.x0, rect.x1, (view.x0, view.x1), y, true);
    }
    for x in [rect.x0, rect.x1].into_iter().filter(|x| (view.x0..view.x1).contains(x)) {
        line(ui, rect.y0, rect.y1, (view.y0, view.y1), x, false);
    }
}

fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// The card by what is picked: its name and size, and the ways to take it elsewhere.
fn actions(ui: &mut Ui<Action>, name: &str, size: &str, by: Rect, view: Rect) {
    let buttons = [(Icon::Image, "Copy PNG", Action::CopyImage), (Icon::Code, "Code", Action::CopyCode), (Icon::Copy, "Reference", Action::CopyReference), (Icon::Export, "Export", Action::Export)];
    let (name_wide, size_wide) = (ui.width(name, 12.5, true).min(180.0), ui.width(size, 12.0, false));
    let widths = buttons.each_ref().map(|(_, text, _)| ui.width(text, 12.5, false) + 40.0);
    let total = 14.0 + name_wide + 8.0 + size_wide + 12.0 + widths.iter().sum::<f32>() + 4.0;
    // Under the layer, or as near as the window lets it and clear of the strip below.
    let left = (by.center().x as f32 - total / 2.0).clamp(12.0, (view.x1 as f32 - total - 12.0).max(12.0));
    let top = (by.y1 as f32 + 10.0).clamp(view.y0 as f32 + 12.0, (view.y1 as f32 - 104.0).max(view.y0 as f32 + 12.0));
    let rect = [left, top, left + total, top + 36.0];
    ui.float(rect, 11.0);
    ui.hit(rect, Action::Nothing);
    let middle = top + 18.0;
    ui.text(name, left + 14.0, middle, 12.5, true, TEXT, name_wide, ALL);
    ui.text(size, left + 22.0 + name_wide, middle, 12.0, false, DIM, size_wide, ALL);
    let mut x = left + 34.0 + name_wide + size_wide;
    for ((icon, text, action), width) in buttons.into_iter().zip(widths) {
        let area = [x, top + 4.0, x + width, top + 32.0];
        if ui.hovered(area) {
            ui.fill(area, 8.0, white(0.1), ALL);
        }
        ui.icon(icon, (x + 17.0, middle), 14.0, DIM, ALL);
        ui.text(text, x + 30.0, middle, 12.5, false, TEXT, width, ALL);
        ui.hit(area, action);
        x += width;
    }
}
