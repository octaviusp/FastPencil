//! What a person drops or pastes on the canvas, on its way into the design: read, laid out and
//! put there by the same edit the CLI makes, under the same lock, off the main thread.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use fastpencil_core::edit::{self, Given};
use fastpencil_core::file::lock;
use fastpencil_core::media::{self, Kind, Media, Refused};
use fastpencil_core::FigFile;
use open_pencil_fig::index::guid_string;

use crate::doc::Shift;
use crate::images::{self, Pixels};

/// More at once would be a mistake.
pub const MOST: usize = 20;
/// The longer side of the picture that goes with the pointer.
const PREVIEW: usize = 512;
/// Between things put in one row.
const GAP: f64 = 24.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    Address(String),
    Data(Vec<u8>),
}

/// One thing dropped, with what else it can be had from when the first way fails.
pub type Item = Vec<Source>;

/// Where things go: in a layer, on a page, or as what fills a shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub into: u64,
    /// The name of it, to say so.
    pub name: String,
    pub fills: bool,
    /// The shape shows a picture already, which goes.
    pub replaces: bool,
    /// The middle of what is put there, from the corner of `into`.
    pub at: (f64, f64),
    /// The room there is; a page has no end.
    pub room: Option<(f64, f64)>,
    /// Auto layout decides where in it.
    pub laid_out: bool,
}

/// What there is to show of a thing before it is in the design.
pub struct Peek {
    pub size: (f64, f64),
    pub pixels: Option<Pixels>,
}

/// What a person did to a design, to undo it.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    Put { file: PathBuf, layers: Vec<u64> },
    /// A layer's record as it was, and as it became.
    Filled { file: PathBuf, layer: u64, before: Vec<u8>, after: Vec<u8> },
    Moved { file: PathBuf, shifts: Vec<Shift> },
    /// One variant shows in place of another.
    Picked { file: PathBuf, from: u64, to: u64 },
}

impl Done {
    pub fn file(&self) -> &Path {
        let (Self::Put { file, .. } | Self::Filled { file, .. } | Self::Moved { file, .. } | Self::Picked { file, .. }) = self;
        file
    }
}

pub enum News {
    /// Of a drag, by its number: what one of its things looks like.
    Peek(u64, usize, Peek),
    Put(u64, Result<Done, String>),
    /// The file, and what became of moving layers in it.
    Moved(PathBuf, Result<Done, String>),
    /// The variant picked, and what became of that.
    Picked(u64, Result<Done, String>),
    Undone(Result<Done, String>),
}

pub struct Intake {
    give: Sender<News>,
    news: Receiver<News>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// One edit after the other, in the order they were asked for.
    turn: Arc<Mutex<()>>,
}

impl Intake {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (give, news) = channel();
        Self { give, news, wake: Arc::new(wake), turn: Arc::default() }
    }

    pub fn take(&self) -> Vec<News> {
        self.news.try_iter().collect()
    }

    fn work(&self, job: impl FnOnce(&dyn Fn(News)) + Send + 'static) {
        let (give, wake) = (self.give.clone(), Arc::clone(&self.wake));
        std::thread::spawn(move || {
            job(&|news| {
                let _ = give.send(news);
                wake();
            });
        });
    }

    /// Looks at things while they are still held over the canvas. Nothing is downloaded for that.
    pub fn peek(&self, drag: u64, items: &[Item]) {
        let items = items.to_vec();
        self.work(move |tell| {
            for (at, item) in items.iter().enumerate() {
                let near = item.iter().find(|source| !matches!(source, Source::Address(_)));
                if let Some(peek) = near.and_then(peek) {
                    tell(News::Peek(drag, at, peek));
                }
            }
        });
    }

    pub fn put(&self, drag: u64, file: &Path, place: &Place, items: &[Item]) {
        let (file, place, items) = (file.to_owned(), place.clone(), items.to_vec());
        let turn = Arc::clone(&self.turn);
        self.work(move |tell| {
            // Read and downloaded all at once, and before anything is locked.
            let read: Vec<_> = std::thread::scope(|scope| {
                let work: Vec<_> = items.iter().map(|item| scope.spawn(|| read(item))).collect();
                work.into_iter().map(|work| work.join().unwrap_or_else(|_| Err("it could not be read".into()))).collect()
            });
            let _turn = turn.lock();
            tell(News::Put(drag, read.into_iter().collect::<Result<Vec<_>, _>>().and_then(|media| put(&file, &place, &items, media))));
        });
    }

    /// Writes where layers were put by hand.
    pub fn shift(&self, file: &Path, shifts: Vec<Shift>) {
        let (file, turn) = (file.to_owned(), Arc::clone(&self.turn));
        self.work(move |tell| {
            let _turn = turn.lock();
            let done = shift(&file, &shifts).map(|()| Done::Moved { file: file.clone(), shifts });
            tell(News::Moved(file, done));
        });
    }

    /// Shows a variant in place of the one that shows.
    pub fn pick(&self, file: &Path, from: u64, to: u64) {
        let (file, turn) = (file.to_owned(), Arc::clone(&self.turn));
        self.work(move |tell| {
            let _turn = turn.lock();
            tell(News::Picked(to, pick(&file, to).map(|()| Done::Picked { file, from, to })));
        });
    }

    pub fn undo(&self, done: Done) {
        let turn = Arc::clone(&self.turn);
        self.work(move |tell| {
            let _turn = turn.lock();
            tell(News::Undone(undo(&done).map(|()| done)));
        });
    }
}

/// What a thing is called in the design: its file's name, without what a script could trip on.
fn title(item: &Item, kind: Kind) -> String {
    let last = |path: &str| path.split(['?', '#']).next().and_then(|path| path.rsplit('/').next()).map(|name| name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_owned());
    let named = item.iter().find_map(|source| match source {
        Source::File(path) => Some(path.file_stem()?.to_string_lossy().into_owned()),
        Source::Address(address) => last(address.split_once("://")?.1.split_once('/')?.1),
        Source::Data(_) => None,
    });
    let clean: String = plain(&named.unwrap_or_default()).chars().filter(|c| !c.is_control() && !"\"\\".contains(*c)).take(60).collect();
    match (clean.trim(), kind) {
        ("", Kind::Video) => "Video".into(),
        ("", _) => "Image".into(),
        (name, _) => name.to_owned(),
    }
}

/// An address's words as they are read: `hero%20one` is `hero one`.
fn plain(name: &str) -> String {
    let mut out = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let [first, after @ ..] = rest {
        let code = after.get(..2).filter(|_| *first == b'%').and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        out.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(out).unwrap_or_else(|_| name.to_owned())
}

fn bytes(source: &Source) -> Result<Vec<u8>, String> {
    match source {
        Source::File(path) => media::load(&path.to_string_lossy()),
        Source::Address(address) => media::load(address),
        Source::Data(data) => Ok(data.clone()),
    }
}

/// Makes a design's kind of picture of one that only the Mac knows, as HEIC.
fn turned(bytes: Vec<u8>) -> Result<Media, String> {
    let kept = |refused: Refused| refused.says;
    match media::head(&bytes) {
        Err(Refused { picture: true, says }) => {
            let png = images::decode(&bytes, 4096).and_then(|mut pixels| images::png(&mut pixels)).ok_or(says)?;
            Media::new(png).map_err(kept)
        }
        _ => {
            let media = Media::new(bytes).map_err(kept)?;
            // Its head may be whole and the rest not.
            images::decode(&media.bytes, 64).map(|_| media).ok_or_else(|| "it is damaged: it does not open".into())
        }
    }
}

fn read(item: &Item) -> Result<Media, String> {
    let mut first = None;
    for source in item {
        match bytes(source).and_then(turned) {
            Ok(media) => return Ok(media),
            Err(error) => _ = first.get_or_insert(error),
        }
    }
    let says = first.unwrap_or_else(|| "there is nothing in it".into());
    Err(match called(item) {
        Some(name) => format!("{name}: {says}"),
        None => says.chars().next().map_or_else(String::new, |first| first.to_uppercase().chain(says.chars().skip(1)).collect()),
    })
}

/// What a person knows a thing by: its file, or the site it is on.
fn called(item: &Item) -> Option<String> {
    let name = match item.first()? {
        Source::File(path) => path.file_name()?.to_string_lossy().into_owned(),
        Source::Address(address) => address.split_once("://")?.1.split('/').next()?.to_owned(),
        Source::Data(_) => return None,
    };
    Some(if name.chars().count() > 32 { name.chars().take(31).chain(['…']).collect() } else { name })
}

fn peek(source: &Source) -> Option<Peek> {
    let bytes = bytes(source).ok()?;
    let pixels = images::decode(&bytes, PREVIEW);
    let size = media::head(&bytes).ok().map(|(_, size)| size);
    let size = size.or_else(|| pixels.as_ref().map(|pixels| (pixels.width as u32, pixels.height as u32)))?;
    Some(Peek { size: (size.0.into(), size.1.into()), pixels })
}

/// Where things of some sizes come to lie, from the corner of what they go in: in a row around
/// the pointer, and no larger than the room there is.
pub fn lay(place: &Place, sizes: &[(f64, f64)]) -> Vec<kurbo::Rect> {
    let gaps = GAP * sizes.len().saturating_sub(1) as f64;
    let (wide, tall) = (sizes.iter().map(|size| size.0).sum::<f64>(), sizes.iter().map(|size| size.1).fold(1.0, f64::max));
    let fit = match place.room {
        // Auto layout sets them one after the other, so each has all the room.
        Some((w, _)) if place.laid_out => (w / sizes.iter().map(|size| size.0).fold(1.0, f64::max)).min(1.0),
        Some((w, h)) => ((w - gaps).max(w * 0.2) / wide.max(1.0)).min(h / tall).min(1.0),
        None => 1.0,
    };
    let whole = (wide * fit + gaps, tall * fit);
    let start = |middle: f64, takes: f64, room: Option<f64>| {
        let start = middle - takes / 2.0;
        room.map_or(start, |room| start.clamp(0.0, (room - takes).max(0.0))).round()
    };
    let (mut x, y) = (start(place.at.0, whole.0, place.room.map(|room| room.0)), start(place.at.1, whole.1, place.room.map(|room| room.1)));
    let mut row = Vec::with_capacity(sizes.len());
    for size in sizes {
        let (w, h) = ((size.0 * fit).max(1.0).round(), (size.1 * fit).max(1.0).round());
        row.push(kurbo::Rect::new(x, y, x + w, y + h));
        x += w + GAP;
    }
    row
}

fn put(file: &Path, place: &Place, items: &[Item], media: Vec<Media>) -> Result<Done, String> {
    let into = guid_string(place.into);
    let names: Vec<String> = items.iter().zip(&media).map(|(item, media)| title(item, media.kind)).collect();
    let script: String = if place.fills {
        format!("set {into} src=1")
    } else {
        let sizes: Vec<(f64, f64)> = media.iter().map(|media| (media.size.0.into(), media.size.1.into())).collect();
        let spot = |rect: &kurbo::Rect| if place.laid_out { String::new() } else { format!("x={} y={} ", rect.x0, rect.y0) };
        let one = |(at, (name, rect)): (usize, (&String, &kurbo::Rect))| format!("new image \"{name}\" in {into} {}w={} h={} src={}\n", spot(rect), rect.width(), rect.height(), at + 1);
        names.iter().zip(&lay(place, &sizes)).enumerate().map(one).collect()
    };
    let shelf = media.into_iter().enumerate().map(|(at, media)| ((at + 1).to_string(), Ok(media))).collect();
    let told = |error: fastpencil_core::Error| match error {
        // What the script is made of means nothing to a person.
        fastpencil_core::Error::Edit(says) => says.lines().next().unwrap_or_default().trim_start_matches("op 1: ").to_owned(),
        other => other.to_string(),
    };
    let _lock = lock(file).map_err(told)?;
    let mut design = FigFile::open_to_edit(file).map_err(told)?;
    let before = edit::record(&design, place.into);
    let made = edit::run_with(&mut design, &script, &Given { shelf, ..Given::default() }).map_err(told)?.made;
    design.save(file).map_err(told)?;
    let file = file.to_owned();
    Ok(match (place.fills, before, edit::record(&design, place.into)) {
        (true, Some(before), Some(after)) => Done::Filled { file, layer: place.into, before, after },
        _ => Done::Put { file, layers: made.iter().filter_map(|made| fastpencil_core::select::parse_id(&made.id)).collect() },
    })
}

/// Puts layers where `shifts` say, all of them or none.
fn shift(file: &Path, shifts: &[Shift]) -> Result<(), String> {
    let told = |error: fastpencil_core::Error| error.to_string();
    let _lock = lock(file).map_err(told)?;
    let mut design = FigFile::open_to_edit(file).map_err(told)?;
    place(&mut design, shifts)?;
    design.save(file).map_err(told)
}

fn place(design: &mut FigFile, shifts: &[Shift]) -> Result<(), String> {
    if shifts.iter().any(|shift| design.doc.index.find(shift.layer).is_none()) {
        return Err("it is gone from the design".into());
    }
    let script: String = shifts.iter().map(|Shift { layer, to, .. }| format!("set {} x={} y={}\n", guid_string(*layer), to.x, to.y)).collect();
    edit::run(design, &script).map(|_| ()).map_err(|error| error.to_string())
}

fn pick(file: &Path, to: u64) -> Result<(), String> {
    let told = |error: fastpencil_core::Error| error.to_string();
    let _lock = lock(file).map_err(told)?;
    let mut design = FigFile::open_to_edit(file).map_err(told)?;
    if design.doc.index.find(to).is_none() {
        return Err("it is gone from the design".into());
    }
    edit::run(&mut design, &format!("pick {}", guid_string(to))).map_err(told)?;
    design.save(file).map_err(told)
}

fn undo(done: &Done) -> Result<(), String> {
    if let Done::Picked { file, from, .. } = done {
        return pick(file, *from);
    }
    let told = |error: fastpencil_core::Error| error.to_string();
    let file = done.file();
    let _lock = lock(file).map_err(told)?;
    let mut design = FigFile::open_to_edit(file).map_err(told)?;
    match done {
        Done::Put { layers, .. } => {
            let left: Vec<String> = layers.iter().filter(|layer| design.doc.index.find(**layer).is_some()).map(|layer| format!("rm {}", guid_string(*layer))).collect();
            if left.is_empty() {
                return Err("it is gone already".into());
            }
            edit::run(&mut design, &left.join("\n")).map_err(told)?;
        }
        Done::Moved { shifts, .. } => {
            let there = |at: (f64, f64), to: kurbo::Point| (at.0 - to.x).abs() < 0.01 && (at.1 - to.y).abs() < 0.01;
            if shifts.iter().any(|shift| edit::position(&mut design, shift.layer).is_some_and(|at| !there(at, shift.to))) {
                return Err("it was moved since".into());
            }
            let back: Vec<Shift> = shifts.iter().map(|&Shift { layer, from, to }| Shift { layer, from: to, to: from }).collect();
            place(&mut design, &back)?;
        }
        Done::Picked { .. } => {}
        Done::Filled { layer, before, after, .. } => edit::put_back(&mut design, *layer, after, before).map_err(told)?,
    }
    design.save(file).map_err(told)
}

/// Puts a picture off the clipboard in a file, for a program that takes only those.
pub fn kept(bytes: &[u8]) -> Option<PathBuf> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let png = images::decode(bytes, 4096).and_then(|mut pixels| images::png(&mut pixels))?;
    let to = std::env::temp_dir().join(format!("fastpencil-{}.png", &media::sha256(&png)[..16]));
    match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&to) {
        Ok(mut file) => file.write_all(&png).ok()?,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return None,
    }
    Some(to)
}

/// The things a text names, each a line: addresses, and files by their whole path.
pub fn named(text: &str) -> Vec<Item> {
    let one = |line: &str| {
        let line = line.trim().trim_matches(['"', '\'', '<', '>']);
        let web = ["https://", "http://"].iter().any(|start| line.get(..start.len()).is_some_and(|head| head.eq_ignore_ascii_case(start)));
        match line {
            _ if web && !line.contains(char::is_whitespace) => Some(vec![Source::Address(line.to_owned())]),
            _ if line.starts_with('/') || line.starts_with("~/") => Some(vec![Source::File(line.into())]),
            _ => None,
        }
    };
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    if lines.len() > MOST {
        return Vec::new();
    }
    // A text that says anything else is no list of pictures.
    lines.into_iter().map(one).collect::<Option<_>>().unwrap_or_default()
}

/// The address of the picture a browser copied, which it only says in HTML.
pub fn pictured(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let tag = &html[lower.find("<img")?..];
    let from = &tag[tag.to_ascii_lowercase().find("src=")? + 4..];
    let quote = from.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let address = from[1..].split(quote).next()?.replace("&amp;", "&");
    (address.starts_with("https://") || address.starts_with("http://")).then_some(address)
}

/// Whether an address is of something that moves, by its name: a browser copies only a still of it.
pub fn moves(address: &str) -> bool {
    let path = address.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    [".gif", ".webp", ".mp4", ".mov"].iter().any(|end| path.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_a_text_names() {
        assert_eq!(named(" https://a.b/c.png \n"), [vec![Source::Address("https://a.b/c.png".into())]]);
        assert_eq!(named("/tmp/a b.png\n~/c.gif").len(), 2);
        assert!(named("look at https://a.b/c.png").is_empty() && named("").is_empty());
        assert_eq!(pictured("<meta><img alt='x' src=\"https://a.b/c.gif?x=1&amp;y=2\">").as_deref(), Some("https://a.b/c.gif?x=1&y=2"));
        assert_eq!(pictured("<img src=\"data:image/png;base64,AA\">"), None);
        assert!(moves("https://a.b/C.GIF?x") && !moves("https://a.b/c.png"));
        assert_eq!(title(&vec![Source::Address("https://a.b/x/hero%20one.png?w=2".into())], Kind::Png), "hero one");
        assert_eq!(title(&vec![Source::Address("https://a.b".into())], Kind::Video), "Video");
    }

    #[test]
    fn lays_things_in_the_room_there_is() {
        let place = |room, laid_out| Place { into: 1, name: String::new(), fills: false, replaces: false, at: (100.0, 100.0), room, laid_out };
        // Whole, around the pointer.
        assert_eq!(lay(&place(None, false), &[(80.0, 40.0)]), [kurbo::Rect::new(60.0, 80.0, 140.0, 120.0)]);
        // Never out of its board, nor larger.
        assert_eq!(lay(&place(Some((120.0, 90.0)), false), &[(400.0, 300.0)]), [kurbo::Rect::new(0.0, 0.0, 120.0, 90.0)]);
        let row = lay(&place(Some((300.0, 300.0)), false), &[(400.0, 200.0), (400.0, 400.0)]);
        assert!(row[1].x0 == row[0].x1 + GAP && row[1].x1 <= 300.0, "{row:?}");
    }
}
