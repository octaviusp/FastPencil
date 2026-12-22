//! Things on their way onto the canvas: held over it, where they would go, and how they land.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use fastpencil_core::page::{Kind, NONE, Paint};
use kurbo::{Point, Rect, Vec2};

use crate::doc::{Doc, bounds};
use crate::gpu::Texture;
use crate::intake::{Item, Place, Source, lay};
use crate::motion::ease;

/// How large something is taken to be until it is known.
const UNKNOWN: (f64, f64) = (320.0, 200.0);
/// How long a landed one stays over its layer, which has its own picture by then.
const LANDED: f32 = 0.4;
pub const REFUSED: f32 = 0.45;
const LEFT: f32 = 0.14;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Under the pointer.
    Held,
    /// Let go: it glides to its place, and waits there for its layer.
    Landing,
    Landed,
    Refused,
    /// Taken out of the window again.
    Left,
}

/// What is known of one of the things.
#[derive(Default)]
pub struct Seen {
    pub size: Option<(f64, f64)>,
    pub texture: Option<Texture>,
}

pub struct Carry {
    pub number: u64,
    pub file: PathBuf,
    /// The page it is over.
    pub page: u64,
    pub items: Vec<Item>,
    pub seen: Vec<Seen>,
    /// Where it goes, and since when.
    pub place: Place,
    pub aimed: Instant,
    /// The box on the page of what it goes in; a page has none.
    pub around: Option<Rect>,
    pub phase: Phase,
    /// When the phase began.
    pub since: Instant,
    /// The pointer and, after it on a spring, the things. On screen.
    pub pointer: Point,
    pub shown: Point,
    speed: Vec2,
    stepped: Instant,
}

impl Carry {
    pub fn new(number: u64, file: PathBuf, page: u64, items: Vec<Item>, (place, around): (Place, Option<Rect>), pointer: Point) -> Self {
        let now = Instant::now();
        let seen = items.iter().map(|_| Seen::default()).collect();
        Self { number, file, page, items, seen, place, aimed: now, around, phase: Phase::Held, since: now, pointer, shown: pointer, speed: Vec2::ZERO, stepped: now }
    }

    pub fn turn(&mut self, phase: Phase) {
        (self.phase, self.since) = (phase, Instant::now());
    }

    pub fn age(&self) -> f32 {
        self.since.elapsed().as_secs_f32()
    }

    pub fn aim(&mut self, (place, around): (Place, Option<Rect>), pointer: Point) {
        if (place.into, place.fills) != (self.place.into, self.place.fills) {
            self.aimed = Instant::now();
        }
        (self.place, self.around, self.pointer) = (place, around, pointer);
    }

    /// Whether it has nothing more to show.
    pub fn over(&self) -> bool {
        match self.phase {
            Phase::Held => false,
            // Whatever became of it, nobody waits longer than a download may take.
            Phase::Landing => self.since.elapsed() > Duration::from_secs(45),
            Phase::Landed => self.age() > LANDED,
            Phase::Refused => self.age() > REFUSED,
            Phase::Left => self.age() > LEFT,
        }
    }

    pub fn fade(&self) -> f32 {
        match self.phase {
            Phase::Held | Phase::Landing => 1.0,
            Phase::Landed => 1.0 - ((self.age() - 0.15) / (LANDED - 0.15)).clamp(0.0, 1.0),
            Phase::Refused => 1.0 - ease((self.age() - 0.25) / (REFUSED - 0.25)),
            Phase::Left => 1.0 - (self.age() / LEFT).min(1.0),
        }
    }

    /// Whether something of it still moves.
    pub fn moving(&self) -> bool {
        self.phase != Phase::Held || self.speed.hypot() > 2.0 || (self.shown - self.pointer).hypot() > 0.3 || self.age() < 0.3 || self.aimed.elapsed() < Duration::from_millis(300)
    }

    /// Lets the things follow the pointer a little behind, as if they had weight.
    pub fn step(&mut self, calm: bool) {
        let time = self.stepped.elapsed().as_secs_f64().min(0.05);
        self.stepped = Instant::now();
        if calm {
            return self.shown = self.pointer;
        }
        let steps = (time / 0.004).ceil().max(1.0);
        for _ in 0..steps as usize {
            self.speed += ((self.pointer - self.shown) * 900.0 - self.speed * 50.0) * (time / steps);
            self.shown += self.speed * (time / steps);
        }
    }

    /// Where the things will lie on the page.
    pub fn spots(&self) -> Vec<Rect> {
        if let (true, Some(around)) = (self.place.fills, self.around) {
            return vec![around];
        }
        let sizes: Vec<(f64, f64)> = self.seen.iter().map(|seen| seen.size.unwrap_or(UNKNOWN)).collect();
        let from = self.around.map_or(Vec2::ZERO, |around| around.origin().to_vec2());
        lay(&self.place, &sizes).into_iter().map(|rect| rect + from).collect()
    }

    /// The size of the only one there is, once known.
    pub fn size(&self) -> Option<(f64, f64)> {
        if let [seen] = &self.seen[..] { seen.size } else { None }
    }

    pub fn downloads(&self) -> bool {
        self.items.iter().all(|item| matches!(item[..], [Source::Address(_), ..]))
    }
}

/// Whether a picture can be what fills a layer: a shape or a frame with nothing in it.
pub fn fillable(doc: &Doc, node: u32) -> bool {
    let layer = &doc.page.nodes[node as usize];
    !layer.inside && (matches!(layer.kind, Kind::Rect | Kind::Ellipse) || layer.kind == Kind::Frame && layer.parent != NONE && doc.page.children(node).next().is_none())
}

/// Whether a layer shows a picture or a video.
pub fn pictured(doc: &Doc, node: u32) -> bool {
    doc.page.nodes[node as usize].fills.iter().any(|fill| matches!(fill, Paint::Image { .. }))
}

/// The place that fills a layer.
pub fn fills(doc: &Doc, node: u32) -> (Place, Option<Rect>) {
    let layer = &doc.page.nodes[node as usize];
    let place = Place { into: layer.guid, name: layer.name.clone(), fills: true, replaces: pictured(doc, node), at: (0.0, 0.0), room: Some((layer.w.into(), layer.h.into())), laid_out: false };
    (place, Some(bounds(&doc.page, node)))
}

/// Where a thing let go at a point of the page would go: the shape there, unless it has to lie
/// `over` it, else the innermost frame that is not a copy, else the page.
pub fn aim(doc: &Doc, point: Point, over: bool) -> (Place, Option<Rect>) {
    let nodes = &doc.page.nodes;
    let holds = |node: u32| node != NONE && matches!(nodes[node as usize].kind, Kind::Frame | Kind::Component);
    let (mut holder, mut shape) = (None, None);
    let mut at = 0;
    while at < nodes.len() {
        let node = &nodes[at];
        let local = node.world.inverse() * point;
        let within = local.x >= 0.0 && local.y >= 0.0 && local.x <= node.w.into() && local.y <= node.h.into();
        let copy = node.kind == Kind::Instance;
        if !node.visible || (node.clips || copy) && !within {
            at = node.end as usize;
            continue;
        }
        if within {
            let here = at as u32;
            // What is on top of a shape hides it, and is in the same frame or in another.
            if holds(here) {
                (holder, shape) = (Some(here), None);
            } else if matches!(node.kind, Kind::Rect | Kind::Ellipse) || copy {
                (holder, shape) = (Some(node.parent).filter(|&above| holds(above)), None);
            }
            // One as large as what it is in is the ground of it, and not a place for a picture.
            let area = |node: u32| f64::from(nodes[node as usize].w) * f64::from(nodes[node as usize].h);
            if fillable(doc, here) && (node.parent == NONE || area(here) < area(node.parent) * 0.9) {
                shape = Some(here);
            }
        }
        at = if copy { node.end as usize } else { at + 1 };
    }
    if let Some(shape) = shape.filter(|_| !over) {
        return fills(doc, shape);
    }
    // An empty frame is a shape too: beside what is in it, over it means in it.
    let Some(holder) = holder else {
        let name = doc.pages.iter().find(|(at, _)| *at == doc.at).map_or_else(String::new, |(_, name)| name.clone());
        return (Place { into: doc.page.guid, name, fills: false, replaces: false, at: (point.x, point.y), room: None, laid_out: false }, None);
    };
    let layer = &nodes[holder as usize];
    let local = layer.world.inverse() * point;
    let place = Place { into: layer.guid, name: layer.name.clone(), fills: false, replaces: false, at: (local.x, local.y), room: Some((layer.w.into(), layer.h.into())), laid_out: layer.layout.is_some() };
    (place, Some(bounds(&doc.page, holder)))
}
