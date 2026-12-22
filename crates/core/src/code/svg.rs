//! Icons as inline SVG: a small layer made only of shapes is one drawing, not a box of boxes.

use kurbo::{Affine, BezPath, PathEl, Point, Shape as _};

use super::tree::Layer;
use crate::page::{GradientKind, Kind, Paint, Rgba, solid};
use crate::tokens::number;

/// The largest side a group of shapes may have and still be read as an icon.
const ICON_SIDE: f32 = 64.0;

fn only_shapes(layer: &Layer) -> bool {
    matches!(layer.kind, Kind::Vector | Kind::Ellipse | Kind::Rect | Kind::Group | Kind::Frame | Kind::Component)
        && layer.text.is_none()
        && layer.children.iter().all(only_shapes)
}

fn draws_vectors(layer: &Layer) -> bool {
    layer.kind == Kind::Vector || layer.children.iter().any(draws_vectors)
}

/// Nothing but vectors, however they are grouped: one drawing at any size, as a chart's ticks are.
fn only_vectors(layer: &Layer) -> bool {
    layer.kind == Kind::Vector || (!layer.children.is_empty() && layer.text.is_none() && layer.children.iter().all(only_vectors))
}

/// Whether a box inside has a look of its own, which takes an element to show.
fn holds_painted_box(layer: &Layer) -> bool {
    let shape = |child: &Layer| matches!(child.kind, Kind::Vector | Kind::Ellipse | Kind::Rect);
    let painted = |child: &Layer| !shape(child) && (!child.fills.is_empty() || child.stroke.is_some());
    layer.children.iter().filter(|child| child.visible).any(|child| painted(child) || holds_painted_box(child))
}

pub fn is_icon(layer: &Layer) -> bool {
    if holds_painted_box(layer) {
        return false;
    }
    let small = layer.w <= ICON_SIDE && layer.h <= ICON_SIDE;
    only_vectors(layer) || (small && only_shapes(layer) && draws_vectors(layer))
}

fn path_data(path: &BezPath) -> String {
    let mut data = String::new();
    let mut put = |command: char, points: &[Point]| {
        data.push(command);
        for (at, point) in points.iter().enumerate() {
            if at > 0 {
                data.push(' ');
            }
            data.push_str(&number(point.x));
            data.push(' ');
            data.push_str(&number(point.y));
        }
    };
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => put('M', &[p]),
            PathEl::LineTo(p) => put('L', &[p]),
            PathEl::QuadTo(a, p) => put('Q', &[a, p]),
            PathEl::CurveTo(a, b, p) => put('C', &[a, b, p]),
            PathEl::ClosePath => put('Z', &[]),
        }
    }
    data
}

struct Part {
    data: String,
    even_odd: bool,
    color: String,
    /// A line drawn as a stroke: its width, round caps, round joins. None fills the path.
    line: Option<(f32, bool, bool)>,
}

/// A gradient definition. Figma's matrix takes the layer's box to the gradient's unit square, so
/// its inverse is SVG's `gradientTransform`.
fn gradient(id: &str, kind: GradientKind, stops: &[(f32, Rgba)], matrix: [f32; 6], opacity: f32) -> Option<String> {
    let affine = Affine::new(matrix.map(f64::from));
    if affine.determinant().abs() < 1e-9 {
        return None;
    }
    let inverse = affine.inverse().as_coeffs().map(number).join(" ");
    let stop = |&(at, [r, g, b, a]): &(f32, Rgba)| {
        let color = crate::ascii::hex([r, g, b, a * opacity]);
        format!("<stop offset=\"{}\" stopColor=\"{color}\" />", number(f64::from(at)))
    };
    let stops: String = stops.iter().map(stop).collect();
    let (tag, shape) = match kind {
        GradientKind::Linear | GradientKind::Angular => ("linearGradient", "x1=\"0\" y1=\"0.5\" x2=\"1\" y2=\"0.5\""),
        GradientKind::Radial | GradientKind::Diamond => ("radialGradient", "cx=\"0.5\" cy=\"0.5\" r=\"0.5\""),
    };
    Some(format!("<{tag} id=\"{id}\" {shape} gradientTransform=\"matrix({inverse})\">{stops}</{tag}>"))
}

/// An image covering the layer's box, as a pattern the layer's outline is painted with.
fn pattern(id: &str, hash: &str, layer: &Layer, to_root: Affine, opacity: f32) -> String {
    let [.., x, y] = to_root.as_coeffs();
    let (w, h) = (number(f64::from(layer.w)), number(f64::from(layer.h)));
    let href = format!("{{new URL('./{}', import.meta.url).href}}", super::style::asset(hash));
    let fade = if opacity < 1.0 { format!(" opacity=\"{}\"", number(f64::from(opacity))) } else { String::new() };
    format!(
        "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{w}\" height=\"{h}\"><image href={href} width=\"{w}\" height=\"{h}\" preserveAspectRatio=\"xMidYMid slice\"{fade} /></pattern>",
        number(x),
        number(y)
    )
}

/// The gradients and images of a shape, bottom first, each as a definition and a reference.
fn textures(layer: &Layer, to_root: Affine, defs: &mut Vec<String>) -> Vec<String> {
    let base = crate::select::id(layer.guid).replace(':', "-");
    let mut references = Vec::new();
    for (at, paint) in layer.fills.iter().enumerate() {
        let id = format!("p{base}-{at}");
        let definition = match paint.plain() {
            Paint::Gradient { kind, stops, matrix, opacity } => gradient(&id, *kind, stops, *matrix, *opacity),
            Paint::Image { hash, opacity, .. } => Some(pattern(&id, hash, layer, to_root, *opacity)),
            _ => None,
        };
        if let Some(definition) = definition {
            defs.push(format!("<defs>{definition}</defs>"));
            references.push(format!("url(#{id})"));
        }
    }
    references
}

fn parts(layer: &Layer, to_root: Affine, outlined: bool, color_of: &dyn Fn(&Layer, bool) -> Option<String>, defs: &mut Vec<String>, out: &mut Vec<Part>) {
    let moved = |path: &BezPath| if outlined { path_data(&(to_root * path.clone())) } else { String::new() };
    let shape = matches!(layer.kind, Kind::Vector | Kind::Ellipse | Kind::Rect);
    // A solid color is the shape's paint; gradients and images over it are painted in turn.
    let mut fills: Vec<String> = color_of(layer, false).into_iter().collect();
    if shape {
        fills.extend(textures(layer, to_root, defs));
    }
    if !fills.is_empty() {
        let outlines: Vec<(BezPath, bool)> = if !layer.fill_shapes.is_empty() {
            layer.fill_shapes.iter().map(|shape| (shape.path.clone(), shape.even_odd)).collect()
        } else if matches!(layer.kind, Kind::Ellipse) {
            vec![(kurbo::Ellipse::from_rect(kurbo::Rect::new(0.0, 0.0, f64::from(layer.w), f64::from(layer.h))).to_path(0.05), false)]
        } else if matches!(layer.kind, Kind::Rect) {
            let rect = kurbo::Rect::new(0.0, 0.0, f64::from(layer.w), f64::from(layer.h));
            vec![(rect.to_rounded_rect(f64::from(layer.radii[0])).to_path(0.05), false)]
        } else {
            Vec::new()
        };
        for color in fills {
            out.extend(outlines.iter().map(|(path, even_odd)| Part { data: moved(path), even_odd: *even_odd, color: color.clone(), line: None }));
        }
    }
    if let (Some(color), Some(stroke)) = (color_of(layer, true), layer.stroke.as_ref()) {
        if layer.stroke_shapes.is_empty() {
            let drawn = (stroke.weights[0], stroke.round_caps, stroke.round_joins);
            out.extend(layer.line.as_ref().map(|line| Part { data: moved(line), even_odd: false, color, line: Some(drawn) }));
        } else {
            let outlined = layer.stroke_shapes.iter();
            out.extend(outlined.map(|shape| Part { data: moved(&shape.path), even_odd: shape.even_odd, color: color.clone(), line: None }));
        }
    }
    for child in layer.children.iter().filter(|child| child.visible && child.opacity > 0.0) {
        parts(child, to_root * child.local, outlined, color_of, defs, out);
    }
}

#[derive(Debug, Clone)]
pub struct Drawing {
    pub view_box: String,
    /// The `<defs>` and `<path>` elements inside the `<svg>`.
    pub paths: Vec<String>,
    /// The single color drawn, to set on the element; the paths then say `currentColor`.
    pub color: Option<String>,
}

/// The drawing of an icon, spelled as JSX. `css` turns a layer's color into CSS, a token where
/// one is bound. Without outlines it still tells the color, at a fraction of the cost.
pub fn drawing(root: &Layer, outlined: bool, css: &dyn Fn(&Layer, &str, Rgba) -> String) -> Drawing {
    let color_of = |layer: &Layer, stroke: bool| {
        if stroke {
            let paint = layer.stroke.as_ref().and_then(|s| solid(&s.paints))?;
            return Some(css(layer, "stroke", paint));
        }
        // A frame's own fill is its background, which the element's CSS draws.
        let shape = matches!(layer.kind, Kind::Vector | Kind::Ellipse | Kind::Rect);
        // No program runs inside a drawing: its first color stands for it.
        let shaded = || layer.fills.iter().rev().find_map(|paint| if let Paint::Shader(shader) = paint.plain() { shader.colors.first().copied() } else { None });
        shape.then(|| solid(&layer.fills).or_else(shaded)).flatten().map(|color| css(layer, "fill", color))
    };
    let (mut defs, mut found) = (Vec::new(), Vec::new());
    parts(root, Affine::IDENTITY, outlined, &color_of, &mut defs, &mut found);
    let one = |first: &&Part| !first.color.starts_with("url(") && found.iter().all(|part| part.color == first.color);
    let single = found.first().filter(one).map(|first| first.color.clone());
    let drawn = found
        .iter()
        .map(|part| {
            let color = if single.is_some() { "currentColor" } else { &part.color };
            match part.line {
                Some((width, caps, joins)) => {
                    let mut attributes = format!("strokeWidth=\"{}\"", number(f64::from(width)));
                    if caps {
                        attributes.push_str(" strokeLinecap=\"round\"");
                    }
                    if joins {
                        attributes.push_str(" strokeLinejoin=\"round\"");
                    }
                    format!("<path d=\"{}\" fill=\"none\" stroke=\"{color}\" {attributes} />", part.data)
                }
                None => {
                    let rule = if part.even_odd { " fillRule=\"evenodd\"" } else { "" };
                    format!("<path d=\"{}\" fill=\"{color}\"{rule} />", part.data)
                }
            }
        })
        .collect::<Vec<String>>();
    defs.extend(drawn);
    let paths = defs;
    Drawing { view_box: format!("0 0 {} {}", number(f64::from(root.w)), number(f64::from(root.h))), paths, color: single }
}
