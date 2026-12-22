//! What an edit looks like as it lands. A page is compared with the one it takes the place of:
//! a layer that is new comes in, one that changed goes over to its new place, size and color,
//! and text is typed. Only primitives move; the page itself is already the new one.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use fastpencil_core::page::{Kind, NONE, Page};
use fastpencil_core::scene::{Clip, Prim, Scene, kind};
use kurbo::{Point, Rect};

use crate::doc::bounds;

const ENTER: f32 = 0.30;
const MORPH: f32 = 0.34;
const LETTER: f32 = 0.10;
/// Between one letter typed and the next, and the longest a whole text takes.
const KEY: f32 = 0.028;
const TYPING: f32 = 0.6;
/// The outline of a new layer is drawn this long before the layer fills it.
const LEAD: f32 = 0.12;

/// What the front of an agent's marks still takes to pass over the last layer once that is there.
const TAIL: f32 = crate::crew::SHOWS - LEAD - ENTER;

/// A page as it was drawn, kept to compare the next one with.
#[derive(Default, Clone)]
pub struct Still {
    /// What a layer is known by from one version to the next.
    keys: Vec<u64>,
    texts: Vec<u64>,
    boxes: Vec<Rect>,
    /// The layer each primitive draws.
    owners: Vec<u32>,
    pub prims: Vec<Prim>,
    pub clips: Vec<Clip>,
    /// The primitives of each layer and all in it.
    pub spans: Vec<std::ops::Range<u32>>,
}

fn hashed(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl Still {
    pub fn of(page: &Page, scene: &Scene) -> Self {
        let mut keys: Vec<u64> = Vec::with_capacity(page.nodes.len());
        let mut owners = vec![0; scene.prims.len()];
        for (at, node) in page.nodes.iter().enumerate() {
            // Layers of a copy share their ids with the component's: the copy tells them apart.
            keys.push(if node.inside { hashed((keys[node.parent as usize], node.guid)) } else { node.guid });
            // A layer comes after the one it is in, so the innermost has the last word.
            let span = &scene.spans[at];
            owners[span.start as usize..span.end as usize].fill(at as u32);
        }
        Self {
            keys,
            texts: page.nodes.iter().map(|node| node.text.as_ref().map_or(0, |text| hashed(&text.chars))).collect(),
            boxes: (0..page.nodes.len() as u32).map(|at| bounds(page, at)).collect(),
            owners,
            prims: scene.prims.clone(),
            clips: scene.clips.clone(),
            spans: scene.spans.clone(),
        }
    }

    /// The page before some of its layers were made, for one that was not on screen then.
    pub fn without(&mut self, page: &Page, made: &HashSet<u64>) {
        let mut hidden = vec![false; page.nodes.len()];
        for (at, node) in page.nodes.iter().enumerate() {
            hidden[at] = made.contains(&node.guid) && !node.inside || node.parent != NONE && hidden[node.parent as usize];
            if hidden[at] {
                self.keys[at] = u64::MAX;
            }
        }
    }

    fn by_layer(&self) -> HashMap<u64, (usize, Vec<u32>)> {
        let mut found: HashMap<u64, (usize, Vec<u32>)> = self.keys.iter().enumerate().filter(|(_, key)| **key != u64::MAX).map(|(at, key)| (*key, (at, Vec::new()))).collect();
        for (prim, owner) in self.owners.iter().enumerate() {
            if let Some((at, prims)) = found.get_mut(&self.keys[*owner as usize])
                && *at == *owner as usize
            {
                prims.push(prim as u32);
            }
        }
        found
    }
}

enum How {
    /// Grows a little into place around a point.
    Enter(Point),
    /// Shows, as a letter typed.
    Letter,
    /// Goes over from what was drawn.
    From(Box<Prim>),
}

struct Move {
    prim: u32,
    start: f32,
    how: How,
}

pub struct Motion {
    began: Instant,
    /// By when each starts. Those before `first` are over.
    moves: Vec<Move>,
    first: usize,
    clips: Vec<(u32, f32, Clip)>,
    /// The page as it stands: a frame changes only what moves in it.
    prims: Vec<Prim>,
    shown: Vec<Clip>,
    pub length: f32,
    /// The layers that were not there before, as they lie on the page.
    entering: HashSet<u32>,
    /// Where layers were that are gone.
    pub gone: Vec<Rect>,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    if a.is_finite() && b.is_finite() { a + (b - a) * t } else { b }
}

fn mixed<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|at| mix(a[at], b[at], t))
}

pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// Goes a little past the end and back.
pub fn spring(t: f32) -> f32 {
    let (over, back) = (1.4, t.clamp(0.0, 1.0) - 1.0);
    1.0 + (over + 1.0) * back.powi(3) + over * back.powi(2)
}

/// Whether two primitives look the same. Outlines and gradients live at other words in each
/// version, so those are left out.
fn alike(a: &Prim, b: &Prim) -> bool {
    let place = |prim: &Prim| (prim.matrix, prim.offset, prim.params, prim.radii, prim.kind, prim.paint_kind);
    place(a) == place(b) && a.opacity == b.opacity && (a.kind == kind::SHAPE || a.rect == b.rect) && (a.paint_kind != 0 || a.paint == b.paint)
}

fn between(from: &Prim, to: &Prim, t: f32) -> Prim {
    let mut prim = *to;
    prim.matrix = mixed(from.matrix, to.matrix, t);
    prim.offset = mixed(from.offset, to.offset, t);
    prim.opacity = mix(from.opacity, to.opacity, t);
    if from.kind == to.kind && to.kind != kind::SHAPE {
        prim.rect = mixed(from.rect, to.rect, t);
        prim.radii = mixed(from.radii, to.radii, t);
        prim.params = mixed(from.params, to.params, t);
    }
    if from.paint_kind == 0 && to.paint_kind == 0 {
        let (a, b) = (from.paint.to_le_bytes(), to.paint.to_le_bytes());
        prim.paint = u32::from_le_bytes(std::array::from_fn(|at| mix(a[at].into(), b[at].into(), t).round() as u8));
    }
    prim
}

impl Motion {
    /// How `new` comes out of `old`. `starts` says when the layers an agent named are reached,
    /// in seconds; what is in them goes along.
    pub fn new(old: &Still, new: &Still, page: &Page, starts: &HashMap<u64, f32>) -> Option<Self> {
        let known = old.by_layer();
        let mut start = vec![0.0f32; page.nodes.len()];
        // Where an entering layer grows from: a copy comes in as one.
        let mut pivots: Vec<Point> = Vec::with_capacity(page.nodes.len());
        let mut moves = Vec::new();
        let mut clips: HashMap<u32, (f32, Clip)> = HashMap::new();
        let mut entering = HashSet::new();
        let mut own: Vec<Vec<u32>> = vec![Vec::new(); page.nodes.len()];
        for (prim, owner) in new.owners.iter().enumerate() {
            own[*owner as usize].push(prim as u32);
        }
        for (at, node) in page.nodes.iter().enumerate() {
            let above = node.parent as usize;
            let named = starts.get(&node.guid).filter(|_| !node.inside);
            start[at] = named.copied().unwrap_or(if node.parent == NONE { 0.0 } else { start[above] });
            pivots.push(if node.inside { pivots[above] } else { new.boxes[at].center() });
            let prims = &own[at];
            let before = known.get(&new.keys[at]);
            if before.is_none_or(|(_, was)| !was.is_empty() && was.iter().all(|&from| old.prims[from as usize].opacity == 0.0)) {
                entering.insert(at as u32);
            }
            let same_text = before.is_some_and(|(was, _)| old.texts[*was] == new.texts[at]);
            if node.kind == Kind::Text && !same_text {
                let step = (TYPING / prims.len().max(1) as f32).min(KEY);
                moves.extend(prims.iter().enumerate().map(|(letter, &prim)| Move { prim, start: start[at] + 0.04 + letter as f32 * step, how: How::Letter }));
                continue;
            }
            let Some((_, was)) = before else {
                moves.extend(prims.iter().map(|&prim| Move { prim, start: start[at] + LEAD, how: How::Enter(pivots[at]) }));
                continue;
            };
            for (place, &prim) in prims.iter().enumerate() {
                let to = &new.prims[prim as usize];
                let Some(from) = was.get(place).map(|&from| &old.prims[from as usize]).filter(|_| was.len() == prims.len()) else {
                    // It gained or lost a fill or a border: the new ones show.
                    if was.get(place).is_none_or(|&from| !alike(&old.prims[from as usize], to)) {
                        moves.push(Move { prim, start: start[at], how: How::Letter });
                    }
                    continue;
                };
                if !alike(from, to) {
                    moves.push(Move { prim, start: start[at], how: How::From(Box::new(*from)) });
                }
                if let (Some(a), Some(b)) = (old.clips.get(from.clip as usize), new.clips.get(to.clip as usize))
                    && a.tested == b.tested
                    && (a.bounds, a.rect, a.offset, a.radii) != (b.bounds, b.rect, b.offset, b.radii)
                {
                    clips.entry(to.clip).or_insert((start[at], *a));
                }
            }
        }
        let there: HashSet<u64> = new.keys.iter().copied().collect();
        let mut gone: Vec<Rect> = Vec::new();
        for (at, key) in old.keys.iter().enumerate() {
            let rect = old.boxes[at];
            // The outermost of what went stands for the rest.
            if *key != u64::MAX && !there.contains(key) && !gone.iter().any(|known| known.contains(rect.center())) {
                gone.push(rect);
            }
        }
        if moves.is_empty() && clips.is_empty() && gone.is_empty() {
            return None;
        }
        let length = moves.iter().map(|one| one.start + one.how.takes()).chain(clips.values().map(|(start, _)| start + MORPH)).fold(MORPH, f32::max) + if entering.is_empty() { 0.0 } else { TAIL };
        let clips = clips.into_iter().map(|(at, (start, from))| (at, start, from)).collect();
        moves.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut prims = new.prims.clone();
        moves.iter().for_each(|one| one.set(new, &mut prims, 0.0));
        Some(Self { began: Instant::now(), moves, first: 0, clips, prims, shown: new.clips.clone(), length, entering, gone })
    }

    pub fn enters(&self, node: u32) -> bool {
        self.entering.contains(&node)
    }

    /// Whether nothing of a layer has started to show.
    #[cfg(test)]
    pub fn waits(&self, node: u32, still: &Still) -> bool {
        let age = self.age();
        self.moves.iter().filter(|one| still.owners[one.prim as usize] == node).all(|one| one.start > age)
    }

    pub fn age(&self) -> f32 {
        self.began.elapsed().as_secs_f32()
    }

    /// The primitives as they stand `age` seconds in, which only grows. What has not started
    /// waits as it was, so a frame costs what moves and not what is there.
    pub fn frame(&mut self, still: &Still, age: f32) -> (&[Prim], &[Clip]) {
        for one in self.moves[self.first..].iter().take_while(|one| one.start <= age) {
            one.set(still, &mut self.prims, ((age - one.start) / one.how.takes()).clamp(0.0, 1.0));
        }
        self.first += self.moves[self.first..].iter().take_while(|one| one.start + one.how.takes() <= age).count();
        for (at, start, from) in &self.clips {
            let (t, to, clip) = (ease((age - start) / MORPH), &still.clips[*at as usize], &mut self.shown[*at as usize]);
            clip.bounds = mixed(from.bounds, to.bounds, t);
            clip.inverse = mixed(from.inverse, to.inverse, t);
            clip.offset = mixed(from.offset, to.offset, t);
            clip.rect = mixed(from.rect, to.rect, t);
            clip.radii = mixed(from.radii, to.radii, t);
        }
        (&self.prims, &self.shown)
    }
}

impl Move {
    /// Puts its primitive where it is `t` of the way.
    fn set(&self, still: &Still, prims: &mut [Prim], t: f32) {
        let mut prim = still.prims[self.prim as usize];
        match &self.how {
            How::Letter => prim.opacity *= t,
            How::From(from) => prim = between(from, &prim, ease(t)),
            How::Enter(pivot) => {
                prim.opacity *= (t * 2.5).min(1.0);
                let scale = 0.9 + 0.1 * spring(t);
                prim.matrix = prim.matrix.map(|value| value * scale);
                let pivot = [pivot.x as f32, pivot.y as f32];
                prim.offset = std::array::from_fn(|axis| pivot[axis] + (prim.offset[axis] - pivot[axis]) * scale);
            }
        }
        prims[self.prim as usize] = prim;
    }
}

impl How {
    fn takes(&self) -> f32 {
        match self {
            Self::Enter(_) => ENTER,
            Self::Letter => LETTER,
            Self::From(_) => MORPH,
        }
    }
}
