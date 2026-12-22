//! Gradients and shadows, written much as CSS does and saved as the format has them.

use kurbo::Affine;

use super::values::hex;
use super::{Run, fail};
use crate::Result;
use crate::edit::{Target, transform, vector};
use crate::kiwi::Val;
use crate::page::{Kind, Rgba};

/// A gradient as a script gives it, before the size of the layer it goes on is known.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Gradient {
    /// Degrees as in CSS, where 0 goes up and 90 right; none for a radial one.
    angle: Option<f64>,
    stops: Vec<(f32, Rgba)>,
}

/// A gradient at a slant, on a layer that may still change size in this script.
pub(super) struct Slant {
    target: Target,
    gradient: Gradient,
}

impl Gradient {
    /// Reads `linear 135 #4F46E5 #EC4899` or `radial #4F46E5 #EC489900 80%`. None when the value
    /// is no gradient.
    pub(super) fn read(value: &str) -> Result<Option<Self>> {
        let mut words = value.split([' ', ',', '\t', '\n']).filter(|word| !word.is_empty()).peekable();
        let linear = match words.next() {
            Some("linear") => true,
            Some("radial") => false,
            _ => return Ok(None),
        };
        let form = if linear { "linear 135 #4F46E5 #EC4899" } else { "radial #4F46E5 #EC4899" };
        let wrong = |what: String| fail(format!("{what}: write a gradient as \"{form}\", with a place after a color where it needs one, as in #EC4899 80%"));
        let mut angle = linear.then_some(180.0);
        if let Some(given) = words.peek().and_then(|word| word.trim_end_matches("deg").parse::<f64>().ok()).filter(|angle| linear && angle.is_finite()) {
            angle = Some(given.rem_euclid(360.0));
            words.next();
        }
        let mut places: Vec<(Option<f32>, Rgba)> = Vec::new();
        for word in words {
            if let Some(place) = word.strip_suffix('%') {
                let place = place.parse::<f32>().ok().filter(|place| (0.0..=100.0).contains(place));
                match (places.last_mut(), place) {
                    (Some((at @ None, _)), Some(place)) => *at = Some(place / 100.0),
                    _ => return wrong(format!("{word} is not a place from 0% to 100% after a color")),
                }
            } else if let Some(color) = hex(word) {
                places.push((None, color));
            } else if word.starts_with('$') {
                return fail(format!("{word} cannot be in a gradient: write its colors out, as in \"{form}\""));
            } else {
                return wrong(format!("{word} is not a color"));
            }
        }
        if places.len() < 2 {
            return wrong("a gradient takes two colors or more".into());
        }
        let stops = spread(&places);
        if stops.windows(2).any(|pair| pair[1].0 < pair[0].0) {
            return wrong("the places of a gradient only go up".into());
        }
        Ok(Some(Self { angle, stops }))
    }

    /// Whether the size of its layer changes how it is saved.
    fn slants(&self) -> bool {
        self.angle.is_some_and(|angle| angle % 90.0 != 0.0)
    }

    /// The paint, on a layer of some size. The format takes the layer's unit square to the
    /// gradient's, where a linear one runs along x from 0 to 1, and a radial one from the center to
    /// the sides.
    fn paint(&self, w: f64, h: f64) -> Val {
        let to_gradient = self.angle.map_or(Affine::IDENTITY, |angle| {
            let (x, y) = match angle {
                0.0 => (0.0, -1.0),
                90.0 => (1.0, 0.0),
                180.0 => (0.0, 1.0),
                270.0 => (-1.0, 0.0),
                _ => (angle.to_radians().sin(), -angle.to_radians().cos()),
            };
            let (w, h) = if self.slants() { (w.max(1e-3), h.max(1e-3)) } else { (1.0, 1.0) };
            // As long as CSS makes it, so the first and last colors land on the corners.
            let long = (w * x).abs() + (h * y).abs();
            let turned = Affine::new([w * x / long, -w * y / long, h * y / long, h * x / long, 0.0, 0.0]);
            Affine::translate((0.5, 0.5)) * turned * Affine::translate((-0.5, -0.5))
        });
        let stop = |&(at, color): &(f32, Rgba)| Val::Msg(vec![("color", rgba(color)), ("position", Val::Num(at))]);
        Val::Msg(vec![
            ("type", Val::Enum(if self.angle.is_some() { "GRADIENT_LINEAR" } else { "GRADIENT_RADIAL" })),
            ("opacity", Val::Num(1.0)),
            ("visible", Val::Bool(true)),
            ("blendMode", Val::Enum("NORMAL")),
            ("stops", Val::List(self.stops.iter().map(stop).collect())),
            ("transform", transform(to_gradient)),
        ])
    }
}

/// The colors with the places CSS gives those that say none: the ends, and evenly in between.
fn spread(places: &[(Option<f32>, Rgba)]) -> Vec<(f32, Rgba)> {
    let last = places.len() - 1;
    let known = |at: usize| places[at].0.or(if at == 0 { Some(0.0) } else if at == last { Some(1.0) } else { None });
    let place = |at: usize| {
        let before = (0..=at).rev().find_map(|at| Some((at, known(at)?))).unwrap_or((0, 0.0));
        let after = (at..=last).find_map(|at| Some((at, known(at)?))).unwrap_or((last, 1.0));
        let along = (at - before.0) as f32 / (after.0 - before.0).max(1) as f32;
        before.1 + (after.1 - before.1) * along
    };
    places.iter().enumerate().map(|(at, (_, color))| (place(at), *color)).collect()
}

fn rgba([r, g, b, a]: Rgba) -> Val {
    Val::Msg(vec![("r", Val::Num(r)), ("g", Val::Num(g)), ("b", Val::Num(b)), ("a", Val::Num(a))])
}

/// `0 8 24 #00000033`, with a spread before the color and `inset` in front where wanted, and
/// several separated by commas: the effects they are.
pub(super) fn shadows(value: &str, kind: Kind) -> Result<Val> {
    if value == "none" {
        return Ok(Val::List(Vec::new()));
    }
    if !matches!(kind, Kind::Frame | Kind::Component | Kind::ComponentSet | Kind::Instance | Kind::Rect | Kind::Ellipse) {
        return fail(format!("shadow is for frames, components and their copies, rects and ellipses, and this is {}", kind.one()));
    }
    value.split(',').map(shadow).collect::<Result<_>>().map(Val::List)
}

fn shadow(text: &str) -> Result<Val> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let inner = words.first() == Some(&"inset");
    if inner {
        words.remove(0);
    }
    let read = words.split_last().and_then(|(color, lengths)| {
        let lengths: Option<Vec<f32>> = lengths.iter().map(|word| word.trim_end_matches("px").parse().ok().filter(|length: &f32| length.is_finite())).collect();
        let (x, y, blur, spread) = match lengths?[..] {
            [x, y, blur] => (x, y, blur, 0.0),
            [x, y, blur, spread] => (x, y, blur, spread),
            _ => return None,
        };
        Some((x, y, Some(blur).filter(|blur| *blur >= 0.0)?, spread, hex(color)?))
    });
    let Some((x, y, blur, spread, color)) = read else {
        return fail(format!("shadow=\"{}\": write it as \"0 8 24 #00000033\", which is x y blur color, with a spread before the color or inset in front if wanted; none takes it away", text.trim()));
    };
    Ok(Val::Msg(vec![
        ("type", Val::Enum(if inner { "INNER_SHADOW" } else { "DROP_SHADOW" })),
        ("color", rgba(color)),
        ("offset", vector(x, y)),
        ("radius", Val::Num(blur)),
        ("visible", Val::Bool(true)),
        ("blendMode", Val::Enum("NORMAL")),
        ("spread", Val::Num(spread)),
        ("showShadowBehindNode", Val::Bool(false)),
    ]))
}

impl Run<'_, '_> {
    /// The fill a gradient is. One at a slant is written again by [`Run::slant`], once its layer
    /// has its size.
    pub(super) fn gradient(&mut self, target: &Target, gradient: Gradient) -> Val {
        let paint = Val::List(vec![gradient.paint(1.0, 1.0)]);
        if gradient.slants() {
            self.slants.push(Slant { target: target.clone(), gradient });
        }
        paint
    }

    /// Forgets the slanted fill of a layer that takes another.
    pub(super) fn straighten(&mut self, target: &Target) {
        self.slants.retain(|slant| slant.target != *target);
    }

    /// Turns the slanted gradients of this script to their angle on the size their layers now have.
    pub(super) fn slant(&mut self) -> Result<()> {
        if self.slants.is_empty() {
            return Ok(());
        }
        self.write()?;
        for Slant { target, gradient } in std::mem::take(&mut self.slants) {
            let size = if target.inside.is_empty() {
                // One that was removed since has no size.
                self.edit.now(target.guid).ok().and_then(|record| record.size().map(|size| (size.x, size.y)))
            } else {
                self.built()?;
                let pages = self.pages.iter().flatten();
                pages.into_iter().find_map(|page| Some(&page.nodes[crate::edit::locate(self.edit.file, page, &target)? as usize])).map(|node| (node.w.into(), node.h.into()))
            };
            if let Some((w, h)) = size {
                self.edit.set(&target, vec![("fillPaints", Some(Val::List(vec![gradient.paint(w, h)])))]);
            }
        }
        self.write()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_without_a_place_are_spread_evenly() {
        let places = |value: &str| Gradient::read(value).unwrap().unwrap().stops.iter().map(|stop| (stop.0 * 100.0).round()).collect::<Vec<_>>();
        assert_eq!(places("linear 90 #000 #111 #222"), [0.0, 50.0, 100.0]);
        assert_eq!(places("linear #000 20% #111 #222 #333 80%"), [20.0, 40.0, 60.0, 80.0]);
        assert_eq!(places("radial #000, #111 30%, #222"), [0.0, 30.0, 100.0]);
        assert_eq!(Gradient::read("linear #000 #fff").unwrap(), Gradient::read("linear 180deg #000 #fff").unwrap());
        assert_eq!(Gradient::read("#000").unwrap(), None);
    }
}
