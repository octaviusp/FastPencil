//! Lowering a layer tree to elements: which tag each layer is, what CSS places and paints it, and
//! where props and other components stand in for layers. React and HTML both print these.

use std::collections::{BTreeSet, HashMap};

use super::layout::{self, Rect};
use super::motion;
use super::names::camel;
use super::props::{Field, Key, Units, at, changes, is_picture, keyed, replaced, value};
use super::shaders;
use super::style::{self, Container, Css, Parent, Sheet, difference, px};
use super::svg::{Drawing, drawing};
use super::tree::Layer;
use crate::page::{Kind, Paint, Place, Sizing};
use crate::select::fold;

/// A literal, or a prop with what to show where the caller gives none.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Literal(String),
    Prop { name: String, fallback: Option<String> },
}

#[derive(Debug, Clone)]
pub enum Arg {
    Text(Content),
    Flag(Content),
    Choice(String),
    Node(Box<Element>),
    /// What a canvas shows, nothing where the use takes it away, unless the caller's own prop says.
    Look { look: Option<shaders::Look>, prop: Option<String> },
    /// The caller's own prop, passed on.
    Pass(String),
}

/// Another component used here.
#[derive(Debug, Clone)]
pub struct Call {
    pub unit: usize,
    pub args: Vec<(String, Arg)>,
}

/// What a use of a component changes on a layer inside it.
#[derive(Debug, Clone)]
pub struct Part {
    /// Reaches the layer from the use, by the `data-part` of each step.
    pub selector: String,
    pub css: Css,
    /// What the component itself declares there.
    pub under: Css,
    /// What a hover and a press of a group go along with, by the way to it from the use.
    pub hosts: [Option<String>; 2],
}

#[derive(Debug, Clone, Default)]
pub struct Element {
    /// The layer it shows; zero for one the markup adds.
    pub guid: u64,
    /// Empty for a call to another component.
    pub tag: &'static str,
    /// What its class would be called.
    pub label: String,
    pub class: Option<String>,
    pub css: Css,
    /// For a call: what the component declares on its own root, under `css`.
    pub under: Css,
    pub attributes: Vec<(&'static str, String)>,
    pub call: Option<Call>,
    /// A prop whose element replaces this one when given.
    pub slot: Option<String>,
    /// A boolean that must hold for it to show.
    pub when: Option<Content>,
    pub drawing: Option<Drawing>,
    pub text: Option<Content>,
    pub children: Vec<Element>,
    /// What its padding takes across and down: a flex item is never smaller.
    pub floor: [f32; 2],
    /// For a call: every layer inside it that some use changes, whether or not this one does.
    pub parts: Vec<Part>,
    /// The layer around it that a hover and a press of a group go along with.
    pub hosts: [Option<u64>; 2],
    /// Whether it leans to the pointer.
    pub tilts: bool,
    /// For a canvas: the program that paints it.
    pub shader: Option<shaders::Look>,
    /// For a canvas: the prop that says what it shows instead.
    pub given: Option<String>,
    /// What the code cannot say, for who reads it.
    pub note: Vec<String>,
}

impl Element {
    /// The elements under this one: those it passes to a component, then its children.
    pub fn below(&self) -> impl Iterator<Item = &Element> {
        let passed = self.call.iter().flat_map(|call| &call.args).filter_map(|(_, arg)| match arg {
            Arg::Node(node) => Some(&**node),
            _ => None,
        });
        passed.chain(&self.children)
    }

    /// What the code of it and of all under it cannot say.
    pub fn notes(&self, into: &mut BTreeSet<String>) {
        into.extend(self.note.iter().cloned());
        self.below().for_each(|child| child.notes(into));
    }

    /// Whether it or any under it leans to the pointer.
    pub fn leans(&self) -> bool {
        self.tilts || self.below().any(Element::leans)
    }

    pub fn below_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        let passed = self.call.iter_mut().flat_map(|call| &mut call.args).filter_map(|(_, arg)| match arg {
            Arg::Node(node) => Some(&mut **node),
            _ => None,
        });
        passed.chain(&mut self.children)
    }
}

struct Arrangement<'l> {
    children: Vec<(String, &'l Layer)>,
    /// A first child that is really the layer's own background.
    backdrop: Option<&'l Layer>,
    flow: Option<layout::Flow>,
    container: Option<Container>,
    inner: Parent,
}

pub struct Lowering<'a> {
    pub units: &'a Units,
    pub unit: usize,
    pub sheet: &'a Sheet,
    /// Heading sizes used in the file, largest first.
    pub headings: &'a [f32],
    /// The layers inside other components that the uses lowered so far change, as `(unit, key)`.
    restyled: Vec<(usize, Key)>,
    /// Lowers only to find what is restyled.
    draft: bool,
    key: Key,
    interactive: bool,
    /// Which sides of the container being filled do not come from what it holds.
    definite: [bool; 2],
    /// Components are lowered in place, layer by layer, to compare a use with what it shows.
    whole: bool,
}

/// The words of a name, for reading what a designer meant by it.
fn says(name: &str, words: &[&str]) -> bool {
    fold(name).split(|c: char| !c.is_alphanumeric()).any(|word| words.contains(&word))
}

const BUTTON: [&str; 5] = ["button", "btn", "boton", "accion", "cta"];
const NAV: [&str; 6] = ["nav", "navigation", "navegacion", "navbar", "sidebar", "breadcrumb"];
const HEADER: [&str; 4] = ["header", "cabecera", "encabezado", "topbar"];
const FOOTER: [&str; 2] = ["footer", "pie"];

fn holds_button(layer: &Layer) -> bool {
    layer.children.iter().any(|child| says(&child.name, &BUTTON) || holds_button(child))
}

pub fn image(layer: &Layer) -> Option<&str> {
    layer.fills.iter().rev().find_map(|paint| match paint.plain() {
        Paint::Image { hash, .. } => Some(hash.as_str()),
        _ => None,
    })
}

fn has_words(element: &Element) -> bool {
    element.text.is_some() || element.call.is_some() || element.children.iter().any(has_words)
}

/// The instance's layer for a key of its component, matched record by record.
fn mirrored<'a>(instance: &'a Layer, component: &Layer, key: &[String]) -> Option<&'a Layer> {
    let mut ours = instance;
    let mut theirs = component;
    for segment in key {
        theirs = keyed(theirs).find(|(s, _)| s == segment)?.1;
        ours = ours.children.iter().find(|child| child.guid == theirs.guid)?;
    }
    Some(ours)
}

fn covers(child: &Layer, parent: &Layer) -> bool {
    child.kind == Kind::Rect
        && child.children.is_empty()
        && child.acts.is_empty()
        && child.filter.is_none()
        && !shaders::runs(child)
        && child.x.abs() < 1.0
        && child.y.abs() < 1.0
        && (child.w - parent.w).abs() < 1.0
        && (child.h - parent.h).abs() < 1.0
        && image(child).is_none()
}

/// A child exactly as large as its container follows it, so an instance placed at another size
/// still looks like itself.
fn stretch(parent: &Layer, definite: [bool; 2], child: &Layer, element: &mut Element) {
    if (child.w - parent.w).abs() >= 0.5 || (child.h - parent.h).abs() >= 0.5 || element.call.is_some() {
        return;
    }
    for (side, _) in ["width", "height"].into_iter().zip(definite).filter(|(_, definite)| *definite) {
        element.css.iter_mut().filter(|d| d.0 == side).for_each(|d| "100%".clone_into(&mut d.1));
    }
}

/// Where fixed children add up past their container, they must not be squeezed to fit.
fn keep_sizes(layer: &Layer, column: bool, children: &mut [(&Layer, Element)]) {
    let main = |child: &Layer| if column { child.h } else { child.w };
    let shown: Vec<&Layer> = layer.children.iter().filter(|c| c.visible && !c.absolute).collect();
    // Padding along the main axis, and a gap between each pair.
    let spacing = layer.layout.as_ref().map_or(0.0, |auto| {
        let [top, right, bottom, left] = auto.padding;
        let padding = if column { top + bottom } else { left + right };
        padding + auto.gap * shown.len().saturating_sub(1) as f32
    });
    let room = if column { layer.h } else { layer.w };
    if shown.iter().map(|c| main(c)).sum::<f32>() + spacing <= room + 0.5 {
        return;
    }
    let property = if column { "height" } else { "width" };
    for (child, element) in children {
        // A use of a component may leave its size to the component.
        let fixed = element.call.is_some() && child.sizing[usize::from(column)] == Sizing::Fixed;
        if fixed || element.css.iter().any(|(name, _)| *name == property) {
            element.css.push(("flex-shrink", "0".into()));
        }
    }
}

/// Items share a line evenly only from an equal start, and CSS starts each at no less than its
/// padding. Where paddings differ, all start from the largest.
fn share_evenly(column: bool, children: &mut [(&Layer, Element)]) {
    let even = |element: &Element| element.css.iter().position(|d| d.0 == "flex" && d.1 == "1 1 0");
    let floors: Vec<f32> = children.iter().filter(|(_, e)| even(e).is_some()).map(|(_, e)| e.floor[usize::from(column)]).collect();
    let most = floors.iter().copied().fold(0.0, f32::max);
    if floors.iter().all(|&floor| (floor - most).abs() < 0.5) {
        return;
    }
    for (_, element) in children {
        if let Some(at) = even(element) {
            element.css[at].1 = format!("1 1 {}", px(most));
        }
    }
}

/// Whether a child reaches past the layer's edges, or past the round of a corner.
fn overflows(layer: &Layer) -> bool {
    let past = |c: &Layer| {
        let [left, top, right, bottom] = [c.x, c.y, layer.w - c.x - c.w, layer.h - c.y - c.h];
        // A square corner at this share of the radius touches the arc.
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)].into_iter().zip(layer.radii);
        [left, top, right, bottom].iter().any(|&side| side < -0.5) || corners.into_iter().any(|((x, y), radius)| x.max(y) < radius * 0.29 - 0.5)
    };
    layer.children.iter().filter(|c| c.visible).any(past)
}

impl<'a> Lowering<'a> {
    pub fn new(units: &'a Units, unit: usize, sheet: &'a Sheet, headings: &'a [f32]) -> Self {
        Self { units, unit, sheet, headings, restyled: Vec::new(), draft: false, key: Vec::new(), interactive: false, definite: [false; 2], whole: false }
    }

    /// The layers inside other components that this one's uses of them change.
    pub fn restyled(mut self) -> Vec<(usize, Key)> {
        self.draft = true;
        let units = self.units;
        units.list[self.unit].variants.iter().for_each(|variant| drop(self.root(&variant.root)));
        self.restyled
    }

    /// The prop bound to a field of the layer at the current key, as content showing `own`.
    fn bound(&self, field: Field, own: Option<String>) -> Option<Content> {
        let unit = &self.units.list[self.unit];
        let prop = &unit.props[unit.binding(&self.key, field)?];
        let fallback = if prop.default == own { None } else { own };
        Some(Content::Prop { name: prop.name.clone(), fallback })
    }

    fn drawing(&self, layer: &Layer) -> Drawing {
        drawing(layer, !self.whole && !self.draft, &|layer, property, color| self.sheet.color(layer, property, color))
    }

    pub fn root(&mut self, layer: &Layer) -> Element {
        self.key.clear();
        self.interactive = false;
        self.definite = [false; 2];
        let mut element = self.lower(layer, Parent::None);
        element.label = "root".into();
        element
    }

    fn lower(&mut self, layer: &Layer, parent: Parent) -> Element {
        let when = self.bound(Field::Visible, Some(layer.visible.to_string()));
        let target = self.units.target(layer).filter(|&(unit, _)| unit != self.unit);
        let mut element = match target {
            Some((unit, variant)) if self.whole => self.opened(layer, parent, unit, variant),
            Some((unit, variant)) => self.call(layer, parent, unit, variant),
            None => self.plain(layer, parent),
        };
        element.guid = layer.guid;
        element.hosts = layer.hosts;
        element.when = when;
        // A use of a component is given its mode by what is around it.
        if let (Some(mode), None) = (&layer.mode, &element.call) {
            element.attributes.push(("data-theme", crate::tokens::slug(mode)));
        }
        if let Some(part) = self.units.list[self.unit].parts.get(&self.key) {
            element.attributes.push(("data-part", part.clone()));
        }
        element.slot = self.units.list[self.unit].binding(&self.key, Field::Component).map(|p| self.units.list[self.unit].props[p].name.clone());
        element
    }

    fn plain(&mut self, layer: &Layer, parent: Parent) -> Element {
        let mut element = self.still(layer, parent);
        self.enliven(layer, &mut element);
        element
    }

    /// The prop that says what shader paints a layer of this component.
    fn shader_prop(&self, key: &[String]) -> Option<&'a str> {
        let unit = &self.units.list[self.unit];
        unit.binding(key, Field::Shader).map(|prop| unit.props[prop].name.as_str())
    }

    /// Gives an element what its layer does, and the shader that paints it.
    fn enliven(&self, layer: &Layer, element: &mut Element) {
        shaders::add(self.sheet, layer, self.shader_prop(&self.key), element);
        motion::add(self.sheet, layer, element);
    }

    fn still(&mut self, layer: &Layer, parent: Parent) -> Element {
        if layer.text.is_some() {
            self.text(layer, parent)
        } else if self.units.list[self.unit].draws(&self.key, layer) {
            self.icon(layer, parent)
        } else if is_picture(layer) {
            self.picture(layer, parent)
        } else {
            self.container(layer, parent)
        }
    }

    fn leaf(&self, tag: &'static str, layer: &Layer, parent: Parent) -> Element {
        let mut element = Element { tag, label: camel(&layer.name, tag), ..Element::default() };
        style::size(layer, parent, &mut element.css);
        style::placement(layer, &mut element.css);
        element
    }

    fn heading(&self, size: f32) -> Option<&'static str> {
        let rank = self.headings.iter().position(|&heading| (heading - size).abs() < 0.5)?;
        Some(["h1", "h2", "h3"][rank.min(2)])
    }

    fn text(&mut self, layer: &Layer, parent: Parent) -> Element {
        let Some(text) = &layer.text else { return Element::default() };
        let line = text.style.line_height.unwrap_or(text.style.size * 1.21);
        // A generous estimate of the line's width: a box this wide cannot wrap it.
        let single = !text.chars.contains('\n') && (text.hug_width || text.chars.chars().count() as f32 * text.style.size * 0.65 <= layer.w);
        let paragraph = !single && (text.chars.contains('\n') || text.chars.chars().count() > 60 || layer.h > line * 1.6);
        let tag = match self.heading(text.style.size) {
            _ if self.interactive => "span",
            Some(heading) => heading,
            None if paragraph => "p",
            None => "span",
        };
        let mut element = self.leaf(tag, layer, parent);
        element.label = if element.label == camel(&text.chars, tag) { tag_label(tag) } else { element.label };
        // Spans ignore a size unless they are boxes.
        if tag == "span" && element.css.iter().any(|(property, _)| matches!(*property, "width" | "height")) && !matches!(parent, Parent::Flex { .. }) {
            element.css.push(("display", "inline-block".into()));
        }
        style::text(self.sheet, layer, &mut element.css);
        if text.vertical == Place::Center && single && !text.hug_height {
            // One line centered in its box is a line as tall as the box.
            element.css.retain(|(property, _)| !matches!(*property, "height" | "line-height"));
            element.css.push(("line-height", px(layer.h)));
        } else if text.vertical != Place::Start && !text.hug_height {
            let justify = if text.vertical == Place::Center { "center" } else { "flex-end" };
            element.css.extend([("display", "flex".into()), ("flex-direction", "column".into()), ("justify-content", justify.into())]);
        }
        match self.bound(Field::Text, Some(text.chars.clone())) {
            Some(content) => element.text = Some(content),
            None if text.runs.is_empty() => element.text = Some(Content::Literal(text.chars.clone())),
            None => element.children = self.runs(layer),
        }
        element
    }

    /// A text with styled stretches, as spans that restate only what differs.
    fn runs(&self, layer: &Layer) -> Vec<Element> {
        let Some(text) = &layer.text else { return Vec::new() };
        let base = style::typography(&text.style);
        let mut spans = Vec::new();
        let mut done = 0;
        let plain = |range: std::ops::Range<usize>| Element {
            tag: "span",
            text: text.chars.get(range).map(|s| Content::Literal(s.to_owned())),
            ..Element::default()
        };
        for (at, run) in text.runs.iter().enumerate() {
            if run.bytes.start > done {
                spans.push(plain(done..run.bytes.start));
            }
            let mut span = plain(run.bytes.clone());
            span.label = format!("run{}", at + 1);
            span.css = difference(&base, &style::typography(&run.style));
            if let Some(color) = run.fills.as_deref().and_then(crate::page::solid) {
                span.css.push(("color", crate::ascii::hex(color)));
            }
            spans.push(span);
            done = run.bytes.end;
        }
        if done < text.chars.len() {
            spans.push(plain(done..text.chars.len()));
        }
        spans
    }

    fn icon(&mut self, layer: &Layer, parent: Parent) -> Element {
        let mut element = self.leaf("svg", layer, parent);
        element.label = camel(&layer.name, "icon");
        // A drawing has no content to take a size from.
        for (axis, (side, length)) in [("width", layer.w), ("height", layer.h)].into_iter().enumerate() {
            if layer.sizing[axis] == Sizing::Hug {
                element.css.push((side, px(length)));
            }
        }
        let drawing = self.drawing(layer);
        if let Some(color) = &drawing.color {
            element.css.push(("color", color.clone()));
        }
        // A frame behind the shapes is the element's own background.
        if layer.kind != Kind::Vector {
            style::paint(self.sheet, layer, None, &mut element.css);
            if layer.clips && overflows(layer) {
                element.css.push(("overflow", "hidden".into()));
            }
        }
        element.drawing = Some(drawing);
        element
    }

    fn picture(&self, layer: &Layer, parent: Parent) -> Element {
        let video = layer.fills.iter().rev().find_map(|paint| if let Paint::Image { video, .. } = paint.plain() { Some(*video) } else { None }) == Some(true);
        let mut element = self.leaf(if video { "video" } else { "img" }, layer, parent);
        if let Some(hash) = image(layer) {
            element.attributes = vec![("src", style::asset(hash)), (if video { "aria-label" } else { "alt" }, layer.name.clone())];
            if video {
                element.attributes.extend(["autoPlay", "muted", "loop", "playsInline"].map(|flag| (flag, String::new())));
            }
        }
        element.css.push(("object-fit", "cover".into()));
        let mut paint = Css::new();
        style::paint(self.sheet, layer, None, &mut paint);
        if self.whole && !video {
            // A use may show another image, which only CSS can set from outside.
            element.css.extend(image(layer).map(|hash| ("content", format!("url(\"./{}\")", style::asset(hash)))));
        } else {
            paint.retain(|(property, _)| *property != "background");
        }
        element.css.extend(paint);
        element
    }

    fn tag_of(&self, layer: &Layer) -> &'static str {
        let several = layer.children.len() > 1;
        if !self.interactive && layer.h <= 96.0 && says(&layer.name, &BUTTON) && !holds_button(layer) {
            "button"
        } else if self.interactive {
            "span"
        } else if several && says(&layer.name, &NAV) {
            "nav"
        } else if several && says(&layer.name, &HEADER) {
            "header"
        } else if several && says(&layer.name, &FOOTER) {
            "footer"
        } else {
            "div"
        }
    }

    /// Which children of a layer are shown, and how they are laid out.
    fn arrangement<'l>(&self, layer: &'l Layer) -> Arrangement<'l> {
        let mut children: Vec<(String, &Layer)> = keyed(layer)
            .filter(|(segment, child)| {
                let mut key = self.key.clone();
                key.push(segment.clone());
                child.visible || self.units.list[self.unit].binding(&key, Field::Visible).is_some()
            })
            .collect();
        // Masks cut their siblings; CSS has no counterpart that keeps the markup, so they go.
        children.retain(|(_, child)| !child.mask);
        // A rectangle drawn behind everything is the container's own background, unless a use may
        // give it a shader.
        let given = |segment: &String| self.shader_prop(&[&self.key[..], std::slice::from_ref(segment)].concat()).is_some();
        let backdrop = match children.first() {
            Some((segment, first)) if layer.fills.is_empty() && layer.stroke.is_none() && first.visible && covers(first, layer) && !given(segment) => {
                let first = *first;
                children.remove(0);
                Some(first)
            }
            _ => None,
        };

        let flow = match layer.layout {
            None if !children.is_empty() && children.iter().all(|(_, c)| c.rotation.abs() < 0.01) => {
                let rects: Vec<Rect> = children.iter().map(|(_, c)| Rect { x: c.x, y: c.y, w: c.w, h: c.h }).collect();
                layout::infer((layer.w, layer.h), &rects)
            }
            _ => None,
        };
        let container = match (&layer.layout, &flow) {
            (Some(auto), _) => Some(Container {
                column: auto.column,
                wrap: auto.wrap,
                gap: auto.gap,
                cross_gap: auto.cross_gap,
                padding: auto.padding,
                justify: auto.justify,
                align: auto.align,
            }),
            (None, flow) => flow.as_ref().map(Container::from_flow),
        };
        let inner = match &container {
            Some(container) => Parent::Flex { column: container.column },
            None => Parent::Absolute,
        };

        Arrangement { children, backdrop, flow, container, inner }
    }

    /// Where a child of a layer sits: its own position when it is free of the flow.
    fn within(&self, parent: &Layer, child: &Layer) -> Parent {
        if child.absolute && parent.layout.is_some() { Parent::Absolute } else { self.arrangement(parent).inner }
    }

    fn container(&mut self, layer: &Layer, parent: Parent) -> Element {
        let tag = self.tag_of(layer);
        let mut element = Element { tag, label: camel(&layer.name, tag), ..Element::default() };
        let was_interactive = self.interactive;
        self.interactive |= tag == "button";
        let around = self.definite;
        self.definite = std::array::from_fn(|axis| match layer.sizing[axis] {
            Sizing::Fixed => true,
            Sizing::Fill => around[axis],
            Sizing::Hug => false,
        });

        let Arrangement { mut children, backdrop, flow, mut container, inner } = self.arrangement(layer);

        style::size(layer, parent, &mut element.css);
        let [top, right, bottom, left] = container.as_ref().map_or([0.0; 4], |c| c.padding);
        element.floor = [left + right, top + bottom];
        let painted = backdrop.unwrap_or(layer);
        let mut paint = Css::new();
        style::paint(self.sheet, painted, container.as_mut().map(|c| &mut c.padding), &mut paint);
        if let Some(container) = &container {
            let hugs = matches!(parent, Parent::None) && layer.sizing[0] == Sizing::Hug;
            container.css(self.sheet, layer, hugs, &mut element.css);
        }
        element.css.extend(paint);
        if layer.clips && overflows(layer) {
            element.css.push(("overflow", "hidden".into()));
        }
        style::placement(layer, &mut element.css);

        if let Some(flow) = &flow {
            children = flow.order.iter().map(|&at| children[at].clone()).collect();
        }
        let mut positioned = false;
        let mut lowered_children = Vec::new();
        let modes: Vec<(usize, String)> = children.iter().enumerate().filter_map(|(at, (_, child))| Some((at, child.mode.clone()?))).collect();
        for (at, (segment, child)) in children.into_iter().enumerate() {
            let free = child.absolute && layer.layout.is_some();
            let within = if free { Parent::Absolute } else { inner };
            self.key.push(segment);
            let mut lowered = self.lower(child, within);
            stretch(layer, self.definite, child, &mut lowered);
            self.key.pop();
            positioned |= matches!(within, Parent::Absolute);
            if let Some(flow) = &flow
                && let Some(&extra) = at.checked_sub(1).and_then(|before| flow.extra.get(before))
                && extra > 0.0
            {
                let side = if flow.column { "margin-top" } else { "margin-left" };
                match lowered.css.iter_mut().find(|(property, _)| *property == side) {
                    Some((_, room)) => *room = px(extra + room.trim_end_matches("px").parse::<f32>().unwrap_or(0.0)),
                    None => lowered.css.push((side, px(extra))),
                }
            }
            lowered_children.push((child, lowered));
        }
        if let Parent::Flex { column } = inner {
            keep_sizes(layer, column, &mut lowered_children);
            share_evenly(column, &mut lowered_children);
        }
        element.children = lowered_children.into_iter().map(|(_, lowered)| lowered).collect();
        if positioned && !element.css.iter().any(|(property, _)| *property == "position") {
            element.css.push(("position", "relative".into()));
        }
        self.interactive = was_interactive;
        self.definite = around;
        if self.whole {
            return element;
        }
        for (at, mode) in modes {
            let used = std::mem::take(&mut element.children[at]);
            if used.call.is_none() {
                element.children[at] = used;
                continue;
            }
            let attributes = vec![("data-theme", crate::tokens::slug(&mode))];
            element.children[at] = Element { tag: "div", label: "theme".into(), css: vec![("display", "contents".into())], attributes, children: vec![used], ..Element::default() };
        }
        self.listify(&mut element);
        if tag == "button" {
            element.attributes.push(("type", "button".into()));
            if !has_words(&element) {
                let name = layer.name.rsplit('/').next().unwrap_or(&layer.name).trim();
                element.attributes.push(("aria-label", name.to_owned()));
            }
        }
        element
    }

    /// Repeated uses of one component are a list.
    fn listify(&self, element: &mut Element) {
        let first = element.children.first().and_then(|child| child.call.as_ref()).map(|call| call.unit);
        let repeated = element.children.len() > 1 && first.is_some() && element.children.iter().all(|c| c.call.as_ref().map(|call| call.unit) == first);
        if !repeated || !matches!(element.tag, "div" | "nav") {
            return;
        }
        // The item is only markup: the use inside it is what the list lays out.
        let items = std::mem::take(&mut element.children).into_iter().map(|mut child| {
            let when = child.when.take();
            Element { tag: "li", label: "item".into(), css: vec![("display", "contents".into())], when, children: vec![child], ..Element::default() }
        });
        let items: Vec<Element> = items.collect();
        if element.tag == "nav" {
            let list = Element { tag: "ul", label: "list".into(), css: vec![("display", "contents".into())], children: items, ..Element::default() };
            element.children = vec![list];
        } else {
            element.tag = "ul";
            element.children = items;
        }
    }

    /// The values an instance gives the component it shows.
    fn arguments(&mut self, layer: &Layer, unit: usize, variant: usize) -> Vec<(String, Arg)> {
        let units = self.units;
        let (own, target) = (&units.list[self.unit], &units.list[unit]);
        let shown = &target.variants[variant];
        let mut args = Vec::new();
        for (at, axis) in target.axes.iter().enumerate() {
            let value = shown.values.get(at).map_or("", String::as_str);
            if super::react::is_state_axis(axis) {
                if crate::tokens::slug(value) == "disabled" {
                    args.push(("disabled".into(), Arg::Flag(Content::Literal("true".into()))));
                }
            } else if target.variants.first().and_then(|v| v.values.get(at)).is_some_and(|first| first != value) {
                args.push((camel(&axis.name, "variant"), Arg::Choice(value.to_owned())));
            }
        }
        let mut wanted: Vec<(Key, Field)> = changes(layer, &shown.root).into_iter().map(|c| (c.key, c.field)).collect();
        wanted.extend(own.bound_under(&self.key));
        wanted.sort();
        wanted.dedup();
        for (rest, field) in wanted {
            let Some(prop) = target.binding(&rest, field).map(|p| &target.props[p]) else { continue };
            let Some(theirs) = mirrored(layer, &shown.root, &rest) else { continue };
            let mut key = self.key.clone();
            key.extend(rest.iter().cloned());
            let passed = own.binding(&key, field).map(|p| &own.props[p]);
            let changed = at(&shown.root, &rest).is_none_or(|original| match field {
                Field::Component => replaced(theirs, original),
                Field::Shader => shaders::shown(original) != shaders::shown(theirs),
                _ => value(original, field) != value(theirs, field),
            });
            let arg = match (field, passed) {
                (Field::Component, Some(passed)) => Arg::Pass(passed.name.clone()),
                (Field::Component, None) => {
                    let outer = std::mem::replace(&mut self.key, key);
                    // It takes the place of what the slot shows, so it sits where that sits.
                    let parent = mirrored(layer, &shown.root, &rest[..rest.len().saturating_sub(1)]);
                    let node = self.lower(theirs, parent.map_or(Parent::None, |parent| self.within(parent, theirs)));
                    self.key = outer;
                    Arg::Node(Box::new(node))
                }
                (Field::Shader, passed) => match (changed, passed) {
                    (true, passed) => Arg::Look { look: shaders::look(self.sheet, theirs), prop: passed.map(|prop| prop.name.clone()) },
                    (false, Some(passed)) => Arg::Pass(passed.name.clone()),
                    (false, None) => continue,
                },
                (_, passed) => {
                    let literal = value(theirs, field).unwrap_or_default();
                    let content = match passed {
                        Some(passed) => {
                            let fallback = (passed.default.as_ref() != Some(&literal) || changed).then_some(literal.clone());
                            let fallback = fallback.filter(|own| passed.default.as_ref() != Some(own));
                            Content::Prop { name: passed.name.clone(), fallback }
                        }
                        None if changed => Content::Literal(literal),
                        None => continue,
                    };
                    if field == Field::Text { Arg::Text(content) } else { Arg::Flag(content) }
                }
            };
            args.push((prop.name.clone(), arg));
        }
        args
    }

    /// A use of a component as the layers it shows, in that component's own terms.
    fn opened(&mut self, layer: &Layer, parent: Parent, unit: usize, variant: usize) -> Element {
        let icon = self.units.list[unit].drawn(variant);
        let outer = (self.unit, std::mem::take(&mut self.key), self.interactive);
        (self.unit, self.interactive) = (unit, false);
        // An icon is a drawing at any size it is used in.
        let mut element = if icon { self.icon(layer, parent) } else { self.still(layer, parent) };
        self.enliven(layer, &mut element);
        (self.unit, self.key, self.interactive) = outer;
        element.call = Some(Call { unit, args: Vec::new() });
        element
    }

    fn call(&mut self, layer: &Layer, parent: Parent, unit: usize, variant: usize) -> Element {
        let units = self.units;
        let target = &units.list[unit];
        let component = &target.variants[variant].root;
        let mut element = Element { label: camel(&layer.name, &camel(&target.name, "part")), ..Element::default() };
        element.call = Some(Call { unit, args: self.arguments(layer, unit, variant) });

        // The use and the component are lowered alike, so what differs is all the use has to say.
        self.whole = true;
        let mut theirs = self.opened(component, Parent::None, unit, variant);
        let ours = self.opened(layer, parent, unit, variant);
        self.whole = false;
        element.floor = ours.floor;
        if !matches!(parent, Parent::None) {
            // Whatever sits in a container is a block to it.
            theirs.css.iter_mut().filter(|d| d.1 == "inline-flex").for_each(|d| "flex".clone_into(&mut d.1));
        }
        let mut changed = HashMap::new();
        let mut notes = BTreeSet::new();
        restyles((component, &theirs), (layer, &ours), &mut Vec::new(), &mut changed, &mut notes);
        (element.css, element.under) = changed.remove(&Key::new()).unwrap_or_default();
        self.restyled.extend(changed.iter().filter(|(_, (css, _))| !css.is_empty()).map(|(key, _)| (unit, key.clone())));

        let mut hooked = Vec::new();
        hooks(units, unit, component, &mut Vec::new(), &mut hooked, 0);
        let ways: HashMap<Key, String> = hooked.iter().cloned().collect();
        let part = |(key, selector)| {
            let (css, under) = changed.remove(&key).unwrap_or_default();
            let hosts = host_ways(layer, component, &key, &ways);
            Part { selector, css, under, hosts }
        };
        notes.extend(ours.note);
        for change in changes(layer, component).iter().filter(|change| change.field == Field::Shader && target.binding(&change.key, Field::Shader).is_none()) {
            let (name, Some(shader)) = (&change.layer.name, shaders::shown(change.layer)) else { continue };
            if !notes.iter().any(|note| note.starts_with(&format!("{name}: its shader ("))) {
                notes.insert(format!("{name}: a copy of {} gives it a shader ({}), and no canvas fits in the drawing or picture it is there. The copy is here without it.", target.name, shader.name));
            }
        }
        element.note = notes.into_iter().collect();
        element.parts = hooked.into_iter().map(part).collect();
        element
    }
}

/// What a copy declares otherwise than its component, and what the component declares, for each
/// layer they share; and what the code cannot say of the copy that it does not of the component.
fn restyles(theirs: (&Layer, &Element), ours: (&Layer, &Element), key: &mut Key, out: &mut HashMap<Key, (Css, Css)>, notes: &mut BTreeSet<String>) {
    let (component, before) = theirs;
    let (copy, after) = ours;
    // An image is its element's content, and a background on any other.
    let foreign: &[&str] = if before.tag == "img" { &["background"] } else { &["content", "object-fit"] };
    let own = |css: &Css| css.iter().filter(|(property, _)| !foreign.contains(property)).cloned().collect::<Css>();
    let (under, css) = (own(&before.css), own(&after.css));
    let mut changed = difference(&under, &css);
    if !key.is_empty() {
        motion::restate(&mut changed, &css);
    }
    out.insert(key.clone(), (changed, under));
    notes.extend(after.note.iter().filter(|note| !before.note.contains(note)).cloned());
    let canvas = |element: &Element| element.children.iter().find(|child| child.tag == "canvas").map(|canvas| canvas.css.clone());
    if let (Some(theirs), Some(ours)) = (canvas(before), canvas(after))
        && theirs != ours
        && shaders::shown(copy).is_some()
    {
        notes.insert(format!("{}: a copy changes its border or its corners, and the canvas of its shader keeps the place it has in the component.", copy.name));
    }
    for (segment, child) in keyed(component) {
        let Some(shown) = copy.children.iter().find(|c| c.guid == child.guid) else { continue };
        // What takes its place is passed as a prop, with styles of its own; what is hidden has none.
        if replaced(shown, child) || !shown.visible {
            continue;
        }
        let find = |element: &Element| element.children.iter().position(|e| e.guid == child.guid);
        let (Some(a), Some(b)) = (find(before), find(after)) else { continue };
        key.push(segment);
        restyles((child, &before.children[a]), (shown, &after.children[b]), key, out, notes);
        key.pop();
    }
}

/// The way from the use of a component to what a layer inside it goes along with, in a group.
fn host_ways(copy: &Layer, component: &Layer, key: &Key, ways: &HashMap<Key, String>) -> [Option<String>; 2] {
    let hosts = mirrored(copy, component, key).map_or([None; 2], |layer| layer.hosts);
    hosts.map(|host| {
        let above = (0..key.len()).rev().find(|&many| mirrored(copy, component, &key[..many]).is_some_and(|around| Some(around.guid) == host));
        // With no hook of its own, any that holds the layer and has the pointer will do.
        host.map(|_| above.map_or_else(String::new, |many| if many == 0 { String::new() } else { ways.get(&key[..many]).cloned().unwrap_or_else(|| "*".into()) }))
    })
}

/// Every hook reachable from a component's root: its key, and the selector that walks to it.
fn hooks(units: &Units, unit: usize, layer: &Layer, key: &mut Key, out: &mut Vec<(Key, String)>, depth: usize) {
    if depth > 32 {
        return;
    }
    for (segment, child) in keyed(layer) {
        key.push(segment);
        let own = units.list[unit].parts.get(key).map(|name| format!("[data-part=\"{name}\"]"));
        out.extend(own.iter().map(|own| (key.clone(), own.clone())));
        match units.target(child).filter(|&(target, _)| target != unit) {
            Some((target, variant)) => {
                let mut inner = Vec::new();
                hooks(units, target, &units.list[target].variants[variant].root, &mut Vec::new(), &mut inner, depth + 1);
                // What is inside another component is reached through the hook on its use.
                if let Some(own) = &own {
                    out.extend(inner.into_iter().map(|(rest, chain)| (key.iter().cloned().chain(rest).collect(), format!("{own} {chain}"))));
                }
            }
            None => hooks(units, unit, child, key, out, depth + 1),
        }
        key.pop();
    }
}

fn tag_label(tag: &str) -> String {
    match tag {
        "h1" | "h2" | "h3" => "title".into(),
        _ => "label".into(),
    }
}
