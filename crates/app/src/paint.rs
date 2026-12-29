//! One frame: the page, the marks over it, the panels. Each is one draw call, and only what
//! changed is built again: a pan rebuilds the marks and nothing else.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use fastpencil_core::page::{Kind, NONE, Rgba};
use kurbo::{Affine, Rect};
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandEncoder, MTLTexture};

use crate::crew::Agent;
use crate::doc::{Doc, bounds, is_component};
use crate::gpu::{Camera, Lattice, Upload};
use crate::hero::Hero;
use crate::icons::Icon;
use crate::images::{self, Pixels};
use crate::over;
use crate::panels;
use crate::play::{self, Theater};
use crate::stage::Encoder;
use crate::start;
use crate::thumbs::{self, Studio};
use crate::ui::{ALL, BONE, Box4, DIM, GROUND, INNER, Kept, OVER, SIGNAL, TEXT, Ui, faded};
use crate::viewer::{Action, Viewer};
use crate::work::{BESIDE, WORDS, work};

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
    pub hero: Hero,
}

/// The canvas behind the page: the file's own color, unless it is one of the usual grays.
fn ground(viewer: &Viewer) -> Rgba {
    let Some(doc) = viewer.doc() else { return GROUND };
    let [r, g, b, _] = doc.page.background;
    let gray = (r - g).abs() < 0.02 && (g - b).abs() < 0.02;
    if gray { GROUND } else { [r, g, b, 1.0] }
}

/// The points of the canvas, which go along with the page, and a ring that spreads through them
/// while an agent works.
fn canvas(viewer: &Viewer) -> Lattice {
    let (camera, [r, g, b, _], scale) = (viewer.camera(), ground(viewer), viewer.scale);
    let origin = [camera.x, camera.y].map(|at| ((at.rem_euclid(24.0) * scale).round() / scale) as f32);
    let mut lattice = Lattice::new(viewer.size, origin, scale, viewer.time());
    lattice.light = f32::from(u8::from(r * 0.3 + g * 0.59 + b * 0.11 > 0.5));
    if let Some((spot, [r, g, b, _])) = viewer.hand_at().filter(|_| !viewer.calm) {
        lattice.hand = [(spot.x * camera.zoom + camera.x) as f32, (spot.y * camera.zoom + camera.y) as f32];
        lattice.agent = [r, g, b, 1.0];
    }
    lattice
}

impl Painter {
    pub fn paint(&mut self, viewer: &mut Viewer, loader: &Loader, commands: &ProtocolObject<dyn MTLCommandBuffer>, target: &ProtocolObject<dyn MTLTexture>) {
        loader.want(viewer);
        if let Some(at) = viewer.active {
            viewer.docs[at].step(&viewer.gpu);
        }
        let mouse = viewer.mouse;
        if std::mem::take(&mut viewer.panels_stale) || self.panels_upload.is_none() {
            let mut ui = self.panels.begin(mouse, viewer.scale);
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
        let mut ui = self.marks.begin(mouse, viewer.scale);
        marks(viewer, &mut ui);
        let (scene, hits) = ui.finish();
        viewer.mark_hits = hits;
        let scene = self.marks.end(scene);
        viewer.gpu.refill(&mut self.marks_upload, scene);
        if let Some(upload) = &mut self.marks_upload {
            over::hang(viewer, &scene.images, upload);
        }
        viewer.stale = false;
        let home = viewer.active.is_none();
        self.hero.prepare(viewer, commands);

        let (width, height) = (viewer.size.0 * viewer.scale, viewer.size.1 * viewer.scale);
        let camera = viewer.camera();
        let page = Camera { x: camera.x * viewer.scale, y: camera.y * viewer.scale, zoom: camera.zoom * viewer.scale };
        let (points, time) = (Camera { x: 0.0, y: 0.0, zoom: viewer.scale }, viewer.time());
        let draw = |encoder: &Encoder, upload: &Option<Upload>| {
            if let Some(upload) = upload {
                viewer.gpu.draw(encoder, upload, points, (width, height), time);
            }
        };
        let beneath = |encoder: &Encoder| {
            if viewer.playing.is_none() {
                viewer.gpu.draw_lattice(encoder, &canvas(viewer));
            }
        };
        let encoder = match viewer.doc().and_then(|doc| Some((doc, doc.upload.as_ref()?))) {
            Some((doc, upload)) => {
                // What plays is alone.
                let span = viewer.stage().map_or(0..usize::MAX, |board| doc.span(board));
                viewer.gpu.page(commands, target, ground(viewer), &beneath, upload, &doc.moment(), std::slice::from_ref(&span), page, (width, height))
            }
            None => viewer.gpu.begin(commands, target, ground(viewer)),
        };
        let Some(encoder) = encoder else { return };
        if home {
            self.hero.show(&encoder, start::veil(viewer));
        }
        // On the start screen the marks are about its cards, which the panels draw.
        let (first, second) = if home { (&self.panels_upload, &self.marks_upload) } else { (&self.marks_upload, &self.panels_upload) };
        draw(&encoder, first);
        draw(&encoder, second);
        encoder.endEncoding();
    }
}

/// Names over the boards, a line around what is hovered and picked, and what can be done with it.
fn marks(viewer: &Viewer, ui: &mut Ui<Action>) {
    let Some(doc) = viewer.doc() else { return start::marks(viewer, ui) };
    if viewer.playing.is_some() {
        return over::playing(viewer, ui);
    }
    let (view, page) = (viewer.view(), &doc.page);
    if let Some((nodes, by)) = doc.held() {
        over::lifted(viewer, doc, nodes, by, ui);
    }
    names(viewer, doc, ui, view);
    if let Some(node) = viewer.hover.filter(|&node| !doc.selection.contains(&node) && (node as usize) < page.nodes.len()) {
        outline(viewer, doc, ui, node, 0.0, 1.0);
    }
    doc.selection.iter().for_each(|&node| outline(viewer, doc, ui, node, 3.0, 1.5));
    if let Some(rect) = viewer.marquee() {
        ui.fill(corners(rect), 0.0, faded(BONE, 0.08), ALL);
        ui.ring(corners(rect), 0.0, 1.0, BONE, ALL);
    }
    over::highlighted(viewer, doc, ui, view);
    crate::variants::around(viewer, doc, ui, view);
    work(viewer, doc, ui);
    // What floats is over all that is on the page, the agents too.
    if let Some(rect) = doc.selected().filter(|_| viewer.marquee().is_none() && viewer.carries.is_empty() && doc.lift.is_none()) {
        handles(ui, viewer.to_screen(rect));
        let size = format!("{} × {}", tenth(rect.width()), tenth(rect.height()));
        let name = match doc.selection[..] {
            [node] => page.nodes[node as usize].name.clone(),
            _ => format!("{} selected", doc.selection.len()),
        };
        let alive = doc.selection.iter().any(|&node| doc.is_alive(page.ancestry(node)[0]));
        actions(viewer, ui, &name, &size, viewer.to_screen(rect), alive);
    }
    if doc.whole().is_some_and(|whole| !viewer.to_screen(whole).overlaps(view)) {
        let text = "Nothing here. Show everything";
        let took = ui.width(text, 13.0, false) + 36.0;
        let (x, y) = (view.center().x as f32 - took / 2.0, view.center().y as f32);
        let rect = [x, y - 18.0, x + took, y + 18.0];
        ui.float(rect);
        ui.text(text, x + 18.0, y, 13.0, false, TEXT, took, ALL);
        ui.hit(rect, Action::ZoomFit);
    }
    over::carried(viewer, doc, ui, view);
}

/// The names of the boards. One has none to show until it is drawn.
fn names(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>, view: Rect) {
    let page = &doc.page;
    let coming: HashSet<u64> = viewer.crew.iter().filter(|agent| agent.file == doc.path && doc.motion.is_some()).flat_map(Agent::pending).map(|(layer, _)| layer).collect();
    for node in page.children(NONE) {
        let layer = &page.nodes[node as usize];
        if !layer.visible || !(layer.kind.holds_children() && layer.kind != Kind::Group) || coming.contains(&layer.guid) && doc.motion.as_ref().is_some_and(|motion| motion.enters(node)) {
            continue;
        }
        let rect = viewer.to_screen(bounds(page, node));
        if rect.x1 < view.x0 || rect.x0 > view.x1 || rect.y0 < view.y0 || rect.y0 > view.y1 + 20.0 || rect.width() < 24.0 {
            continue;
        }
        let color = if doc.selection.contains(&node) || viewer.hover == Some(node) { TEXT } else { DIM };
        let (mut x, y) = (rect.x0 as f32, rect.y0 as f32 - 19.0);
        let from = x;
        let shared = rect.width() > BESIDE && viewer.crew.iter().any(|agent| agent.board == Some(layer.guid) && agent.file == doc.path);
        let mut room = rect.width() as f32 - if shared { WORDS as f32 } else { 0.0 };
        if is_component(layer.kind) && room > 40.0 {
            // Its icon says what it is.
            ui.icon(Icon::Component, (x + 5.0, y), 10.5, color, ALL);
            (x, room) = (x + 16.0, room - 16.0);
        }
        let took = ui.text(&layer.name, x, y, 12.0, false, color, room, ALL);
        ui.hit([from, y - 10.0, x + took, y + 10.0], Action::Layer(node));
    }
}

/// A line around a layer, `gap` points away from it.
fn outline(viewer: &Viewer, doc: &Doc, ui: &mut Ui<Action>, node: u32, gap: f64, width: f32) {
    let (camera, layer) = (viewer.camera(), &doc.page.nodes[node as usize]);
    let to_screen = Affine::translate((camera.x, camera.y)) * Affine::scale(camera.zoom);
    let away = gap / camera.zoom;
    let (at, more) = (to_screen * layer.world * Affine::translate((-away, -away)), away as f32 * 2.0);
    let radius = if gap > 0.0 { 0.0 } else { layer.radii[0] };
    ui.ring_at(at, [layer.w + more, layer.h + more], radius, width / camera.zoom as f32, BONE);
}

/// A cell on each corner of what is picked.
fn handles(ui: &mut Ui<Action>, rect: Rect) {
    let [x0, y0, x1, y1] = corners(rect.inset(3.0)).map(|value| ui.whole(value));
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        ui.fill([x - 4.0, y - 4.0, x + 4.0, y + 4.0], 0.0, BONE, ALL);
    }
}

pub fn corners(rect: Rect) -> Box4 {
    [rect.x0, rect.y0, rect.x1, rect.y1].map(|value| value as f32)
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
            let dash = if lying { [at, across - 0.5, end, across + 0.5] } else { [across - 0.5, at, across + 0.5, end] };
            ui.fill(dash.map(|value| value as f32), 0.0, color, ALL);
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
fn actions(viewer: &Viewer, ui: &mut Ui<Action>, name: &str, size: &str, by: Rect, alive: bool) {
    let (view, glows) = (viewer.view(), viewer.picked_glows());
    let highlight = if glows { "Highlighted" } else { "Highlight" };
    let mut buttons = vec![(Icon::Mark, highlight, Action::Highlight), (Icon::Image, "Copy PNG", Action::CopyImage), (Icon::Code, "Code", Action::CopyCode), (Icon::Copy, "Reference", Action::CopyReference), (Icon::Export, "Export", Action::Export)];
    if alive {
        buttons.insert(0, (Icon::Play, "Play", Action::Play));
    }
    let widths = buttons.iter().map(|(_, text, _)| tool_width(ui, text)).collect::<Vec<_>>();
    let sized = ui.value_width(size, 11.0);
    let rest = 14.0 + 12.0 + sized + 14.0 + widths.iter().sum::<f32>() + 2.0 * widths.len() as f32 + 4.0;
    // The name gives up its width before the card goes past the window.
    let named = ui.width(name, 13.0, true).min(180.0).min((view.x1 as f32 - 24.0 - rest).max(36.0));
    let total = rest + named;
    // Under the layer, or as near as the window lets it and clear of the strips below.
    let below = 112.0 + panels::stacked(viewer);
    let left = ui.whole((by.center().x as f32 - total / 2.0).clamp(12.0, (view.x1 as f32 - total - 12.0).max(12.0)));
    let top = ui.whole((by.y1 as f32 + 16.0).clamp(view.y0 as f32 + 12.0, (view.y1 as f32 - below).max(view.y0 as f32 + 12.0)));
    let rect = [left, top, left + total, top + 40.0];
    ui.float(rect);
    ui.hit(rect, Action::Nothing);
    let middle = top + 20.0;
    ui.text(name, left + 14.0, middle, 13.0, true, TEXT, named, ALL);
    ui.value(size, left + 26.0 + named, middle, 11.0, DIM, sized + 1.0, ALL);
    let mut x = left + 40.0 + named + sized;
    for ((icon, text, action), width) in buttons.into_iter().zip(widths) {
        tool(ui, icon, text, (x, middle), width, if glows && icon == Icon::Mark { SIGNAL } else { TEXT }, action);
        x += width + 2.0;
    }
}

pub fn tool_width(ui: &mut Ui<Action>, text: &str) -> f32 {
    (ui.width(text, 12.5, false) + 44.0).ceil()
}

/// A button of a strip: an icon and a word.
pub fn tool(ui: &mut Ui<Action>, icon: Icon, text: &str, (x, middle): (f32, f32), width: f32, color: Rgba, action: Action) {
    let area = [x, middle - 16.0, x + width, middle + 16.0];
    if ui.hovered(area) {
        ui.fill(area, INNER, OVER, ALL);
    }
    ui.icon(icon, (x + 18.0, middle), 14.0, color, ALL);
    if width > 43.0 {
        ui.text(text, x + 33.0, middle, 12.5, false, color, width - 43.0, ALL);
    }
    ui.hit(area, action);
}
