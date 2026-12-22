//! Gradients and piled fills as CSS backgrounds, each where FastPencil draws it: the matrix of a
//! gradient says it whole, and CSS says the same by an angle, a center and the places of its stops.

use kurbo::{Affine, Point, Vec2};

use super::style::{Css, Sheet, asset, px};
use crate::page::{Blend, Fit, GradientKind, Paint, Rgba};
use crate::tokens::number;

type Stops = [(f32, Rgba)];

/// The stops, each at `from + place * by`: CSS may count along another length than the format.
fn stops(sheet: &Sheet, stops: &Stops, opacity: f32, from: f64, by: f64) -> String {
    let stop = |&(at, [r, g, b, a]): &(f32, Rgba)| format!("{} {}%", sheet.hex([r, g, b, a * opacity]), number((from + f64::from(at) * by) * 100.0));
    stops.iter().map(stop).collect::<Vec<_>>().join(", ")
}

/// Degrees, whole where they are but for what the format rounds.
fn degrees(angle: f64) -> String {
    let angle = angle.rem_euclid(360.0);
    let whole = angle.round();
    number(if (angle - whole).abs() < 0.02 { whole % 360.0 } else { angle })
}

fn percents(at: Vec2) -> String {
    format!("{}% {}%", number(at.x * 100.0), number(at.y * 100.0))
}

/// A gradient that goes from 0 to 1 as `along · p + start` does, for a point `p` of a box in
/// pixels. CSS runs its own from corner to corner through the middle, so the places move.
fn linear(sheet: &Sheet, list: &Stops, opacity: f32, along: Vec2, start: f64, size: Vec2) -> String {
    let steep = along.hypot().max(1e-9);
    let way = along / steep;
    let long = (size.x * way.x).abs() + (size.y * way.y).abs();
    let by = 1.0 / (steep * long);
    let from = 0.5 - (start / steep + size.dot(way) / 2.0) / long;
    let (from, by) = if from.abs() < 1e-3 && (by - 1.0).abs() < 1e-3 { (0.0, 1.0) } else { (from, by) };
    format!("linear-gradient({}deg, {})", degrees(way.x.atan2(-way.y).to_degrees()), stops(sheet, list, opacity, from, by))
}

/// A diamond is four straight gradients that meet at its center, one to each corner.
fn diamond(sheet: &Sheet, list: &Stops, opacity: f32, center: Vec2, reach: Vec2, size: Vec2) -> Vec<String> {
    let middle = Vec2::new(center.x.clamp(0.0, 1.0), center.y.clamp(0.0, 1.0));
    let quarter = |right: bool, down: bool| {
        let share = Vec2::new(if right { 1.0 - middle.x } else { middle.x }, if down { 1.0 - middle.y } else { middle.y });
        let own = Vec2::new(size.x * share.x, size.y * share.y);
        if own.x < 0.01 || own.y < 0.01 {
            return None;
        }
        let corner = Vec2::new(if right { size.x - own.x } else { 0.0 }, if down { size.y - own.y } else { 0.0 });
        let along = Vec2::new(if right { 1.0 } else { -1.0 } / reach.x, if down { 1.0 } else { -1.0 } / reach.y);
        let start = (corner - Vec2::new(size.x * center.x, size.y * center.y)).dot(along);
        let place = format!("{} {}", if right { "100%" } else { "0" }, if down { "100%" } else { "0" });
        Some(format!("{} {place} / {} no-repeat", linear(sheet, list, opacity, along, start, own), percents(share)))
    };
    [(true, true), (false, true), (false, false), (true, false)].into_iter().filter_map(|(right, down)| quarter(right, down)).collect()
}

fn gradient(sheet: &Sheet, kind: GradientKind, list: &Stops, matrix: [f32; 6], opacity: f32, size: Vec2) -> Vec<String> {
    let matrix = Affine::new(matrix.map(f64::from));
    let plain = |from: f64| stops(sheet, list, opacity, from, 1.0);
    if matrix.determinant().abs() < 1e-9 {
        return vec![match kind {
            GradientKind::Linear => format!("linear-gradient(180deg, {})", plain(0.0)),
            GradientKind::Radial | GradientKind::Diamond => format!("radial-gradient(closest-side, {})", plain(0.0)),
            GradientKind::Angular => format!("conic-gradient({})", plain(0.0)),
        }];
    }
    if kind == GradientKind::Linear {
        let [a, _, c, _, start, _] = matrix.as_coeffs();
        return vec![linear(sheet, list, opacity, Vec2::new(a / size.x, c / size.y), start, size)];
    }
    let back = matrix.inverse();
    let center = (back * Point::new(0.5, 0.5)).to_vec2();
    let centered = (center - Vec2::new(0.5, 0.5)).hypot() < 1e-3;
    // Where its two axes end, from the center and in pixels.
    let [a, b, c, d, ..] = back.as_coeffs();
    let (across, down) = (Vec2::new(a * size.x, b * size.y), Vec2::new(c * size.x, d * size.y));
    if kind == GradientKind::Angular {
        let turn = degrees(across.x.atan2(-across.y).to_degrees());
        let from = (turn != "0").then(|| format!("from {turn}deg"));
        let place = (!centered).then(|| format!("at {}", percents(center)));
        let shape: Vec<String> = from.into_iter().chain(place).collect();
        let shape = if shape.is_empty() { String::new() } else { format!("{}, ", shape.join(" ")) };
        return vec![format!("conic-gradient({shape}{})", plain(0.0))];
    }
    // One turned a quarter has its axes the other way around.
    let reach = if across.x.abs() >= across.y.abs() { Vec2::new(across.hypot(), down.hypot()) } else { Vec2::new(down.hypot(), across.hypot()) } / 2.0;
    if kind == GradientKind::Diamond {
        return diamond(sheet, list, opacity, center, reach, size);
    }
    let parts = Vec2::new(reach.x / size.x, reach.y / size.y);
    let shape = if centered && (parts - Vec2::new(0.5, 0.5)).hypot() < 1e-3 {
        "closest-side".to_owned()
    } else if (reach.x - reach.y).abs() < 0.01 && (size.x - size.y).abs() > 0.01 {
        format!("circle {}px at {}", number(reach.x), percents(center))
    } else {
        format!("{} at {}", percents(parts), percents(center))
    };
    vec![format!("radial-gradient({shape}, {})", plain(0.0))]
}

fn layers(sheet: &Sheet, paint: &Paint, size: Vec2) -> Vec<String> {
    match paint {
        Paint::Blend(_, paint) => layers(sheet, paint, size),
        Paint::Shader(_) => Vec::new(),
        Paint::Solid(color) => {
            let color = sheet.hex(*color);
            vec![format!("linear-gradient({color}, {color})")]
        }
        Paint::Gradient { kind, stops, matrix, opacity } => gradient(sheet, *kind, stops, *matrix, *opacity, size),
        // No background plays: a layer that is only a video is an element of its own.
        Paint::Image { video: true, .. } => Vec::new(),
        Paint::Image { hash, fit, .. } => {
            let size = match fit {
                Fit::Fit => "contain",
                Fit::Stretch => "100% 100%",
                Fit::Tile => "auto repeat",
                Fit::Fill => "cover",
            };
            vec![format!("url(\"./{}\") center / {size}", asset(hash))]
        }
    }
}

/// How a fill blends with those under it, by what CSS has for backgrounds.
fn blend(paint: &Paint) -> &'static str {
    // Only whole layers may add up their light: the nearest for one of several fills.
    if paint.blend() == Blend::PlusLighter { "screen" } else { paint.blend().css() }
}

/// Fills one over another as the backgrounds of a box of this size.
pub fn piled(sheet: &Sheet, fills: &[Paint], (w, h): (f32, f32), css: &mut Css) {
    let size = Vec2::new(f64::from(w).max(0.01), f64::from(h).max(0.01));
    // CSS paints the first background on top; Figma paints the last.
    let made: Vec<(String, &'static str)> = fills.iter().rev().flat_map(|paint| layers(sheet, paint, size).into_iter().map(|layer| (layer, blend(paint)))).collect();
    css.push(("background", made.iter().map(|(layer, _)| layer.as_str()).collect::<Vec<_>>().join(", ")));
    // The lowest has nothing under it.
    if let Some((_, over)) = made.split_last()
        && over.iter().any(|(_, blend)| *blend != "normal")
    {
        css.push(("background-blend-mode", made.iter().map(|(_, blend)| *blend).collect::<Vec<_>>().join(", ")));
    }
}

/// A stroke of a gradient as a ring over a box, which keeps its corners round: a border image
/// would not. `out` is how far past the box it goes.
pub fn ring(sheet: &Sheet, paints: &[Paint], (w, h): (f32, f32), weight: f32, out: f32, radius: &str, css: &mut Css) {
    super::motion::hold(css);
    let mut fills = Css::new();
    piled(sheet, paints, (w + out * 2.0, h + out * 2.0), &mut fills);
    let round = if out == 0.0 || radius == "50%" { "inherit".to_owned() } else { format!("calc({radius} + {})", px(out)) };
    css.extend([("after:content", "\"\"".into()), ("after:position", "absolute".into()), ("after:inset", px(-out)), ("after:padding", px(weight)), ("after:border-radius", round)]);
    css.extend(fills.into_iter().map(|(name, value)| (if name == "background" { "after:background" } else { "after:background-blend-mode" }, value)));
    css.extend([("after:mask", "linear-gradient(#000 0 0) content-box exclude, linear-gradient(#000 0 0)".into()), ("after:pointer-events", "none".into())]);
}
