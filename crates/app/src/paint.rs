//! One frame: the page, the marks over it, the panels. Each is one draw call, and only what
//! changed is built again: a pan rebuilds the marks and nothing else.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use fastpencil_core::live::State;
use fastpencil_core::page::{Kind, NONE, Rgba};
use kurbo::{Affine, Rect};
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandEncoder, MTLTexture};

use crate::crew::{Agent, GLOW, NAMED, TURN};
use crate::doc::{Doc, bounds, is_component};
use crate::gpu::{Camera, Upload};
use crate::icons::Icon;
use crate::images::{self, Pixels};
use crate::motion::{ease, spring};
use crate::over;
use crate::panels;
use crate::play::{self, Theater};
use crate::thumbs::{self, Studio};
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
    studio: Studio,
    theater: RefCell<Theater>,
}

impl Loader {
    pub fn new(wake: impl Fn() + Send + Sync + Clone + 'static) -> Self {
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
        Self { ask, done, theater: RefCell::new(Theater::new(wake.clone())), studio: Studio::new(wake) }
    }

    /// Asks for the images in view at the size they show, once per size.
    fn want(&self, viewer: &mut Viewer) {
        let view = viewer.view();
        let (from, to) = (viewer.to_page(view.x0, view.y0), viewer.to_page(view.x1, view.y1));
        let seen = Rect::from_points(from, to);
        let pixels = viewer.camera().zoom * viewer.scale;
        let calm = viewer.calm;
        let mut theater = self.theater.borrow_mut();
        let Some(doc) = viewer.doc_mut() else { return theater.show(Vec::new(), |_| None) };
        let mut playing = Vec::new();
        for image in &mut doc.images {
            // In steps, so a zoom in progress does not decode at every size on its way.
            let shown = ((f64::from(image.side) * pixels) as usize).clamp(128, 4096);
            let side = if shown <= 1024 { shown.next_power_of_two() } else { shown.next_multiple_of(512) };
            if !image.places.iter().any(|place| place.overlaps(seen)) {
                continue;
            }
            let moves = !calm && *image.moves.get_or_insert_with(|| doc.file.image(&image.hash).is_some_and(|data| play::moves(&data)));
            if moves {
                playing.push(((doc.path.clone(), image.hash.clone()), side));
            }
            // What plays brings its own pictures, once it has begun.
            if side <= image.asked || moves && theater.plays(&(doc.path.clone(), image.hash.clone())) {
                continue;
            }
            image.asked = side;
            if let Some(data) = doc.file.image(&image.hash) {
                let _ = self.ask.send(Wanted { file: doc.path.clone(), hash: image.hash.clone(), data: data.into_owned(), side });
            }
        }
        playing.sort_by_key(|(_, side)| std::cmp::Reverse(*side));
        playing.truncate(play::MOST);
        theater.show(playing, |(_, hash)| doc.file.image(hash).map(std::borrow::Cow::into_owned));
    }

    /// Stops all that plays, until the next frame is drawn: nobody sees the window.
    pub fn rest(&self) {
        self.theater.borrow_mut().show(Vec::new(), |_| None);
    }

    pub fn take(&self, viewer: &mut Viewer) {
        self.studio.take(viewer);
        let mut theater = self.theater.borrow_mut();
        let mut ready = Vec::new();
        while let Ok(decoded) = self.done.try_recv() {
            let name = (decoded.file, decoded.hash);
            // A still that comes late does not stop what plays by now.
            if !theater.plays(&name) {
                ready.extend(images::upload(&viewer.gpu, &decoded.pixels).map(|texture| (name, texture)));
            }
        }
        ready.extend(theater.take(&viewer.gpu));
        for ((file, hash), texture) in ready {
            for doc in viewer.docs.iter_mut().filter(|doc| doc.path == file) {
                let at = doc.images.iter().position(|image| image.hash == hash);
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
            if viewer.playing.is_none() {
                panels::draw(viewer, &mut ui);
            }
            let (scene, hits) = ui.finish();
            viewer.hits = hits;
            let scene = self.panels.end(scene);
            viewer.gpu.refill(&mut self.panels_upload, scene);
            if let Some(upload) = &mut self.panels_upload {
                thumbs::hang(&viewer.album, &scene.images, upload);
            }
            if viewer.active.is_none() {
                loader.studio.want(viewer);
            }
        }
        let mut ui = self.marks.begin(mouse);
        marks(viewer, &mut ui);
        let (scene, hits) = ui.finish();
        viewer.mark_hits = hits;
        let scene = self.marks.end(scene);
        viewer.gpu.refill(&mut self.marks_upload, scene);
        if let Some(upload) = &mut self.marks_upload {
            over::hang(viewer, &scene.images, upload);
        }
        viewer.stale = false;

        let (width, height) = (viewer.size.0 * viewer.scale, viewer.size.1 * viewer.scale);
        let camera = viewer.camera();
        let page = Camera { x: camera.x * viewer.scale, y: camera.y * viewer.scale, zoom: camera.zoom * viewer.scale };
        let encoder = match viewer.doc().and_then(|doc| Some((doc, doc.upload.as_ref()?))) {
            Some((doc, upload)) => {
                // What plays is alone.
                let span = viewer.stage().map_or(0..usize::MAX, |board| doc.span(board));
                viewer.gpu.page(commands, target, ground(viewer), upload, &doc.moment(), std::slice::from_ref(&span), page, (width, height))
            }
            None => viewer.gpu.begin(commands, target, ground(viewer)),
        };
        let Some(encoder) = encoder else { return };
        let points = Camera { x: 0.0, y: 0.0, zoom: viewer.scale };
        // On the start screen the marks are about its cards, which the panels draw.
        let home = viewer.active.is_none();
        for upload in if home { [&self.panels_upload, &self.marks_upload] } else { [&self.marks_upload, &self.panels_upload] }.into_iter().flatten() {
            viewer.gpu.draw(&encoder, upload, points, width, height);
        }
        encoder.endEncoding();
    }
}

/// Names over the boards, a line around what is hovered and picked, and what can be done with it.
fn marks(viewer: &Viewer, ui: &mut Ui<Action>) {
    let Some(doc) = viewer.doc() else { return at_home(viewer, ui) };
    if viewer.playing.is_some() {
        return over::playing(viewer, ui);
    }
    let camera = viewer.camera();
    let to_screen = Affine::translate((camera.x, camera.y)) * Affine::scale(camera.zoom);
    let view = viewer.view();
    let page = &doc.page;
    // A board has no name to show until it is drawn.
    let mut coming: HashMap<u64, f32> = HashMap::new();
    for (layer, left) in viewer.crew.iter().filter(|agent| agent.file == doc.path && doc.motion.is_some()).flat_map(Agent::pending) {
        coming.insert(layer, left);
    }
    let tint = |node: u32| if is_component(page.nodes[node as usize].kind) { COMPONENT } else { ACCENT };
    for node in page.children(NONE) {
        let layer = &page.nodes[node as usize];
        if !layer.visible || !(layer.kind.holds_children() && layer.kind != Kind::Group) || coming.contains_key(&layer.guid) && doc.motion.as_ref().is_some_and(|motion| motion.enters(node)) {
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
    }
    over::highlighted(viewer, doc, ui, view);
    work(viewer, doc, ui);
    // What floats is over all that is on the page, the agents too.
    if let Some(rect) = doc.selected().filter(|_| viewer.marquee().is_none() && viewer.carries.is_empty() && doc.lift.is_none()) {
        let size = format!("{} × {}", tenth(rect.width()), tenth(rect.height()));
        let name = match doc.selection[..] {
            [node] => page.nodes[node as usize].name.clone(),
            _ => format!("{} selected", doc.selection.len()),
        };
        let alive = doc.selection.iter().any(|&node| doc.is_alive(page.ancestry(node)[0]));
        actions(ui, &name, &size, viewer.to_screen(rect), view, viewer.picked_glows(), alive);
    }
    if doc.whole().is_some_and(|whole| !viewer.to_screen(whole).overlaps(view)) {
        let text = "Nothing here. Show everything";
        let took = ui.width(text, 13.0, false) + 36.0;
        let (x, y) = (view.center().x as f32 - took / 2.0, view.center().y as f32);
        let rect = [x, y - 17.0, x + took, y + 17.0];
        ui.float(rect, 10.0);
        ui.text(text, x + 18.0, y, 13.0, false, TEXT, took, ALL);
        ui.hit(rect, Action::ZoomFit);
    }
    over::carried(viewer, doc, ui, view);
}

/// The agents at work: lights around what each one works on, a glow on what it just touched, and
/// its cursor with its name.
fn work(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>) {
    let view = viewer.view();
    let place = |guid: u64| doc.place(guid).map(|node| viewer.to_screen(bounds(&doc.page, node)));
    if let Some(agent) = viewer.arriving() {
        sketch(viewer, ui, agent, view);
    }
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
    let solo = here().filter(|(_, agent)| agent.works()).count() < 2;
    for (_, agent) in here() {
        // One with no area of its own is where its hand is.
        let at_hand = || agent.at_layer().filter(|_| agent.area.is_none() && agent.building()).and_then(|layer| doc.board_of(layer));
        if let Some(board) = at_hand().or(agent.board).filter(|_| !given(agent)).and_then(place) {
            frame(ui, agent, board, view, viewer.calm);
            status(ui, agent, board, view, viewer.calm, &mut pills);
        }
        let age = agent.age();
        for &(layer, start) in agent.touched.iter().filter(|(_, start)| age >= *start && age < start + GLOW) {
            let Some(node) = doc.place(layer) else { continue };
            trace(ui, viewer.to_screen(bounds(&doc.page, node)), view, age - start, tint(doc, node, agent, solo), viewer.calm);
        }
        if let Some((node, since)) = agent.drawing().and_then(|(layer, since)| Some((doc.place(layer)?, since))).filter(|_| !viewer.calm) {
            let within = at_hand().or(agent.board).and_then(place).map_or(view, |board| board.intersect(view));
            let layer = &doc.page.nodes[node as usize];
            measure(ui, &layer.name, (layer.w, layer.h), viewer.to_screen(bounds(&doc.page, node)), within, view, since, tint(doc, node, agent, solo));
        }
    }
    for (at, agent) in here().filter(|(_, agent)| (agent.works() || agent.done() && agent.turned() < TURN && !viewer.calm) && !given(agent) && agent.placed == agent.page) {
        cursor(viewer, ui, at, agent, view);
    }
}

/// What color a layer is drawn in: the agent's, so that each is told apart or, with one alone,
/// by what the layer is.
fn tint(doc: &Doc, node: u32, agent: &Agent, solo: bool) -> Rgba {
    match doc.page.nodes[node as usize].kind {
        _ if !solo => agent.color(),
        Kind::Text => [1.0, 0.8, 0.32, 1.0],
        Kind::Component | Kind::ComponentSet | Kind::Instance => [0.74, 0.56, 1.0, 1.0],
        Kind::Vector | Kind::Ellipse => [1.0, 0.5, 0.68, 1.0],
        Kind::Rect => [0.42, 0.9, 0.66, 1.0],
        _ => agent.color(),
    }
}

/// A layer as it is made, `t` seconds in: its outline is drawn from two corners, the others get
/// a handle, and the lines fade once the layer fills it.
fn trace(ui: &mut Ui<Action>, rect: Rect, view: Rect, t: f32, [r, g, b, _]: Rgba, calm: bool) {
    if !rect.overlaps(view) {
        return;
    }
    let fade = 1.0 - ((t - 0.4) / (GLOW - 0.4)).clamp(0.0, 1.0);
    let line = [r, g, b, fade * fade];
    let [x0, y0, x1, y1] = corners(rect.inset(1.0));
    if calm {
        return ui.ring([x0, y0, x1, y1], 2.0, 1.5, line, ALL);
    }
    let (w, h) = (x1 - x0, y1 - y0);
    // A light wash, as of a brush that goes over it.
    ui.fill([x0, y0, x1, y1], 1.0, [r, g, b, 0.16 * (1.0 - ease(t / 0.5))], ALL);
    let drawn = ease(t / 0.42);
    // Along the longer way first, then down.
    let (across, down) = ((drawn * 1.6).min(1.0) * w, (drawn * 1.6 - 0.6).clamp(0.0, 1.0) * h);
    ui.fill([x0, y0, x0 + across, y0 + 1.5], 0.0, line, ALL);
    ui.fill([x1 - across, y1 - 1.5, x1, y1], 0.0, line, ALL);
    if down > 0.0 {
        ui.fill([x1 - 1.5, y0, x1, y0 + down], 0.0, line, ALL);
        ui.fill([x0, y1 - down, x0 + 1.5, y1], 0.0, line, ALL);
    }
    let handle = 3.0 * spring(t / 0.3);
    if w.min(h) > 14.0 && handle > 0.5 {
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            ui.fill([x - handle, y - handle, x + handle, y + handle], 1.0, line, ALL);
            ui.fill([x - handle + 1.25, y - handle + 1.25, x + handle - 1.25, y + handle - 1.25], 0.5, white(fade * fade), ALL);
        }
    }
}

/// Of the layer an agent is drawing: guides along its edges over the board it is on, and its
/// name and size.
#[allow(clippy::too_many_arguments)]
fn measure(ui: &mut Ui<Action>, name: &str, (w, h): (f32, f32), rect: Rect, within: Rect, view: Rect, since: f32, [r, g, b, _]: Rgba) {
    if !rect.overlaps(view) {
        return;
    }
    let come = ease(since / 0.18);
    let guide = [r, g, b, 0.42 * come * (1.0 - (since / NAMED).clamp(0.0, 1.0) * 0.5)];
    let [x0, y0, x1, y1] = corners(within);
    for y in [rect.y0, rect.y1].into_iter().filter(|y| (within.y0..within.y1).contains(y)) {
        ui.fill([x0, y as f32 - 0.5, x1, y as f32 + 0.5], 0.0, guide, ALL);
    }
    for x in [rect.x0, rect.x1].into_iter().filter(|x| (within.x0..within.x1).contains(x)) {
        ui.fill([x as f32 - 0.5, y0, x as f32 + 0.5, y1], 0.0, guide, ALL);
    }
    let size = format!("{} × {}", w.round(), h.round());
    let (named, sized) = (ui.width(name, 11.0, true).min(150.0), ui.width(&size, 11.0, false));
    let wide = named + sized + 22.0;
    let x = (rect.x0 as f32).clamp(view.x0 as f32 + 6.0, (view.x1 as f32 - wide - 6.0).max(view.x0 as f32 + 6.0));
    // Under the layer: what is over it is the name of its board, and the status.
    let y = (rect.y1 as f32 + 15.0).clamp(view.y0 as f32 + 14.0, view.y1 as f32 - 70.0) + 4.0 * (1.0 - come);
    ui.fill([x, y - 9.0, x + wide, y + 9.0], 5.0, [r, g, b, come], ALL);
    ui.text(name, x + 7.0, y, 11.0, true, [0.07, 0.07, 0.09, come], named, ALL);
    ui.text(&size, x + 14.0 + named, y, 11.0, false, [0.07, 0.07, 0.09, 0.75 * come], sized + 1.0, ALL);
}

/// The boxes of the sketch an agent makes on a page that is still empty, on a square of one, each
/// with the hue of what it could be.
const SKETCH: [([f32; 4], usize); 10] = [
    ([0.0, 0.0, 1.0, 0.11], 0),
    ([0.03, 0.035, 0.13, 0.075], 1),
    ([0.84, 0.03, 0.97, 0.08], 2),
    ([0.06, 0.2, 0.5, 0.29], 3),
    ([0.06, 0.32, 0.42, 0.36], 3),
    ([0.06, 0.42, 0.2, 0.5], 2),
    ([0.58, 0.19, 0.94, 0.55], 4),
    ([0.06, 0.64, 0.33, 0.93], 0),
    ([0.365, 0.64, 0.635, 0.93], 1),
    ([0.67, 0.64, 0.94, 0.93], 4),
];

/// An agent at an empty page, before the first layer is there: it sketches, rubs it out and starts
/// again, so that it shows that someone is at it.
fn sketch(viewer: &Viewer, ui: &mut Ui<Action>, agent: &Agent, view: Rect) {
    const STEP: f32 = 0.42;
    let Some([left, top, right, bottom]) = panels::easel(viewer) else { return };
    let (w, h) = (right - left, bottom - top);
    let hues: [Rgba; 5] = [agent.color(), [1.0, 0.5, 0.68, 1.0], [0.42, 0.9, 0.66, 1.0], [1.0, 0.8, 0.32, 1.0], [0.74, 0.56, 1.0, 1.0]];
    let whole = SKETCH.len() as f32 * STEP + 1.6;
    let t = if viewer.calm { whole - 1.0 } else { agent.turned() % whole };
    let left_over = 1.0 - ((t - whole + 0.6) / 0.6).clamp(0.0, 1.0);
    let place = |[x0, y0, x1, y1]: [f32; 4]| [left + x0 * w, top + y0 * h, left + x1 * w, top + y1 * h];
    let [r, g, b, _] = agent.color();
    ui.ring([left, top, right, bottom], 6.0, 1.0, [r, g, b, 0.28], ALL);
    if !viewer.calm {
        ui.light([left, top, right, bottom], 6.0, agent.turn(), 9.0, [r, g, b, 1.0], ALL);
    }
    for (at, (rect, hue)) in SKETCH.iter().enumerate() {
        let since = t - at as f32 * STEP;
        if since <= 0.0 {
            break;
        }
        let ([x0, y0, x1, y1], [r, g, b, _]) = (place(*rect), hues[*hue]);
        let drawn = ease(since / 0.5);
        ui.fill([x0, y0, x1, y1], 4.0, [r, g, b, 0.13 * ease((since - 0.2) / 0.5) * left_over], ALL);
        let line = [r, g, b, (0.9 - 0.55 * ease((since - 0.5) / 0.8)) * left_over];
        ui.fill([x0, y0, x0 + (x1 - x0) * drawn, y0 + 1.25], 0.0, line, ALL);
        ui.fill([x1 - (x1 - x0) * drawn, y1 - 1.25, x1, y1], 0.0, line, ALL);
        ui.fill([x0, y1 - (y1 - y0) * drawn, x0 + 1.25, y1], 0.0, line, ALL);
        ui.fill([x1 - 1.25, y0, x1, y0 + (y1 - y0) * drawn], 0.0, line, ALL);
    }
    // The hand is where the last line is.
    let end = |at: usize| {
        let [_, _, x, y] = place(SKETCH[at.min(SKETCH.len() - 1)].0);
        (x - 6.0, y - 6.0)
    };
    let at = (t / STEP) as usize;
    let (from, to, go) = (end(at.saturating_sub(1)), end(at), ease((t / STEP).fract() * 1.3));
    pointer(ui, (from.0 + (to.0 - from.0) * go, from.1 + (to.1 - from.1) * go), &agent.name, agent.color(), 1.0, view);
}

pub fn corners(rect: Rect) -> Box4 {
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
        _ if agent.done() => {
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
                ui.light(corners(edge), 3.0, agent.turn(), 9.0, [r, g, b, came], ALL);
            }
        }
    }
}

/// An agent's cursor and its name.
fn cursor(viewer: &Viewer, ui: &mut Ui<Action>, at: usize, agent: &Agent, view: Rect) {
    let done = agent.done();
    let fade = if done { 1.0 - ease(agent.turned() / TURN) } else if agent.quiet() { 0.45 } else { 1.0 };
    let (mut spot, camera) = (agent.at(), viewer.camera());
    if agent.busy() && !viewer.calm {
        // A hand is never quite still.
        let t = f64::from(agent.turned());
        spot += kurbo::Vec2::new((t * 1.3).sin() * 2.0, (t * 1.9).cos() * 1.6) / camera.zoom;
    }
    let at_page = ((spot.x * camera.zoom + camera.x) as f32, (spot.y * camera.zoom + camera.y) as f32);
    if let Some(since) = agent.looked().filter(|since| *since < 0.8 && !viewer.calm) {
        // It looks at what it came to.
        let ([r, g, b, _], out) = (agent.color(), ease(since / 0.8));
        let half = 6.0 + 20.0 * out;
        ui.ring([at_page.0 - half, at_page.1 - half, at_page.0 + half, at_page.1 + half], half, 1.5, [r, g, b, 0.7 * (1.0 - out)], ALL);
    }
    let area = pointer(ui, at_page, &agent.name, agent.color(), fade, view);
    if !done {
        ui.hit(area, Action::Agent(at));
    }
}

/// A cursor with a name, and the box they take.
fn pointer(ui: &mut Ui<Action>, (x, y): (f32, f32), name: &str, [r, g, b, _]: Rgba, fade: f32, view: Rect) -> Box4 {
    let color = [r, g, b, fade];
    let took = ui.width(name, 12.5, true).min(180.0);
    let [x0, y0, x1, y1] = corners(view);
    // One that works out of view waits at the edge.
    let x = x.clamp(x0 + 8.0, (x1 - took - 48.0).max(x0 + 8.0));
    let y = y.clamp(y0 + 8.0, (y1 - 52.0).max(y0 + 8.0));
    let tag = [x + 16.0, y + 18.0, x + 34.0 + took, y + 42.0];
    ui.shadow([tag[0], tag[1] + 2.0, tag[2], tag[3] + 2.0], 6.0, 8.0, [0.0, 0.0, 0.0, 0.3 * fade]);
    ui.icon(Icon::CursorEdge, (x + 9.0, y + 9.0), 22.0, white(fade), ALL);
    ui.icon(Icon::Cursor, (x + 9.0, y + 9.0), 22.0, color, ALL);
    ui.fill(tag, 6.0, color, ALL);
    ui.text(name, tag[0] + 9.0, y + 30.0, 12.5, true, [0.07, 0.07, 0.09, fade], took + 1.0, ALL);
    [x, y, tag[2], tag[3]]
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
    if agent.done() {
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
    ui.text_at(&status.text, x + 20.0, y + 5.0 * (1.0 - come), 11.5, [tr, tg, tb, ta * come], ALL);
    if busy {
        ellipsis(ui, agent, (x + 23.0 + took, y), [tr, tg, tb], calm, ALL);
        if ago > 0.0 {
            ui.text(&status.ago, x + 20.0 + took + DOTS + 4.0, y, 11.5, false, DIM, ago, ALL);
        }
    }
}

/// Three dots that ripple while there is work.
fn ellipsis(ui: &mut Ui<Action>, agent: &Agent, (x, y): (f32, f32), [r, g, b]: [f32; 3], calm: bool, clip: u32) {
    for dot in 0..3u8 {
        let wave = if calm { 1.0 } else { 0.5 + 0.5 * (agent.turned() * 5.0 - f32::from(dot) * 0.9).sin() };
        let left = x + f32::from(dot) * 4.5;
        ui.fill([left, y + 2.0 - wave, left + 2.0, y + 4.0 - wave], 1.0, [r, g, b, 0.35 + 0.6 * wave], clip);
    }
}

/// Over the cards of the start screen: lights around those someone works on and, in their
/// pictures, around the boards; and in words, what is being done.
fn at_home(viewer: &Viewer, ui: &mut Ui<Action>) {
    if viewer.palette.is_some() {
        return;
    }
    let view = viewer.view();
    let clip = ui.clip(corners(view), 0.0);
    for card in &viewer.cards {
        let on = || viewer.crew.iter().filter(|agent| agent.file == card.wanted.path);
        let boards = viewer.album.thumbs.get(&card.wanted.path).map_or(&[][..], |thumb| &thumb.boards);
        let inside = ui.clip(card.picture, 7.0);
        let [x0, y0, x1, y1] = card.picture;
        for agent in on().filter(|agent| agent.works()) {
            let Some((_, rect)) = boards.iter().find(|(guid, _)| Some(*guid) == agent.board) else { continue };
            let [left, top, right, bottom] = corners(rect.inset(0.004));
            let rect = [x0 + left * (x1 - x0), y0 + top * (y1 - y0), x0 + right * (x1 - x0), y0 + bottom * (y1 - y0)];
            let [r, g, b, _] = agent.color();
            // On a few points there is no telling a light from a stain, and what is under the bar
            // stays there.
            if rect[2] - rect[0] > 16.0 && rect[3] - rect[1] > 12.0 && y0 >= view.y0 as f32 {
                ui.ring(rect, 2.0, 1.25, [r, g, b, if agent.busy() { 0.8 } else { 0.35 }], inside);
                if agent.busy() && !viewer.calm {
                    ui.light(rect, 2.0, agent.turn(), 5.0, [r, g, b, 1.0], inside);
                }
            }
        }
        let Some(agent) = on().filter(|agent| agent.busy()).max_by_key(|agent| agent.seen) else { continue };
        let [r, g, b, _] = agent.color();
        ui.ring(card.rect, 12.0, 1.25, [r, g, b, if viewer.calm { 0.8 } else { 0.4 }], clip);
        if !viewer.calm {
            ui.light(card.rect, 12.0, agent.turn(), 9.0, [r, g, b, 1.0], clip);
        }
        let (x, y) = panels::caption(card);
        let status = agent.status();
        let said = match on().filter(|agent| agent.busy()).count() {
            1 => format!("{} · {}", agent.name, status.text),
            count => format!("{count} designing · {}", status.text),
        };
        let room = x1 - x - panels::faces(on().count()) - 24.0;
        let took = ui.text(&said, x, y, 11.5, false, [r, g, b, 1.0], room, clip);
        ellipsis(ui, agent, (x + took + 3.0, y), [r, g, b], viewer.calm, clip);
    }
}

/// A dashed box, as much of it as is in view.
pub fn dashes(ui: &mut Ui<Action>, rect: Rect, view: Rect, color: Rgba) {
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
fn actions(ui: &mut Ui<Action>, name: &str, size: &str, by: Rect, view: Rect, glows: bool, alive: bool) {
    let highlight = if glows { "Highlighted" } else { "Highlight" };
    let mut buttons = vec![(Icon::Spark, highlight, Action::Highlight), (Icon::Image, "Copy PNG", Action::CopyImage), (Icon::Code, "Code", Action::CopyCode), (Icon::Copy, "Reference", Action::CopyReference), (Icon::Export, "Export", Action::Export)];
    if alive {
        buttons.insert(0, (Icon::Play, "Play", Action::Play));
    }
    let (name_wide, size_wide) = (ui.width(name, 12.5, true).min(180.0), ui.width(size, 12.0, false));
    let widths = buttons.iter().map(|(_, text, _)| ui.width(text, 12.5, false) + 40.0).collect::<Vec<_>>();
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
        let lit = glows && icon == Icon::Spark;
        ui.icon(icon, (x + 17.0, middle), 14.0, if lit { over::AMBER } else { DIM }, ALL);
        ui.text(text, x + 30.0, middle, 12.5, false, if lit { over::AMBER } else { TEXT }, width, ALL);
        ui.hit(area, action);
        x += width;
    }
}
