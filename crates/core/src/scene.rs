//! A page as the GPU draws it: one list of rectangles, outlines, and glyphs in paint order.
//!
//! Everything is resolution independent. Boxes, borders, and shadows are formulas; vectors and
//! text are quadratic curves whose coverage the fragment shader works out per pixel. Panning and
//! zooming therefore change one matrix and rebuild nothing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape as _, Vec2};

use crate::acts::{Act, On, number};
use crate::coretext::{self, Font};
use crate::file::FigFile;
use crate::page::{Align, Blend, Effect, Fit, GradientKind, NONE, Node, Page, Paint, Place, Rgba, Stroke, Text, TextAlign, TextStyle};
use crate::path;
use crate::rig::Joint;
use crate::shader::Shader;

/// What a primitive's `kind` tells the shader to compute.
pub mod kind {
    /// A rounded box.
    pub const BOX: u32 = 0;
    /// The band around a rounded box that `params` measures from its edge.
    pub const RING: u32 = 1;
    /// An outline in the word buffer.
    pub const SHAPE: u32 = 2;
    /// A blurred rounded box, `params[0]` its deviation.
    pub const SHADOW: u32 = 3;
    /// A blurred box's outside, seen through the box itself.
    pub const INNER_SHADOW: u32 = 4;
    /// Lights that run along a rounded box's edge: `params[0]` is how far around, from 0 to 1,
    /// and `params[1]` how far they shine.
    pub const LIGHT: u32 = 5;
}

/// What a primitive's `paint_kind` says its `paint` is.
pub mod paint {
    pub const COLOR: u32 = 0;
    pub const GRADIENT: u32 = 1;
    pub const IMAGE: u32 = 2;
    /// A program works it out.
    pub const SHADER: u32 = 3;
    /// What was drawn apart: the layer its cut is about.
    pub const LAYER: u32 = 4;
    /// What is under it by then.
    pub const BEHIND: u32 = 5;
}

/// What a primitive is to the layer whose pose it has, so that an act can change it. The act that
/// brings another shadow or fill goes in the second byte.
pub mod role {
    /// Something inside the layer, or of one that does nothing.
    pub const NONE: u32 = 0;
    pub const FILL: u32 = 1;
    pub const STROKE: u32 = 2;
    pub const SHADOW: u32 = 3;
    pub const OTHER_SHADOW: u32 = 4;
    pub const OTHER_FILL: u32 = 5;
}

/// One thing to draw. The layout is the shader's.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prim {
    /// From its own space to the page's, without the translation.
    pub matrix: [f32; 4],
    /// The box it covers in its own space.
    pub rect: [f32; 4],
    pub radii: [f32; 4],
    pub offset: [f32; 2],
    pub params: [f32; 2],
    /// Red, green, blue, alpha in bytes, or the word its gradient or image starts at.
    pub paint: u32,
    pub kind: u32,
    /// The word its outline starts at.
    pub shape: u32,
    /// Its clip, or `u32::MAX`.
    pub clip: u32,
    pub opacity: f32,
    /// What `paint` is, one of [`paint`].
    pub paint_kind: u32,
    /// The pose it lies on, by its place after [`Scene::joints`]; 0 is the page itself.
    pub pose: u32,
    /// What it is to that pose, one of [`role`].
    pub role: u32,
}

/// A box that hides what falls outside it. Boxes along the axes fold into `bounds`; a rounded or
/// turned one is tested per pixel, then the next in `parent`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    pub bounds: [f32; 4],
    /// From the page to the box's own space.
    pub inverse: [f32; 4],
    pub offset: [f32; 2],
    /// The clip this one is inside that also needs testing, or `u32::MAX`.
    pub parent: u32,
    /// 1 when it is tested, and 2 more when it is the box of the layer whose pose it has, which
    /// the rest of the bits are.
    pub tested: u32,
    pub rect: [f32; 4],
    pub radii: [f32; 4],
}

impl Clip {
    fn is_tested(&self) -> bool {
        self.tested & 1 == 1
    }

    fn pose(&self) -> u32 {
        self.tested >> 2
    }
}

/// Primitives that are not drawn in one go with those around them.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub prims: std::ops::Range<u32>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// Painted by a program of [`Scene::programs`].
    Program(u32),
    /// Each blends in a way that has to see what is there.
    Blend,
    /// They show what is under them, blurred by this deviation.
    Behind(f32),
    /// Drawn apart, and then by the first of them.
    Layer(Layer),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// The pose it lies on, and whether that is of this very layer, whose blur it then is.
    pub pose: u32,
    pub own: bool,
    /// The deviation of its blur as drawn.
    pub blur: f32,
    pub program: Option<u32>,
    pub blend: bool,
    /// The blur of an act is all it is for: without one its primitives are drawn as any others.
    pub only_blur: bool,
    /// All it covers, on the page as drawn.
    pub rect: [f32; 4],
}

#[derive(Default)]
pub struct Scene {
    pub prims: Vec<Prim>,
    pub clips: Vec<Clip>,
    /// Outlines, gradients, and image placements, as words the shader reads.
    pub words: Vec<u32>,
    /// Image hashes; a placement names its image by position here.
    pub images: Vec<String>,
    /// Each node's primitives, its children's after its own.
    pub spans: Vec<std::ops::Range<u32>>,
    /// Where drawing stops for something else, in order; one inside another comes after it.
    pub cuts: Vec<Cut>,
    pub programs: Vec<Arc<Shader>>,
    /// The layers that move.
    pub joints: Vec<Joint>,
}

/// What the name of an emoji's picture starts with in [`Scene::images`]; its glyph follows.
pub const EMOJI: &str = "emoji/";

const EVERYWHERE: [f32; 4] = [-1e9, -1e9, 1e9, 1e9];

/// What a glyph that is a picture is painted with, as [`Build::push`] takes it.
type Picture = (u32, u32, f32);

/// Glyph outlines by where they come from, so each letter is stored once.
#[derive(Default)]
pub struct Glyphs {
    saved: HashMap<u32, Option<(u32, Rect)>>,
    shaped: HashMap<(u32, u16), Option<(u32, Rect)>>,
    /// The paint of each glyph that is a picture.
    pictures: HashMap<(u32, u16), Option<Picture>>,
    faces: Vec<Font>,
    /// The face of each font object met; a clone keeps its address from being reused.
    met: HashMap<usize, (Font, u32)>,
}

impl Glyphs {
    fn face(&mut self, font: &Font) -> u32 {
        if let Some((_, face)) = self.met.get(&font.address()) {
            return *face;
        }
        let known = self.faces.iter().position(|known| known.same_face(font));
        let face = known.unwrap_or_else(|| {
            self.faces.push(font.clone());
            self.faces.len() - 1
        }) as u32;
        self.met.insert(font.address(), (font.clone(), face));
        face
    }
}

pub fn pack(color: Rgba) -> u32 {
    u32::from_le_bytes(color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
}

fn rect4(rect: Rect) -> [f32; 4] {
    [rect.x0 as f32, rect.y0 as f32, rect.x1 as f32, rect.y1 as f32]
}

/// Most curves one band of an outline is meant to hold.
const BAND_TARGET: usize = 6;
const MAX_BANDS: usize = 24;

/// Writes an outline as curves sorted into horizontal and vertical bands, so a pixel tests only
/// the few that can cross its own row and column.
///
/// Words: band counts and fill rule, the box's corner, bands per unit on x and y, then for each
/// band its first reference and count, the references, and the curves, six floats each.
pub fn outline(words: &mut Vec<u32>, path: &BezPath, even_odd: bool, tolerance: f64) -> Option<(u32, Rect)> {
    let mut curves: Vec<[f32; 6]> = Vec::new();
    let (mut start, mut at) = (Point::ZERO, Point::ZERO);
    let mut push = |a: Point, b: Point, c: Point| {
        if a != c || a != b {
            curves.push([a.x as f32, a.y as f32, b.x as f32, b.y as f32, c.x as f32, c.y as f32]);
        }
    };
    let line = |a: Point, b: Point, push: &mut dyn FnMut(Point, Point, Point)| {
        if a != b {
            push(a, a.midpoint(b), b);
        }
    };
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(to) => {
                line(at, start, &mut push);
                (start, at) = (to, to);
            }
            PathEl::LineTo(to) => {
                line(at, to, &mut push);
                at = to;
            }
            PathEl::QuadTo(by, to) => {
                push(at, by, to);
                at = to;
            }
            PathEl::CurveTo(a, b, to) => {
                for (_, _, quad) in kurbo::CubicBez::new(at, a, b, to).to_quads(tolerance) {
                    push(quad.p0, quad.p1, quad.p2);
                }
                at = to;
            }
            PathEl::ClosePath => {
                line(at, start, &mut push);
                at = start;
            }
        }
    }
    line(at, start, &mut push);
    if curves.is_empty() {
        return None;
    }
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for curve in &curves {
        for point in curve.as_chunks::<2>().0 {
            bounds = [bounds[0].min(point[0]), bounds[1].min(point[1]), bounds[2].max(point[0]), bounds[3].max(point[1])];
        }
    }
    let bands = (curves.len() / BAND_TARGET).clamp(1, MAX_BANDS);
    let per = [0, 1].map(|axis| bands as f32 / (bounds[axis + 2] - bounds[axis]).max(1e-6));
    let head = words.len() as u32;
    words.extend([bands as u32 | u32::from(even_odd) << 16, bounds[0].to_bits(), bounds[1].to_bits(), per[0].to_bits(), per[1].to_bits()]);
    let table = words.len();
    words.resize(table + bands * 4, 0);
    // Curves go after the references, whose number the bands decide.
    let mut lists: Vec<Vec<u32>> = vec![Vec::new(); bands * 2];
    for (index, curve) in curves.iter().enumerate() {
        for axis in 0..2 {
            let across = 1 - axis;
            let ends = [curve[across], curve[across + 2], curve[across + 4]];
            let (low, high) = (ends.iter().copied().fold(f32::MAX, f32::min), ends.iter().copied().fold(f32::MIN, f32::max));
            if low == high {
                // Runs along the ray, so it never crosses one.
                continue;
            }
            let band = |value: f32| (((value - bounds[across]) * per[across]) as usize).min(bands - 1);
            for list in &mut lists[axis * bands + band(low)..=axis * bands + band(high)] {
                list.push(index as u32);
            }
        }
    }
    let first_curve = table + bands * 4 + lists.iter().map(Vec::len).sum::<usize>();
    for (at, list) in lists.iter_mut().enumerate() {
        // Farthest first: once one ends behind the pixel, so do the rest.
        let axis = at / bands;
        let far = |index: &u32| {
            let curve = &curves[*index as usize];
            curve[axis].max(curve[axis + 2]).max(curve[axis + 4])
        };
        list.sort_by(|a, b| far(b).total_cmp(&far(a)));
        words[table + at * 2] = words.len() as u32;
        words[table + at * 2 + 1] = list.len() as u32;
        words.extend(list.iter().map(|&index| (first_curve + index as usize * 6) as u32));
    }
    words.extend(curves.iter().flatten().map(|value| value.to_bits()));
    let bounds = bounds.map(f64::from);
    Some((head, Rect::new(bounds[0], bounds[1], bounds[2], bounds[3])))
}

struct Build<'a> {
    file: Option<&'a FigFile>,
    /// The layers that get a pose whether they do something or not.
    apart: &'a [u32],
    scene: Scene,
    glyphs: &'a mut Glyphs,
}

/// Where a node's own primitives go.
#[derive(Clone, Copy)]
struct Spot {
    world: Affine,
    opacity: f32,
    clip: u32,
    /// The deviation of the blur of a box, which needs no layer.
    blur: f32,
    pose: u32,
    role: u32,
    blend: Blend,
}

impl Spot {
    fn new(world: Affine, clip: u32) -> Self {
        Self { world, opacity: 1.0, clip, blur: 0.0, pose: 0, role: role::NONE, blend: Blend::Normal }
    }

    /// Where a paint goes that may blend in its own way.
    fn with(self, paint: &Paint) -> Self {
        Self { blend: if paint.blend() == Blend::Normal { self.blend } else { paint.blend() }, ..self }
    }
}

impl Build<'_> {
    fn program(&mut self, shader: &Arc<Shader>) -> u32 {
        let known = self.scene.programs.iter().position(|known| known.source == shader.source);
        known.unwrap_or_else(|| {
            self.scene.programs.push(Arc::clone(shader));
            self.scene.programs.len() - 1
        }) as u32
    }

    /// Writes what a program is told: which it is, the size and corners of its layer, the way to
    /// its unit square and from there to the page, its colors and its numbers.
    fn told(&mut self, shader: &Arc<Shader>, [w, h]: [f32; 2], radii: [f32; 4], to_unit: Affine, to_page: Affine) -> u32 {
        let program = self.program(shader);
        let words = &mut self.scene.words;
        let head = words.len() as u32;
        words.extend([program, shader.colors.len() as u32]);
        words.extend([shader.speed, w, h].map(f32::to_bits));
        words.extend(radii.map(f32::to_bits));
        for way in [to_unit, to_page] {
            words.extend(way.as_coeffs().map(|value| (value as f32).to_bits()));
        }
        words.extend((0..crate::shader::COLORS).map(|at| shader.colors.get(at).map_or(0, |color| pack(*color))));
        words.extend(shader.values.iter().map(|(_, value)| value.to_bits()));
        head
    }

    fn cut(&mut self, what: What) {
        let end = self.scene.prims.len() as u32;
        match self.scene.cuts.last_mut() {
            Some(last) if last.prims.end == end - 1 && last.what == what && !matches!(what, What::Layer(_)) => last.prims.end = end,
            _ => self.scene.cuts.push(Cut { prims: end - 1..end, what }),
        }
    }

    fn paint(&mut self, paint: &Paint, w: f32, h: f32) -> Option<(u32, u32, f32)> {
        match paint {
            Paint::Solid(color) if color[3] == 0.0 => None,
            Paint::Solid(color) => Some((pack(*color), 0, 1.0)),
            Paint::Blend(_, paint) => self.paint(paint, w, h),
            // Its place on the page is the layer's, which `fills` has.
            Paint::Shader(_) => None,
            Paint::Gradient { kind, stops, matrix, opacity } => {
                let head = self.scene.words.len() as u32;
                let kind = match kind {
                    GradientKind::Linear => 0u32,
                    GradientKind::Radial => 1,
                    GradientKind::Angular => 2,
                    GradientKind::Diamond => 3,
                };
                self.scene.words.push(kind | (stops.len() as u32) << 8);
                self.scene.words.extend([w, h].map(f32::to_bits));
                self.scene.words.extend(matrix.map(f32::to_bits));
                for (position, color) in stops {
                    self.scene.words.extend([position.to_bits(), pack(*color)]);
                }
                Some((head, 1, *opacity))
            }
            Paint::Image { hash, fit, matrix, opacity, .. } => {
                let known = self.scene.images.iter().position(|image| image == hash);
                let image = known.unwrap_or_else(|| {
                    self.scene.images.push(hash.clone());
                    self.scene.images.len() - 1
                });
                let head = self.scene.words.len() as u32;
                let fit = match fit {
                    Fit::Fill => 0u32,
                    Fit::Fit => 1,
                    Fit::Stretch => 2,
                    Fit::Tile => 3,
                };
                self.scene.words.extend([image as u32, fit, w.to_bits(), h.to_bits()]);
                self.scene.words.extend(matrix.map(f32::to_bits));
                Some((head, 2, *opacity))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, spot: Spot, kind: u32, rect: [f32; 4], radii: [f32; 4], params: [f32; 2], shape: u32, paint: (u32, u32, f32)) {
        let c = spot.world.as_coeffs().map(|value| value as f32);
        self.scene.prims.push(Prim {
            matrix: [c[0], c[1], c[2], c[3]],
            rect,
            radii,
            offset: [c[4], c[5]],
            params,
            paint: paint.0,
            kind: kind | (spot.blend as u32) << 8,
            shape,
            clip: spot.clip,
            opacity: spot.opacity * paint.2,
            paint_kind: paint.1,
            pose: spot.pose,
            role: spot.role,
        });
        if paint.1 == paint::SHADER {
            self.cut(What::Program(self.scene.words[paint.0 as usize]));
        } else if spot.blend != Blend::Normal && paint.1 != paint::LAYER {
            self.cut(What::Blend);
        }
    }

    /// A paint on a layer of a size, whose own space `at` leads to from that of the primitive.
    fn laid(&mut self, paint: &Paint, spot: Spot, node: &Node, at: Affine) -> Option<(u32, u32, f32)> {
        let Paint::Shader(shader) = paint.plain() else { return self.paint(paint, node.w, node.h) };
        let size = Affine::scale_non_uniform(node.w.max(1e-3).into(), node.h.max(1e-3).into());
        let to_page = spot.world * at.inverse() * size;
        Some((self.told(shader, [node.w, node.h], node.radii, size.inverse() * at, to_page), paint::SHADER, 1.0))
    }

    fn shape(&mut self, spot: Spot, path: &BezPath, even_odd: bool, paints: &[Paint], node: &Node) {
        // A hundredth of a pixel at 4× zoom, or finer for a small icon drawn large.
        let size = path.control_box();
        let tolerance = (size.width().max(size.height()) / 4000.0).clamp(1e-4, 0.02);
        let Some((shape, bounds)) = outline(&mut self.scene.words, path, even_odd, tolerance) else { return };
        for paint in paints {
            if let Some(made) = self.laid(paint, spot, node, Affine::IDENTITY) {
                self.push(spot.with(paint), kind::SHAPE, rect4(bounds), [0.0; 4], [0.0; 2], shape, made);
            }
        }
    }

    /// The shadows of a layer, and those an act gives it in their place.
    fn shadows(&mut self, spot: Spot, node: &Node, inner: bool) {
        let role = if spot.role == role::NONE { role::NONE } else { role::SHADOW };
        self.cast(Spot { role, ..spot }, node, &node.effects, inner);
        for (at, look) in others(spot, node) {
            if let Some(effects) = &look.shadow {
                self.cast(Spot { role: role::OTHER_SHADOW | at << 8, ..spot }, node, effects, inner);
            }
        }
    }

    fn cast(&mut self, spot: Spot, node: &Node, effects: &[Effect], inner: bool) {
        // A box casts a shadow when something in it is opaque enough to see.
        let solid = !node.fills.is_empty() && node.geometry.is_none() && node.text.is_none();
        for effect in effects {
            let Effect::Shadow { inner: is_inner, color, x, y, blur, spread } = *effect else { continue };
            if is_inner != inner || !solid || color[3] <= 0.0 {
                continue;
            }
            let paint = (pack(color), 0, 1.0);
            let grow = if inner { -spread } else { spread };
            let rect = [x - grow, y - grow, node.w + x + grow, node.h + y + grow];
            let radii = node.radii.map(|radius| if radius > 0.0 { (radius + grow).max(0.0) } else { 0.0 });
            let deviation = (blur / 2.0).max(0.01);
            if inner {
                // Clipped to the box itself, whose own corners the shader tests.
                let clip = self.clip(spot.world, [0.0, 0.0, node.w, node.h], node.radii, spot.clip, spot.pose, true);
                self.push(Spot { clip, ..spot }, kind::INNER_SHADOW, rect, radii, [deviation, 0.0], 0, paint);
            } else {
                self.push(spot, kind::SHADOW, rect, radii, [deviation, 0.0], 0, paint);
            }
        }
    }

    fn fills(&mut self, spot: Spot, node: &Node) {
        let seen = |paint: &Paint| !matches!(paint.plain(), Paint::Solid(color) if color[3] <= 0.0);
        match colored(spot, node, |look| look.color()).filter(|_| !node.fills.iter().any(seen)) {
            Some(color) => self.fill(spot, node, &[color]),
            None => self.fill(spot, node, &node.fills),
        }
        for (at, look) in others(spot, node) {
            if let Some(fills) = look.fill.as_ref().filter(|_| look.color().is_none()) {
                let paints: Vec<Paint> = fills.iter().map(|fill| fill.paint(node.w, node.h)).collect();
                self.fill(Spot { role: role::OTHER_FILL | at << 8, ..spot }, node, &paints);
            }
        }
    }

    fn fill(&mut self, spot: Spot, node: &Node, paints: &[Paint]) {
        if spot.blur > 0.0 {
            return self.blurred(spot, node, paints);
        }
        if let Some(geometry) = &node.geometry {
            for shape in &geometry.fills {
                self.shape(spot, &shape.path, shape.even_odd, paints, node);
            }
            return;
        }
        if node.kind == crate::page::Kind::Ellipse && (node.w - node.h).abs() > 0.01 {
            let path = kurbo::Ellipse::from_rect(Rect::new(0.0, 0.0, node.w.into(), node.h.into())).to_path(0.01);
            self.shape(spot, &path, false, paints, node);
            return;
        }
        for paint in paints {
            if let Some(made) = self.laid(paint, spot, node, Affine::IDENTITY) {
                self.push(spot.with(paint), kind::BOX, [0.0, 0.0, node.w, node.h], node.radii, [0.0; 2], 0, made);
            }
        }
    }

    /// What is under a layer, blurred, for what goes over it to let through.
    fn behind(&mut self, spot: Spot, node: &Node) {
        let deviation = node.effects.iter().find_map(|effect| if let Effect::Blur { backdrop: true, radius } = effect { Some(radius / 2.0) } else { None });
        let boxed = node.geometry.is_none() && node.text.is_none();
        if let Some(deviation) = deviation.filter(|deviation| boxed && *deviation > 0.0) {
            self.push(Spot { blend: Blend::Normal, ..spot }, kind::BOX, [0.0, 0.0, node.w, node.h], node.radii, [0.0; 2], 0, (0, paint::BEHIND, 1.0));
            self.cut(What::Behind(deviation));
        }
    }

    /// A blurred layer: a box by the shadow formula, exactly; any other shape as the oval that
    /// fills its box, which a blur wide enough to notice makes it look like.
    fn blurred(&mut self, spot: Spot, node: &Node, paints: &[Paint]) {
        let round = node.geometry.is_some() || node.kind == crate::page::Kind::Ellipse;
        let side = f64::from(node.w.min(node.h)).max(0.01);
        let (mut world, mut rect, mut radii) = (spot.world, [0.0, 0.0, node.w, node.h], node.radii);
        if round {
            // An oval is a circle, stretched.
            world *= Affine::scale_non_uniform(f64::from(node.w) / side, f64::from(node.h) / side);
            (rect, radii) = ([0.0, 0.0, side as f32, side as f32], [side as f32 / 2.0; 4]);
        }
        let stretch = if round { ((f64::from(node.w) * f64::from(node.h)).sqrt() / side) as f32 } else { 1.0 };
        for paint in paints {
            if let Some(made) = self.paint(paint, rect[2], rect[3]) {
                self.push(Spot { world, ..spot.with(paint) }, kind::SHADOW, rect, radii, [spot.blur / stretch, 0.0], 0, made);
            }
        }
    }

    fn stroke(&mut self, spot: Spot, node: &Node, stroke: &Stroke) {
        let weight = stroke.weights[0];
        let even = stroke.weights.iter().all(|&side| side == weight);
        let (inside, outside) = match stroke.align {
            Align::Inside => (weight, 0.0),
            Align::Center => (weight / 2.0, weight / 2.0),
            Align::Outside => (0.0, weight),
        };
        let boxed = node.geometry.is_none() && !(node.kind == crate::page::Kind::Ellipse && (node.w - node.h).abs() > 0.01);
        if boxed && even && stroke.dashes.is_empty() {
            for paint in &stroke.paints {
                if let Some(made) = self.laid(paint, spot, node, Affine::IDENTITY) {
                    self.push(spot.with(paint), kind::RING, [0.0, 0.0, node.w, node.h], node.radii, [-inside, outside], 0, made);
                }
            }
            return;
        }
        if boxed && !even {
            let [top, right, bottom, left] = stroke.weights;
            let (w, h) = (node.w, node.h);
            let sides = [[0.0, 0.0, w, top], [w - right, top, w, h - bottom], [0.0, h - bottom, w, h], [0.0, top, left, h - bottom]];
            for paint in &stroke.paints {
                let Some(made) = self.laid(paint, spot, node, Affine::IDENTITY) else { continue };
                for side in sides.into_iter().filter(|side| side[2] > side[0] && side[3] > side[1]) {
                    self.push(spot.with(paint), kind::BOX, side, [0.0; 4], [0.0; 2], 0, made);
                }
            }
            return;
        }
        if let Some(geometry) = node.geometry.as_ref().filter(|geometry| !geometry.stroked.is_empty()) {
            for shape in &geometry.stroked {
                self.shape(spot, &shape.path, shape.even_odd, &stroke.paints, node);
            }
            return;
        }
        let line = match &node.geometry {
            Some(geometry) => geometry.line.clone(),
            None => {
                // The line itself moves in or out by half the weight: a box and an oval stay ones.
                let by = f64::from((outside - inside) / 2.0);
                let rect = Rect::new(0.0, 0.0, node.w.into(), node.h.into()).inflate(by, by);
                Some(if node.kind == crate::page::Kind::Ellipse {
                    kurbo::Ellipse::from_rect(rect).to_path(0.01)
                } else {
                    let corner = |radius: f32| if radius > 0.0 { (f64::from(radius) + by).max(0.0) } else { 0.0 };
                    let [a, b, c, d] = node.radii.map(corner);
                    rect.to_rounded_rect((a, b, c, d)).to_path(0.01)
                })
            }
        };
        let Some(line) = line else { return };
        let mut style = kurbo::Stroke::new(weight.into())
            .with_caps(if stroke.round_caps { kurbo::Cap::Round } else { kurbo::Cap::Butt })
            .with_join(if stroke.round_joins { kurbo::Join::Round } else { kurbo::Join::Miter });
        if stroke.dashes.iter().sum::<f32>() > 0.0 {
            style = style.with_dashes(0.0, stroke.dashes.iter().map(|&dash| f64::from(dash)));
        }
        let outlined = kurbo::stroke(line, &style, &kurbo::StrokeOpts::default(), 0.02);
        self.shape(spot, &outlined, false, &stroke.paints, node);
    }

    /// What clips a layer that takes a pose of its own: the clip around it stays on the other.
    fn cross(&mut self, clip: u32) -> u32 {
        let Some(outer) = self.scene.clips.get(clip as usize).copied() else { return clip };
        let around = Clip {
            bounds: EVERYWHERE,
            inverse: [1.0, 0.0, 0.0, 1.0],
            offset: [0.0; 2],
            parent: if outer.is_tested() { clip } else { outer.parent },
            tested: 1 | outer.pose() << 2,
            rect: outer.bounds,
            radii: [0.0; 4],
        };
        self.scene.clips.push(around);
        let parent = self.scene.clips.len() as u32 - 1;
        self.scene.clips.push(Clip { parent, tested: 0, ..around });
        parent + 1
    }

    /// A clip along the page's axes only narrows its parent's bounds; any other is tested. `own`
    /// is the box of the layer the pose is of.
    #[allow(clippy::too_many_arguments)]
    fn clip(&mut self, world: Affine, rect: [f32; 4], radii: [f32; 4], parent: u32, pose: u32, own: bool) -> u32 {
        let outer = self.scene.clips.get(parent as usize).copied();
        let bounds = outer.map_or(EVERYWHERE, |outer| outer.bounds);
        let cover = rect4(world.transform_rect_bbox(Rect::new(rect[0].into(), rect[1].into(), rect[2].into(), rect[3].into())));
        let c = world.as_coeffs();
        let straight = c[1].abs() < 1e-6 && c[2].abs() < 1e-6;
        let inverse = world.inverse().as_coeffs().map(|value| value as f32);
        self.scene.clips.push(Clip {
            bounds: [bounds[0].max(cover[0]), bounds[1].max(cover[1]), bounds[2].min(cover[2]), bounds[3].min(cover[3])],
            inverse: [inverse[0], inverse[1], inverse[2], inverse[3]],
            offset: [inverse[4], inverse[5]],
            parent: outer.map_or(u32::MAX, |outer| if outer.is_tested() { parent } else { outer.parent }),
            // An act may round the box of its layer.
            tested: u32::from(!straight || radii.iter().any(|&radius| radius > 0.0) || own && pose != 0) | u32::from(own) << 1 | pose << 2,
            rect,
            radii,
        });
        self.scene.clips.len() as u32 - 1
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph(&mut self, spot: Spot, at: Point, size: f64, up: bool, outline: (u32, Rect), paints: &[Paint], node: Option<&Node>) {
        // From the letter's own units to the text's box.
        let own = Affine::translate(at.to_vec2()) * Affine::scale_non_uniform(size, if up { -size } else { size });
        let spot = Spot { world: spot.world * own, ..spot };
        for paint in paints {
            let made = match (paint.plain(), node) {
                // A gradient spans the text's box, so each letter's matrix goes through it.
                (Paint::Gradient { kind, stops, matrix, opacity }, Some(node)) => {
                    let to_box = Affine::scale_non_uniform(1.0 / f64::from(node.w.max(1e-3)), 1.0 / f64::from(node.h.max(1e-3)));
                    let whole = Affine::new(matrix.map(f64::from)) * to_box * own;
                    let matrix = whole.as_coeffs().map(|value| value as f32);
                    self.paint(&Paint::Gradient { kind: *kind, stops: stops.clone(), matrix, opacity: *opacity }, 1.0, 1.0)
                }
                (Paint::Shader(_), Some(node)) => self.laid(paint, spot, node, own),
                (solid @ Paint::Solid(_), _) => self.paint(solid, 1.0, 1.0),
                _ => None,
            };
            if let Some(made) = made {
                self.push(spot.with(paint), kind::SHAPE, rect4(outline.1), [0.0; 4], [1.0, 0.0], outline.0, made);
            }
        }
    }

    /// A glyph that is a picture, which goes among the images under a name of its own.
    fn emoji(&mut self, spot: Spot, at: Point, font: &Font, glyph: u16) {
        let place = font.bounds(glyph) + at.to_vec2();
        let (w, h) = (place.width() as f32, place.height() as f32);
        let key = (self.glyphs.face(font), glyph);
        let paint = self.glyphs.pictures.get(&key).copied().unwrap_or_else(|| {
            let picture = Paint::Image { hash: format!("{EMOJI}{glyph}"), fit: Fit::Stretch, matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], opacity: 1.0, size: [w, h], video: false };
            let made = self.paint(&picture, w, h);
            self.glyphs.pictures.insert(key, made);
            made
        });
        if let Some(paint) = paint {
            let world = spot.world * Affine::translate(place.origin().to_vec2());
            self.push(Spot { world, ..spot }, kind::BOX, [0.0, 0.0, w, h], [0.0; 4], [0.0; 2], 0, paint);
        }
    }

    fn text(&mut self, spot: Spot, node: &Node, text: &Text) {
        let fills_of = |run: usize| text.runs.get(run).and_then(|run| run.fills.as_ref()).unwrap_or(&node.fills);
        if !text.saved.is_empty() {
            for glyph in &text.saved {
                let outline = match self.glyphs.saved.get(&glyph.blob) {
                    Some(known) => *known,
                    None => {
                        let path = self.file.and_then(|file| file.blob(glyph.blob)).and_then(path::commands);
                        let made = path.and_then(|path| outline(&mut self.scene.words, &path, false, 2e-4));
                        self.glyphs.saved.insert(glyph.blob, made);
                        made
                    }
                };
                if let Some(outline) = outline {
                    let at = Point::new(glyph.x.into(), glyph.y.into());
                    self.glyph(spot, at, glyph.size.into(), true, outline, fills_of(glyph.run as usize), Some(node));
                }
            }
            return;
        }
        let laid = lay_out(text, node.w);
        let extra = f64::from(node.h) - laid.height;
        let top = match text.vertical {
            Place::Center => extra / 2.0,
            Place::End => extra,
            _ => 0.0,
        };
        for line in &laid.lines {
            for glyph in &line.glyphs {
                let face = self.glyphs.face(&glyph.font);
                let outline = match self.glyphs.shaped.get(&(face, glyph.glyph)) {
                    Some(known) => *known,
                    None => {
                        let made = outline(&mut self.scene.words, &glyph.font.outline(glyph.glyph), false, glyph.font.size() * 2e-4);
                        self.glyphs.shaped.insert((face, glyph.glyph), made);
                        made
                    }
                };
                let at = Point::new(line.x + glyph.x, top + line.baseline + glyph.y);
                if let Some(outline) = outline {
                    self.glyph(spot, at, 1.0, false, outline, fills_of(laid.runs[glyph.span]), Some(node));
                } else if glyph.font.is_emoji() {
                    self.emoji(spot, at, &glyph.font, glyph.glyph);
                }
            }
            for (on, y) in [(text.style.underline, 0.12), (text.style.strike, -0.28)] {
                if on {
                    let size = f64::from(text.style.size);
                    let y = top + line.baseline + y * size;
                    let rect = rect4(Rect::new(line.x, y, line.x + line.width, y + (size / 14.0).max(1.0)));
                    if let Some(paint) = node.fills.first().and_then(|paint| self.laid(paint, spot, node, Affine::IDENTITY)) {
                        self.push(spot, kind::BOX, rect, [0.0; 4], [0.0; 2], 0, paint);
                    }
                }
            }
        }
    }

    /// Gives a layer that does something a pose, `nth` of those next to it.
    fn joint(&mut self, page: &Page, at: u32, parent: Spot, blur: f32, nth: usize) -> Option<u32> {
        let node = &page.nodes[at as usize];
        let above = node.acts.iter().flat_map(|acts| &acts.0).filter(|act| act.stagger.is_none()).cloned();
        let mut acts: Vec<Act> = above.collect();
        let led = page.nodes.get(node.parent as usize).and_then(|parent| parent.acts.as_ref()?.on(On::Enter));
        if let Some((led, stagger)) = led.and_then(|led| Some((led, led.stagger?))).filter(|_| !acts.iter().any(|act| act.on == On::Enter)) {
            acts.insert(0, Act { delay: led.delay + stagger * nth as f32, stagger: None, ..led.clone() });
        }
        let points = |shader: &Arc<Shader>| shader.uses.pointer;
        let pointed = node.filter.as_ref().is_some_and(points) || node.fills.iter().any(|paint| matches!(paint.plain(), Paint::Shader(shader) if points(shader)));
        if acts.is_empty() && !pointed && !self.apart.contains(&at) {
            return None;
        }
        self.scene.joints.push(Joint { node: at, parent: parent.pose, acts, world: node.world, size: [node.w, node.h], opacity: node.opacity, blur });
        Some(self.scene.joints.len() as u32)
    }

    fn node(&mut self, page: &Page, at: u32, parent: Spot, nth: usize) {
        let node = &page.nodes[at as usize];
        let start = self.scene.prims.len() as u32;
        self.scene.spans[at as usize] = start..start;
        if !node.visible {
            return;
        }
        let blur = node.effects.iter().find_map(|effect| if let Effect::Blur { backdrop: false, radius } = effect { Some(radius / 2.0) } else { None }).unwrap_or(0.0);
        let pose = self.joint(page, at, parent, blur, nth);
        if pose.is_none() && node.opacity <= 0.0 {
            return;
        }
        let mut spot = Spot { world: node.world, blur: 0.0, blend: Blend::Normal, ..parent };
        match pose {
            // The pose has the opacity, which an act may change.
            Some(pose) => (spot.pose, spot.role, spot.clip) = (pose, role::FILL, self.cross(parent.clip)),
            None => (spot.role, spot.opacity) = (role::NONE, parent.opacity * node.opacity),
        }
        let bare = node.end == at + 1 && node.stroke.is_none() && node.text.is_none() && node.effects.iter().all(|effect| matches!(effect, Effect::Blur { backdrop: false, .. }));
        let acts = pose.map_or(&[][..], |pose| &self.scene.joints[pose as usize - 1].acts);
        let blurs = acts.iter().flat_map(|act| &act.steps).any(|(_, look)| look.numbers[number::BLUR].is_some());
        let formula = bare && !blurs && node.geometry.is_none() && !node.fills.iter().any(|paint| matches!(paint.plain(), Paint::Shader(_) | Paint::Image { .. }));
        let blends = node.blend != Blend::Normal && !(bare && node.fills.len() == 1 && blur == 0.0);
        let always = node.filter.is_some() || blends || blur > 0.0 && !formula;
        if !always && node.blend != Blend::Normal {
            spot.blend = node.blend;
        }
        if !always && !blurs {
            spot.blur = blur;
            self.whole(page, at, spot);
            self.scene.spans[at as usize] = start..self.scene.prims.len() as u32;
            return;
        }
        // What it looks like is drawn apart: over nothing, whole, and clipped only then.
        let program = node.filter.as_ref().map(|shader| self.program(shader));
        let paint = node.filter.as_ref().map_or((0, paint::LAYER, 1.0), |shader| {
            let size = Affine::scale_non_uniform(node.w.max(1e-3).into(), node.h.max(1e-3).into());
            let to_page = node.world * size;
            (self.told(shader, [node.w, node.h], node.radii, to_page.inverse(), to_page), paint::LAYER, 1.0)
        });
        let shown = Spot { world: Affine::IDENTITY, role: role::NONE, blend: node.blend, opacity: if always { spot.opacity } else { 1.0 }, ..spot };
        self.push(shown, kind::BOX, [0.0; 4], [0.0; 4], [0.0; 2], 0, paint);
        let cut = self.scene.cuts.len();
        self.scene.cuts.push(Cut { prims: start..start, what: What::Blend });
        let joints = self.scene.joints.len();
        let clip = if always { u32::MAX } else { spot.clip };
        self.whole(page, at, Spot { opacity: if always { 1.0 } else { spot.opacity }, clip, ..spot });
        let end = self.scene.prims.len() as u32;
        let Some(covers) = self.covers(start + 1..end) else {
            self.scene.prims.truncate(start as usize);
            self.scene.cuts.truncate(cut);
            self.scene.spans[at as usize] = start..start;
            return;
        };
        // What moves in it may go further than it lies.
        let room = if self.scene.joints.len() > joints { (covers.width().max(covers.height()) * 0.25).max(64.0) } else { 1.0 };
        let covers = if node.filter.is_some() { covers.union(node.world.transform_rect_bbox(Rect::new(0.0, 0.0, node.w.into(), node.h.into()))) } else { covers };
        // A filter draws no further than this, and its blur does.
        let room = room + if node.filter.is_some() { f64::from(blur) * 3.0 } else { 0.0 };
        let rect = rect4(covers.inflate(room, room));
        self.scene.prims[start as usize].rect = rect;
        self.scene.cuts[cut] = Cut { prims: start..end, what: What::Layer(Layer { pose: spot.pose, own: pose.is_some(), blur, program, blend: node.blend != Blend::Normal, only_blur: !always, rect }) };
        self.scene.spans[at as usize] = start..end;
    }

    /// All that some primitives cover, on the page as drawn.
    fn covers(&self, prims: std::ops::Range<u32>) -> Option<Rect> {
        let one = |prim: &Prim| {
            let more = match prim.kind & 0xff {
                kind::SHADOW => prim.params[0] * 3.0,
                kind::RING => prim.params[1].max(0.0),
                _ => 0.0,
            };
            let ([a, b, c, d], [x, y]) = (prim.matrix, prim.offset);
            let own = Rect::new(prim.rect[0].into(), prim.rect[1].into(), prim.rect[2].into(), prim.rect[3].into()).inflate(more.into(), more.into());
            let rect = Affine::new([a, b, c, d, x, y].map(f64::from)).transform_rect_bbox(own);
            let within = self.scene.clips.get(prim.clip as usize).map_or(EVERYWHERE, |clip| clip.bounds).map(f64::from);
            rect.intersect(Rect::new(within[0], within[1], within[2], within[3]))
        };
        self.scene.prims[prims.start as usize..prims.end as usize].iter().map(one).filter(|rect| rect.width() > 0.0 && rect.height() > 0.0).reduce(|a, b| a.union(b))
    }

    /// A layer and those inside it.
    fn whole(&mut self, page: &Page, at: u32, spot: Spot) {
        let node = &page.nodes[at as usize];
        let start = self.scene.prims.len() as u32;
        self.shadows(spot, node, false);
        self.behind(spot, node);
        if node.kind == crate::page::Kind::Text {
            if let Some(text) = &node.text {
                self.text(spot, node, text);
            }
        } else {
            self.fills(spot, node);
        }
        self.shadows(spot, node, true);
        let mut within = Spot { role: role::NONE, blur: 0.0, blend: Blend::Normal, ..spot };
        if node.clips && node.end > at + 1 {
            within.clip = self.clip(node.world, [0.0, 0.0, node.w, node.h], node.radii, spot.clip, spot.pose, spot.role != role::NONE);
        }
        let mut nth = 0;
        for child in page.children(at) {
            let layer = &page.nodes[child as usize];
            if layer.mask && layer.visible {
                // A mask shows its later siblings through its shape: here, its rounded box.
                self.scene.spans[child as usize] = start..start;
                within.clip = self.clip(layer.world, [0.0, 0.0, layer.w, layer.h], layer.radii, within.clip, spot.pose, false);
            } else {
                self.node(page, child, within, nth);
                nth += usize::from(layer.visible);
            }
        }
        let ghost = colored(spot, node, |look| look.stroke).filter(|_| node.stroke.is_none()).map(|color| Box::new(Stroke { paints: vec![color], align: Align::Inside, weights: [1.0; 4], dashes: Vec::new(), round_caps: false, round_joins: false }));
        if let Some(stroke) = node.stroke.as_ref().or(ghost.as_ref()) {
            self.stroke(Spot { role: if spot.role == role::NONE { role::NONE } else { role::STROKE }, ..spot }, node, stroke);
        }
    }
}

/// The color an act gives a layer that has none of its own, not to be seen until then. Below 0,
/// for it to be drawn all the same.
fn colored(spot: Spot, node: &Node, color: impl Fn(&crate::acts::Look) -> Option<Rgba>) -> Option<Paint> {
    let acts = node.acts.iter().filter(|_| spot.role != role::NONE).flat_map(|acts| &acts.0);
    let [r, g, b, _] = acts.flat_map(|act| &act.steps).find_map(|(_, look)| color(look))?;
    Some(Paint::Solid([r, g, b, -1.0]))
}

/// The looks that bring a shadow or a fill of their own, with the place of the act.
fn others(spot: Spot, node: &Node) -> impl Iterator<Item = (u32, &crate::acts::Look)> {
    let acts = node.acts.iter().filter(move |_| spot.role != role::NONE).flat_map(|acts| &acts.0);
    acts.filter_map(|act| {
        let at = On::ALL.iter().position(|on| *on == act.on)? as u32;
        let look = act.steps.iter().map(|(_, look)| look).find(|look| look.shadow.is_some() || look.fill.is_some() && look.color().is_none())?;
        Some((at, look))
    })
}

/// Builds the primitives of a page.
pub fn build(file: &FigFile, page: &Page, glyphs: &mut Glyphs) -> Scene {
    build_apart(file, page, glyphs, &[])
}

/// The same, with a pose for each layer of `apart`, to move it without building the page again.
pub fn build_apart(file: &FigFile, page: &Page, glyphs: &mut Glyphs, apart: &[u32]) -> Scene {
    *glyphs = Glyphs { faces: std::mem::take(&mut glyphs.faces), ..Glyphs::default() };
    let scene = Scene { spans: vec![0..0; page.nodes.len()], ..Scene::default() };
    let mut build = Build { file: Some(file), apart, scene, glyphs };
    for root in page.children(NONE) {
        build.node(page, root, Spot::new(Affine::IDENTITY, u32::MAX), 0);
    }
    build.scene
}

/// What the primitives of a cut cover, on the page as drawn.
pub fn placed(scene: &Scene, cut: &Cut) -> [f32; 4] {
    if let What::Layer(layer) = &cut.what {
        return layer.rect;
    }
    let boxes = scene.prims[cut.prims.start as usize..cut.prims.end as usize].iter().map(|prim| {
        let ([a, b, c, d], [x, y]) = (prim.matrix, prim.offset);
        let rect = Rect::new(prim.rect[0].into(), prim.rect[1].into(), prim.rect[2].into(), prim.rect[3].into());
        Affine::new([a, b, c, d, x, y].map(f64::from)).transform_rect_bbox(rect)
    });
    let whole = boxes.reduce(|a, b| a.union(b)).unwrap_or_default();
    [whole.x0 as f32, whole.y0 as f32, whole.x1 as f32, whole.y1 as f32]
}

pub struct Laid {
    pub lines: Vec<LaidLine>,
    pub width: f64,
    pub height: f64,
    /// The style run each shaped span belongs to, or `usize::MAX`.
    pub runs: Vec<usize>,
}

pub struct LaidLine {
    pub glyphs: Vec<coretext::Shaped>,
    pub x: f64,
    pub baseline: f64,
    pub width: f64,
}

fn font(style: &TextStyle) -> Font {
    Font::new(&style.family, style.weight, style.italic, style.size.into())
}

/// Everything a text's layout follows from, as one number.
fn layout_key(text: &Text, width: f32) -> u64 {
    let mut hasher = rustc_hash::FxHasher::default();
    let mut style = |style: &TextStyle| {
        (&style.family, style.weight, style.italic, style.size.to_bits(), style.tracking.to_bits(), style.line_height.map(f32::to_bits)).hash(&mut hasher);
    };
    style(&text.style);
    text.runs.iter().for_each(|run| style(&run.style));
    text.runs.iter().for_each(|run| run.bytes.hash(&mut hasher));
    (&text.chars, text.align as u8, text.hug_width, width.to_bits()).hash(&mut hasher);
    hasher.finish()
}

/// Lays text out as Figma does: each line's box is the line height, its letters centered in it.
/// Layouts are kept, so an edit shapes again only the text it changed.
pub fn lay_out(text: &Text, width: f32) -> Rc<Laid> {
    thread_local!(static KNOWN: RefCell<HashMap<u64, Rc<Laid>>> = RefCell::default());
    let key = layout_key(text, width);
    if let Some(laid) = KNOWN.with_borrow(|known| known.get(&key).cloned()) {
        return laid;
    }
    let laid = Rc::new(shape(text, width));
    KNOWN.with_borrow_mut(|known| {
        if known.len() >= 4096 {
            known.clear();
        }
        known.insert(key, Rc::clone(&laid));
    });
    laid
}

fn shape(text: &Text, width: f32) -> Laid {
    let base = font(&text.style);
    let fonts: Vec<Font> = text.runs.iter().map(|run| font(&run.style)).collect();
    let limit = if text.hug_width { f64::from(f32::MAX) } else { f64::from(width) + 0.01 };
    let mut laid = Laid { lines: Vec::new(), width: 0.0, height: 0.0, runs: Vec::new() };
    let mut start = 0;
    for paragraph in text.chars.split('\n') {
        let end = start + paragraph.len();
        let first_span = laid.runs.len();
        let mut spans = Vec::new();
        let mut add = |from: usize, to: usize, run: usize| {
            if to > from {
                let (font, style) = text.runs.get(run).map_or((&base, &text.style), |found| (&fonts[run], &found.style));
                spans.push(coretext::Span { text: &text.chars[from..to], font, tracking: style.tracking.into() });
                laid.runs.push(run);
            }
        };
        let mut at = start;
        for (index, run) in text.runs.iter().enumerate() {
            let (from, to) = (run.bytes.start.clamp(at, end), run.bytes.end.clamp(at, end));
            add(at, from, usize::MAX);
            add(from, to, index);
            at = to;
        }
        add(at, end, usize::MAX);
        let lines = coretext::paragraph(&spans, limit);
        let empty = lines.is_empty().then(|| coretext::Line { glyphs: Vec::new(), width: 0.0, ascent: base.ascent(), descent: base.descent() });
        for mut line in lines.into_iter().chain(empty) {
            let tallest = line.glyphs.iter().filter_map(|glyph| laid.runs.get(first_span + glyph.span)).filter_map(|&run| text.runs.get(run)).map(|run| &run.style);
            let height = tallest.chain([&text.style]).filter_map(|style| style.line_height).fold(0.0f32, f32::max);
            let natural = line.ascent + line.descent;
            let height = if height > 0.0 { f64::from(height) } else { natural.max(base.line_height().min(natural * 1.001)) };
            for glyph in &mut line.glyphs {
                glyph.span += first_span;
            }
            laid.width = laid.width.max(line.width);
            laid.lines.push(LaidLine {
                baseline: laid.height + (height - natural) / 2.0 + line.ascent,
                glyphs: line.glyphs,
                x: 0.0,
                width: line.width,
            });
            laid.height += height;
        }
        start = end + 1;
    }
    let within = if text.hug_width { laid.width.max(f64::from(width)) } else { f64::from(width) };
    for line in &mut laid.lines {
        line.x = match text.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => (within - line.width) / 2.0,
            TextAlign::Right => within - line.width,
        };
    }
    laid
}

/// Draws interface text with the same outlines as the canvas.
pub struct Canvas<'a> {
    build: Build<'a>,
}

impl<'a> Canvas<'a> {
    /// Continues a scene the interface rebuilds each frame, keeping its outlines.
    pub fn new(scene: Scene, glyphs: &'a mut Glyphs) -> Self {
        Self { build: Build { file: None, apart: &[], scene, glyphs } }
    }

    pub fn finish(self) -> Scene {
        self.build.scene
    }

    fn spot(at: Affine, clip: u32) -> Spot {
        Spot::new(at, clip)
    }

    pub fn clip(&mut self, rect: [f32; 4], radius: f32, parent: u32) -> u32 {
        self.build.clip(Affine::IDENTITY, rect, [radius; 4], parent, 0, false)
    }

    pub fn fill(&mut self, rect: [f32; 4], radius: f32, color: Rgba, clip: u32) {
        self.build.push(Self::spot(Affine::IDENTITY, clip), kind::BOX, rect, [radius; 4], [0.0; 2], 0, (pack(color), 0, 1.0));
    }

    /// A line around a box, `inside` and `outside` its edge.
    pub fn ring(&mut self, rect: [f32; 4], radius: f32, inside: f32, outside: f32, color: Rgba, clip: u32) {
        let paint = (pack(color), 0, 1.0);
        self.build.push(Self::spot(Affine::IDENTITY, clip), kind::RING, rect, [radius; 4], [-inside, outside], 0, paint);
    }

    /// A line just inside a box that has its own place and turn, as a selected layer does.
    pub fn ring_at(&mut self, at: Affine, size: [f32; 2], radius: f32, width: f32, color: Rgba) {
        let paint = (pack(color), 0, 1.0);
        self.build.push(Self::spot(at, u32::MAX), kind::RING, [0.0, 0.0, size[0], size[1]], [radius; 4], [-width / 2.0, width / 2.0], 0, paint);
    }

    /// Two lights that run along a box's edge, `turn` of the way around.
    pub fn light(&mut self, rect: [f32; 4], radius: f32, turn: f32, shine: f32, color: Rgba, within: u32) {
        let [x0, y0, x1, y1] = rect;
        let paint = (pack(color), 0, 1.0);
        // Only the four edges are drawn: what is between them costs nothing.
        for strip in [[x0 - shine, y0 - shine, x1 + shine, y0 + shine], [x0 - shine, y1 - shine, x1 + shine, y1 + shine], [x0 - shine, y0 + shine, x0 + shine, y1 - shine], [x1 - shine, y0 + shine, x1 + shine, y1 - shine]] {
            let clip = self.clip(strip, 0.0, within);
            self.build.push(Self::spot(Affine::IDENTITY, clip), kind::LIGHT, rect, [radius; 4], [turn, shine], 0, paint);
        }
    }

    pub fn shadow(&mut self, rect: [f32; 4], radius: f32, blur: f32, color: Rgba) {
        let paint = (pack(color), 0, 1.0);
        self.build.push(Self::spot(Affine::IDENTITY, u32::MAX), kind::SHADOW, rect, [radius; 4], [blur / 2.0, 0.0], 0, paint);
    }

    /// Stores an outline to draw with [`Self::icon`], in any frame that continues this scene.
    pub fn outline(&mut self, path: &BezPath) -> Option<(u32, Rect)> {
        outline(&mut self.build.scene.words, path, false, 0.005)
    }

    /// A stored outline, scaled from its own units and moved into place.
    pub fn icon(&mut self, outline: (u32, Rect), at: Vec2, scale: f64, color: Rgba, clip: u32) {
        let spot = Self::spot(Affine::translate(at) * Affine::scale(scale), clip);
        self.build.push(spot, kind::SHAPE, rect4(outline.1), [0.0; 4], [0.0; 2], outline.0, (pack(color), 0, 1.0));
    }

    /// Stores how the image of that name fills a box of a size, to draw with [`Self::image`] in
    /// any frame that continues this scene.
    pub fn picture(&mut self, name: &str, [w, h]: [f32; 2]) -> u32 {
        let scene = &mut self.build.scene;
        let image = scene.images.iter().position(|known| known == name).unwrap_or_else(|| {
            scene.images.push(name.to_owned());
            scene.images.len() - 1
        });
        let at = scene.words.len() as u32;
        scene.words.extend([image as u32, 0]);
        scene.words.extend([w, h, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0].map(f32::to_bits));
        at
    }

    /// A stored image, with its corner at a point.
    pub fn image(&mut self, picture: u32, (x, y): (f32, f32), [w, h]: [f32; 2], radius: f32, opacity: f32, clip: u32) {
        let spot = Self::spot(Affine::translate((f64::from(x), f64::from(y))), clip);
        self.build.push(spot, kind::BOX, [0.0, 0.0, w, h], [radius; 4], [0.0; 2], 0, (picture, 2, opacity));
    }

    /// One line of shaped glyphs from its baseline.
    pub fn line(&mut self, line: &coretext::Line, x: f64, baseline: f64, color: Rgba, clip: u32) {
        for glyph in &line.glyphs {
            let face = self.build.glyphs.face(&glyph.font);
            let known = self.build.glyphs.shaped.get(&(face, glyph.glyph)).copied();
            let shape = known.unwrap_or_else(|| {
                let made = outline(&mut self.build.scene.words, &glyph.font.outline(glyph.glyph), false, glyph.font.size() * 2e-4);
                self.build.glyphs.shaped.insert((face, glyph.glyph), made);
                made
            });
            if let Some(shape) = shape {
                let spot = Self::spot(Affine::IDENTITY, clip);
                self.build.glyph(spot, Point::new(x + glyph.x, baseline + glyph.y), 1.0, false, shape, &[Paint::Solid(color)], None);
            } else if glyph.font.is_emoji() {
                let spot = Spot { opacity: color[3], ..Self::spot(Affine::IDENTITY, clip) };
                self.build.emoji(spot, Point::new(x + glyph.x, baseline + glyph.y), &glyph.font, glyph.glyph);
            }
        }
    }
}
