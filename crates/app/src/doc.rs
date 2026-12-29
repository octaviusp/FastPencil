//! One open file: its page as drawn, where it is looked at from, and what is picked.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fastpencil_core::code::{self, Language};
use fastpencil_core::components::{self, Component};
use fastpencil_core::edit::{self, Target};
use fastpencil_core::page::{self, Kind, NONE, Page};
use fastpencil_core::scene::{self, Glyphs, Scene};
use fastpencil_core::{FigFile, Result, select};
use kurbo::{Affine, Point, Rect, Vec2};

use crate::gpu::{Camera, Gpu, Upload};
use fastpencil_core::life::{Life, Touch};
use crate::motion::{Motion, Still};
use crate::stage::Moment;

/// An image of the page: how large it is drawn, in page units.
pub struct Shown {
    pub hash: String,
    pub side: f32,
    /// Where the page shows it.
    pub places: Vec<Rect>,
    /// The longer side last asked for, in pixels.
    pub asked: usize,
    /// Whether it is more than a still, once looked at.
    pub moves: Option<bool>,
}

/// A version of a file read from disk, its page ready to be drawn. Made on any thread.
pub struct Read {
    file: FigFile,
    pages: Vec<(usize, String)>,
    components: Vec<Component>,
    at: usize,
    page: Page,
    scene: Scene,
    still: Still,
}

impl Read {
    /// Whether nothing was written since it was read.
    pub fn is_last(&self) -> bool {
        !self.file.changed_on_disk()
    }

    /// With the page that has the id `shown` or, without one there, the first with something on it.
    pub fn new(path: &Path, shown: Option<u64>) -> Result<Self> {
        let file = FigFile::open_kept(path)?;
        let mut pages: Vec<(usize, String)> = select::Outline::new(&file).pages().map(|(at, _, name)| (at, name.trim().to_owned())).collect();
        pages.retain(|(_, name)| name != "Internal Only Canvas");
        let components = components::list(&file)?;
        let same = shown.and_then(|shown| (0..file.doc.index.pages.len()).find(|&at| page_guid(&file, at) == Some(shown)));
        let first = || pages.iter().find(|(at, _)| count(&file, *at) > 0).or(pages.first()).map_or(0, |(at, _)| *at);
        let at = same.unwrap_or_else(first);
        let (page, scene, still) = drawn(&file, at)?;
        Ok(Self { file, pages, components, at, page, scene, still })
    }
}

fn drawn(file: &FigFile, at: usize) -> Result<(Page, Scene, Still)> {
    let page = page::build(file, &page::variables(file), at)?;
    let scene = scene::build(file, &page, &mut Glyphs::default());
    let still = Still::of(&page, &scene);
    Ok((page, scene, still))
}

fn page_guid(file: &FigFile, page: usize) -> Option<u64> {
    let index = &file.doc.index;
    index.pages.get(page).map(|&record| index.records[record].guid)
}

/// How many layers lie on a page itself.
fn count(file: &FigFile, page: usize) -> usize {
    let guid = page_guid(file, page);
    file.doc.index.records.iter().filter(|record| Some(record.parent) == guid).count()
}

pub struct Doc {
    pub path: PathBuf,
    pub file: FigFile,
    pub pages: Vec<(usize, String)>,
    pub at: usize,
    pub page: Page,
    pub upload: Option<Upload>,
    pub images: Vec<Shown>,
    pub cameras: Vec<Option<Camera>>,
    /// What is picked, in the order it was.
    pub selection: Vec<u32>,
    pub components: Vec<Component>,
    /// The file is not there any more; this is its last version.
    pub gone: bool,
    still: Still,
    /// The layers of the page by their id, but for those inside copies.
    places: HashMap<u64, u32>,
    /// The last edit on its way in.
    pub motion: Option<Motion>,
    pub life: Life,
    pub lift: Option<Lift>,
}

/// Layers in a hand. The page has them where they are by now; what is drawn has not been built
/// again since they were taken, and shows them there by their pose.
pub struct Lift {
    nodes: Vec<u32>,
    by: Vec2,
}

/// Where a layer was in what it is in, and where a hand put it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift {
    pub layer: u64,
    pub from: Point,
    pub to: Point,
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|data| data.modified()).ok()
}

/// A layer's box on the page.
pub fn bounds(page: &Page, node: u32) -> Rect {
    let node = &page.nodes[node as usize];
    node.world.transform_rect_bbox(Rect::new(0.0, 0.0, node.w.into(), node.h.into()))
}

pub fn is_component(kind: Kind) -> bool {
    matches!(kind, Kind::Component | Kind::ComponentSet | Kind::Instance)
}

impl Doc {
    pub fn open(path: &Path, gpu: &Gpu) -> Result<Self> {
        let Read { file, pages, components, at, page, scene, still } = Read::new(path, None)?;
        let cameras = vec![None; file.doc.index.pages.len()];
        let mut doc = Self { path: path.to_path_buf(), file, pages, at, page, upload: None, images: Vec::new(), cameras, selection: Vec::new(), components, gone: false, still, places: HashMap::new(), motion: None, life: Life::default(), lift: None };
        doc.draw(&scene, gpu);
        Ok(doc)
    }

    pub fn title(&self) -> String {
        self.path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Uploads the page.
    fn draw(&mut self, scene: &Scene, gpu: &Gpu) {
        self.motion = None;
        self.life.take(&self.page, &scene.joints);
        self.places = self.page.nodes.iter().zip(0..).filter(|(node, _)| !node.inside).map(|(node, at)| (node.guid, at)).collect();
        let old = std::mem::take(&mut self.images);
        self.images = shown(scene);
        let before = self.upload.take();
        self.upload = gpu.upload(scene);
        // Images already decoded stay through a reload.
        if let (Some(before), Some(upload)) = (before, self.upload.as_mut()) {
            for (at, image) in self.images.iter_mut().enumerate() {
                let known = old.iter().position(|known| known.hash == image.hash);
                if let Some(texture) = known.and_then(|known| before.image(known)) {
                    upload.set_image(at, texture);
                    image.asked = known.map_or(0, |known| old[known].asked);
                    image.moves = known.and_then(|known| old[known].moves);
                }
            }
        }
    }

    pub fn show_page(&mut self, at: usize, gpu: &Gpu) -> Result<()> {
        let (page, scene, still) = drawn(&self.file, at)?;
        (self.at, self.page, self.still) = (at, page, still);
        self.selection.clear();
        self.images.clear();
        self.upload = None;
        (self.life, self.lift) = (Life::default(), None);
        self.draw(&scene, gpu);
        Ok(())
    }

    /// Why a layer cannot be moved by hand, if so.
    fn stays(&self, node: u32) -> Option<String> {
        let nodes = &self.page.nodes;
        let layer = &nodes[node as usize];
        if layer.inside {
            return Some(format!("{} is part of a copy: move the copy, or change its component", layer.name));
        }
        if let Some(&locked) = self.page.ancestry(node).iter().find(|&&at| nodes[at as usize].locked) {
            return Some(format!("{} is locked", nodes[locked as usize].name));
        }
        let above = nodes.get(layer.parent as usize).filter(|above| above.layout.is_some())?;
        Some(format!("{} is placed by the auto layout of {}", layer.name, above.name))
    }

    /// Takes what is picked in the hand; says what stays where it is, and why.
    pub fn lift(&mut self, gpu: &Gpu) -> Option<String> {
        let picked = &self.selection;
        // What is in a layer that moves goes along.
        let outer = |node: &u32| !self.page.ancestry(*node).iter().any(|above| above != node && picked.contains(above));
        let (stay, nodes): (Vec<u32>, Vec<u32>) = picked.iter().copied().filter(outer).partition(|&node| self.stays(node).is_some());
        let why = stay.first().and_then(|&node| self.stays(node));
        if !nodes.is_empty() {
            self.lift = Some(Lift { nodes, by: Vec2::ZERO });
            self.redrawn(gpu);
        }
        why
    }

    /// Moves what is in the hand to `by` from where it was taken, in whole pixels of the page.
    pub fn carry(&mut self, by: Vec2) {
        let Some(lift) = &mut self.lift else { return };
        let by = by.round();
        let step = Affine::translate(by - std::mem::replace(&mut lift.by, by));
        for &node in &lift.nodes {
            let parent = self.page.nodes[node as usize].parent;
            let above = self.page.nodes.get(parent as usize).map_or(Affine::IDENTITY, |above| above.world);
            let end = self.page.nodes[node as usize].end;
            self.page.nodes[node as usize..end as usize].iter_mut().for_each(|layer| layer.world = step * layer.world);
            let layer = &mut self.page.nodes[node as usize];
            layer.local = above.inverse() * layer.world;
        }
        self.life.held = (lift.nodes.clone(), by);
    }

    /// What is in the hand, and how far it went.
    pub fn held(&self) -> Option<(&[u32], Vec2)> {
        self.lift.as_ref().map(|lift| (&lift.nodes[..], lift.by))
    }

    /// Lets go of what is in the hand, there; what moved, to be written.
    pub fn set_down(&mut self, gpu: &Gpu) -> Vec<Shift> {
        let Some(Lift { nodes, by }) = self.lift.take() else { return Vec::new() };
        self.redrawn(gpu);
        if by == Vec2::ZERO {
            return Vec::new();
        }
        let shift = |&node: &u32| {
            let layer = &self.page.nodes[node as usize];
            let above = self.page.nodes.get(layer.parent as usize).map_or(Affine::IDENTITY, |above| above.world);
            let was = above.inverse() * Affine::translate(-by) * layer.world;
            Shift { layer: layer.guid, from: was.translation().to_point(), to: layer.local.translation().to_point() }
        };
        nodes.iter().map(shift).collect()
    }

    /// Builds what is drawn from the page as it is by now.
    fn redrawn(&mut self, gpu: &Gpu) {
        let apart = self.lift.as_ref().map_or(&[][..], |lift| &lift.nodes);
        let scene = scene::build_apart(&self.file, &self.page, &mut Glyphs::default(), apart);
        self.still = Still::of(&self.page, &scene);
        self.life.held = Default::default();
        self.draw(&scene, gpu);
    }

    /// How many layers lie on a page itself.
    pub fn count(&self, page: usize) -> usize {
        count(&self.file, page)
    }

    /// The layer on the canvas itself that a layer is in, or is, on whatever page.
    pub fn board_of(&self, guid: u64) -> Option<u64> {
        let index = &self.file.doc.index;
        let mut record = index.find(guid)?;
        loop {
            let above = index.find(index.records[record].parent)?;
            if index.records[above].ty == index.ids.canvas {
                return Some(index.records[record].guid);
            }
            record = above;
        }
    }

    /// The name of the component a layer is in, or is, on whatever page.
    pub fn component_of(&self, guid: u64) -> Option<&str> {
        let index = &self.file.doc.index;
        let mut record = index.find(guid)?;
        while index.records[record].ty != index.ids.canvas {
            if let Some(found) = self.components.iter().find(|component| component.guid == index.records[record].guid) {
                return Some(&found.name);
            }
            record = index.find(index.records[record].parent)?;
        }
        None
    }

    /// A layer on the page shown.
    pub fn place(&self, guid: u64) -> Option<u32> {
        self.places.get(&guid).copied()
    }

    /// A layer's name, on whatever page it is.
    pub fn name(&self, guid: u64) -> Option<String> {
        let record = self.file.doc.index.find(guid)?;
        Some(select::Outline::new(&self.file).layer(record).facts.name.to_string())
    }

    pub fn page_guid(&self, page: usize) -> Option<u64> {
        page_guid(&self.file, page)
    }

    /// The page a layer is on.
    pub fn page_of(&self, guid: u64) -> Option<usize> {
        let index = &self.file.doc.index;
        let mut record = index.find(guid)?;
        while index.records[record].ty != index.ids.canvas {
            record = index.find(index.records[record].parent)?;
        }
        index.pages.iter().position(|&page| page == record)
    }

    /// Sends the GPU the frame of an edit that is still coming in. The last one is the page.
    pub fn step(&mut self, gpu: &Gpu) {
        let (Some(motion), Some(upload)) = (&mut self.motion, self.upload.as_mut()) else { return };
        let age = motion.age();
        if age < motion.length {
            let (prims, clips) = motion.frame(&self.still, age);
            gpu.redraw(upload, prims, clips);
        } else {
            gpu.redraw(upload, &self.still.prims, &self.still.clips);
            self.motion = None;
        }
    }

    /// Whether a layer is still to be drawn.
    #[cfg(test)]
    pub fn waits(&self, node: u32) -> bool {
        self.motion.as_ref().is_some_and(|motion| motion.enters(node) && motion.waits(node, &self.still))
    }

    /// Whether the page and the area an agent works on are still there.
    pub fn holds(&self, page: u64, area: Option<&str>) -> bool {
        let area = area.and_then(fastpencil_core::select::parse_id);
        (0..self.cameras.len()).any(|at| self.page_guid(at) == Some(page)) && area.is_none_or(|area| self.page_of(area).is_some())
    }

    /// Shows layers of a page just turned to as if they were made now.
    pub fn enter(&mut self, starts: &HashMap<u64, f32>) {
        let made: HashSet<u64> = starts.keys().copied().collect();
        let mut before = self.still.clone();
        before.without(&self.page, &made);
        self.motion = Motion::new(&before, &self.still, &self.page, starts);
        self.life.arrive(&self.page, starts);
    }

    /// Brings what is alive to this moment; whether some of it goes on by itself.
    pub fn live(&mut self, touch: Touch, seen: Rect, calm: bool) -> bool {
        let programs = self.upload.as_ref().is_some_and(|upload| upload.runs(seen));
        if self.life.is_empty() && !programs {
            return false;
        }
        self.life.step(&self.page, touch, seen, programs, calm)
    }

    pub fn moment(&self) -> Moment<'_> {
        Moment { poses: &self.life.poses, time: self.life.time }
    }

    /// Whether something in a layer moves, by itself or for the pointer.
    pub fn is_alive(&self, node: u32) -> bool {
        self.life.within(&self.page, node) || self.upload.as_ref().is_some_and(|upload| upload.runs(bounds(&self.page, node)))
    }

    /// What is drawn for a layer and all in it.
    pub fn span(&self, node: u32) -> std::ops::Range<usize> {
        self.still.spans.get(node as usize).map_or(0..usize::MAX, |span| span.start as usize..span.end as usize)
    }

    /// Takes the file as another program left it: the same page, view and pick where they remain.
    /// With `starts`, what changed on the page moves there, each layer from its time on.
    pub fn accept(&mut self, mut read: Read, gpu: &Gpu, starts: Option<&HashMap<u64, f32>>) -> Result<()> {
        let shown = self.page.guid;
        // The person turned the page while this was read.
        if read.page.guid != shown
            && let Some(at) = (0..read.file.doc.index.pages.len()).find(|&at| page_guid(&read.file, at) == Some(shown))
        {
            read.at = at;
            (read.page, read.scene, read.still) = drawn(&read.file, at)?;
        }
        // An edit that lands on another goes on from what is on screen.
        let frame = self.motion.as_mut().map(|motion| motion.frame(&self.still, motion.age())).map(|(prims, clips)| (prims.to_vec(), clips.to_vec()));
        let picked = self.targets();
        let camera = |at: usize| (0..self.cameras.len()).find(|&old| self.page_guid(old) == page_guid(&read.file, at)).and_then(|old| self.cameras[old]);
        let cameras = (0..read.file.doc.index.pages.len()).map(camera).collect();
        let mut old = std::mem::replace(&mut self.still, read.still);
        if let Some((prims, clips)) = frame {
            (old.prims, old.clips) = (prims, clips);
        }
        (self.file, self.pages, self.components, self.at, self.page, self.cameras) = (read.file, read.pages, read.components, read.at, read.page, cameras);
        self.draw(&read.scene, gpu);
        if let Some(starts) = starts.filter(|_| self.page.guid == shown) {
            self.motion = Motion::new(&old, &self.still, &self.page, starts);
            self.life.arrive(&self.page, starts);
        }
        self.selection = self.found(&picked);
        Ok(())
    }

    /// Goes back to what the file says.
    pub fn reread(&mut self, gpu: &Gpu) {
        if let Ok(read) = Read::new(&self.path, Some(self.page.guid)) {
            let _ = self.accept(read, gpu, Some(&HashMap::new()));
        }
    }

    /// What is picked, to be found again in another version.
    pub fn targets(&self) -> Vec<Target> {
        self.selection.iter().map(|&node| Target::of(&self.file, &self.page, node)).collect()
    }

    pub fn found(&self, targets: &[Target]) -> Vec<u32> {
        targets.iter().filter_map(|target| edit::locate(&self.file, &self.page, target)).collect()
    }

    /// What is picked as React with Tailwind: each layer's own file, then those of the components it uses.
    pub fn code(&self) -> Result<String> {
        let index = &self.file.doc.index;
        let targets: Vec<_> = self.selection.iter().filter_map(|&node| index.find(self.page.nodes[node as usize].guid)).collect();
        let generated = code::generate(&self.file, &self.components, &targets, Language::Tailwind)?;
        let texts = generated.files.iter().filter_map(|file| Some((&file.path, std::str::from_utf8(&file.contents).ok()?)));
        Ok(texts.map(|(path, text)| format!("// ==> {path}\n{text}\n")).collect())
    }

    pub fn whole(&self) -> Option<Rect> {
        self.page.children(NONE).filter(|&node| self.page.nodes[node as usize].visible).map(|node| bounds(&self.page, node)).reduce(|a, b| a.union(b))
    }

    pub fn selected(&self) -> Option<Rect> {
        self.selection.iter().map(|&node| bounds(&self.page, node)).reduce(|a, b| a.union(b))
    }

    /// What a box drawn from `from` picks: the layers it touches on the canvas or, when it began
    /// on a board, those of that board.
    pub fn boxed(&self, from: Point, rect: Rect) -> Vec<u32> {
        let seen = |node: &u32| self.page.nodes[*node as usize].visible;
        let board = self.page.children(NONE).filter(seen).filter(|&node| bounds(&self.page, node).contains(from)).last();
        let touched = |node: &u32| bounds(&self.page, *node).overlaps(rect);
        let inside: Vec<u32> = board.map(|board| self.page.children(board).filter(seen).filter(touched).collect()).unwrap_or_default();
        // A box that leaves the board is about boards.
        match board.filter(|&board| bounds(&self.page, board).union(rect) == bounds(&self.page, board)) {
            Some(_) => inside,
            None => self.page.children(NONE).filter(seen).filter(touched).collect(),
        }
    }

    /// What a click at a point means: the component there or, `deeper`, the next one inside what
    /// is picked. Where there is none it is the board, the layer that lies on the canvas itself.
    pub fn pick(&self, point: Point, deeper: bool) -> Option<u32> {
        let nodes = &self.page.nodes;
        let mut board = None;
        // The components at the point, each within the one before.
        let mut chain: Vec<u32> = Vec::new();
        let mut at = 0;
        while at < nodes.len() {
            let node = &nodes[at];
            let local = node.world.inverse() * point;
            let within = local.x >= 0.0 && local.y >= 0.0 && local.x <= node.w.into() && local.y <= node.h.into();
            if !node.visible || (node.clips && !within) {
                at = node.end as usize;
                continue;
            }
            if within && node.parent == NONE {
                board = Some(at as u32);
                chain.clear();
            }
            // A set only holds its variants: one of those is what was meant.
            if within && matches!(node.kind, Kind::Component | Kind::Instance) {
                chain.retain(|&above| nodes[above as usize].end as usize > at);
                chain.push(at as u32);
            }
            at += 1;
        }
        let current = chain.iter().position(|&node| self.selection == [node]);
        match current {
            Some(current) if deeper => chain.get(current + 1).or(chain.get(current)).copied(),
            _ => chain.first().copied().or(board),
        }
    }

    /// A layer in the words the CLI takes. A layer inside an instance goes by the one it copies,
    /// which is where it can be read and changed.
    pub fn reference(&self, node: u32) -> String {
        let node = &self.page.nodes[node as usize];
        format!("\"{}\" {} in {}", node.name, node.id(), self.path.display())
    }
}

/// The images a scene places and the largest each is drawn.
fn shown(scene: &Scene) -> Vec<Shown> {
    let mut images: Vec<Shown> = scene.images.iter().map(|hash| Shown { hash: hash.clone(), side: 0.0, places: Vec::new(), asked: 0, moves: None }).collect();
    for prim in scene.prims.iter().filter(|prim| prim.paint_kind == 2) {
        let word = |at: u32| scene.words[(prim.paint + at) as usize];
        let (w, h) = (f32::from_bits(word(2)), f32::from_bits(word(3)));
        let [a, b, c, d] = prim.matrix;
        let Some(image) = images.get_mut(word(0) as usize) else { continue };
        image.side = image.side.max((w * a.hypot(b)).max(h * c.hypot(d)));
        let at = kurbo::Affine::new([a, b, c, d, prim.offset[0], prim.offset[1]].map(f64::from));
        image.places.push(at.transform_rect_bbox(Rect::new(0.0, 0.0, w.into(), h.into())));
    }
    images
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &Path, script: &str) {
        let mut file = FigFile::open(path).unwrap();
        edit::run(&mut file, script).unwrap();
        file.save(path).unwrap();
    }

    #[test]
    fn an_edit_comes_in_and_ends_as_the_page_itself() {
        let path = std::env::temp_dir().join(format!("fastpencil-motion-{}.fig", std::process::id()));
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        change(&path, "new frame Card in \"Page 1\" w=200 h=100 fill=#FF0000 radius=8; new rect Gone in \"Page 1\" x=400 w=50 h=50 fill=#000000");
        let gpu = Gpu::new().unwrap();
        let mut doc = Doc::open(&path, &gpu).unwrap();
        let reload = |doc: &mut Doc| doc.accept(Read::new(&path, Some(doc.page.guid)).unwrap(), &gpu, Some(&HashMap::new())).unwrap();
        change(&path, "set Card w=300 fill=#0000FF; rm Gone; new text Title in Card text=Hello");
        reload(&mut doc);
        let (motion, still) = (doc.motion.as_mut().expect("something moves"), &doc.still);
        let width = |prims: &[scene::Prim]| prims[0].rect[2];
        let first = motion.frame(still, 0.0).0;
        assert!((width(first) - 200.0).abs() < 0.01 && first.last().unwrap().opacity == 0.0);
        let half = motion.frame(still, 0.1).0;
        assert!(width(half) > 200.0 && width(half) < 300.0);
        let last = motion.frame(still, motion.length);
        assert!(last.0 == still.prims && last.1 == still.clips);
        assert_eq!(motion.gone.len(), 1);
        assert!(motion.length < 0.8);
        // Nothing changed, so nothing moves.
        doc.motion = None;
        reload(&mut doc);
        assert!(doc.motion.is_none());
        std::fs::remove_file(path).unwrap();
    }
}
