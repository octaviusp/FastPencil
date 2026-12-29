//! The interface's drawing: boxes, icons and lines of text, and what a click on each does.

use std::collections::HashMap;
use std::rc::Rc;

use fastpencil_core::coretext::{self, Font, Line};
use fastpencil_core::page::Rgba;
use fastpencil_core::scene::{Canvas, Glyphs, Prim, Scene, kind, pack};
use kurbo::{Affine, Rect, Vec2};

use crate::icons::{CELLS, Icon};

pub const ALL: u32 = u32::MAX;

/// A color as it is written, `0xRRGGBB`.
pub const fn rgb(hex: u32) -> Rgba {
    [(hex >> 16 & 255) as f32 / 255.0, (hex >> 8 & 255) as f32 / 255.0, (hex & 255) as f32 / 255.0, 1.0]
}

/// The same color, `by` as strong.
pub const fn faded([r, g, b, a]: Rgba, by: f32) -> Rgba {
    [r, g, b, a * by]
}

pub const GROUND: Rgba = rgb(0x060707);
pub const PANEL: Rgba = rgb(0x0C0E0E);
pub const RAISED: Rgba = rgb(0x171A1A);
/// What is raised, under the pointer.
pub const OVER: Rgba = rgb(0x2A2F2F);
pub const LINE: Rgba = rgb(0x262A2A);
/// The person: what they picked, and what they are meant to press.
pub const BONE: Rgba = rgb(0xE9ECE4);
pub const TEXT: Rgba = BONE;
pub const DIM: Rgba = rgb(0xA2A89F);
pub const FAINT: Rgba = rgb(0x7D837B);
/// On what is bright, and what is said there in passing.
pub const INK: Rgba = rgb(0x0A0C06);
pub const PALE_INK: Rgba = faded(INK, 0.72);
/// What the person hands to the agents.
pub const SIGNAL: Rgba = rgb(0xC6F432);
pub const WRONG: Rgba = rgb(0xFF7468);

/// The corners of what floats, and of what lies in it.
pub const ROUND: f32 = 3.0;
pub const INNER: f32 = 2.0;

pub type Box4 = [f32; 4];

pub fn inside(rect: Box4, x: f64, y: f64) -> bool {
    x >= rect[0].into() && y >= rect[1].into() && x < rect[2].into() && y < rect[3].into()
}

type Outline = Option<(u32, Rect)>;

/// What a line is set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Face {
    Plain,
    Bold,
    /// For values and shortcuts, which keep their width as they change.
    Fixed,
}

impl Face {
    fn font(self, size: f32) -> Font {
        match self {
            Self::Fixed => Font::new("Menlo", 400, false, size.into()),
            _ => Font::system(size.into(), self == Self::Bold),
        }
    }
}

/// The primitives only the interface has, as `shader.metal` numbers them and says what each takes.
#[derive(Clone, Copy)]
#[repr(u32)]
enum Signal {
    Marks = 16,
    Sign,
    Hatch,
    Seed,
    Wordmark,
    Trail,
}

/// How the marks of an agent cover a box.
#[derive(Clone, Copy)]
pub struct Marks {
    /// Which marks: 0 dots, 1 lines, 2 cells, 3 rings.
    pub kind: usize,
    /// How far the front that uncovers the box is: 0 with none yet, 1 when nothing is covered.
    pub done: f32,
    /// Whether the front goes straight down and not at a slant.
    pub down: bool,
    /// Whether they move.
    pub runs: bool,
    /// How dense they are at least, over what is dark.
    pub least: f32,
    /// How much of what is under them they hide.
    pub hides: f32,
}

/// What the interface keeps between frames: outlines on the GPU's side, shaped lines on ours.
#[derive(Default)]
pub struct Kept {
    glyphs: Glyphs,
    icons: HashMap<Icon, Outline>,
    lines: HashMap<(String, u32, Face), Rc<Line>>,
    /// Placements of pictures, by name and size.
    pictures: HashMap<(String, [u32; 2]), u32>,
    scene: Scene,
}

pub struct Ui<'a, A> {
    scene: Scene,
    glyphs: &'a mut Glyphs,
    icons: &'a mut HashMap<Icon, Outline>,
    lines: &'a mut HashMap<(String, u32, Face), Rc<Line>>,
    pictures: &'a mut HashMap<(String, [u32; 2]), u32>,
    pub hits: Vec<(Box4, A)>,
    pub mouse: (f64, f64),
    /// Pixels in a point.
    scale: f32,
}

impl Kept {
    /// Starts a frame over; outlines already made keep their place.
    pub fn begin<A>(&mut self, mouse: (f64, f64), scale: f64) -> Ui<'_, A> {
        if self.lines.len() > 4096 {
            self.lines.clear();
        }
        // Names seen once would otherwise pile up; every outline is made again when needed.
        if self.scene.words.len() > 1 << 20 {
            (self.glyphs, self.icons, self.pictures, self.scene.words, self.scene.images) = Default::default();
        }
        let mut scene = std::mem::take(&mut self.scene);
        scene.prims.clear();
        scene.clips.clear();
        Ui { scene, glyphs: &mut self.glyphs, icons: &mut self.icons, lines: &mut self.lines, pictures: &mut self.pictures, hits: Vec::new(), mouse, scale: scale as f32 }
    }

    pub fn end(&mut self, scene: Scene) -> &Scene {
        self.scene = scene;
        &self.scene
    }
}

impl<A> Ui<'_, A> {
    pub fn finish(self) -> (Scene, Vec<(Box4, A)>) {
        (self.scene, self.hits)
    }

    fn canvas<T>(&mut self, draw: impl FnOnce(&mut Canvas) -> T) -> T {
        let mut canvas = Canvas::new(std::mem::take(&mut self.scene), self.glyphs);
        let made = draw(&mut canvas);
        self.scene = canvas.finish();
        made
    }

    #[allow(clippy::too_many_arguments)]
    fn signal(&mut self, signal: Signal, rect: Box4, radii: [f32; 4], params: [f32; 2], color: Rgba, clip: u32) {
        self.scene.prims.push(Prim {
            matrix: [1.0, 0.0, 0.0, 1.0],
            rect,
            radii,
            offset: [0.0; 2],
            params,
            paint: pack(color),
            kind: signal as u32,
            shape: 0,
            clip,
            opacity: 1.0,
            paint_kind: 0,
            pose: 0,
            role: 0,
        });
    }

    /// An agent's marks over a box.
    pub fn marks(&mut self, rect: Box4, marks: Marks, color: Rgba, clip: u32) {
        let flag = |on: bool| f32::from(u8::from(on));
        self.signal(Signal::Marks, rect, [marks.kind as f32, flag(marks.runs), marks.least, marks.hides], [marks.done, flag(marks.down)], color, clip);
    }

    /// The sign of an agent: its marks in ink on its color.
    pub fn sign(&mut self, kind: usize, center: (f32, f32), size: f32, color: Rgba, runs: bool, clip: u32) {
        let (x, y) = (self.whole(center.0 - size / 2.0), self.whole(center.1 - size / 2.0));
        let rect = [x, y, x + size, y + size];
        self.fill(rect, 1.0, color, clip);
        self.signal(Signal::Sign, rect, [kind as f32, f32::from(u8::from(runs)), 0.0, 0.0], [0.0; 2], faded(INK, color[3]), clip);
    }

    /// The strokes of a marker, which never cover what is under them.
    pub fn hatch(&mut self, rect: Box4, color: Rgba, runs: bool) {
        self.signal(Signal::Hatch, rect, [0.0; 4], [f32::from(u8::from(runs)), 0.0], color, ALL);
    }

    /// Points set as in a sunflower, `grown` from their middle so far.
    pub fn seed(&mut self, rect: Box4, gap: f32, grown: f32, color: Rgba, runs: bool) {
        self.signal(Signal::Seed, rect, [gap, grown, f32::from(u8::from(runs)), 0.0], [0.0; 2], color, ALL);
    }

    /// Two lights that run around a box, opposite each other.
    pub fn trail(&mut self, [x0, y0, x1, y1]: Box4, radius: f32, color: Rgba) {
        // Their shine goes past its edge.
        const SHINE: f32 = 9.0;
        self.signal(Signal::Trail, [x0 - SHINE, y0 - SHINE, x1 + SHINE, y1 + SHINE], [radius, SHINE, 0.0, 0.0], [0.0; 2], color, ALL);
    }

    pub fn wordmark(&mut self, rect: Box4, clip: u32) {
        self.signal(Signal::Wordmark, rect, [0.0; 4], [0.0; 2], SIGNAL, clip);
    }

    /// Goes over a box as a marker does: what is dark stays so.
    pub fn marker(&mut self, rect: Box4, color: Rgba) {
        const MULTIPLY: u32 = 1 << 8;
        self.fill(rect, 0.0, color, ALL);
        self.scene.prims.last_mut().into_iter().for_each(|prim| prim.kind = kind::BOX | MULTIPLY);
    }

    /// The nearest place that is on a whole pixel.
    pub fn whole(&self, at: f32) -> f32 {
        (at * self.scale).round() / self.scale
    }

    pub fn hovered(&self, rect: Box4) -> bool {
        inside(rect, self.mouse.0, self.mouse.1)
    }

    pub fn hit(&mut self, rect: Box4, action: A) {
        self.hits.push((rect, action));
    }

    pub fn clip(&mut self, rect: Box4, radius: f32) -> u32 {
        self.canvas(|canvas| canvas.clip(rect, radius, ALL))
    }

    /// A clip within another.
    pub fn clip_in(&mut self, rect: Box4, radius: f32, clip: u32) -> u32 {
        self.canvas(|canvas| canvas.clip(rect, radius, clip))
    }

    pub fn fill(&mut self, rect: Box4, radius: f32, color: Rgba, clip: u32) {
        self.canvas(|canvas| canvas.fill(rect, radius, color, clip));
    }

    pub fn ring(&mut self, rect: Box4, radius: f32, width: f32, color: Rgba, clip: u32) {
        self.canvas(|canvas| canvas.ring(rect, radius, width, 0.0, color, clip));
    }

    pub fn ring_at(&mut self, at: Affine, size: [f32; 2], radius: f32, width: f32, color: Rgba) {
        self.canvas(|canvas| canvas.ring_at(at, size, radius, width, color));
    }

    pub fn shadow(&mut self, rect: Box4, radius: f32, blur: f32, color: Rgba) {
        self.canvas(|canvas| canvas.shadow(rect, radius, blur, color));
    }

    /// A surface that floats over the canvas.
    pub fn float(&mut self, rect: Box4) {
        let [x0, y0, x1, y1] = rect;
        self.shadow([x0, y0 + 12.0, x1, y1 + 12.0], ROUND, 32.0, [0.0, 0.0, 0.0, 0.6]);
        self.fill(rect, ROUND, PANEL, ALL);
        self.ring(rect, ROUND, 1.0, LINE, ALL);
    }

    /// An icon about as large as `size`: its cells are whole pixels, and lie on them.
    pub fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, color: Rgba, clip: u32) {
        let made = self.icons.get(&icon).copied().unwrap_or_else(|| {
            let made = self.canvas(|canvas| canvas.outline(&icon.outline()));
            self.icons.insert(icon, made);
            made
        });
        if let Some(outline) = made {
            let cell = (size * self.scale / CELLS as f32).round().max(1.0) / self.scale;
            let half = cell * CELLS as f32 / 2.0;
            let at = Vec2::new(self.whole(center.0 - half).into(), self.whole(center.1 - half).into());
            self.canvas(|canvas| canvas.icon(outline, at, cell.into(), color, clip));
        }
    }

    /// The picture of that name over a box, once it is there.
    pub fn picture(&mut self, name: &str, rect: Box4, radius: f32, clip: u32) {
        self.hang(name, rect, radius, 1.0, clip);
    }

    /// As [`Self::picture`], over all and as strong as `opacity`.
    pub fn picture_at(&mut self, name: &str, rect: Box4, radius: f32, opacity: f32) {
        self.hang(name, rect, radius, opacity, ALL);
    }

    fn hang(&mut self, name: &str, rect: Box4, radius: f32, opacity: f32, clip: u32) {
        let size = [rect[2] - rect[0], rect[3] - rect[1]];
        let key = (name.to_owned(), size.map(f32::to_bits));
        let placed = self.pictures.get(&key).copied().unwrap_or_else(|| {
            let placed = self.canvas(|canvas| canvas.picture(name, size));
            self.pictures.insert(key, placed);
            placed
        });
        self.canvas(|canvas| canvas.image(placed, (rect[0], rect[1]), size, radius, opacity, clip));
    }

    fn line(&mut self, text: &str, size: f32, face: Face) -> Rc<Line> {
        let key = (text.to_owned(), size.to_bits(), face);
        if let Some(line) = self.lines.get(&key) {
            return Rc::clone(line);
        }
        let font = face.font(size);
        let span = coretext::Span { text, font: &font, tracking: 0.0 };
        let made = coretext::paragraph(&[span], f64::MAX).into_iter().next();
        let line = Rc::new(made.unwrap_or(Line { glyphs: Vec::new(), width: 0.0, ascent: font.ascent(), descent: font.descent() }));
        self.lines.insert(key, Rc::clone(&line));
        line
    }

    pub fn width(&mut self, text: &str, size: f32, bold: bool) -> f32 {
        self.line(text, size, if bold { Face::Bold } else { Face::Plain }).width as f32
    }

    pub fn value_width(&mut self, text: &str, size: f32) -> f32 {
        self.line(text, size, Face::Fixed).width as f32
    }

    /// One line on its way somewhere, which need not sit on whole points.
    pub fn text_at(&mut self, text: &str, x: f32, middle: f32, size: f32, color: Rgba, clip: u32) {
        let line = self.line(text, size, Face::Plain);
        self.canvas(|canvas| canvas.line(&line, x.into(), f64::from(middle + size * 0.355), color, clip));
    }

    /// A line made elsewhere, each of its spans in a color, as strong as `by`.
    pub fn set_line(&mut self, line: &Line, x: f32, baseline: f32, colors: &[Rgba], by: f32, clip: u32) {
        let baseline = f64::from(self.whole(baseline));
        let color = |span: usize| faded(colors.get(span).or(colors.last()).copied().unwrap_or(TEXT), by);
        if line.glyphs.windows(2).all(|pair| color(pair[0].span) == color(pair[1].span)) {
            let ink = color(line.glyphs.first().map_or(0, |glyph| glyph.span));
            return self.canvas(|canvas| canvas.line(line, x.into(), baseline, ink, clip));
        }
        for run in line.glyphs.chunk_by(|a, b| a.span == b.span) {
            let part = Line { glyphs: run.to_vec(), width: line.width, ascent: line.ascent, descent: line.descent };
            self.canvas(|canvas| canvas.line(&part, x.into(), baseline, color(run[0].span), clip));
        }
    }

    /// One line centered on `middle`, cut with an ellipsis past `room`; the width it took.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, text: &str, x: f32, middle: f32, size: f32, bold: bool, color: Rgba, room: f32, clip: u32) -> f32 {
        self.set(text, (x, middle), size, if bold { Face::Bold } else { Face::Plain }, color, room, clip)
    }

    /// The same for a value or a shortcut, in letters that are all as wide.
    #[allow(clippy::too_many_arguments)]
    pub fn value(&mut self, text: &str, x: f32, middle: f32, size: f32, color: Rgba, room: f32, clip: u32) -> f32 {
        self.set(text, (x, middle), size, Face::Fixed, color, room, clip)
    }

    #[allow(clippy::too_many_arguments)]
    fn set(&mut self, text: &str, (x, middle): (f32, f32), size: f32, face: Face, color: Rgba, room: f32, clip: u32) -> f32 {
        let text = text.lines().next().unwrap_or_default();
        let line = self.line(text, size, face);
        let baseline = f64::from((middle + size * 0.355).round());
        if line.width <= f64::from(room) + 0.5 {
            self.canvas(|canvas| canvas.line(&line, x.into(), baseline, color, clip));
            return line.width as f32;
        }
        let dots = self.line("…", size, face);
        let limit = f64::from(room) - dots.width;
        // A glyph ends where the next begins.
        let kept = line.glyphs.windows(2).take_while(|pair| pair[1].x <= limit).count();
        let end = line.glyphs.get(kept).map_or(0.0, |glyph| glyph.x);
        let cut = Line { glyphs: line.glyphs[..kept].to_vec(), width: end, ascent: line.ascent, descent: line.descent };
        self.canvas(|canvas| {
            canvas.line(&cut, x.into(), baseline, color, clip);
            canvas.line(&dots, f64::from(x) + end, baseline, color, clip);
        });
        room
    }
}

/// What of a box lies in none of others.
pub fn without(rect: Box4, others: &[Box4]) -> Vec<Box4> {
    others.iter().fold(vec![rect], |left, cut| left.into_iter().flat_map(|rect| outside(rect, *cut)).collect())
}

/// The parts of a box over, under and beside another.
fn outside([x0, y0, x1, y1]: Box4, cut: Box4) -> Vec<Box4> {
    let [left, top, right, bottom] = [cut[0].clamp(x0, x1), cut[1].clamp(y0, y1), cut[2].clamp(x0, x1), cut[3].clamp(y0, y1)];
    if left >= right || top >= bottom {
        return vec![[x0, y0, x1, y1]];
    }
    let parts = [[x0, y0, x1, top], [x0, bottom, x1, y1], [x0, top, left, bottom], [right, top, x1, bottom]];
    parts.into_iter().filter(|part| part[0] < part[2] && part[1] < part[3]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As WCAG measures it.
    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let light = |color: Rgba| {
            let [r, g, b] = [color[0], color[1], color[2]].map(|part| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (light(a) + 0.05, light(b) + 0.05);
        a.max(b) / a.min(b)
    }

    fn over(top: Rgba, under: Rgba) -> Rgba {
        std::array::from_fn(|at| if at < 3 { top[at] * top[3] + under[at] * (1.0 - top[3]) } else { 1.0 })
    }

    #[test]
    fn every_text_stands_out_from_what_it_is_on() {
        for ground in [GROUND, PANEL, RAISED] {
            for text in [TEXT, DIM, FAINT, SIGNAL, WRONG] {
                assert!(contrast(text, ground) >= 4.5, "{text:?} on {ground:?}: {}", contrast(text, ground));
            }
        }
        assert!(contrast(TEXT, OVER) >= 4.5 && contrast(DIM, OVER) >= 4.5);
        for bright in crate::crew::COLORS.into_iter().chain([BONE, SIGNAL, WRONG]) {
            assert!(contrast(INK, bright) >= 4.5 && contrast(over(PALE_INK, bright), bright) >= 4.5, "ink on {bright:?}");
            assert!(contrast(bright, GROUND) >= 4.5, "{bright:?}");
        }
    }

    #[test]
    fn what_is_left_of_a_box_is_all_but_the_others() {
        let area = |parts: &[Box4]| parts.iter().map(|part| (part[2] - part[0]) * (part[3] - part[1])).sum::<f32>();
        let rect = [0.0, 0.0, 100.0, 100.0];
        assert_eq!(without(rect, &[[200.0, 0.0, 300.0, 100.0]]), [rect]);
        assert_eq!(area(&without(rect, &[[50.0, 50.0, 150.0, 150.0]])), 7500.0);
        assert_eq!(area(&without(rect, &[[50.0, 50.0, 150.0, 150.0], [0.0, 0.0, 60.0, 60.0]])), 4000.0);
        assert!(without(rect, &[[-1.0, -1.0, 101.0, 101.0]]).is_empty());
    }
}
