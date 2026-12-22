//! The interface's drawing: boxes, icons and lines of text, and what a click on each does.

use std::collections::HashMap;
use std::rc::Rc;

use fastpencil_core::coretext::{self, Font, Line};
use fastpencil_core::page::Rgba;
use fastpencil_core::scene::{Canvas, Glyphs, Scene};
use kurbo::{Affine, Rect, Vec2};

use crate::icons::Icon;

pub const ALL: u32 = u32::MAX;

/// A gray or a tint, by how strongly it shows on the dark ground.
pub const fn white(alpha: f32) -> Rgba {
    [1.0, 1.0, 1.0, alpha]
}

pub const GROUND: Rgba = [0.094, 0.094, 0.102, 1.0];
pub const PANEL: Rgba = [0.125, 0.125, 0.137, 1.0];
pub const RAISED: Rgba = [0.165, 0.165, 0.18, 1.0];
pub const HAIRLINE: Rgba = white(0.07);
pub const TEXT: Rgba = white(0.92);
pub const DIM: Rgba = white(0.56);
pub const FAINT: Rgba = white(0.34);
pub const ACCENT: Rgba = [0.29, 0.55, 1.0, 1.0];
pub const COMPONENT: Rgba = [0.68, 0.47, 1.0, 1.0];

pub type Box4 = [f32; 4];

pub fn inside(rect: Box4, x: f64, y: f64) -> bool {
    x >= rect[0].into() && y >= rect[1].into() && x < rect[2].into() && y < rect[3].into()
}

type Outline = Option<(u32, Rect)>;

/// What the interface keeps between frames: outlines on the GPU's side, shaped lines on ours.
#[derive(Default)]
pub struct Kept {
    glyphs: Glyphs,
    icons: HashMap<Icon, Outline>,
    lines: HashMap<(String, u32, bool), Rc<Line>>,
    /// Placements of pictures, by name and size.
    pictures: HashMap<(String, [u32; 2]), u32>,
    scene: Scene,
}

pub struct Ui<'a, A> {
    canvas: Canvas<'a>,
    icons: &'a mut HashMap<Icon, Outline>,
    lines: &'a mut HashMap<(String, u32, bool), Rc<Line>>,
    pictures: &'a mut HashMap<(String, [u32; 2]), u32>,
    pub hits: Vec<(Box4, A)>,
    pub mouse: (f64, f64),
}

impl Kept {
    /// Starts a frame over; outlines already made keep their place.
    pub fn begin<A>(&mut self, mouse: (f64, f64)) -> Ui<'_, A> {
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
        Ui { canvas: Canvas::new(scene, &mut self.glyphs), icons: &mut self.icons, lines: &mut self.lines, pictures: &mut self.pictures, hits: Vec::new(), mouse }
    }

    pub fn end(&mut self, scene: Scene) -> &Scene {
        self.scene = scene;
        &self.scene
    }
}

impl<A> Ui<'_, A> {
    pub fn finish(self) -> (Scene, Vec<(Box4, A)>) {
        (self.canvas.finish(), self.hits)
    }

    pub fn hovered(&self, rect: Box4) -> bool {
        inside(rect, self.mouse.0, self.mouse.1)
    }

    pub fn hit(&mut self, rect: Box4, action: A) {
        self.hits.push((rect, action));
    }

    pub fn clip(&mut self, rect: Box4, radius: f32) -> u32 {
        self.canvas.clip(rect, radius, ALL)
    }

    pub fn fill(&mut self, rect: Box4, radius: f32, color: Rgba, clip: u32) {
        self.canvas.fill(rect, radius, color, clip);
    }

    pub fn ring(&mut self, rect: Box4, radius: f32, width: f32, color: Rgba, clip: u32) {
        self.canvas.ring(rect, radius, width, 0.0, color, clip);
    }

    pub fn ring_at(&mut self, at: Affine, size: [f32; 2], radius: f32, width: f32, color: Rgba) {
        self.canvas.ring_at(at, size, radius, width, color);
    }

    pub fn shadow(&mut self, rect: Box4, radius: f32, blur: f32, color: Rgba) {
        self.canvas.shadow(rect, radius, blur, color);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn light(&mut self, rect: Box4, radius: f32, turn: f32, shine: f32, color: Rgba, clip: u32) {
        self.canvas.light(rect, radius, turn, shine, color, clip);
    }

    /// A surface that floats over the canvas.
    pub fn float(&mut self, rect: Box4, radius: f32) {
        let [x0, y0, x1, y1] = rect;
        self.canvas.shadow([x0, y0 + 8.0, x1, y1 + 8.0], radius, 28.0, [0.0, 0.0, 0.0, 0.38]);
        self.canvas.shadow([x0, y0 + 1.0, x1, y1 + 1.0], radius, 3.0, [0.0, 0.0, 0.0, 0.3]);
        self.canvas.fill(rect, radius, PANEL, ALL);
        self.canvas.ring(rect, radius, 0.0, 1.0, white(0.08), ALL);
    }

    pub fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, color: Rgba, clip: u32) {
        let made = self.icons.get(&icon).copied().unwrap_or_else(|| {
            let made = self.canvas.outline(&icon.outline());
            self.icons.insert(icon, made);
            made
        });
        if let Some(outline) = made {
            let at = Vec2::new(f64::from(center.0 - size / 2.0), f64::from(center.1 - size / 2.0));
            self.canvas.icon(outline, at, f64::from(size) / 16.0, color, clip);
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
            let placed = self.canvas.picture(name, size);
            self.pictures.insert(key, placed);
            placed
        });
        self.canvas.image(placed, (rect[0], rect[1]), size, radius, opacity, clip);
    }

    fn line(&mut self, text: &str, size: f32, bold: bool) -> Rc<Line> {
        let key = (text.to_owned(), size.to_bits(), bold);
        if let Some(line) = self.lines.get(&key) {
            return Rc::clone(line);
        }
        let font = Font::system(size.into(), bold);
        let span = coretext::Span { text, font: &font, tracking: 0.0 };
        let made = coretext::paragraph(&[span], f64::MAX).into_iter().next();
        let line = Rc::new(made.unwrap_or(Line { glyphs: Vec::new(), width: 0.0, ascent: font.ascent(), descent: font.descent() }));
        self.lines.insert(key, Rc::clone(&line));
        line
    }

    pub fn width(&mut self, text: &str, size: f32, bold: bool) -> f32 {
        self.line(text, size, bold).width as f32
    }

    /// One line on its way somewhere, which need not sit on whole points.
    pub fn text_at(&mut self, text: &str, x: f32, middle: f32, size: f32, color: Rgba, clip: u32) {
        let line = self.line(text, size, false);
        self.canvas.line(&line, x.into(), f64::from(middle + size * 0.355), color, clip);
    }

    /// One line centered on `middle`, cut with an ellipsis past `room`; the width it took.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, text: &str, x: f32, middle: f32, size: f32, bold: bool, color: Rgba, room: f32, clip: u32) -> f32 {
        let text = text.lines().next().unwrap_or_default();
        let line = self.line(text, size, bold);
        let baseline = f64::from((middle + size * 0.355).round());
        if line.width <= f64::from(room) + 0.5 {
            self.canvas.line(&line, x.into(), baseline, color, clip);
            return line.width as f32;
        }
        let dots = self.line("…", size, bold);
        let limit = f64::from(room) - dots.width;
        // A glyph ends where the next begins.
        let kept = line.glyphs.windows(2).take_while(|pair| pair[1].x <= limit).count();
        let end = line.glyphs.get(kept).map_or(0.0, |glyph| glyph.x);
        let cut = Line { glyphs: line.glyphs[..kept].to_vec(), width: end, ascent: line.ascent, descent: line.descent };
        self.canvas.line(&cut, x.into(), baseline, color, clip);
        self.canvas.line(&dots, f64::from(x) + end, baseline, color, clip);
        room
    }
}

