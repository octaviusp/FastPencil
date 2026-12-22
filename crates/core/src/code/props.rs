//! What a component must take as props: the properties it declares, and every text, visibility,
//! swap, and shader an instance of it changes without one. An override with no property would otherwise be
//! lost the moment the instance becomes `<Component />`, so it is promoted to a prop.

use std::collections::{BTreeMap, HashMap};

use open_pencil_fig::index::GuidMap;

use super::element::image;
use super::names::{Unique, camel, pascal};
use super::shaders;
use super::svg::is_icon;
use super::tree::Layer;
use crate::components::Axis;
use crate::page::Kind;

/// Which field of a layer a prop sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Text,
    Visible,
    Component,
    /// The program that paints it, with its colors and numbers.
    Shader,
}

/// A layer's place in its component: child names from the root, repeats numbered. Names rather
/// than ids, so the variants of a set share their props.
pub type Key = Vec<String>;

#[derive(Debug, Clone)]
pub struct Prop {
    pub name: String,
    pub field: Field,
    /// The value every variant shows there; none where they differ or the value is an element.
    pub default: Option<String>,
}

pub struct Variant {
    pub guid: u64,
    pub values: Vec<String>,
    pub root: Layer,
}

/// One component to generate.
pub struct Unit {
    pub name: String,
    pub axes: Vec<Axis>,
    pub variants: Vec<Variant>,
    /// Layer records bound to declared properties, as `(field, definition)`.
    pub refs: GuidMap<u64, Vec<(Field, u64)>>,
    /// The declared properties' names, by definition.
    pub declared: GuidMap<u64, String>,
    pub props: Vec<Prop>,
    bindings: HashMap<(Key, Field), usize>,
    /// The layers instances restyle, and the hook each carries for the caller's CSS to reach.
    pub parts: BTreeMap<Key, String>,
    taken: Unique,
}

/// A layer's children with their key segments.
pub fn keyed(layer: &Layer) -> impl Iterator<Item = (String, &Layer)> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    layer.children.iter().map(move |child| {
        let count = seen.entry(&child.name).or_insert(0);
        *count += 1;
        let segment = if *count == 1 { child.name.clone() } else { format!("{}\u{1}{count}", child.name) };
        (segment, child)
    })
}

/// The value a layer shows for a field, as a prop's literal.
pub fn value(layer: &Layer, field: Field) -> Option<String> {
    match field {
        Field::Text => layer.text.as_ref().map(|text| text.chars.clone()),
        Field::Visible => Some(layer.visible.to_string()),
        Field::Component | Field::Shader => None,
    }
}

/// Whether a layer is an `<img>` or a `<video>`.
pub fn is_picture(layer: &Layer) -> bool {
    image(layer).is_some() && layer.children.is_empty() && !shaders::runs(layer)
}

pub fn at<'a>(root: &'a Layer, key: &[String]) -> Option<&'a Layer> {
    key.iter().try_fold(root, |layer, segment| keyed(layer).find(|(s, _)| s == segment).map(|(_, child)| child))
}

impl Unit {
    pub fn new(name: String, axes: Vec<Axis>, variants: Vec<Variant>) -> Self {
        let mut taken = Unique::default();
        ["className", "children"].iter().for_each(|reserved| {
            taken.take(reserved);
        });
        axes.iter().for_each(|axis| {
            taken.take(&camel(&axis.name, "variant"));
        });
        Self { name, axes, variants, refs: GuidMap::default(), declared: GuidMap::default(), props: Vec::new(), bindings: HashMap::new(), parts: BTreeMap::new(), taken }
    }

    pub fn binding(&self, key: &[String], field: Field) -> Option<usize> {
        self.bindings.get(&(key.to_vec(), field)).copied()
    }

    /// The bindings below a key, as `(rest of the key, field)`, in a stable order. The shader of a
    /// use of a component is the shader of that component's root, so it is one of them.
    pub fn bound_under(&self, prefix: &[String]) -> Vec<(Key, Field)> {
        let below = |(key, field): &(Key, Field)| (key.len() + usize::from(*field == Field::Shader) > prefix.len() && key.starts_with(prefix)).then(|| (key[prefix.len()..].to_vec(), *field));
        let mut found: Vec<(Key, Field)> = self.bindings.keys().filter_map(below).collect();
        found.sort();
        found
    }

    /// Whether a layer is one drawing: an icon with nothing in it a caller may change.
    pub fn draws(&self, key: &[String], layer: &Layer) -> bool {
        is_icon(layer) && !self.bindings.keys().any(|(bound, _)| bound.len() > key.len() && bound.starts_with(key))
    }

    /// Whether the whole of a variant is one drawing.
    pub fn drawn(&self, variant: usize) -> bool {
        self.draws(&[], &self.variants[variant].root)
    }

    /// The layer at a key in the first variant that has one.
    pub fn layer(&self, key: &[String]) -> Option<&Layer> {
        self.variants.iter().find_map(|variant| at(&variant.root, key))
    }

    /// What every variant shows at a key, if they agree.
    fn agreed(&self, key: &[String], field: Field) -> Option<String> {
        let mut values = self.variants.iter().filter_map(|variant| at(&variant.root, key)).map(|layer| value(layer, field));
        let first = values.next()??;
        values.all(|other| other.as_ref() == Some(&first)).then_some(first)
    }

    fn wanted_name(&self, key: &[String], field: Field) -> String {
        let segment = key.last().map_or("", |segment| segment.split('\u{1}').next().unwrap_or_default());
        let layer = self.layer(key);
        // Figma names a text layer after its own characters, which names no role.
        let echoes = layer.and_then(|l| l.text.as_ref()).is_some_and(|text| text.chars == segment);
        let fallback = match field {
            Field::Text => "label",
            Field::Visible => "part",
            Field::Component => "slot",
            Field::Shader if key.is_empty() => return "shader".to_owned(),
            Field::Shader => "canvas",
        };
        let base = if echoes { fallback.to_owned() } else { camel(segment, fallback) };
        match field {
            Field::Visible if !base.starts_with("show") => format!("show{}", pascal(&base)),
            Field::Shader if !base.to_lowercase().ends_with("shader") => format!("{base}Shader"),
            _ => base,
        }
    }

    fn add(&mut self, key: Key, field: Field, name: Option<String>) -> usize {
        let wanted = name.unwrap_or_else(|| self.wanted_name(&key, field));
        let name = self.taken.take(&wanted);
        let default = self.agreed(&key, field);
        self.props.push(Prop { name, field, default });
        self.bindings.insert((key, field), self.props.len() - 1);
        self.props.len() - 1
    }
}

/// Every unit, and which unit and variant each component's guid is.
pub struct Units {
    pub list: Vec<Unit>,
    pub by_variant: GuidMap<u64, (usize, usize)>,
}

/// A change an instance makes to the component it shows.
pub struct Change<'a> {
    pub key: Key,
    pub field: Field,
    /// The layer as the instance shows it.
    pub layer: &'a Layer,
}

/// Whether an instance shows something else in a layer's place: another component, or a slot
/// with other content.
pub fn replaced(ours: &Layer, theirs: &Layer) -> bool {
    match (ours.kind, theirs.kind) {
        (Kind::Instance, Kind::Instance) if ours.component != theirs.component => true,
        _ => !ours.children.iter().map(|child| child.guid).eq(theirs.children.iter().map(|child| child.guid)),
    }
}

/// Where an instance's layers differ from its component's, matched record by record.
pub fn changes<'a>(instance: &'a Layer, component: &Layer) -> Vec<Change<'a>> {
    fn walk<'a>(instance: &'a Layer, component: &Layer, key: &mut Key, out: &mut Vec<Change<'a>>) {
        if shaders::shown(instance) != shaders::shown(component) {
            out.push(Change { key: key.clone(), field: Field::Shader, layer: instance });
        }
        for (segment, theirs) in keyed(component) {
            let Some(ours) = instance.children.iter().find(|child| child.guid == theirs.guid) else { continue };
            key.push(segment);
            if ours.visible != theirs.visible {
                out.push(Change { key: key.clone(), field: Field::Visible, layer: ours });
            }
            if replaced(ours, theirs) {
                out.push(Change { key: key.clone(), field: Field::Component, layer: ours });
            } else {
                if value(ours, Field::Text) != value(theirs, Field::Text) {
                    out.push(Change { key: key.clone(), field: Field::Text, layer: ours });
                }
                walk(ours, theirs, key, out);
            }
            key.pop();
        }
    }
    let mut out = Vec::new();
    walk(instance, component, &mut Vec::new(), &mut out);
    out
}

impl Units {
    pub fn target(&self, instance: &Layer) -> Option<(usize, usize)> {
        (instance.kind == Kind::Instance).then(|| self.by_variant.get(&instance.component).copied()).flatten()
    }

    /// The first instance strictly on the way to a key, as `(its unit, variant, key length)`.
    pub fn through(&self, unit: usize, key: &[String]) -> Option<(usize, usize, usize)> {
        (1..key.len()).find_map(|cut| {
            let (target, variant) = self.target(self.list[unit].layer(&key[..cut])?)?;
            (target != unit).then_some((target, variant, cut))
        })
    }

    fn name_part(&mut self, unit: usize, key: &[String]) {
        let unit = &mut self.list[unit];
        if unit.parts.contains_key(key) {
            return;
        }
        let segment = key.last().map_or("root", |segment| segment.split('\u{1}').next().unwrap_or_default());
        // Named after its component too, so one selector cannot reach another component's layer.
        let wanted = format!("{}-{}", crate::tokens::slug(&unit.name), crate::tokens::slug(segment));
        let mut name = wanted.clone();
        for at in 2.. {
            if !unit.parts.values().any(|taken| *taken == name) {
                break;
            }
            name = format!("{wanted}-{at}");
        }
        unit.parts.insert(key.to_vec(), name);
    }

    /// Hooks a restyled layer, and every component use on the way to it, so a selector follows
    /// one path even where a component is used twice. An icon is styled as a whole.
    pub fn hook(&mut self, unit: usize, key: &[String], depth: usize) {
        match self.through(unit, key) {
            Some((target, variant, cut)) if depth < 32 => {
                self.name_part(unit, &key[..cut]);
                if !self.list[target].drawn(variant) {
                    self.hook(target, &key[cut..], depth + 1);
                }
            }
            _ => self.name_part(unit, key),
        }
    }

    /// Makes sure a unit has a prop for a layer. Where the layer is inside a nested instance, the
    /// nested component needs one too, so the value can be passed down.
    fn require(&mut self, unit: usize, key: &[String], field: Field, name: Option<String>, depth: usize) {
        if self.list[unit].binding(key, field).is_some() || self.list[unit].layer(key).is_none() || depth > 32 {
            return;
        }
        // The root of a component has a shader of its own, and its text and visibility are its use's.
        let last = key.len() + usize::from(field == Field::Shader);
        let through = (1..last).find_map(|cut| {
            let (target, _) = self.target(self.list[unit].layer(&key[..cut])?)?;
            Some((target, cut))
        });
        if let Some((target, cut)) = through {
            self.require(target, &key[cut..], field, None, depth + 1);
        }
        self.list[unit].add(key.to_vec(), field, name);
    }

    /// Binds declared properties, then promotes every override the instances make.
    pub fn resolve(&mut self) {
        for unit in 0..self.list.len() {
            let mut found = Vec::new();
            for variant in &self.list[unit].variants {
                declared_uses(&variant.root, &mut Vec::new(), &self.list[unit], &mut found);
            }
            for (key, field, name) in found {
                self.require(unit, &key, field, Some(name), 0);
            }
        }
        let mut painted = Vec::new();
        for unit in 0..self.list.len() {
            let mut needed = Vec::new();
            for variant in &self.list[unit].variants {
                self.overrides(unit, &variant.root, &mut Vec::new(), &mut needed);
            }
            // What a caller may change inside a layer decides whether it is one drawing, so shaders go last.
            let (shaders, others): (Vec<_>, Vec<_>) = needed.into_iter().partition(|(.., field)| *field == Field::Shader);
            for (target, key, field) in others {
                self.require(target, &key, field, None, 0);
            }
            painted.extend(shaders);
        }
        for (target, key, field) in painted {
            if self.paintable(target, &key, 0) {
                self.require(target, &key, field, None, 0);
            }
        }
    }

    /// Whether the element of a layer can hold a canvas: a drawing and a picture cannot.
    fn paintable(&self, unit: usize, key: &[String], depth: usize) -> bool {
        let own = &self.list[unit];
        let through = (1..=key.len()).find_map(|cut| {
            let (target, _) = self.target(own.layer(&key[..cut])?)?;
            (target != unit).then_some((target, cut))
        });
        let last = through.map_or(key.len() + 1, |(_, cut)| cut);
        let layers = || own.variants.iter().flat_map(|variant| (0..last).filter_map(|cut| Some((cut, at(&variant.root, &key[..cut])?))));
        if depth > 32 || layers().any(|(cut, layer)| own.draws(&key[..cut], layer) || is_picture(layer)) {
            return false;
        }
        through.is_none_or(|(target, cut)| self.paintable(target, &key[cut..], depth + 1))
    }

    fn overrides(&self, unit: usize, layer: &Layer, key: &mut Key, out: &mut Vec<(usize, Key, Field)>) {
        if let Some((target, variant)) = self.target(layer).filter(|&(target, _)| target != unit) {
            let component = &self.list[target].variants[variant].root;
            for change in changes(layer, component) {
                // What it puts in a slot, or in another's place, may change components too.
                if change.field == Field::Component {
                    self.overrides(unit, change.layer, key, out);
                }
                out.push((target, change.key, change.field));
            }
            return;
        }
        for (segment, child) in keyed(layer) {
            key.push(segment);
            self.overrides(unit, child, key, out);
            key.pop();
        }
    }
}

fn declared_uses(layer: &Layer, key: &mut Key, unit: &Unit, out: &mut Vec<(Key, Field, String)>) {
    for &(field, definition) in unit.refs.get(&layer.guid).into_iter().flatten() {
        if let Some(name) = unit.declared.get(&definition) {
            out.push((key.clone(), field, camel(name, "prop")));
        }
    }
    for (segment, child) in keyed(layer) {
        key.push(segment);
        declared_uses(child, key, unit, out);
        key.pop();
    }
}
