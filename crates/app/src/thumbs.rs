//! Small pictures of designs for the start screen, drawn on a thread of their own from the files
//! as they are on disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use fastpencil_core::page::{self, NONE};
use fastpencil_core::{FigFile, select};
use kurbo::Rect;

use crate::doc::bounds;
use crate::gpu::{Gpu, Texture, Upload};
use crate::images::{self, Pixels};
use crate::shot::Sheet;
use crate::ui::Box4;
use crate::viewer::Viewer;

/// The box a picture fits in, in pixels: a card at two pixels a point.
const WIDE: f64 = 640.0;
const TALL: f64 = 400.0;
/// How wide a card's picture is for its height.
pub const SHAPE: f32 = (WIDE / TALL) as f32;
/// What is left free around the boards, as a share of the height.
const MARGIN: f64 = 0.07;
/// Pictures kept, at about a megabyte each.
const MOST: usize = 24;

/// Which picture: of a file as it was at a time, and of the page where the work is.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub page: Option<u64>,
}

/// A design on the start screen, where it shows.
pub struct Card {
    pub wanted: Wanted,
    pub rect: Box4,
    pub picture: Box4,
}

struct Drawn {
    wanted: Wanted,
    pixels: Option<Pixels>,
    boards: Vec<(u64, Rect)>,
}

pub struct Thumb {
    wanted: Wanted,
    pub texture: Option<Texture>,
    /// The layers on the page itself and where the picture has them, from 0 to 1.
    pub boards: Vec<(u64, Rect)>,
    /// When it was last on screen, to know which to let go.
    seen: u64,
}

#[derive(Default)]
pub struct Album {
    pub thumbs: HashMap<PathBuf, Thumb>,
    asked: Vec<Wanted>,
    frame: u64,
}

pub struct Studio {
    ask: Sender<Wanted>,
    done: Receiver<Drawn>,
}

/// The page to show of a design: the one asked for, else the one with the most screens, since
/// the first often holds the components.
fn page_of(file: &FigFile, wanted: Option<u64>) -> Option<usize> {
    let index = &file.doc.index;
    let guid = |at: usize| index.records[index.pages[at]].guid;
    if let Some(at) = wanted.and_then(|wanted| (0..index.pages.len()).find(|&at| guid(at) == wanted)) {
        return Some(at);
    }
    let shown = select::Outline::new(file).pages().map(|(at, ..)| at).collect::<Vec<_>>();
    let count = |at: usize| {
        let on = index.records.iter().filter(|record| record.parent == guid(at));
        on.fold((0, 0), |(screens, all), record| (screens + usize::from(record.ty != index.ids.symbol && record.ty != index.ids.instance), all + 1))
    };
    let best = shown.into_iter().map(|at| (count(at), at)).filter(|((_, all), _)| *all > 0);
    best.max_by_key(|&((screens, all), at)| (screens, all, std::cmp::Reverse(at))).map(|(_, at)| at)
}

fn draw(gpu: &Gpu, wanted: &Wanted) -> Option<(Pixels, Vec<(u64, Rect)>)> {
    let file = FigFile::open_kept(&wanted.path).ok()?;
    let at = page_of(&file, wanted.page)?;
    let page = page::build(&file, &page::variables(&file), at).ok()?;
    let boards: Vec<(u64, Rect)> = page.children(NONE).filter(|&node| page.nodes[node as usize].visible).map(|node| (page.nodes[node as usize].guid, bounds(&page, node))).collect();
    let whole = boards.iter().map(|(_, rect)| *rect).reduce(|a, b| a.union(b))?;
    // All of it, in the middle of the card.
    let room = (WIDE - TALL * MARGIN * 2.0, TALL * (1.0 - MARGIN * 2.0));
    let zoom = (room.0 / whole.width().max(1.0)).min(room.1 / whole.height().max(1.0)).min(2.0);
    let part = Rect::from_center_size(whole.center(), (WIDE / zoom, TALL / zoom));
    let pixels = Sheet::with(gpu, &file, &page, &[], 512).and_then(|sheet| sheet.part(part, zoom)).ok()?;
    let share = |rect: Rect| Rect::new((rect.x0 - part.x0) / part.width(), (rect.y0 - part.y0) / part.height(), (rect.x1 - part.x0) / part.width(), (rect.y1 - part.y0) / part.height());
    Some((pixels, boards.into_iter().map(|(guid, rect)| (guid, share(rect))).collect()))
}

impl Studio {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let (ask, asked) = channel::<Wanted>();
        let (give, done) = channel();
        std::thread::spawn(move || {
            // Begun when there is something to draw: a window on one design needs none of it.
            let mut gpu = None;
            for wanted in asked {
                if gpu.is_none() {
                    gpu = Gpu::new().ok();
                }
                let drawn = gpu.as_ref().and_then(|gpu| objc2::rc::autoreleasepool(|_| draw(gpu, &wanted)));
                let (pixels, boards) = drawn.map_or((None, Vec::new()), |(pixels, boards)| (Some(pixels), boards));
                if give.send(Drawn { wanted, pixels, boards }).is_err() {
                    return;
                }
                wake();
            }
        });
        Self { ask, done }
    }

    /// Asks for the pictures of the cards just laid out, once for each version.
    pub fn want(&self, viewer: &mut Viewer) {
        let album = &mut viewer.album;
        album.frame += 1;
        for Card { wanted, .. } in &viewer.cards {
            let known = album.thumbs.get_mut(&wanted.path).is_some_and(|thumb| {
                thumb.seen = album.frame;
                thumb.wanted == *wanted
            });
            // One at a time for each file: an agent saves faster than anyone looks.
            if !known && !album.asked.iter().any(|asked| asked.path == wanted.path) {
                album.asked.push(wanted.clone());
                let _ = self.ask.send(wanted.clone());
            }
        }
    }

    pub fn take(&self, viewer: &mut Viewer) {
        for Drawn { wanted, pixels, boards } in self.done.try_iter() {
            let texture = pixels.and_then(|pixels| images::upload(&viewer.gpu, &pixels));
            let album = &mut viewer.album;
            album.asked.retain(|asked| asked.path != wanted.path);
            album.thumbs.insert(wanted.path.clone(), Thumb { wanted, texture, boards, seen: album.frame });
            // Those on screen stay, however many a large window shows.
            let frame = album.frame;
            while album.thumbs.len() > MOST {
                let away = album.thumbs.iter().filter(|(_, thumb)| thumb.seen < frame);
                let Some(oldest) = away.min_by_key(|(_, thumb)| thumb.seen).map(|(path, _)| path.clone()) else { break };
                album.thumbs.remove(&oldest);
            }
            // The file may have changed again: the cards laid out anew ask for what they lack.
            viewer.refresh();
        }
    }
}

/// What a file's picture goes by among the images of the interface.
pub fn name(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Puts the pictures there are in their places among the images of the interface.
pub fn hang(album: &Album, names: &[String], upload: &mut Upload) {
    for (at, name) in names.iter().enumerate() {
        if let Some(texture) = album.thumbs.get(Path::new(name)).and_then(|thumb| thumb.texture.as_ref()) {
            upload.renew_image(at, texture);
        }
    }
}
