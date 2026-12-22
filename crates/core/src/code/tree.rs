//! A component's layers as an owned tree. `page::Node` shares names through `Rc`, so it cannot
//! cross threads; this copy can, and every later stage reads only this.

use std::sync::Arc;

use open_pencil_fig::index::GuidMap;
use open_pencil_scene_graph::Variables;

use crate::acts::{Act, Acts, On};
use crate::page::{Blend, Effect, Kind, Layout, Node, Page, Paint, Shape, Sizing, Stroke, Text};
use crate::shader::Shader;

#[derive(Debug, Clone)]
pub struct Layer {
    pub guid: u64,
    pub kind: Kind,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    /// In the parent's space.
    pub x: f32,
    pub y: f32,
    /// Degrees, clockwise.
    pub rotation: f32,
    /// From its own space to its parent's.
    pub local: kurbo::Affine,
    pub w: f32,
    pub h: f32,
    pub clips: bool,
    pub mask: bool,
    pub radii: [f32; 4],
    pub fills: Vec<Paint>,
    pub stroke: Option<Box<Stroke>>,
    pub effects: Vec<Effect>,
    pub blend: Blend,
    /// What it does, a stand-in for each token among its colors: see [`Tokens`].
    pub acts: Vec<Act>,
    /// The layer around it that a hover and a press of a group go along with.
    pub hosts: [Option<u64>; 2],
    /// A program that draws it again from what it looks like.
    pub filter: Option<Arc<Shader>>,
    pub layout: Option<Box<Layout>>,
    pub sizing: [Sizing; 2],
    pub absolute: bool,
    pub text: Option<Box<Text>>,
    /// Filled outlines and outlined strokes.
    pub fill_shapes: Vec<Shape>,
    pub stroke_shapes: Vec<Shape>,
    pub line: Option<kurbo::BezPath>,
    /// The component an instance shows.
    pub component: u64,
    pub vars: Vec<(&'static str, String)>,
    /// The mode of the variables it sets.
    pub mode: Option<String>,
    pub children: Vec<Layer>,
}

impl Layer {
    pub fn var(&self, property: &str) -> Option<&str> {
        self.vars.iter().find(|(name, _)| *name == property).map(|(_, var)| var.as_str())
    }
}

/// Acts and shaders know colors and no tokens. While they are read each token goes as a color of
/// its own that no design has, and is a token again when it is written.
pub struct Tokens {
    /// The names, a longer one before one it starts with.
    names: Vec<String>,
}

impl Tokens {
    pub fn new(variables: &Variables) -> Self {
        let mut names: Vec<String> = variables.variables().filter(|variable| !variable.deleted && !variable.name.is_empty()).map(|variable| variable.name.clone()).collect();
        names.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        names.dedup();
        Self { names }
    }

    /// Each name with its stand-in, as `ascii::hex` writes it.
    pub fn stands(&self) -> impl Iterator<Item = (&str, String)> {
        self.names.iter().enumerate().map(|(at, name)| (name.as_str(), stand(at)))
    }

    /// A text with a color in the place of every token it names.
    fn stood(&self, text: &str) -> String {
        let (mut made, mut rest) = (String::with_capacity(text.len()), text);
        while let Some(at) = rest.find('$') {
            let after = &rest[at + 1..];
            made.push_str(&rest[..at]);
            let Some((found, name)) = self.names.iter().enumerate().find(|(_, name)| after.starts_with(name.as_str())) else {
                made.push('$');
                rest = after;
                continue;
            };
            made.push_str(&stand(found));
            rest = &after[name.len()..];
        }
        made.push_str(rest);
        // One whose variable is gone is the gray that the viewer shows.
        crate::acts::colored(&made, |_| None)
    }
}

/// Hardly there: 1 in 255 of a pink.
fn stand(at: usize) -> String {
    format!("#{:06x}01", (0xfa_0000 + at) & 0xff_ffff)
}

/// What a layer does itself; its children come in one by one where that is what it says.
fn acts(said: &[(&'static str, String)], led: Option<Act>) -> Vec<Act> {
    let mut acts = Acts::of(said).map_or_else(Vec::new, |acts| acts.0);
    acts.retain(|act| act.stagger.is_none());
    if !acts.iter().any(|act| act.on == On::Enter) {
        acts.extend(led);
    }
    acts.sort_by_key(|act| On::ALL.iter().position(|on| *on == act.on));
    acts
}

fn layer(page: &Page, at: u32, tokens: &Tokens, led: Option<Act>) -> Layer {
    let node: &Node = &page.nodes[at as usize];
    let said: Vec<(&'static str, String)> = node.said.iter().map(|(key, text)| (*key, tokens.stood(text))).collect();
    let shader = said.iter().find(|(key, _)| *key == "shader").and_then(|(_, text)| Shader::saved(text).ok()).map(Arc::new);
    let leads = Acts::of(&said).and_then(|acts| acts.on(On::Enter).filter(|act| act.stagger.is_some()).cloned());
    let mut nth = 0;
    let children = page.children(at).map(|child| {
        let inside = &page.nodes[child as usize];
        let led = leads.as_ref().map(|lead| Act { delay: lead.delay + lead.stagger.unwrap_or(0.0) * nth as f32, stagger: None, ..lead.clone() });
        nth += usize::from(inside.visible && !inside.mask);
        layer(page, child, tokens, led)
    });
    let children = children.collect();
    let acts = acts(&said, led);
    let hosts = [On::Hover, On::Press].map(|on| acts.iter().any(|act| act.on == on && act.group).then(|| page.nodes[crate::rig::host(page, at) as usize].guid));
    let [a, b, ..] = node.local.as_coeffs();
    #[expect(clippy::cast_possible_truncation, reason = "an angle in degrees")]
    let rotation = b.atan2(a).to_degrees() as f32;
    let geometry = node.geometry.as_deref();
    Layer {
        guid: node.guid,
        kind: node.kind,
        name: node.name.clone(),
        visible: node.visible,
        opacity: node.opacity,
        x: node.x(),
        y: node.y(),
        rotation,
        local: node.local,
        w: node.w,
        h: node.h,
        clips: node.clips,
        mask: node.mask,
        radii: node.radii,
        fills: node.fills.iter().map(|paint| if let (Paint::Shader(_), Some(shader)) = (paint, &shader) { Paint::Shader(Arc::clone(shader)) } else { paint.clone() }).collect(),
        stroke: node.stroke.clone(),
        effects: node.effects.clone(),
        blend: node.blend,
        acts,
        hosts,
        filter: node.filter.clone(),
        layout: node.layout.clone(),
        sizing: node.sizing,
        absolute: node.absolute,
        text: node.text.clone(),
        fill_shapes: geometry.map_or_else(Vec::new, |g| g.fills.clone()),
        stroke_shapes: geometry.map_or_else(Vec::new, |g| g.stroked.clone()),
        line: geometry.and_then(|g| g.line.clone()),
        component: node.component,
        vars: node.vars.iter().map(|(property, name)| (*property, name.to_string())).collect(),
        mode: node.mode.clone(),
        children,
    }
}

/// The subtrees of a page rooted at the wanted records.
pub fn detach(page: &Page, wanted: &[u64], tokens: &Tokens) -> Vec<(u64, Layer)> {
    let at: GuidMap<u64, u32> = (0u32..).zip(&page.nodes).filter(|(_, node)| !node.inside).map(|(at, node)| (node.guid, at)).collect();
    let read = |&n: &u32| {
        let mut root = layer(page, n, tokens, None);
        // A screen is seen in the mode of what it is in; a component takes that of its place.
        if root.mode.is_none() && root.kind != Kind::Component {
            root.mode = page.ancestry(n).iter().rev().find_map(|&above| page.nodes[above as usize].mode.clone());
        }
        root
    };
    wanted.iter().filter_map(|guid| at.get(guid).map(|n| (*guid, read(n)))).collect()
}
