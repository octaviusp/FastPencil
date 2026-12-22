//! A layer's CSS declarations: its box, paint, text, and place in its parent.

use std::collections::{BTreeMap, HashMap};

use open_pencil_scene_graph::Variables;

use super::layout::{Cross, Flow};
use super::tree::Layer;
use crate::ascii::hex;
use crate::page::{Align, Effect, Fit, GradientKind, Kind, Paint, Place, Rgba, Sizing, TextAlign, TextStyle};
use crate::tokens::{number, sorted};

/// Declarations in the order they are written.
pub type Css = Vec<(&'static str, String)>;

pub fn px(value: f32) -> String {
    let text = number(f64::from(value));
    if text == "0" { text } else { format!("{text}px") }
}

/// The variables a layer can name, and the images the CSS points at.
pub struct Sheet {
    names: HashMap<String, String>,
}

impl Sheet {
    /// `ids` gives the custom property of each variable id.
    pub fn new(variables: &Variables, ids: &HashMap<String, String>) -> Self {
        let mut names = HashMap::new();
        for variable in sorted(variables).iter().flat_map(|(_, own)| own) {
            if let Some(css) = ids.get(&variable.id) {
                names.entry(variable.name.clone()).or_insert_with(|| css.clone());
            }
        }
        Self { names }
    }

    /// The token a property is bound to, or the value itself.
    pub fn bound(&self, layer: &Layer, property: &str, value: String) -> String {
        layer.var(property).and_then(|name| self.names.get(name)).map_or(value, |name| format!("var({name})"))
    }

    pub fn color(&self, layer: &Layer, property: &str, color: Rgba) -> String {
        self.bound(layer, property, hex(color))
    }
}

/// The file name an image is written and referenced under.
pub fn asset(hash: &str) -> String {
    format!("assets/{hash}")
}

fn stops(stops: &[(f32, Rgba)], opacity: f32) -> String {
    let stop = |&(at, [r, g, b, a]): &(f32, Rgba)| format!("{} {}%", hex([r, g, b, a * opacity]), number(f64::from(at) * 100.0));
    stops.iter().map(stop).collect::<Vec<_>>().join(", ")
}

/// The CSS angle of a gradient: the direction of the gradient's x axis in the layer's box.
fn angle(matrix: [f32; 6], w: f32, h: f32) -> String {
    let [m00, m10, m01, m11, ..] = matrix.map(f64::from);
    let determinant = m00 * m11 - m01 * m10;
    if determinant.abs() < 1e-9 {
        return "180".into();
    }
    let (dx, dy) = (m11 / determinant * f64::from(w), -m10 / determinant * f64::from(h));
    number(dx.atan2(-dy).to_degrees().rem_euclid(360.0).round())
}

fn background_layer(paint: &Paint, layer: &Layer) -> Option<String> {
    match paint {
        Paint::Blend(_, paint) => background_layer(paint, layer),
        Paint::Shader(_) => None,
        Paint::Solid(color) => {
            let color = hex(*color);
            Some(format!("linear-gradient({color}, {color})"))
        }
        Paint::Gradient { kind, stops: list, matrix, opacity } => {
            let list = stops(list, *opacity);
            Some(match kind {
                GradientKind::Linear => format!("linear-gradient({}deg, {list})", angle(*matrix, layer.w, layer.h)),
                GradientKind::Radial | GradientKind::Diamond => format!("radial-gradient(closest-side, {list})"),
                GradientKind::Angular => format!("conic-gradient({list})"),
            })
        }
        // No background plays: a layer that is only a video is an element of its own.
        Paint::Image { video: true, .. } => None,
        Paint::Image { hash, fit, .. } => {
            let size = match fit {
                Fit::Fit => "contain",
                Fit::Stretch => "100% 100%",
                Fit::Tile => "auto repeat",
                Fit::Fill => "cover",
            };
            Some(format!("url(\"./{}\") center / {size}", asset(hash)))
        }
    }
}

fn background(sheet: &Sheet, layer: &Layer, css: &mut Css) {
    match &layer.fills[..] {
        [] => {}
        [Paint::Solid(color)] => css.push(("background", sheet.color(layer, "fill", *color))),
        fills => {
            // CSS paints the first background on top; Figma paints the last.
            let list: Vec<String> = fills.iter().rev().filter_map(|paint| background_layer(paint, layer)).collect();
            css.push(("background", list.join(", ")));
        }
    }
}

/// A stroke as a border where padding can absorb its width, keeping the content where Figma has
/// it, and as an outline where it cannot.
fn stroke(sheet: &Sheet, layer: &Layer, padding: Option<&mut [f32; 4]>, css: &mut Css) {
    let Some(stroke) = &layer.stroke else { return };
    let Some(color) = crate::page::solid(&stroke.paints) else { return };
    let color = sheet.color(layer, "stroke", color);
    let style = if stroke.dashes.is_empty() { "solid" } else { "dashed" };
    let [top, right, bottom, left] = stroke.weights;
    if top != right || top != bottom || top != left {
        let sides = [("border-top", top), ("border-right", right), ("border-bottom", bottom), ("border-left", left)];
        let mut padding = padding;
        for (at, (side, weight)) in sides.into_iter().enumerate().filter(|(_, (_, weight))| *weight > 0.0) {
            css.push((side, format!("{} {style} {color}", px(weight))));
            // The border takes its width back from the padding, so content stays put.
            if let Some(padding) = padding.as_deref_mut() {
                padding[at] = (padding[at] - weight).max(0.0);
            }
        }
        return;
    }
    let inside = stroke.align == Align::Inside;
    match padding {
        Some(padding) if inside && padding.iter().all(|&side| side >= top) => {
            padding.iter_mut().for_each(|side| *side -= top);
            css.push(("border", format!("{} {style} {color}", px(top))));
        }
        _ => {
            css.push(("outline", format!("{} {style} {color}", px(top))));
            let offset = match stroke.align {
                Align::Inside => -top,
                Align::Center => -top / 2.0,
                Align::Outside => 0.0,
            };
            if offset != 0.0 {
                css.push(("outline-offset", px(offset)));
            }
        }
    }
}

fn radius(sheet: &Sheet, layer: &Layer, css: &mut Css) {
    if layer.kind == Kind::Ellipse {
        css.push(("border-radius", "50%".into()));
        return;
    }
    let [a, b, c, d] = layer.radii;
    if a == b && b == c && c == d {
        if a > 0.0 {
            let value = sheet.bound(layer, "topLeftRadius", sheet.bound(layer, "cornerRadius", px(a)));
            css.push(("border-radius", value));
        }
    } else {
        css.push(("border-radius", [a, b, c, d].map(px).join(" ")));
    }
}

fn effects(layer: &Layer, text: bool, css: &mut Css) {
    let mut shadows = Vec::new();
    for effect in &layer.effects {
        match *effect {
            Effect::Shadow { inner, color, x, y, blur, spread } => {
                let inset = if inner { "inset " } else { "" };
                let spread = if spread != 0.0 && !text { format!(" {}", px(spread)) } else { String::new() };
                shadows.push(format!("{inset}{} {} {}{spread} {}", px(x), px(y), px(blur), hex(color)));
            }
            Effect::Blur { backdrop, radius } => {
                let property = if backdrop { "backdrop-filter" } else { "filter" };
                css.push((property, format!("blur({})", px(radius / 2.0))));
            }
        }
    }
    if !shadows.is_empty() {
        css.push((if text { "text-shadow" } else { "box-shadow" }, shadows.join(", ")));
    }
}

/// Fill, stroke, corners, shadows, and opacity. `padding` is the box's, when it has one.
pub fn paint(sheet: &Sheet, layer: &Layer, padding: Option<&mut [f32; 4]>, css: &mut Css) {
    background(sheet, layer, css);
    stroke(sheet, layer, padding, css);
    radius(sheet, layer, css);
    effects(layer, false, css);
}

pub fn placement(layer: &Layer, css: &mut Css) {
    if layer.opacity < 1.0 {
        css.push(("opacity", number(f64::from(layer.opacity))));
    }
    let [a, b, c, d, ..] = layer.local.as_coeffs();
    if a * d - b * c < 0.0 {
        let matrix = [a, b, c, d].map(number).join(", ");
        css.push(("transform", format!("matrix({matrix}, 0, 0)")));
        css.push(("transform-origin", "0 0".into()));
    } else if layer.rotation.abs() > 0.01 {
        css.push(("transform", format!("rotate({}deg)", number(f64::from(layer.rotation)))));
        css.push(("transform-origin", "0 0".into()));
    }
}

/// The type a text is set in.
pub fn typography(style: &TextStyle) -> Css {
    let mut css: Css = vec![("font-family", format!("\"{}\", sans-serif", style.family.replace('"', "")))];
    css.push(("font-size", px(style.size)));
    if style.weight != 400 {
        css.push(("font-weight", style.weight.to_string()));
    }
    if style.italic {
        css.push(("font-style", "italic".into()));
    }
    if let Some(height) = style.line_height {
        css.push(("line-height", px(height)));
    }
    if style.tracking.abs() >= 0.01 {
        css.push(("letter-spacing", px(style.tracking)));
    }
    if style.underline || style.strike {
        css.push(("text-decoration", if style.underline { "underline" } else { "line-through" }.into()));
    }
    css
}

pub fn text(sheet: &Sheet, layer: &Layer, css: &mut Css) {
    let Some(text) = &layer.text else { return };
    for (property, value) in typography(&text.style) {
        let binding = match property {
            "font-size" => "fontSize",
            "font-weight" => "fontWeight",
            "line-height" => "lineHeight",
            "letter-spacing" => "letterSpacing",
            _ => "",
        };
        // Figma rounds a line's box up to a whole pixel, and what follows it sits after that.
        let whole = text.style.line_height.filter(|height| property == "line-height" && layer.h >= *height && layer.h - height < 1.0);
        let value = if whole.is_some() { px(layer.h) } else { value };
        css.push((property, sheet.bound(layer, binding, value)));
    }
    if let Some(color) = layer.fills.iter().rev().find_map(|paint| match paint {
        Paint::Solid(color) => Some(sheet.color(layer, "fill", *color)),
        Paint::Gradient { stops, .. } => stops.first().map(|stop| hex(stop.1)),
        _ => None,
    }) {
        css.push(("color", color));
    }
    match text.align {
        TextAlign::Left => {}
        TextAlign::Center => css.push(("text-align", "center".into())),
        TextAlign::Right => css.push(("text-align", "right".into())),
    }
    let breaks = text.chars.contains('\n');
    if text.hug_width {
        css.push(("white-space", if breaks { "pre" } else { "nowrap" }.into()));
    } else if breaks {
        css.push(("white-space", "pre-line".into()));
    }
    effects(layer, true, css);
}

/// How a layer's parent lays it out.
#[derive(Debug, Clone, Copy)]
pub enum Parent {
    /// The component's own root.
    None,
    Flex { column: bool },
    Absolute,
}

/// Width, height, and flex behavior in the parent.
pub fn size(layer: &Layer, parent: Parent, css: &mut Css) {
    let hugs_text = layer.text.as_ref().map(|text| [text.hug_width, text.hug_height]);
    for (axis, (property, minimum, length)) in [("width", "min-width", layer.w), ("height", "min-height", layer.h)].into_iter().enumerate() {
        let sizing = match hugs_text {
            Some(hugs) if hugs[axis] && layer.sizing[axis] == Sizing::Fixed => Sizing::Hug,
            _ => layer.sizing[axis],
        };
        let main = matches!(parent, Parent::Flex { column } if usize::from(column) == axis);
        match (sizing, parent) {
            (Sizing::Fixed, _) => css.push((property, px(length))),
            (Sizing::Fill, Parent::Flex { .. }) if main => {
                css.push(("flex", "1 1 0".into()));
                css.push((minimum, "0".into()));
            }
            (Sizing::Fill, Parent::Flex { .. }) => css.push(("align-self", "stretch".into())),
            (Sizing::Fill, _) => css.push((property, "100%".into())),
            (Sizing::Hug, _) => {}
        }
    }
    if matches!(parent, Parent::Absolute) {
        css.push(("position", "absolute".into()));
        css.push(("left", px(layer.x)));
        css.push(("top", px(layer.y)));
    }
}

fn align(place: Place) -> Option<&'static str> {
    match place {
        Place::Start => Some("flex-start"),
        Place::Center => Some("center"),
        Place::End => Some("flex-end"),
        Place::Between => Some("space-between"),
        Place::Baseline => Some("baseline"),
        Place::Stretch => None,
    }
}

fn padding_css(sheet: &Sheet, layer: &Layer, sides: [f32; 4], css: &mut Css) {
    if sides == [0.0; 4] {
        return;
    }
    let names = ["paddingTop", "paddingRight", "paddingBottom", "paddingLeft"];
    let [t, r, b, l] = std::array::from_fn(|at| sheet.bound(layer, names[at], px(sides[at])));
    let value = match (t == b, r == l) {
        (true, true) if t == r => t,
        (true, true) => format!("{t} {r}"),
        (false, true) => format!("{t} {r} {b}"),
        _ => format!("{t} {r} {b} {l}"),
    };
    css.push(("padding", value));
}

/// The flex container an auto layout, or a flow read from geometry, describes.
pub struct Container {
    pub column: bool,
    pub wrap: bool,
    pub gap: f32,
    pub cross_gap: f32,
    pub padding: [f32; 4],
    pub justify: Place,
    pub align: Place,
}

impl Container {
    pub fn from_flow(flow: &Flow) -> Self {
        let lead = if flow.centered { 0.0 } else { flow.lead };
        let [start, end] = match flow.cross {
            Cross::Start => [flow.inset, 0.0],
            Cross::End => [0.0, flow.inset],
            Cross::Center => [0.0, 0.0],
        };
        Self {
            column: flow.column,
            wrap: false,
            gap: if flow.order.len() > 1 { flow.gap } else { 0.0 },
            cross_gap: 0.0,
            padding: if flow.column { [lead, end, 0.0, start] } else { [start, 0.0, end, lead] },
            justify: if flow.centered { Place::Center } else { Place::Start },
            align: match flow.cross {
                Cross::Start => Place::Start,
                Cross::Center => Place::Center,
                Cross::End => Place::End,
            },
        }
    }

    /// The container's declarations. `hugs` makes it shrink to its content when nothing around
    /// it would.
    pub fn css(&self, sheet: &Sheet, layer: &Layer, hugs: bool, css: &mut Css) {
        css.push(("display", if hugs { "inline-flex" } else { "flex" }.into()));
        if self.column {
            css.push(("flex-direction", "column".into()));
        }
        if self.wrap {
            css.push(("flex-wrap", "wrap".into()));
        }
        if let Some(value) = align(self.align) {
            css.push(("align-items", value.into()));
        }
        if let Some(value) = align(self.justify).filter(|_| self.justify != Place::Start) {
            css.push(("justify-content", value.into()));
        }
        if self.gap != 0.0 && self.justify != Place::Between {
            css.push(("gap", sheet.bound(layer, "itemSpacing", px(self.gap))));
        }
        if self.wrap && self.cross_gap != 0.0 {
            css.push((if self.column { "column-gap" } else { "row-gap" }, px(self.cross_gap)));
        }
        padding_css(sheet, layer, self.padding, css);
    }
}

/// The value that takes back what another rule declares.
pub fn undone(property: &str) -> String {
    match property {
        "width" | "height" => "auto",
        "display" => "block",
        _ => "unset",
    }
    .into()
}

/// The declarations of `other` that differ from `base`, after those that take back what it drops:
/// a shorthand among them must not undo what follows.
pub fn difference(base: &Css, other: &Css) -> Css {
    let map = |css: &Css| css.iter().map(|(property, value)| (*property, value.clone())).collect::<BTreeMap<_, _>>();
    let (before, after) = (map(base), map(other));
    let mut changed: Css = before.keys().filter(|property| !after.contains_key(*property)).map(|&property| (property, undone(property))).collect();
    changed.extend(other.iter().filter(|(property, value)| before.get(property) != Some(value)).cloned());
    changed
}
