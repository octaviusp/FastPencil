//! A page ready to draw, as one file: what a browser needs to show it as the window does, with no
//! fonts, no `.fig` and nothing to work out. It is made where the fonts are, once a version.
//!
//! In little-endian words of 32 bits: `FPK1`, then parts, each after its length in bytes and
//! padded to whole words:
//!
//! 1. what the browser reads itself, as JSON;
//! 2. the layers and what they do, which [`Pack::read`] gives back to [`crate::life`];
//! 3. primitives, 4. clips, 5. words, all as the shader has them. The first two lie field by
//!    field and not one by one: neighbors are then alike, and take a third of the room;
//! 6. the pictures of emoji, as PNG, one after another.
//!
//! The whole goes through gzip, which every browser undoes by itself.

use kurbo::Affine;
use open_pencil_fig::index::NO_GUID;

use crate::acts::{Act, Acts, Ease, Look, On, number};
use crate::file::FigFile;
use crate::gradient::{Fill, Ink};
use crate::json::Json;
use crate::page::{self, Blend, Kind, Node, Page, Paint, Pin, Sizing};
use crate::rig::Joint;
use crate::scene::{self, Clip, Cut, EMOJI, Glyphs, Prim, Scene, What};
use crate::shader;

const MARK: u32 = u32::from_le_bytes(*b"FPK1");
/// Words of a primitive and of a clip.
pub const PRIM: usize = size_of::<Prim>() / 4;
pub const CLIP: usize = size_of::<Clip>() / 4;
/// Pixels of the side of an emoji, that of Apple's own drawings.
const SIDE: usize = 160;

/// A page made ready.
pub struct Packed {
    /// Gzip.
    pub bytes: Vec<u8>,
    /// Pictures and videos it shows, by the SHA-1 the design knows them by.
    pub media: Vec<String>,
    pub layers: usize,
}

/// Makes a page ready to draw elsewhere.
pub fn page(file: &FigFile, page: &Page, glyphs: &mut Glyphs) -> Packed {
    let scene = scene::build(file, page, glyphs);
    let pictures: Vec<Vec<u8>> = scene.images.iter().map(|name| emoji(name).unwrap_or_default()).collect();
    let mut out = MARK.to_le_bytes().to_vec();
    let mut told = String::new();
    head(page, &scene, &pictures).write(&mut told);
    part(&mut out, told.as_bytes(), b' ');
    part(&mut out, &rig(page, &scene.joints), 0);
    part(&mut out, &by_field(words_of(&scene.prims), PRIM), 0);
    part(&mut out, &by_field(words_of(&scene.clips), CLIP), 0);
    part(&mut out, &scene.words.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<_>>(), 0);
    part(&mut out, &pictures.concat(), 0);
    let media = scene.images.into_iter().filter(|name| !name.starts_with(EMOJI)).collect();
    Packed { bytes: gzip(&out), media, layers: page.nodes.len() }
}

/// Makes every page a person sees ready, several at once, with its id and its name.
pub fn pages(file: &FigFile) -> crate::Result<Vec<(String, String, Packed)>> {
    let outline = crate::select::Outline::new(file);
    let seen: Vec<usize> = outline.pages().map(|(at, ..)| at).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let variables = page::variables(file);
        let mut made = Vec::new();
        while let Some(&at) = seen.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let built = page::build(file, &variables, at)?;
            made.push((at, open_pencil_fig::index::guid_string(built.guid), built.name.clone(), self::page(file, &built, &mut Glyphs::default())));
        }
        Ok::<_, crate::Error>(made)
    };
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get).min(seen.len());
    let mut made = std::thread::scope(|scope| {
        let workers: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
        let mut made = work()?;
        for worker in workers {
            made.extend(worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))?);
        }
        Ok::<_, crate::Error>(made)
    })?;
    made.sort_by_key(|(at, ..)| seen.iter().position(|page| page == at));
    Ok(made.into_iter().map(|(_, id, name, packed)| (id, name, packed)).collect())
}

fn part(out: &mut Vec<u8>, bytes: &[u8], pad: u8) {
    let room = bytes.len().next_multiple_of(4);
    out.extend((room as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    out.resize(out.len() + room - bytes.len(), pad);
}

/// Structs of the shader as words.
trait Words {}
impl Words for Prim {}
impl Words for Clip {}

fn words_of<T: Words>(items: &[T]) -> &[u32] {
    // SAFETY: both structs are `repr(C)`, made of floats and words alone, with no room between.
    unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), size_of_val(items) / 4) }
}

/// The first word of each, then the second of each, and so on.
fn by_field(words: &[u32], each: usize) -> Vec<u8> {
    (0..each).flat_map(|field| words.iter().skip(field).step_by(each)).flat_map(|word| word.to_le_bytes()).collect()
}

/// [`by_field`] undone.
pub fn one_by_one(fields: &[u32], each: usize) -> Vec<u32> {
    let count = fields.len() / each;
    let mut out = vec![0; count * each];
    for (at, word) in fields.iter().take(count * each).enumerate() {
        out[at % count * each + at / count] = *word;
    }
    out
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend(miniz_oxide::deflate::compress_to_vec(bytes, 8));
    out.extend(crate::crc32(bytes).to_le_bytes());
    out.extend((bytes.len() as u32).to_le_bytes());
    out
}

fn emoji(name: &str) -> Option<Vec<u8>> {
    let (width, height, mut pixels) = crate::coretext::emoji(name.strip_prefix(EMOJI)?.parse().ok()?, SIDE)?;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        // From blue first with its alpha in it to what PNG has.
        let [blue, green, red, alpha] = *pixel;
        let whole = |channel: u8| (u32::from(channel) * 255 + u32::from(alpha) / 2).checked_div(alpha.into()).unwrap_or(0).min(255) as u8;
        *pixel = [whole(red), whole(green), whole(blue), alpha];
    }
    Some(png(width as u32, height as u32, &pixels))
}

fn png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8; 4], data: &[u8]| {
        let named = [&name[..], data].concat();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend_from_slice(&named);
        out.extend(crate::crc32(&named).to_be_bytes());
    };
    chunk(b"IHDR", &[&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 6, 0, 0, 0]].concat());
    // Each row says how it was filtered: not at all.
    let rows: Vec<u8> = pixels.chunks_exact(width as usize * 4).flat_map(|row| std::iter::once(&0).chain(row)).copied().collect();
    chunk(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 8));
    chunk(b"IEND", &[]);
    out
}

fn numbers(values: &[f32]) -> Json {
    Json::list(values, |value| Json::Exact(*value))
}

/// What the browser reads by itself: lists that go together by place, as names repeat less so.
fn head(page: &Page, scene: &Scene, pictures: &[Vec<u8>]) -> Json {
    let nodes = &page.nodes;
    let place = |at: u32| Json::Number(if at == u32::MAX { -1.0 } else { at.into() });
    let boxes = nodes.iter().flat_map(|node| {
        let whole = node.world.transform_rect_bbox(kurbo::Rect::new(0.0, 0.0, node.w.into(), node.h.into()));
        [whole.x0, whole.y0, whole.x1, whole.y1]
    });
    let hundredths = |value: f64| Json::Number((value * 100.0).round() / 100.0);
    let layers = Json::Object(vec![
        ("name", Json::list(nodes, |node| Json::text(&node.name))),
        ("id", Json::list(0..nodes.len() as u32, |at| Json::text(page.address(at)))),
        ("kind", Json::list(nodes, |node| Json::text(node.kind.label()))),
        ("parent", Json::list(nodes, |node| place(node.parent))),
        ("end", Json::list(nodes, |node| place(node.end))),
        ("hidden", Json::list(nodes, |node| Json::Number(f64::from(u8::from(!node.visible))))),
        ("box", Json::list(boxes, hundredths)),
    ]);
    Json::Object(vec![
        ("name", Json::text(&page.name)),
        ("id", Json::text(open_pencil_fig::index::guid_string(page.guid))),
        ("background", numbers(&page.background)),
        ("images", Json::list(&scene.images, Json::text)),
        // How long the picture of each image is, where it comes along.
        ("pictures", Json::list(pictures, |picture| Json::count(picture.len()))),
        ("programs", Json::list(&scene.programs, |program| told(program))),
        ("cuts", Json::list(&scene.cuts, |cut| cut_json(scene, cut))),
        ("layers", layers),
    ])
}

/// A program as WebGL takes it: GLSL as written, after the functions it calls.
fn told(program: &shader::Shader) -> Json {
    let lent: String = shader::needed(&program.source).iter().map(|(_, helper)| format!("{helper}\n")).collect();
    let uses = program.uses;
    Json::Object(vec![
        ("name", Json::text(&program.name)),
        ("source", Json::text(lent + &program.source)),
        ("numbers", Json::list(shader::numbers(&program.source).unwrap_or_default(), |(name, _)| Json::text(name))),
        ("toy", Json::Bool(shader::is_toy(&program.source))),
        ("content", Json::Bool(uses.content)),
        ("behind", Json::Bool(uses.behind)),
        ("time", Json::Bool(uses.time)),
        ("pointer", Json::Bool(uses.pointer)),
    ])
}

fn cut_json(scene: &Scene, cut: &Cut) -> Json {
    let first = &scene.prims[cut.prims.start as usize];
    let program = |program: Option<u32>| program.map_or(Json::Null, |at| Json::Number(at.into()));
    let mut fields = vec![
        ("from", Json::Number(cut.prims.start.into())),
        ("to", Json::Number(cut.prims.end.into())),
        ("pose", Json::Number(first.pose.into())),
        ("blend", Json::Bool(first.kind >> 8 != 0)),
        ("place", numbers(&scene::placed(scene, cut))),
    ];
    fields.extend(match &cut.what {
        What::Program(at) => vec![("what", Json::text("program")), ("program", program(Some(*at)))],
        What::Blend => vec![("what", Json::text("blend"))],
        What::Behind(blur) => vec![("what", Json::text("behind")), ("blur", Json::Exact(*blur))],
        What::Layer(layer) => vec![
            ("what", Json::text("layer")),
            ("program", program(layer.program)),
            ("blur", Json::Exact(layer.blur)),
            ("own", Json::Bool(layer.own)),
            ("on", Json::Number(layer.pose.into())),
            ("apart", Json::Bool(layer.blend)),
            ("onlyBlur", Json::Bool(layer.only_blur)),
        ],
    });
    Json::Object(fields)
}

/// Whether a layer has something to it, and what else [`crate::life`] asks of one.
const VISIBLE: u32 = 1;
const CLIPS: u32 = 2;
const SHOWS: u32 = 4;
const COMPONENT: u32 = 8;

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn word(&mut self, value: u32) {
        self.0.extend(value.to_le_bytes());
    }

    fn number(&mut self, value: f32) {
        self.word(value.to_bits());
    }

    fn numbers(&mut self, values: &[f32]) {
        values.iter().for_each(|value| self.number(*value));
    }

    /// Far from the corner of a page, 32 bits are not enough to find a pixel.
    fn way(&mut self, way: Affine) {
        way.as_coeffs().iter().for_each(|value| self.0.extend(value.to_le_bytes()));
    }

    fn maybe(&mut self, value: Option<f32>) {
        // No number of a look is NaN: they are read from text that is checked.
        self.number(value.unwrap_or(f32::NAN));
    }
}

fn rig(page: &Page, joints: &[Joint]) -> Vec<u8> {
    let mut out = Out::default();
    // Only what moves asks which layer is under the pointer.
    let nodes = if joints.is_empty() { &[][..] } else { &page.nodes };
    out.word(nodes.len() as u32);
    for node in nodes {
        let shows = node.acts.is_some() || node.filter.is_some() || node.text.is_some() || !node.fills.is_empty() || node.stroke.is_some();
        let flags = [(node.visible, VISIBLE), (node.clips, CLIPS), (shows, SHOWS), (matches!(node.kind, Kind::Component | Kind::Instance), COMPONENT)];
        out.word(node.parent);
        out.word(node.end);
        out.word(flags.iter().filter(|(on, _)| *on).map(|(_, flag)| flag).sum());
        out.numbers(&[node.w, node.h]);
        out.way(node.world);
    }
    out.word(joints.len() as u32);
    for joint in joints {
        out.word(joint.node);
        out.word(joint.parent);
        out.numbers(&[joint.size[0], joint.size[1], joint.opacity, joint.blur]);
        out.way(joint.world);
        out.word(joint.acts.len() as u32);
        joint.acts.iter().for_each(|act| write_act(&mut out, act));
    }
    out.0
}

fn write_act(out: &mut Out, act: &Act) {
    out.word(On::ALL.iter().position(|on| *on == act.on).unwrap_or(0) as u32);
    out.numbers(&[act.time, act.delay]);
    let (kind, curve) = match act.ease {
        Ease::Bezier(curve) => (0, curve),
        Ease::Spring(bounce) => (1, [bounce, 0.0, 0.0, 0.0]),
        Ease::Steps(count) => (2, [f32::from(count), 0.0, 0.0, 0.0]),
    };
    out.word(kind);
    out.numbers(&curve);
    out.word(u32::from(act.alternate) | u32::from(act.group) << 1);
    out.maybe(act.times);
    out.word(act.steps.len() as u32);
    for (place, look) in &act.steps {
        out.number(*place);
        look.numbers.iter().for_each(|value| out.maybe(*value));
        // A fill of more than a color is in the primitives: here is only that there is one.
        out.word(u32::from(look.fill.is_some()) | u32::from(look.color().is_some()) << 1 | u32::from(look.stroke.is_some()) << 2 | u32::from(look.shadow.is_some()) << 3);
        out.numbers(&look.color().unwrap_or_default());
        out.numbers(&look.stroke.unwrap_or_default());
    }
}

/// The parts of a pack after gzip is undone, as they lie in it.
pub struct Parts<'a> {
    pub head: &'a [u8],
    pub rig: &'a [u8],
    pub prims: Vec<u32>,
    pub clips: Vec<u32>,
    pub words: Vec<u32>,
    pub pictures: &'a [u8],
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn number(&mut self) -> Option<f32> {
        self.word().map(f32::from_bits)
    }

    fn numbers<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for value in &mut out {
            *value = self.number()?;
        }
        Some(out)
    }

    fn way(&mut self) -> Option<Affine> {
        let mut out = [0.0; 6];
        for value in &mut out {
            *value = f64::from_le_bytes(self.take(8)?.try_into().ok()?);
        }
        Some(Affine::new(out))
    }

    fn maybe(&mut self) -> Option<Option<f32>> {
        self.number().map(|value| Some(value).filter(|value| !value.is_nan()))
    }

    /// How many follow, each at least this many bytes: no more than there is room for.
    fn count(&mut self, each: usize) -> Option<usize> {
        let count = self.word()? as usize;
        (count.checked_mul(each)? <= self.0.len()).then_some(count)
    }
}

fn to_words(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect()
}

/// Takes a pack apart. `None` where it is no pack, or was cut short.
pub fn parts(bytes: &[u8]) -> Option<Parts<'_>> {
    let mut read = In(bytes);
    (read.word()? == MARK).then_some(())?;
    let mut part = || {
        let length = read.word()? as usize;
        read.take(length)
    };
    let (head, rig, prims, clips, words, pictures) = (part()?, part()?, part()?, part()?, part()?, part()?);
    Some(Parts { head, rig, prims: one_by_one(&to_words(prims), PRIM), clips: one_by_one(&to_words(clips), CLIP), words: to_words(words), pictures })
}

/// The layers and what they do, for [`crate::life::Life`]. The page has of each layer only what
/// that asks.
pub fn alive(rig: &[u8]) -> Option<(Page, Vec<Joint>)> {
    let mut read = In(rig);
    let count = read.count(68)?;
    let mut page = Page { guid: 0, name: String::new(), background: [0.0; 4], nodes: Vec::with_capacity(count) };
    for at in 0..count as u32 {
        let (parent, end, flags) = (read.word()?, read.word()?, read.word()?);
        let [w, h] = read.numbers()?;
        let world = read.way()?;
        // Parents come first and hold what is in them, or a walk over the layers would not end.
        let within = parent == u32::MAX || parent < at;
        (within && end > at && end <= count as u32).then_some(())?;
        page.nodes.push(bare(at, parent, end, flags, [w, h], world));
    }
    let mut joints = Vec::new();
    for at in 0..read.count(76)? as u32 {
        let (node, parent) = (read.word()?, read.word()?);
        (parent <= at && node < count as u32).then_some(())?;
        let [w, h, opacity, blur] = read.numbers()?;
        let world = read.way()?;
        let acts = (0..read.count(48)?).map(|_| read_act(&mut read)).collect::<Option<Vec<_>>>()?;
        page.nodes[node as usize].acts = Some(std::sync::Arc::new(Acts(acts.clone())));
        joints.push(Joint { node, parent, acts, world, size: [w, h], opacity, blur });
    }
    Some((page, joints))
}

fn bare(at: u32, parent: u32, end: u32, flags: u32, [w, h]: [f32; 2], world: Affine) -> Node {
    let has = |flag: u32| flags & flag != 0;
    Node {
        guid: at.into(),
        parent,
        end,
        depth: 0,
        kind: if has(COMPONENT) { Kind::Component } else { Kind::Frame },
        name: String::new(),
        visible: has(VISIBLE),
        locked: false,
        inside: false,
        opacity: 1.0,
        local: world,
        world,
        w,
        h,
        clips: has(CLIPS),
        mask: false,
        radii: [0.0; 4],
        fills: if has(SHOWS) { vec![Paint::Solid([0.0; 4])] } else { Vec::new() },
        stroke: None,
        effects: Vec::new(),
        layout: None,
        sizing: [Sizing::Fixed; 2],
        pins: [Pin::Start; 2],
        absolute: false,
        blend: Blend::Normal,
        acts: None,
        said: Vec::new(),
        filter: None,
        text: None,
        geometry: None,
        component: NO_GUID,
        vars: Vec::new(),
        mode: None,
        variant: None,
    }
}

fn read_act(read: &mut In<'_>) -> Option<Act> {
    let on = *On::ALL.get(read.word()? as usize)?;
    let [time, delay] = read.numbers()?;
    let kind = read.word()?;
    let curve: [f32; 4] = read.numbers()?;
    let ease = match kind {
        0 => Ease::Bezier(curve),
        1 => Ease::Spring(curve[0]),
        _ => Ease::Steps((curve[0] as u16).max(1)),
    };
    let ways = read.word()?;
    let times = read.maybe()?;
    let mut steps = Vec::new();
    for _ in 0..read.count(96)? {
        let place = read.number()?;
        let mut look = Look::default();
        for at in 0..number::COUNT {
            look.numbers[at] = read.maybe()?;
        }
        let has = read.word()?;
        let (fill, stroke) = (read.numbers()?, read.numbers()?);
        look.fill = (has & 1 != 0).then(|| if has & 2 != 0 { vec![Fill { ink: Ink::Color(fill), blend: Blend::Normal }] } else { Vec::new() });
        look.stroke = (has & 4 != 0).then_some(stroke);
        look.shadow = (has & 8 != 0).then(Vec::new);
        steps.push((place, look));
    }
    // An act has a last step, always: `Act::at` takes it.
    (!steps.is_empty()).then_some(Act { on, steps, time, delay, ease, alternate: ways & 1 != 0, times, stagger: None, group: ways & 2 != 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::life::{Life, Touch};
    use crate::rig;

    fn fixtures() -> Vec<std::path::PathBuf> {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.extension().is_some_and(|end| end == "fig")).collect()
    }

    fn undone(bytes: &[u8]) -> Vec<u8> {
        let size = u32::from_le_bytes(bytes[bytes.len() - 4..].try_into().unwrap()) as usize;
        let made = crate::inflate(&bytes[10..bytes.len() - 8], size).unwrap();
        assert_eq!(crate::crc32(&made).to_le_bytes(), bytes[bytes.len() - 8..bytes.len() - 4]);
        made
    }

    #[test]
    fn every_page_comes_back_as_the_window_draws_it() {
        let mut seen = 0;
        for path in fixtures() {
            let file = FigFile::open(&path).unwrap();
            let variables = page::variables(&file);
            for at in 0..file.doc.index.pages.len() {
                let page = page::build(&file, &variables, at).unwrap();
                let mut glyphs = Glyphs::default();
                let scene = scene::build(&file, &page, &mut glyphs);
                let packed = super::page(&file, &page, &mut glyphs);
                let bytes = undone(&packed.bytes);
                let parts = parts(&bytes).unwrap();
                assert_eq!(parts.prims, words_of(&scene.prims), "{}", path.display());
                assert_eq!(parts.clips, words_of(&scene.clips));
                assert_eq!(parts.words, scene.words);
                assert!(std::str::from_utf8(parts.head).unwrap().starts_with('{'));
                assert_eq!(alive(parts.rig).unwrap().1.len(), scene.joints.len());
                seen += scene.prims.len();
            }
        }
        assert!(seen > 1000, "{seen}");
    }

    #[test]
    fn what_moves_moves_alike() {
        let folder = std::env::temp_dir().join(format!("fastpencil-pack-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&folder);
        let path = folder.join("moves.fig");
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        let mut file = FigFile::open(&path).unwrap();
        let script = "new frame \"Card\" in \"Page 1\" x=40 y=40 w=200 h=120 fill=#FFFFFF hover=\"y=-4 scale=1.03 fill=#333333 tilt=8 200ms spring\" press=\"scale=0.97 80ms\"\n\
            new rect \"Dot\" in @1 x=10 y=10 w=20 h=20 fill=#FF0000 loop=\"rotate=360 fill=#00FF00 8s linear alternate\" hover=\"opacity=0.5 group\"\n\
            new text \"Hi\" in @1 x=60 y=60 text=\"Hi 🎨\" enter=\"opacity=0 y=24 blur=8 500ms out delay=100ms\"";
        crate::edit::run(&mut file, script).unwrap();
        let variables = page::variables(&file);
        let page = page::build(&file, &variables, 0).unwrap();
        let mut glyphs = Glyphs::default();
        let scene = scene::build(&file, &page, &mut glyphs);
        assert!(scene.joints.len() >= 3);
        let bytes = undone(&super::page(&file, &page, &mut glyphs).bytes);
        let parts = parts(&bytes).unwrap();
        assert!(parts.pictures.starts_with(b"\x89PNG"));
        let (bare, joints) = alive(parts.rig).unwrap();
        for age in [0.0, 0.05, 0.2, 0.31, 0.7, 3.0, f32::INFINITY] {
            for reach in [0.0, 0.4, 1.0] {
                let now = |joint: &Joint| rig::Now { enter: age, time: age.min(100.0), hover: joint.reach(On::Hover, reach), press: reach, mouse: [0.2, 0.9], ..rig::Now::REST };
                assert_eq!(rig::poses(&scene.joints, now), rig::poses(&joints, now));
            }
        }
        // A layer drawn apart need not move: with no acts a joint is as small as it gets.
        let still: Vec<Joint> = scene.joints.iter().map(|joint| Joint { acts: Vec::new(), ..*joint }).collect();
        assert_eq!(alive(&rig(&page, &still)).unwrap().1.len(), still.len());
        // The pointer finds the same layers over either page.
        let seen = kurbo::Rect::new(0.0, 0.0, 1000.0, 1000.0);
        for at in [(45.0, 45.0), (55.0, 55.0), (150.0, 140.0), (900.0, 900.0)] {
            let answers = [(&page, &scene.joints), (&bare, &joints)].map(|(page, joints)| {
                let mut life = Life::default();
                life.take(page, joints);
                (0..2).for_each(|_| _ = life.step(page, Touch { at: Some(at.into()), pressed: true }, seen, false, true));
                life.poses
            });
            assert_eq!(answers[0], answers[1]);
        }
        std::fs::remove_dir_all(folder).unwrap();
        // Cut short anywhere it is refused, never followed.
        for length in (0..bytes.len()).step_by(7) {
            assert!(super::parts(&bytes[..length]).is_none());
        }
        for length in 0..parts.rig.len() {
            assert!(alive(&parts.rig[..length]).is_none());
        }
    }

    /// How large pages get: `FIG=a.fig:b.fig cargo test -p fastpencil-core weighs -- --ignored --nocapture`.
    #[test]
    #[ignore = "it measures designs of whoever runs it"]
    fn weighs() {
        for path in std::env::var("FIG").unwrap().split(':') {
            let file = FigFile::open(path.as_ref()).unwrap();
            let variables = page::variables(&file);
            for at in 0..file.doc.index.pages.len() {
                let page = page::build(&file, &variables, at).unwrap();
                let began = std::time::Instant::now();
                let packed = super::page(&file, &page, &mut Glyphs::default());
                let took = began.elapsed();
                let raw = undone(&packed.bytes);
                let parts = parts(&raw).unwrap();
                println!("{path} {}: {} layers, {} KB raw (head {}, prims {}, words {}), {} KB sent, {took:.1?}", page.name, packed.layers, raw.len() >> 10, parts.head.len() >> 10, parts.prims.len() >> 8, parts.words.len() >> 8, packed.bytes.len() >> 10);
            }
        }
    }
}
