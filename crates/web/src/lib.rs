//! What the page in a browser works out in Rust: it takes a pack apart into memory the GPU is fed
//! from, and says where what moves is by now. The page calls these by name, with numbers alone.
//!
//! Nothing the page gives is taken for an address: bytes come in through [`room`], and an open
//! pack goes by its place in a list. A pack that is no pack is refused with -1.
//!
//! The names are exported for the browser alone: elsewhere `open` and `close` are the system's.

use std::cell::RefCell;

use fastpencil_core::life::{Life, Touch};
use fastpencil_core::pack::{self, CLIP, PRIM};
use fastpencil_core::page::Page;
use fastpencil_core::rig::{Joint, Pose};
use kurbo::{Point, Rect};

/// What the page reads of an open pack: of the head, the pictures, the primitives, the clips, the
/// words and the poses, where they lie and how many there are; then the time programs have.
const TOLD: usize = 13;

struct Open {
    bytes: Vec<u8>,
    head: std::ops::Range<usize>,
    pictures: std::ops::Range<usize>,
    prims: Vec<u32>,
    clips: Vec<u32>,
    words: Vec<u32>,
    page: Page,
    joints: Vec<Joint>,
    life: Life,
    told: [u32; TOLD],
}

#[derive(Default)]
struct State {
    /// What the page wrote last, for the call that follows.
    given: Vec<u8>,
    open: Vec<Option<Open>>,
}

impl State {
    fn at(&mut self, at: u32) -> Option<&mut Open> {
        self.open.get_mut(at as usize)?.as_mut()
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Runs over an open pack; for one that is not open the answer is nothing.
fn with<T: Default>(at: u32, run: impl FnOnce(&mut Open) -> T) -> T {
    STATE.with_borrow_mut(|state| state.at(at).map(run)).unwrap_or_default()
}

fn within(whole: &[u8], part: &[u8]) -> std::ops::Range<usize> {
    let from = part.as_ptr().addr() - whole.as_ptr().addr();
    from..from + part.len()
}

/// Memory in a browser has 32 bits.
#[allow(clippy::cast_possible_truncation)]
fn address<T>(items: &[T]) -> u32 {
    items.as_ptr().addr() as u32
}

impl Open {
    fn new(bytes: Vec<u8>) -> Option<Self> {
        let parts = pack::parts(&bytes)?;
        let (page, joints) = pack::alive(parts.rig)?;
        let (head, pictures) = (within(&bytes, parts.head), within(&bytes, parts.pictures));
        let (prims, clips, words) = (parts.prims, parts.clips, parts.words);
        Some(Self { bytes, head, pictures, prims, clips, words, page, joints, life: Life::default(), told: [0; TOLD] })
    }

    fn tell(&mut self) -> *const u32 {
        let bytes = |range: &std::ops::Range<usize>| [address(&self.bytes[range.clone()]), range.len() as u32];
        let items = |words: &[u32], each: usize| [address(words), (words.len() / each) as u32];
        let poses = [address(&self.life.poses), self.life.poses.len() as u32];
        let parts = [bytes(&self.head), bytes(&self.pictures), items(&self.prims, PRIM), items(&self.clips, CLIP), items(&self.words, 1), poses];
        self.told = std::array::from_fn(|at| parts.as_flattened().get(at).copied().unwrap_or_else(|| self.life.time.to_bits()));
        self.told.as_ptr()
    }
}

/// Room for the bytes the next call takes: the page writes them there.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn room(length: u32) -> *mut u8 {
    STATE.with_borrow_mut(|state| {
        state.given = vec![0; length as usize];
        state.given.as_mut_ptr()
    })
}

/// Opens the pack given, its gzip undone; -1 if it is damaged.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn open() -> i32 {
    STATE.with_borrow_mut(|state| {
        let Some(made) = Open::new(std::mem::take(&mut state.given)) else { return -1 };
        let at = state.open.iter().position(Option::is_none).unwrap_or(state.open.len());
        state.open.resize_with(state.open.len().max(at + 1), || None);
        state.open[at] = Some(made);
        i32::try_from(at).unwrap_or(-1)
    })
}

/// Where the parts of an open pack lie, until the next call; 0 if it is not open.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn tell(at: u32) -> *const u32 {
    STATE.with_borrow_mut(|state| state.at(at).map_or(std::ptr::null(), Open::tell))
}

/// Lets go of all but what moves: the GPU has the rest by now.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn lighten(at: u32) {
    with(at, |open| {
        (open.bytes, open.prims, open.clips, open.words) = Default::default();
        (open.head, open.pictures) = (0..0, 0..0);
    });
}

#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn close(at: u32) {
    STATE.with_borrow_mut(|state| {
        if let Some(open) = state.open.get_mut(at as usize) {
            *open = None;
        }
    });
}

/// Begins the life of a page. What is given is 64 bits for each layer, the same from one version
/// to the next. After the version `before`, or -1, what was under way goes on and what is new
/// comes in.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn live(at: u32, before: i32) {
    STATE.with_borrow_mut(|state| {
        let names = std::mem::take(&mut state.given);
        let old = u32::try_from(before).ok().filter(|before| *before != at).and_then(|before| Some(std::mem::take(&mut state.at(before)?.life)));
        let Some(open) = state.at(at) else { return };
        for (node, name) in open.page.nodes.iter_mut().zip(names.as_chunks().0) {
            node.guid = u64::from_le_bytes(*name);
        }
        let follows = old.is_some();
        open.life = old.unwrap_or_default();
        open.life.take(&open.page, &open.joints);
        if follows {
            open.life.arrive(&open.page, &std::collections::HashMap::new());
        }
    });
}

/// Goes to this moment, with the pointer at `x` and `y` of the page, or nowhere if they are no
/// numbers, and that part of it in view. Whether more changes by itself.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn step(at: u32, x: f64, y: f64, pressed: u32, x0: f64, y0: f64, x1: f64, y1: f64, programs: u32, calm: u32) -> u32 {
    with(at, |open| {
        let touch = Touch { at: Some(Point::new(x, y)).filter(|at| at.is_finite()), pressed: pressed != 0 };
        u32::from(open.life.step(&open.page, touch, Rect::new(x0, y0, x1, y1), programs != 0, calm != 0))
    })
}

/// Plays all in a layer from its beginning or, for a layer there is not, all on the page.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn replay(at: u32, node: u32) {
    with(at, |open| {
        let nodes = &open.page.nodes;
        if (node as usize) < nodes.len() {
            return open.life.replay(&open.page, node);
        }
        let mut next = 0;
        while let Some(end) = nodes.get(next as usize).map(|node| node.end) {
            open.life.replay(&open.page, next);
            next = end;
        }
    });
}

/// How many words a pose has.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn pose_words() -> u32 {
    (size_of::<Pose>() / 4) as u32
}

const OURS: &[(&str, &str)] = &include!("../../core/src/shaders/list.rs");

/// How long each of our programs is, and what its text comes to: the texts stay out of the page.
const KNOWN: [(usize, u64); OURS.len()] = {
    let mut known = [(0, 0); OURS.len()];
    let mut at = 0;
    while at < known.len() {
        let text = OURS[at].1.as_bytes();
        known[at] = (text.len(), sum(text, 0));
        at += 1;
    }
    known
};

/// FNV-1a, which can run as this is compiled.
const fn sum(text: &[u8], from: usize) -> u64 {
    let (mut sum, mut at) = (0xcbf2_9ce4_8422_2325, from);
    while at < text.len() {
        sum = (sum ^ text[at] as u64).wrapping_mul(0x0100_0000_01b3);
        at += 1;
    }
    sum
}

/// Whether the program given ends as one that comes with FastPencil: a pack puts the helpers it
/// calls before it.
#[cfg_attr(target_family = "wasm", unsafe(no_mangle))]
pub extern "C" fn ours() -> u32 {
    STATE.with_borrow_mut(|state| {
        let text = std::mem::take(&mut state.given);
        let is = |(length, known): &(usize, u64)| text.len().checked_sub(*length).is_some_and(|from| sum(&text, from) == *known);
        u32::from(KNOWN.iter().any(is))
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::process::{Command, Stdio};

    use fastpencil_core::scene::Glyphs;
    use fastpencil_core::{FigFile, page, shader};

    use super::*;

    fn give(bytes: &[u8]) {
        room(bytes.len() as u32);
        STATE.with_borrow_mut(|state| state.given.copy_from_slice(bytes));
    }

    fn names(names: &[u64]) {
        give(&names.iter().flat_map(|name| name.to_le_bytes()).collect::<Vec<_>>());
    }

    /// A page as a pack, its gzip undone by the system's own.
    fn packed(script: &str, name: &str) -> Vec<u8> {
        let path = std::env::temp_dir().join(format!("fastpencil-web-{}-{name}.fig", std::process::id()));
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        let mut file = FigFile::open(&path).unwrap();
        fastpencil_core::edit::run(&mut file, script).unwrap();
        let made = page::build(&file, &page::variables(&file), 0).unwrap();
        let packed = pack::page(&file, &made, &mut Glyphs::default()).bytes;
        std::fs::remove_file(path).unwrap();
        let mut child = Command::new("gzip").arg("-dc").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut to = child.stdin.take().unwrap();
        let writes = std::thread::spawn(move || to.write_all(&packed).unwrap());
        let mut out = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
        writes.join().unwrap();
        assert!(child.wait().unwrap().success());
        out
    }

    const MOVES: &str = "new frame Card in \"Page 1\" x=40 y=40 w=200 h=120 fill=#FFFFFF hover=\"y=-4 scale=1.5 100ms linear\"; new rect Dot in @1 x=10 y=10 w=20 h=20 fill=#FF0000 loop=\"rotate=360 1s linear\"";

    fn poses(at: u32) -> Vec<Pose> {
        with(at, |open| open.life.poses.clone())
    }

    fn go(at: u32, x: f64, y: f64) -> u32 {
        step(at, x, y, 0, 0.0, 0.0, 1000.0, 1000.0, 0, 0)
    }

    #[test]
    fn a_page_opens_moves_and_goes_on_in_its_next_version() {
        give(&packed(MOVES, "moves"));
        let at = u32::try_from(open()).unwrap();
        // The sizes the page counts on.
        assert_eq!((pose_words(), PRIM, CLIP), (44, 24, 20));
        assert_eq!(with(at, |open| (open.prims.len() / PRIM, open.page.nodes.len())), (2, 2));
        names(&[1, 2]);
        live(at, -1);
        lighten(at);
        assert_eq!(go(at, f64::NAN, 0.0), 1);
        assert!(poses(at)[1].is_flat(), "nothing is over the card");
        go(at, 100.0, 100.0);
        std::thread::sleep(std::time::Duration::from_millis(150));
        go(at, 100.0, 100.0);
        assert!((poses(at)[1].scale() - 1.5).abs() < 1e-3);

        // The next version has a layer before it, and the card is still under the pointer.
        let more = format!("new rect First in \"Page 1\" x=900 y=900 w=10 h=10 fill=#000000 enter=\"opacity=0 5s\"; {}", MOVES.replace("@1", "@2"));
        give(&packed(&more, "next"));
        let next = u32::try_from(open()).unwrap();
        assert_ne!(at, next);
        names(&[3, 1, 2]);
        live(next, at as i32);
        close(at);
        go(next, 100.0, 100.0);
        let made = poses(next);
        assert!(made[1].opacity() < 0.1, "what is new comes in");
        assert!((made[2].scale() - 1.5).abs() < 1e-3, "what was hovered still is");
        close(next);
        assert!(tell(next).is_null() && go(next, 0.0, 0.0) == 0 && poses(77).is_empty());
    }

    #[test]
    fn a_damaged_pack_is_refused_or_harmless() {
        let whole = packed(MOVES, "damaged");
        let mut seed = 11_u32;
        let mut any = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % below.max(1)
        };
        let mut refused = 0;
        for round in 0..20_000 {
            let mut broken = whole.clone();
            for _ in 0..=any(3) {
                let place = any(broken.len());
                broken[place] = any(256) as u8;
            }
            if round % 3 == 0 {
                broken.truncate(any(whole.len()));
            }
            give(&broken);
            let Ok(at) = u32::try_from(open()) else {
                refused += 1;
                continue;
            };
            tell(at);
            live(at, -1);
            go(at, 60.0, 60.0);
            replay(at, u32::MAX);
            go(at, 60.0, 60.0);
            close(at);
        }
        assert!(refused > 5000, "{refused}");
        for none in [&b""[..], b"FPK1"] {
            give(none);
            assert_eq!(open(), -1);
        }
    }

    #[test]
    fn ours_are_known_with_their_helpers_and_theirs_are_not() {
        for (name, source) in OURS {
            let lent: String = shader::needed(source).iter().map(|(_, helper)| format!("{helper}\n")).collect();
            give((lent + source).as_bytes());
            assert_eq!(ours(), 1, "{name}");
        }
        give(b"vec4 paint(vec2 uv) { for (;;) {} }");
        assert_eq!(ours(), 0);
    }
}
