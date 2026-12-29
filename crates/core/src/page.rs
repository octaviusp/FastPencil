//! A page as one flat tree in paint order. The renderer, the ASCII view, the inspector, and the
//! code generator all read this and nothing else.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Vec2};
use open_pencil_fig::expand::OccurrenceId;
use open_pencil_fig::index::{NO_GUID, guid_string};
use open_pencil_fig::model::{self, NodeChange, NodeType, NumberUnits, StackAlign, StackCounterAlign, StackJustify, StackSize};
use open_pencil_scene_graph::Variables;
use open_pencil_scene_graph::bindings::{self, Target};

use crate::acts::{self, Acts, KEPT};
use crate::variants::{self, Mark};
use crate::file::FigFile;
use crate::shader::Shader;
use crate::{Result, path};

pub const NONE: u32 = u32::MAX;

/// What a layer keeps its distance to when its parent is resized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pin {
    Start,
    End,
    Center,
    Both,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Frame,
    Group,
    Section,
    Component,
    /// A set of variants.
    ComponentSet,
    Instance,
    Rect,
    Ellipse,
    Vector,
    Text,
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::Group => "group",
            Self::Section => "section",
            Self::Component => "component",
            Self::ComponentSet => "variants",
            Self::Instance => "instance",
            Self::Rect => "rect",
            Self::Ellipse => "ellipse",
            Self::Vector => "vector",
            Self::Text => "text",
            Self::Other => "layer",
        }
    }

    /// `a frame`, `an instance`.
    pub fn one(self) -> String {
        let label = self.label();
        format!("{} {label}", if label.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" })
    }

    pub fn holds_children(self) -> bool {
        matches!(self, Self::Frame | Self::Group | Self::Section | Self::Component | Self::ComponentSet)
    }
}

/// Red, green, blue, and alpha, between 0 and 1.
pub type Rgba = [f32; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GradientKind {
    Linear,
    Radial,
    Angular,
    Diamond,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Fill,
    Fit,
    Stretch,
    Tile,
}

/// How a color goes over what is under it, by its names in CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    PlusLighter,
}

/// Each way to blend: its name in CSS, and in the format.
const BLENDS: [(Blend, &str, &str); 17] = [
    (Blend::Normal, "normal", "NORMAL"),
    (Blend::Multiply, "multiply", "MULTIPLY"),
    (Blend::Screen, "screen", "SCREEN"),
    (Blend::Overlay, "overlay", "OVERLAY"),
    (Blend::Darken, "darken", "DARKEN"),
    (Blend::Lighten, "lighten", "LIGHTEN"),
    (Blend::ColorDodge, "color-dodge", "COLOR_DODGE"),
    (Blend::ColorBurn, "color-burn", "COLOR_BURN"),
    (Blend::HardLight, "hard-light", "HARD_LIGHT"),
    (Blend::SoftLight, "soft-light", "SOFT_LIGHT"),
    (Blend::Difference, "difference", "DIFFERENCE"),
    (Blend::Exclusion, "exclusion", "EXCLUSION"),
    (Blend::Hue, "hue", "HUE"),
    (Blend::Saturation, "saturation", "SATURATION"),
    (Blend::Color, "color", "COLOR"),
    (Blend::Luminosity, "luminosity", "LUMINOSITY"),
    (Blend::PlusLighter, "plus-lighter", "LINEAR_DODGE"),
];

impl Blend {
    pub fn named(word: &str) -> Option<Self> {
        BLENDS.iter().find(|(_, css, _)| *css == word).map(|(blend, ..)| *blend)
    }

    pub fn names() -> impl Iterator<Item = &'static str> {
        BLENDS.iter().map(|(_, css, _)| *css)
    }

    pub fn css(self) -> &'static str {
        BLENDS[self as usize].1
    }

    pub fn saved(self) -> &'static str {
        BLENDS[self as usize].2
    }

    fn read(mode: Option<&model::BlendMode>) -> Self {
        use model::BlendMode as M;
        match mode {
            Some(M::Multiply) => Self::Multiply,
            Some(M::Screen) => Self::Screen,
            Some(M::Overlay) => Self::Overlay,
            Some(M::Darken) => Self::Darken,
            Some(M::Lighten) => Self::Lighten,
            Some(M::ColorDodge) => Self::ColorDodge,
            Some(M::ColorBurn | M::LinearBurn) => Self::ColorBurn,
            Some(M::HardLight) => Self::HardLight,
            Some(M::SoftLight) => Self::SoftLight,
            Some(M::Difference) => Self::Difference,
            Some(M::Exclusion) => Self::Exclusion,
            Some(M::Hue) => Self::Hue,
            Some(M::Saturation) => Self::Saturation,
            Some(M::Color) => Self::Color,
            Some(M::Luminosity) => Self::Luminosity,
            Some(M::LinearDodge) => Self::PlusLighter,
            _ => Self::Normal,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Rgba),
    /// One that does not just cover what is under it.
    Blend(Blend, Box<Paint>),
    /// Worked out for each pixel by a program.
    Shader(Arc<Shader>),
    /// Stops along a gradient whose matrix takes the layer's unit square to the gradient's.
    Gradient { kind: GradientKind, stops: Vec<(f32, Rgba)>, matrix: [f32; 6], opacity: f32 },
    Image { hash: String, fit: Fit, matrix: [f32; 6], opacity: f32, size: [f32; 2], video: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Inside,
    Center,
    Outside,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub paints: Vec<Paint>,
    pub align: Align,
    /// Top, right, bottom, left.
    pub weights: [f32; 4],
    pub dashes: Vec<f32>,
    pub round_caps: bool,
    pub round_joins: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    Shadow { inner: bool, color: Rgba, x: f32, y: f32, blur: f32, spread: f32 },
    Blur { backdrop: bool, radius: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    #[default]
    Start,
    Center,
    End,
    Between,
    Stretch,
    Baseline,
}

/// How a layer is sized on one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sizing {
    #[default]
    Fixed,
    Hug,
    Fill,
}

/// Auto layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub column: bool,
    pub wrap: bool,
    pub gap: f32,
    pub cross_gap: f32,
    /// Top, right, bottom, left.
    pub padding: [f32; 4],
    pub justify: Place,
    pub align: Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub family: String,
    pub style: String,
    pub weight: u16,
    pub italic: bool,
    pub size: f32,
    pub tracking: f32,
    /// In pixels; none follows the font.
    pub line_height: Option<f32>,
    pub underline: bool,
    pub strike: bool,
}

/// A stretch of a text that differs from its layer's own style.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub bytes: std::ops::Range<usize>,
    pub style: TextStyle,
    pub fills: Option<Vec<Paint>>,
}

/// A glyph Figma laid out and saved, its outline a blob in em units, y up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SavedGlyph {
    pub blob: u32,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub run: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub chars: String,
    pub style: TextStyle,
    pub runs: Vec<Run>,
    pub align: TextAlign,
    pub vertical: Place,
    pub hug_width: bool,
    pub hug_height: bool,
    pub saved: Vec<SavedGlyph>,
}

#[derive(Debug, Clone)]
pub struct Shape {
    pub path: BezPath,
    pub even_odd: bool,
}

/// What a layer's fills and strokes cover, where that is not its box.
#[derive(Debug, Clone, Default)]
pub struct Geometry {
    pub fills: Vec<Shape>,
    /// The line a stroke follows.
    pub line: Option<BezPath>,
    /// A stroke already outlined, as Figma saves it.
    pub stroked: Vec<Shape>,
}

#[derive(Debug, Clone)]
pub struct Node {
    /// The record it shows; layers inside instances share theirs with the component.
    pub guid: u64,
    pub parent: u32,
    /// One past the last node below it.
    pub end: u32,
    pub depth: u16,
    pub kind: Kind,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// Below an instance, so its record belongs to a component.
    pub inside: bool,
    pub opacity: f32,
    /// From its own space to its parent's.
    pub local: Affine,
    /// From its own space to the page's.
    pub world: Affine,
    pub w: f32,
    pub h: f32,
    pub clips: bool,
    pub mask: bool,
    /// Top left, top right, bottom right, bottom left.
    pub radii: [f32; 4],
    pub fills: Vec<Paint>,
    pub stroke: Option<Box<Stroke>>,
    pub effects: Vec<Effect>,
    pub layout: Option<Box<Layout>>,
    pub sizing: [Sizing; 2],
    pub pins: [Pin; 2],
    /// Out of its parent's auto layout.
    pub absolute: bool,
    pub blend: Blend,
    /// What it does over time and under the pointer.
    pub acts: Option<Arc<Acts>>,
    /// Its hover, press, enter, loop and shader as they were written, for those that read them.
    pub said: Vec<(&'static str, String)>,
    /// A program that draws the layer again from what the layer looks like.
    pub filter: Option<Arc<Shader>>,
    pub text: Option<Box<Text>>,
    pub geometry: Option<Box<Geometry>>,
    /// The component an instance shows, or `NO_GUID`.
    pub component: u64,
    /// The names of the variables it binds, by the property each sets.
    pub vars: Vec<(&'static str, Arc<str>)>,
    /// The mode of the variables it sets for itself and what is in it.
    pub mode: Option<String>,
    /// Which version of something it is, where there are several.
    pub variant: Option<Box<Mark>>,
}

impl Node {
    /// The box a layer takes in its parent, turned or not.
    pub fn bounds(&self) -> kurbo::Rect {
        self.local.transform_rect_bbox(kurbo::Rect::new(0.0, 0.0, self.w.into(), self.h.into()))
    }

    pub fn id(&self) -> String {
        guid_string(self.guid)
    }

    pub fn x(&self) -> f32 {
        self.local.translation().x as f32
    }

    pub fn y(&self) -> f32 {
        self.local.translation().y as f32
    }

    pub fn var(&self, property: &str) -> Option<&str> {
        self.vars.iter().find(|(name, _)| *name == property).map(|(_, var)| &**var)
    }

    /// The first solid fill, the color a layer mostly shows.
    pub fn color(&self) -> Option<Rgba> {
        solid(&self.fills)
    }
}

pub fn solid(paints: &[Paint]) -> Option<Rgba> {
    paints.iter().rev().find_map(|paint| if let Paint::Solid(color) = paint.plain() { Some(*color) } else { None })
}

impl Paint {
    /// The paint itself, however it blends.
    pub fn plain(&self) -> &Self {
        if let Self::Blend(_, paint) = self { paint } else { self }
    }

    pub fn blend(&self) -> Blend {
        if let Self::Blend(blend, _) = self { *blend } else { Blend::Normal }
    }
}

#[derive(Clone)]
pub struct Page {
    pub guid: u64,
    pub name: String,
    pub background: Rgba,
    pub nodes: Vec<Node>,
}

impl Page {
    pub fn children(&self, of: u32) -> impl Iterator<Item = u32> + '_ {
        let (mut at, end) = if of == NONE { (0, self.nodes.len() as u32) } else { (of + 1, self.nodes[of as usize].end) };
        std::iter::from_fn(move || {
            let found = (at < end).then_some(at)?;
            at = self.nodes[found as usize].end;
            Some(found)
        })
    }

    /// Works out where every layer is on the page again, after layers moved within their parents.
    pub fn place(&mut self) {
        for at in 0..self.nodes.len() {
            let node = &self.nodes[at];
            let above = self.nodes.get(node.parent as usize).map_or(Affine::IDENTITY, |above| above.world);
            self.nodes[at].world = above * node.local;
        }
    }

    /// What names this layer and no other: its id or, inside a copy, the ids of the copies
    /// around it and then its own, as `1:32/1:22`.
    pub fn address(&self, node: u32) -> String {
        let above = self.ancestry(node);
        let named = above.iter().filter(|&&at| {
            let layer = &self.nodes[at as usize];
            at == node || layer.kind == Kind::Instance && self.nodes[node as usize].inside
        });
        named.map(|&at| self.nodes[at as usize].id()).collect::<Vec<_>>().join("/")
    }

    /// The nodes from the page down to this one, itself included.
    pub fn ancestry(&self, node: u32) -> Vec<u32> {
        let mut path = vec![node];
        let mut parent = self.nodes[node as usize].parent;
        while parent != NONE {
            path.push(parent);
            parent = self.nodes[parent as usize].parent;
        }
        path.reverse();
        path
    }

    pub fn path(&self, node: u32) -> String {
        self.ancestry(node).iter().map(|&at| self.nodes[at as usize].name.as_str()).collect::<Vec<_>>().join("/")
    }
}

fn number(value: Option<f64>) -> f32 {
    value.unwrap_or_default() as f32
}

fn rgba(color: &model::Color, opacity: f64) -> Rgba {
    [color.r as f32, color.g as f32, color.b as f32, (color.a * opacity) as f32]
}

fn matrix(m: Option<&model::Matrix>) -> [f32; 6] {
    m.map_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], |m| [m.m00, m.m10, m.m01, m.m11, m.m02, m.m12].map(|v| v as f32))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn paint(paint: &model::Paint) -> Option<Paint> {
    use model::PaintType as T;
    if paint.visible == Some(false) {
        return None;
    }
    let opacity = paint.opacity.unwrap_or(1.0);
    let gradient = |kind| {
        let stops = paint.stops.iter().flatten().map(|stop| (stop.position as f32, rgba(&stop.color, 1.0))).collect::<Vec<_>>();
        (!stops.is_empty()).then_some(Paint::Gradient { kind, stops, matrix: matrix(paint.transform.as_ref()), opacity: opacity as f32 })
    };
    let made = match paint.r#type.as_ref()? {
        T::Solid => Some(Paint::Solid(rgba(paint.color.as_ref()?, opacity))),
        T::GradientLinear => gradient(GradientKind::Linear),
        T::GradientRadial => gradient(GradientKind::Radial),
        T::GradientAngular => gradient(GradientKind::Angular),
        T::GradientDiamond => gradient(GradientKind::Diamond),
        kind @ (T::Image | T::Video) => {
            use model::ImageScaleMode as M;
            let video = *kind == T::Video;
            let hash = hex(if video { paint.video.as_ref()?.hash.as_ref()? } else { paint.image.as_ref()?.hash.as_ref()? });
            let fit = match paint.image_scale_mode {
                Some(M::Fit) => Fit::Fit,
                Some(M::Stretch) => Fit::Stretch,
                Some(M::Tile) => Fit::Tile,
                _ => Fit::Fill,
            };
            let size = [paint.original_image_width, paint.original_image_height].map(|side| side.unwrap_or(0) as f32);
            Some(Paint::Image { hash, fit, matrix: matrix(paint.transform.as_ref()), opacity: opacity as f32, size, video })
        }
        _ => None,
    }?;
    Some(match Blend::read(paint.blend_mode.as_ref()) {
        Blend::Normal => made,
        blend => Paint::Blend(blend, Box::new(made)),
    })
}

/// What FastPencil keeps in a layer that the format has no place for: its shader, and what it does.
pub fn kept<'a>(record: &'a NodeChange, key: &str) -> Option<&'a str> {
    let ours = |data: &&model::PluginData| data.plugin_id.as_deref() == Some(PLUGIN) && data.key.as_deref() == Some(key);
    record.plugin_data()?.iter().find(ours)?.value.as_deref()
}

/// Whose data [`kept`] reads.
pub const PLUGIN: &str = "fastpencil";

fn paints(list: Option<&Vec<model::Paint>>) -> Vec<Paint> {
    list.into_iter().flatten().filter_map(paint).collect()
}

fn effects(record: &NodeChange) -> Vec<Effect> {
    use model::EffectType as T;
    let read = |effect: &model::Effect| {
        if effect.visible == Some(false) {
            return None;
        }
        let blur = number(effect.radius);
        match effect.r#type.as_ref()? {
            kind @ (T::DropShadow | T::InnerShadow) => {
                let offset = effect.offset.as_ref();
                Some(Effect::Shadow {
                    inner: *kind == T::InnerShadow,
                    color: effect.color.as_ref().map_or([0.0, 0.0, 0.0, 0.25], |color| rgba(color, 1.0)),
                    x: offset.map_or(0.0, |offset| offset.x as f32),
                    y: offset.map_or(0.0, |offset| offset.y as f32),
                    blur,
                    spread: number(effect.spread),
                })
            }
            T::ForegroundBlur => Some(Effect::Blur { backdrop: false, radius: blur }),
            T::BackgroundBlur => Some(Effect::Blur { backdrop: true, radius: blur }),
            _ => None,
        }
    };
    record.effects().into_iter().flatten().filter_map(read).collect()
}

/// A CSS weight from a font style's name, as families spell them.
pub fn weight_of(style: &str) -> u16 {
    let name: String = style.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    if let Some(weight) = name.get(..3).and_then(|digits| digits.parse().ok()) {
        return weight;
    }
    [
        ("extralight", 200),
        ("ultralight", 200),
        ("semibold", 600),
        ("demibold", 600),
        ("extrabold", 800),
        ("ultrabold", 800),
        ("thin", 100),
        ("light", 300),
        ("medium", 500),
        ("bold", 700),
        ("black", 900),
        ("heavy", 900),
    ]
    .iter()
    .find(|(word, _)| name.contains(word))
    .map_or(400, |&(_, weight)| weight)
}

fn text_style(record: &NodeChange, base: Option<&TextStyle>) -> TextStyle {
    let size = record.font_size().map_or_else(|| base.map_or(12.0, |base| base.size), |size| size as f32);
    let (family, style) = match (record.font_name(), base) {
        (Some(font), _) => (font.family.clone(), font.style.clone()),
        (None, Some(base)) => (base.family.clone(), base.style.clone()),
        (None, None) => ("Inter".into(), "Regular".into()),
    };
    let tracking = record.letter_spacing().map(|spacing| match spacing.units {
        NumberUnits::Percent => spacing.value as f32 * size / 100.0,
        _ => spacing.value as f32,
    });
    let line_height = record.line_height().map(|height| match height.units {
        NumberUnits::Raw => Some(height.value as f32 * size),
        NumberUnits::Pixels => Some(height.value as f32),
        // 100% is what Figma writes for a line height that follows the font.
        _ if (height.value - 100.0).abs() < 0.01 || height.value == 0.0 => None,
        _ => Some(height.value as f32 * size / 100.0 * 1.21),
    });
    TextStyle {
        weight: weight_of(&style),
        italic: style.to_lowercase().contains("italic"),
        size,
        tracking: tracking.unwrap_or_else(|| base.map_or(0.0, |base| base.tracking)),
        line_height: line_height.unwrap_or_else(|| base.and_then(|base| base.line_height)),
        underline: record.text_decoration() == Some(&model::TextDecoration::Underline),
        strike: record.text_decoration() == Some(&model::TextDecoration::Strikethrough),
        family,
        style,
    }
}

fn cased(text: &str, case: Option<&model::TextCase>) -> Option<String> {
    use model::TextCase as C;
    let changed = match case? {
        C::Upper => text.to_uppercase(),
        C::Lower => text.to_lowercase(),
        C::Title => {
            let mut start = true;
            text.chars()
                .flat_map(|c| {
                    let first = std::mem::replace(&mut start, c.is_whitespace());
                    if first { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] }
                })
                .collect()
        }
        _ => return None,
    };
    Some(changed)
}

fn text(record: &NodeChange) -> Text {
    let data = record.text_data();
    let chars = data.and_then(|data| data.characters.clone()).unwrap_or_default();
    let style = text_style(record, None);
    let mut runs: Vec<Run> = Vec::new();
    // Styles are numbered per UTF-16 unit; zero, or past the list's end, is the layer's own.
    let ids = data.and_then(|data| data.character_style_ids.as_deref()).unwrap_or_default();
    let table = data.and_then(|data| data.style_override_table.as_deref()).unwrap_or_default();
    if ids.iter().any(|&id| id != 0) {
        let (mut unit, mut current) = (0, 0);
        for (at, c) in chars.char_indices() {
            let id = ids.get(unit).copied().unwrap_or(0);
            unit += c.len_utf16();
            let end = at + c.len_utf8();
            if id != 0 && id == current {
                if let Some(run) = runs.last_mut() {
                    run.bytes.end = end;
                }
            } else if let Some(entry) = table.iter().find(|entry| id != 0 && entry.style_id() == Some(id)) {
                let fills = entry.fill_paints().map(|list| paints(Some(list)));
                runs.push(Run { bytes: at..end, style: text_style(entry, Some(&style)), fills });
            }
            current = id;
        }
    }
    let run_of = |unit: u32| {
        let id = ids.get(unit as usize).copied().unwrap_or(0);
        if id == 0 {
            return u16::MAX;
        }
        let mut units = 0;
        let byte = chars.char_indices().find(|(_, c)| {
            units += c.len_utf16() as u32;
            units > unit
        });
        let run = byte.and_then(|(byte, _)| runs.iter().position(|run| run.bytes.contains(&byte)));
        run.map_or(u16::MAX, |run| run as u16)
    };
    let glyphs = record.derived_text_data().and_then(|derived| derived.glyphs.as_deref()).unwrap_or_default();
    let saved = glyphs
        .iter()
        .filter_map(|glyph| {
            let position = glyph.position.as_ref()?;
            Some(SavedGlyph {
                blob: glyph.commands_blob?,
                x: position.x as f32,
                y: position.y as f32,
                size: number(glyph.font_size),
                run: if runs.is_empty() { u16::MAX } else { run_of(glyph.first_character.unwrap_or(0)) },
            })
        })
        .collect();
    let resize = record.text_auto_resize();
    Text {
        // Case changes keep byte lengths for nearly all text; where they do not, runs are dropped.
        chars: match cased(&chars, record.text_case()) {
            Some(changed) if changed.len() == chars.len() || runs.is_empty() => changed,
            _ => chars,
        },
        style,
        runs,
        align: match record.text_align_horizontal() {
            Some(model::TextAlignHorizontal::Center) => TextAlign::Center,
            Some(model::TextAlignHorizontal::Right) => TextAlign::Right,
            _ => TextAlign::Left,
        },
        vertical: match record.text_align_vertical() {
            Some(model::TextAlignVertical::Center) => Place::Center,
            Some(model::TextAlignVertical::Bottom) => Place::End,
            _ => Place::Start,
        },
        hug_width: resize == Some(&model::TextAutoResize::WidthAndHeight),
        hug_height: matches!(resize, Some(model::TextAutoResize::WidthAndHeight | model::TextAutoResize::Height)),
        saved,
    }
}

fn layout(record: &NodeChange) -> Option<Layout> {
    let column = match record.stack_mode()? {
        model::StackMode::Horizontal => false,
        model::StackMode::Vertical => true,
        _ => return None,
    };
    // A side left out has the padding of all sides, or none: never that of the side across.
    let side = |own: Option<_>| number(own.or(record.stack_padding()));
    Some(Layout {
        column,
        wrap: record.stack_wrap() == Some(&model::StackWrap::Wrap),
        gap: number(record.stack_spacing()),
        cross_gap: number(record.stack_counter_spacing()),
        padding: [
            side(record.stack_vertical_padding()),
            side(record.stack_padding_right()),
            side(record.stack_padding_bottom()),
            side(record.stack_horizontal_padding()),
        ],
        justify: match record.stack_primary_align_items() {
            Some(StackJustify::Center) => Place::Center,
            Some(StackJustify::Max) => Place::End,
            Some(StackJustify::SpaceBetween | StackJustify::SpaceEvenly) => Place::Between,
            _ => Place::Start,
        },
        align: match record.stack_counter_align_items() {
            Some(StackAlign::Center) => Place::Center,
            Some(StackAlign::Max) => Place::End,
            Some(StackAlign::Baseline) => Place::Baseline,
            _ => Place::Start,
        },
    })
}

/// How a layer is sized along x and y: hugging by its own auto layout, filling by its parent's.
fn sizing(record: &NodeChange, own: Option<&Layout>, parent: Option<&Layout>) -> [Sizing; 2] {
    let mut sizing = [Sizing::Fixed; 2];
    if let Some(own) = own {
        let hugs = |size: Option<&StackSize>, unset: bool| size.map_or(unset, |size| *size != StackSize::Fixed);
        let main = usize::from(own.column);
        if hugs(record.stack_primary_sizing(), true) {
            sizing[main] = Sizing::Hug;
        }
        // Unset means hugging along the layout and fixed across it, as the format's defaults say.
        if hugs(record.stack_counter_sizing(), false) {
            sizing[1 - main] = Sizing::Hug;
        }
    }
    if let Some(parent) = parent {
        let main = usize::from(parent.column);
        if record.stack_child_primary_grow().is_some_and(|grow| grow > 0.0) {
            sizing[main] = Sizing::Fill;
        }
        if record.stack_child_align_self() == Some(&StackCounterAlign::Stretch) {
            sizing[1 - main] = Sizing::Fill;
        }
    }
    sizing
}

/// The sides, x then y, along which a layer takes the room its parent's auto layout has.
pub fn fills(record: &NodeChange, parent: Option<&NodeChange>) -> [bool; 2] {
    let above = parent.and_then(layout);
    sizing(record, None, above.as_ref()).map(|sizing| sizing == Sizing::Fill)
}

fn pin(constraint: Option<&model::ConstraintType>) -> Pin {
    use model::ConstraintType as C;
    match constraint {
        Some(C::Center) => Pin::Center,
        Some(C::Max | C::FixedMax) => Pin::End,
        Some(C::Stretch) => Pin::Both,
        Some(C::Scale) => Pin::Scale,
        _ => Pin::Start,
    }
}

fn shapes(file: &FigFile, paths: Option<&Vec<model::Path>>) -> Vec<Shape> {
    let read = |saved: &model::Path| {
        let path = path::commands(file.blob(saved.commands_blob?)?)?;
        Some(Shape { path, even_odd: saved.winding_rule == Some(model::WindingRule::Odd) })
    };
    paths.into_iter().flatten().filter_map(read).filter(|shape| !shape.path.elements().is_empty()).collect()
}

fn arc(record: &NodeChange, w: f64, h: f64) -> Option<Geometry> {
    let arc = record.arc_data()?;
    let (start, end) = (arc.starting_angle.unwrap_or(0.0), arc.ending_angle.unwrap_or(std::f64::consts::TAU));
    let inner = arc.inner_radius.unwrap_or(0.0).clamp(0.0, 1.0);
    let sweep = end - start;
    let full = sweep.abs() >= std::f64::consts::TAU - 1e-4;
    if full && inner == 0.0 {
        return None;
    }
    let ring = |radius: f64, from: f64, by: f64| kurbo::Arc::new((0.0, 0.0), (radius, radius), from, by, 0.0);
    let mut path = BezPath::new();
    path.move_to(kurbo::Point::new(start.cos(), start.sin()));
    ring(1.0, start, sweep).to_cubic_beziers(1e-4, |a, b, c| path.curve_to(a, b, c));
    if full {
        path.close_path();
    }
    if inner > 0.0 {
        let to = kurbo::Point::new(end.cos() * inner, end.sin() * inner);
        if full { path.move_to(to) } else { path.line_to(to) }
        ring(inner, end, -sweep).to_cubic_beziers(1e-4, |a, b, c| path.curve_to(a, b, c));
    } else {
        path.line_to((0.0, 0.0));
    }
    path.close_path();
    path.apply_affine(Affine::translate((w / 2.0, h / 2.0)) * Affine::scale_non_uniform(w / 2.0, h / 2.0));
    Some(Geometry { line: Some(path.clone()), fills: vec![Shape { path, even_odd: false }], stroked: Vec::new() })
}

fn polygon(points: usize, inner: Option<f64>, w: f64, h: f64) -> BezPath {
    let total = if inner.is_some() { points * 2 } else { points };
    let mut path = BezPath::new();
    for at in 0..total {
        let reach = if at % 2 == 1 { inner.unwrap_or(1.0) } else { 1.0 };
        let angle = std::f64::consts::TAU * at as f64 / total as f64 - std::f64::consts::FRAC_PI_2;
        let point = kurbo::Point::new(w / 2.0 * (1.0 + reach * angle.cos()), h / 2.0 * (1.0 + reach * angle.sin()));
        if at == 0 { path.move_to(point) } else { path.line_to(point) }
    }
    path.close_path();
    path
}

fn geometry(file: &FigFile, record: &NodeChange, w: f64, h: f64) -> Option<Geometry> {
    use NodeType as T;
    let drawn = |path: BezPath| Some(Geometry { fills: vec![Shape { path: path.clone(), even_odd: false }], line: Some(path), stroked: Vec::new() });
    match record.r#type()? {
        T::Ellipse => arc(record, w, h),
        T::Line => {
            let mut path = BezPath::new();
            path.move_to((0.0, 0.0));
            path.line_to((w, 0.0));
            Some(Geometry { line: Some(path), ..Geometry::default() })
        }
        T::Vector | T::Star | T::RegularPolygon | T::BooleanOperation => {
            let mut fills = shapes(file, record.fill_geometry());
            let stroked = shapes(file, record.stroke_geometry());
            let network = record.vector_data().and_then(|data| {
                let blob = file.blob(data.vector_network_blob?)?;
                let ratio = |size: f64, normal: f64| if size > 0.0 && normal > 0.0 { size / normal } else { 1.0 };
                let scale = data.normalized_size.as_ref().map_or(Vec2::new(1.0, 1.0), |n| Vec2::new(ratio(w, n.x), ratio(h, n.y)));
                path::network(blob, scale)
            });
            let mut line = None;
            if let Some(network) = network {
                if fills.is_empty() {
                    fills = network.regions.into_iter().map(|region| Shape { path: region.path, even_odd: region.even_odd }).collect();
                }
                line = Some(network.strokes);
            } else if fills.is_empty() && stroked.is_empty() {
                return match record.r#type()? {
                    T::Star => drawn(polygon(record.count().unwrap_or(5) as usize, Some(record.star_inner_scale().unwrap_or(0.382)), w, h)),
                    T::RegularPolygon => drawn(polygon(record.count().unwrap_or(3) as usize, None, w, h)),
                    _ => Some(Geometry::default()),
                };
            }
            Some(Geometry { fills, line, stroked })
        }
        _ => None,
    }
}

fn stroke(record: &NodeChange) -> Option<Stroke> {
    let paints = paints(record.stroke_paints());
    let weight = number(record.stroke_weight());
    let sides = [
        record.border_top_weight(),
        record.border_right_weight(),
        record.border_bottom_weight(),
        record.border_left_weight(),
    ];
    let weights = if record.border_stroke_weights_independent() == Some(true) { sides.map(number) } else { [weight; 4] };
    if paints.is_empty() || weights.iter().all(|&weight| weight <= 0.0) {
        return None;
    }
    Some(Stroke {
        paints,
        weights,
        align: match record.stroke_align() {
            Some(model::StrokeAlign::Inside) => Align::Inside,
            Some(model::StrokeAlign::Outside) => Align::Outside,
            _ => Align::Center,
        },
        dashes: record.dash_pattern().into_iter().flatten().map(|&dash| dash as f32).collect(),
        round_caps: record.stroke_cap() == Some(&model::StrokeCap::Round),
        round_joins: record.stroke_join() == Some(&model::StrokeJoin::Round),
    })
}

fn radii(record: &NodeChange, w: f32, h: f32) -> [f32; 4] {
    if record.r#type() == Some(&NodeType::Ellipse) {
        return [w.min(h) / 2.0; 4];
    }
    let own = [
        record.rectangle_top_left_corner_radius(),
        record.rectangle_top_right_corner_radius(),
        record.rectangle_bottom_right_corner_radius(),
        record.rectangle_bottom_left_corner_radius(),
    ];
    let all = record.corner_radius();
    let most = w.min(h).max(0.0) / 2.0;
    own.map(|corner| number(corner.or(all)).clamp(0.0, most))
}

fn kind(record: &NodeChange) -> Kind {
    use NodeType as T;
    match record.r#type() {
        Some(T::Frame) if record.is_state_group() == Some(true) => Kind::ComponentSet,
        Some(T::Frame) if record.resize_to_fit() == Some(true) => Kind::Group,
        Some(T::Frame) => Kind::Frame,
        Some(T::Group) => Kind::Group,
        Some(T::Section) => Kind::Section,
        Some(T::Symbol) => Kind::Component,
        Some(T::Instance) => Kind::Instance,
        Some(T::Rectangle | T::RoundedRectangle) => Kind::Rect,
        Some(T::Ellipse) => Kind::Ellipse,
        Some(T::Text) => Kind::Text,
        Some(T::Vector | T::Star | T::RegularPolygon | T::Line | T::BooleanOperation) => Kind::Vector,
        _ => Kind::Other,
    }
}

/// The property a binding sets, by the names `fastpencil` prints and edits.
fn property(target: Target) -> &'static str {
    match target {
        Target::Field(field) => field.name(),
        Target::Paint { list: bindings::PaintList::Fills, .. } => "fill",
        Target::Paint { .. } => "stroke",
        Target::Effect { .. } => "effect",
    }
}

/// The name of the mode a layer sets, one that is not the default first.
fn mode(record: &NodeChange, variables: &Variables) -> Option<String> {
    let entries = record.variable_mode_by_set_map()?.entries.as_ref()?;
    let set = entries.iter().filter_map(|entry| {
        let guid = |id: &model::GUID| guid_string(id.packed());
        let collection = variables.collection(&guid(entry.variable_set_id.as_ref()?.guid.as_ref()?))?;
        let id = guid(entry.variable_mode_id.as_ref()?);
        let mode = collection.modes.iter().find(|mode| mode.id == id)?;
        Some((mode.id == collection.default_mode_id, mode.name.clone()))
    });
    set.min_by_key(|(default, _)| *default).map(|(_, name)| name)
}

/// The color of a token by its id, in the modes a layer is in.
fn token_color(variables: &Variables, id: &str, mode: &dyn Fn(&str) -> Option<String>) -> Option<Rgba> {
    let variable = variables.variable(&format!("VariableID:{id}")).or_else(|| variables.variable(id))?;
    let mode = |collection: &str| mode(collection).unwrap_or_else(|| variables.default_mode(collection).to_owned());
    match variables.resolve_in(&variable.id, &mode, &mut Default::default())? {
        open_pencil_scene_graph::variables::Literal::Color(color) => Some([color.r, color.g, color.b, color.a].map(|part| part as f32)),
        _ => None,
    }
}

/// A kept text with its tokens by their names, for people.
fn token_names(variables: &Variables, text: String) -> String {
    acts::tokens(&text).into_iter().map(str::to_owned).collect::<Vec<_>>().iter().fold(text, |text, token| {
        let name = variables.variable(&token[1..]).map(|variable| format!("${}", variable.name));
        name.map_or_else(|| text.clone(), |name| text.replace(token, &name))
    })
}

/// The mode a layer shows a collection in, set by itself or by one around it.
fn shown_mode(values: &open_pencil_fig::Properties<'_>, expansion: &open_pencil_fig::Expansion, mut at: OccurrenceId, collection: &str) -> Option<String> {
    while at != OccurrenceId::NONE {
        let record = values.of(at).ok()?;
        let entries = record.variable_mode_by_set_map().and_then(|map| map.entries.as_ref());
        let found = entries.into_iter().flatten().find(|entry| {
            let set = entry.variable_set_id.as_ref().and_then(|set| set.guid.as_ref());
            set.is_some_and(|set| guid_string(set.packed()) == collection)
        });
        if let Some(mode) = found.and_then(|entry| entry.variable_mode_id.as_ref()) {
            return Some(guid_string(mode.packed()));
        }
        at = expansion.occurrences[at].parent;
    }
    None
}

pub fn variables(file: &FigFile) -> Variables {
    Variables::read(&file.doc).map(|(variables, _)| variables).unwrap_or_default()
}

/// Builds a page: instances expanded, variables resolved in the modes each layer is in.
pub fn build(file: &FigFile, variables: &Variables, at: usize) -> Result<Page> {
    let doc = &file.doc;
    let expansion = doc.expand_page(at).ok_or(open_pencil_fig::Error::NoOccurrence)?;
    let values = doc.properties(&expansion)?;
    let mut bound: HashMap<OccurrenceId, _> = HashMap::new();
    let any_variables = variables.variables().next().is_some();
    if any_variables {
        let layers = bindings::bound_values(doc, &expansion, &values, variables)?;
        bound.extend(layers.into_iter().map(|layer| (layer.occurrence, layer.values)));
    }
    let mut names: HashMap<String, Arc<str>> = HashMap::new();
    let page_record = doc.index.pages[at];
    let mut page = Page {
        guid: doc.index.records[page_record].guid,
        name: String::new(),
        background: [0.12, 0.12, 0.125, 1.0],
        nodes: Vec::with_capacity(expansion.occurrences.len()),
    };
    // Where each occurrence landed, or `NONE` for one left out.
    let mut placed = vec![NONE; expansion.occurrences.len()];
    for (occurrence, place) in expansion.occurrences.iter_enumerated() {
        let mut record = values.of(occurrence)?;
        if place.record == page_record {
            page.name = record.name().cloned().unwrap_or_default();
            if let Some(color) = record.background_color() {
                page.background = rgba(color, 1.0);
            }
            continue;
        }
        let mut vars = Vec::new();
        if any_variables {
            // Also those whose value is the one saved, as a color outside any instance is.
            for binding in &bindings::bindings(&record) {
                let name = names.entry(binding.variable.clone()).or_insert_with(|| {
                    variables.variable(&binding.variable).map_or("", |variable| variable.name.as_str()).into()
                });
                if !name.is_empty() {
                    vars.push((property(binding.target), Arc::clone(name)));
                }
            }
        }
        if let Some(values) = bound.get(&occurrence) {
            let mut changed = (*record).clone();
            bindings::apply(&mut changed, values);
            record = Rc::new(changed);
        }
        let parent = if place.parent == OccurrenceId::NONE { NONE } else { placed[place.parent.0 as usize] };
        let index = page.nodes.len() as u32;
        placed[occurrence.0 as usize] = index;
        let above = page.nodes.get(parent as usize);
        let size = record.size();
        let (w, h) = size.map_or((0.0, 0.0), |size| (size.x, size.y));
        let local = record.transform().map_or(Affine::IDENTITY, |m| Affine::new([m.m00, m.m10, m.m01, m.m11, m.m02, m.m12]));
        let kind = kind(&record);
        let own = layout(&record);
        let said: Vec<(&'static str, String)> = KEPT.iter().filter_map(|key| Some((*key, kept(&record, key).filter(|text| !text.is_empty())?.to_owned()))).collect();
        let plain = if said.iter().any(|(_, text)| text.contains('$')) {
            let color = |id: &str| token_color(variables, id, &|collection| shown_mode(&values, &expansion, occurrence, collection));
            said.iter().map(|(key, text)| (*key, acts::colored(text, color))).collect()
        } else {
            said.clone()
        };
        let shader = plain.iter().find(|(key, _)| *key == "shader").and_then(|(_, text)| Shader::saved(text).ok()).map(Arc::new);
        let (filter, shader) = if shader.as_ref().is_some_and(|shader| shader.uses.content) { (shader, None) } else { (None, shader) };
        let mut fills = paints(record.fill_paints());
        fills.extend(shader.map(Paint::Shader));
        let frame = matches!(kind, Kind::Frame | Kind::Component | Kind::ComponentSet | Kind::Instance | Kind::Section);
        let node = Node {
            guid: doc.index.records[place.record].guid,
            parent,
            end: index + 1,
            depth: above.map_or(0, |above| above.depth + 1),
            kind,
            name: record.name().cloned().unwrap_or_default(),
            visible: record.visible() != Some(false),
            locked: record.locked() == Some(true),
            inside: above.is_some_and(|above| above.inside || above.kind == Kind::Instance),
            opacity: record.opacity().unwrap_or(1.0) as f32,
            local,
            world: above.map_or(local, |above| above.world * local),
            w: w as f32,
            h: h as f32,
            clips: frame && kind != Kind::Section && record.frame_mask_disabled() != Some(true),
            mask: record.mask() == Some(true),
            radii: radii(&record, w as f32, h as f32),
            fills,
            stroke: stroke(&record).map(Box::new),
            effects: effects(&record),
            sizing: sizing(&record, own.as_ref(), above.and_then(|above| above.layout.as_deref())),
            layout: own.map(Box::new),
            pins: [record.horizontal_constraint(), record.vertical_constraint()].map(pin),
            absolute: record.stack_positioning() == Some(&model::StackPositioning::Absolute),
            blend: Blend::read(record.blend_mode()),
            acts: Acts::of(&plain).map(Arc::new),
            said: said.into_iter().map(|(key, text)| (key, token_names(variables, text))).collect(),
            filter,
            text: (kind == Kind::Text).then(|| Box::new(text(&record))),
            geometry: geometry(file, &record, w, h).map(Box::new),
            component: if kind == Kind::Instance { place.expands } else { NO_GUID },
            vars,
            mode: mode(&record, variables),
            variant: kept(&record, variants::KEY).and_then(Mark::read).map(Box::new),
        };
        page.nodes.push(node);
    }
    for at in (0..page.nodes.len()).rev() {
        let (parent, end) = (page.nodes[at].parent, page.nodes[at].end);
        if let Some(parent) = page.nodes.get_mut(parent as usize) {
            parent.end = parent.end.max(end);
        }
    }
    Ok(page)
}
