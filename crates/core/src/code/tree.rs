//! A component's layers as an owned tree. `page::Node` shares names through `Rc`, so it cannot
//! cross threads; this copy can, and every later stage reads only this.

use open_pencil_fig::index::GuidMap;

use crate::page::{Effect, Kind, Layout, Node, Page, Paint, Shape, Sizing, Stroke, Text};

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

fn layer(page: &Page, at: u32) -> Layer {
    let node: &Node = &page.nodes[at as usize];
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
        fills: node.fills.clone(),
        stroke: node.stroke.clone(),
        effects: node.effects.clone(),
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
        children: page.children(at).map(|child| layer(page, child)).collect(),
    }
}

/// The subtrees of a page rooted at the wanted records.
pub fn detach(page: &Page, wanted: &[u64]) -> Vec<(u64, Layer)> {
    let at: GuidMap<u64, u32> = (0u32..).zip(&page.nodes).filter(|(_, node)| !node.inside).map(|(at, node)| (node.guid, at)).collect();
    let read = |&n: &u32| {
        let mut root = layer(page, n);
        // A screen is seen in the mode of what it is in; a component takes that of its place.
        if root.mode.is_none() && root.kind != Kind::Component {
            root.mode = page.ancestry(n).iter().rev().find_map(|&above| page.nodes[above as usize].mode.clone());
        }
        root
    };
    wanted.iter().filter_map(|guid| at.get(guid).map(|n| (*guid, read(n)))).collect()
}
