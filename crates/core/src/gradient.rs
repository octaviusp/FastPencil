//! Fills as they are written: colors and gradients, one over the other, each with its own way to
//! blend. The words are those of CSS, and so is what they look like.

use kurbo::{Affine, Vec2};

use crate::edit::hex;
use crate::page::{Blend, GradientKind, Paint, Rgba};
use crate::{Error, Result};

/// The colors between two of a gradient go through one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Space {
    Srgb,
    Oklab,
    Oklch,
}

/// A gradient, before the size of the layer it goes on is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    /// Degrees as in CSS, where 0 goes up and 90 right.
    angle: f64,
    /// The center, in parts of the layer's sides.
    at: Vec2,
    /// How far one from the center goes, in parts of half of each side.
    reach: Vec2,
    /// As far on both sides, in parts of half the shorter one.
    circle: bool,
    pub stops: Vec<(f32, Rgba)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ink {
    Color(Rgba),
    Gradient(Gradient),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fill {
    pub ink: Ink,
    pub blend: Blend,
}

impl Fill {
    /// Whether the size of its layer changes how it is saved.
    pub fn slants(&self) -> bool {
        matches!(&self.ink, Ink::Gradient(gradient) if gradient.slants())
    }

    /// As a layer of some size shows it.
    pub fn paint(&self, w: f32, h: f32) -> Paint {
        let made = match &self.ink {
            Ink::Color(color) => Paint::Solid(*color),
            Ink::Gradient(gradient) => Paint::Gradient { kind: gradient.kind, stops: gradient.stops.clone(), matrix: gradient.matrix(w.into(), h.into()).as_coeffs().map(|part| part as f32), opacity: 1.0 },
        };
        if self.blend == Blend::Normal { made } else { Paint::Blend(self.blend, Box::new(made)) }
    }
}

const FORM: &str = "linear 135 #4F46E5 #EC4899";
const KINDS: [(&str, GradientKind); 4] = [("linear", GradientKind::Linear), ("radial", GradientKind::Radial), ("conic", GradientKind::Angular), ("diamond", GradientKind::Diamond)];

fn fail<T>(message: String) -> Result<T> {
    Err(Error::Edit(message))
}

/// The fills of `linear 135 #4F46E5 #EC4899 + radial at 20% 0% #FFF #FFF0 screen`, the lowest
/// first. None when the value is one color, a token or `none`, which are read elsewhere.
pub fn fills(value: &str) -> Result<Option<Vec<Fill>>> {
    let layers: Vec<&str> = value.split('+').map(str::trim).collect();
    let first = layers[0].split_whitespace().next().unwrap_or_default();
    if layers.len() == 1 && !KINDS.iter().any(|(word, _)| *word == first) && Blend::named(layers[0].split_whitespace().last().unwrap_or_default()).is_none() {
        return match first {
            word if word.ends_with("-gradient") || word.contains("-gradient(") => fail(format!("write a gradient as \"{FORM}\", without the parentheses; there is linear, radial, conic and diamond")),
            "mesh" | "aurora" => fail(format!("{first} is a shader: shader=\"{value}\"")),
            _ => Ok(None),
        };
    }
    layers.into_iter().map(fill).collect::<Result<_>>().map(Some)
}

fn fill(text: &str) -> Result<Fill> {
    let mut words: Vec<&str> = text.split([' ', ',', '\t', '\n']).filter(|word| !word.is_empty()).collect();
    let blend = words.last().and_then(|word| Blend::named(word));
    if blend.is_some() {
        words.pop();
    }
    let ink = match words[..] {
        [] => return fail("a fill is empty: write a color or a gradient on each side of +".into()),
        [one] if one.starts_with('$') => return fail(format!("{one} cannot be one of several fills: write its color out")),
        [one] => match hex(one) {
            Some(color) => Ink::Color(color),
            None => return fail(format!("{one} is not a color: write #RRGGBB or #RRGGBBAA")),
        },
        _ => Ink::Gradient(Gradient::read(&words)?),
    };
    Ok(Fill { ink, blend: blend.unwrap_or_default() })
}

fn percent(word: &str) -> Option<f64> {
    word.strip_suffix('%')?.parse::<f64>().ok().filter(|part| part.is_finite())
}

fn degrees(word: &str) -> Option<f64> {
    word.trim_end_matches("deg").parse::<f64>().ok().filter(|angle| angle.is_finite()).map(|angle| angle.rem_euclid(360.0))
}

impl Gradient {
    fn read(words: &[&str]) -> Result<Self> {
        let Some(&(_, kind)) = KINDS.iter().find(|(word, _)| *word == words[0]) else {
            return fail(format!("\"{}\" is not a fill: write a color, or a gradient as \"{FORM}\"", words.join(" ")));
        };
        let form = match kind {
            GradientKind::Linear => FORM,
            GradientKind::Radial => "radial at 50% 0% #4F46E5 #EC4899",
            GradientKind::Angular => "conic from 45 at 50% 50% #4F46E5 #EC4899 #4F46E5",
            GradientKind::Diamond => "diamond at 50% 50% #4F46E5 #EC4899",
        };
        let wrong = |what: String| fail(format!("{what}: write a gradient as \"{form}\", with a place after a color where it needs one, as in #EC4899 80%"));
        let mut made = Self { kind, angle: if kind == GradientKind::Linear { 180.0 } else { 0.0 }, at: Vec2::new(0.5, 0.5), reach: Vec2::new(1.0, 1.0), circle: false, stops: Vec::new() };
        let mut space = Space::Srgb;
        let mut rest = words[1..].iter().copied().peekable();
        // What comes before the colors.
        while let Some(word) = rest.next_if(|word| hex(word).is_none() || word.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') && matches!(kind, GradientKind::Linear | GradientKind::Angular)) {
            match word {
                "in" => {
                    space = match rest.next() {
                        Some("oklab") => Space::Oklab,
                        Some("oklch") => Space::Oklch,
                        Some("srgb") => Space::Srgb,
                        other => return wrong(format!("in {} is no color space: there is oklab, oklch and srgb", other.unwrap_or_default())),
                    }
                }
                "at" => {
                    let (Some(x), Some(y)) = (rest.next().and_then(percent), rest.next().and_then(percent)) else { return wrong("at takes two places, as at 50% 0%".into()) };
                    made.at = Vec2::new(x, y) / 100.0;
                }
                "from" | "to" if kind == GradientKind::Linear || word == "from" => {
                    let next = rest.next().unwrap_or_default();
                    let side = [("top", 0.0), ("right", 90.0), ("bottom", 180.0), ("left", 270.0)].iter().find(|(side, _)| *side == next).map(|(_, angle)| *angle);
                    let Some(angle) = side.filter(|_| word == "to").or_else(|| degrees(next)) else { return wrong(format!("{word} {next} is no angle")) };
                    made.angle = angle;
                }
                "circle" => made.circle = true,
                "ellipse" => made.circle = false,
                _ if matches!(kind, GradientKind::Radial | GradientKind::Diamond) && percent(word).is_some_and(|part| part > 0.0) => {
                    let across = percent(word).unwrap_or(100.0);
                    let down = rest.peek().copied().and_then(percent);
                    if down.is_some() {
                        rest.next();
                    }
                    made.reach = Vec2::new(across, down.unwrap_or(across)) / 100.0;
                }
                _ if matches!(kind, GradientKind::Linear | GradientKind::Angular) && degrees(word).is_some() => made.angle = degrees(word).unwrap_or(180.0),
                _ if word.starts_with('$') => return fail(format!("{word} cannot be in a gradient: write its colors out, as in \"{form}\"")),
                _ => return wrong(format!("{word} is not a color")),
            }
        }
        let mut places: Vec<(Option<f32>, Rgba)> = Vec::new();
        for word in rest {
            if word.ends_with('%') {
                let place = percent(word).filter(|place| (0.0..=100.0).contains(place)).map(|place| place as f32 / 100.0);
                match (places.last_mut(), place) {
                    (Some((at @ None, _)), Some(_)) => *at = place,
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
        made.stops = through(&stops, space);
        Ok(made)
    }

    fn slants(&self) -> bool {
        match self.kind {
            GradientKind::Linear => self.angle % 90.0 != 0.0,
            GradientKind::Angular => true,
            GradientKind::Radial | GradientKind::Diamond => self.circle,
        }
    }

    /// Takes the unit square of a layer of some size to the gradient's, as the format has it: a
    /// linear one runs along x from 0 to 1, the others go around or away from the center of it.
    pub fn matrix(&self, w: f64, h: f64) -> Affine {
        let (w, h) = (w.max(1e-3), h.max(1e-3));
        let middle = Affine::translate((0.5, 0.5));
        match self.kind {
            GradientKind::Linear => {
                let (x, y) = match self.angle {
                    0.0 => (0.0, -1.0),
                    90.0 => (1.0, 0.0),
                    180.0 => (0.0, 1.0),
                    270.0 => (-1.0, 0.0),
                    angle => (angle.to_radians().sin(), -angle.to_radians().cos()),
                };
                let (w, h) = if self.slants() { (w, h) } else { (1.0, 1.0) };
                // As long as CSS makes it, so the first and last colors land on the corners.
                let long = (w * x).abs() + (h * y).abs();
                let turned = Affine::new([w * x / long, -w * y / long, h * y / long, h * x / long, 0.0, 0.0]);
                middle * turned * Affine::translate((-0.5, -0.5))
            }
            GradientKind::Angular => {
                // The format goes around from the right, CSS from the top.
                let turn = Affine::rotate((90.0 - self.angle).to_radians());
                let side = w.max(h);
                middle * turn * Affine::scale_non_uniform(w / side, h / side) * Affine::translate(-self.at)
            }
            GradientKind::Radial | GradientKind::Diamond => {
                let short = w.min(h);
                let reach = if self.circle { Vec2::new(self.reach.x * short / w, self.reach.x * short / h) } else { self.reach };
                middle * Affine::scale_non_uniform(1.0 / reach.x.max(1e-4), 1.0 / reach.y.max(1e-4)) * Affine::translate(-self.at)
            }
        }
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

/// The stops a gradient has when its colors mix in another space than the format's: that way it
/// looks the same in every program that opens the file.
fn through(stops: &[(f32, Rgba)], space: Space) -> Vec<(f32, Rgba)> {
    const STEPS: usize = 7;
    if space == Space::Srgb {
        return stops.to_vec();
    }
    let mut made = Vec::with_capacity(stops.len() * STEPS);
    for pair in stops.windows(2) {
        let ((from, a), (to, b)) = (pair[0], pair[1]);
        let steps = if a == b || to - from < 1e-4 { 1 } else { STEPS };
        made.extend((0..steps).map(|step| {
            let t = step as f32 / steps as f32;
            (from + (to - from) * t, if step == 0 { a } else { mixed(a, b, t, space) })
        }));
    }
    made.extend(stops.last());
    made
}

fn mixed(a: Rgba, b: Rgba, t: f32, space: Space) -> Rgba {
    let (from, to) = (oklab(a), oklab(b));
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let lab = if space == Space::Oklab {
        std::array::from_fn(|at| mix(from[at], to[at]))
    } else {
        let polar = |[l, a, b]: [f32; 3]| (l, a.hypot(b), b.atan2(a));
        let ((l1, c1, h1), (l2, c2, h2)) = (polar(from), polar(to));
        // A gray has no hue of its own; the rest goes the short way around.
        let (h1, h2) = (if c1 < 0.01 { h2 } else { h1 }, if c2 < 0.01 { h1 } else { h2 });
        let by = (h2 - h1 + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let (chroma, hue) = (mix(c1, c2), h1 + by * t);
        [mix(l1, l2), chroma * hue.cos(), chroma * hue.sin()]
    };
    let [r, g, blue] = srgb(lab);
    [r, g, blue, mix(a[3], b[3])]
}

/// After Björn Ottosson.
fn oklab([r, g, b, _]: Rgba) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|part| if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}

fn srgb([l, a, b]: [f32; 3]) -> [f32; 3] {
    let cube = |value: f32| value * value * value;
    let (long, medium, short) = (cube(l + 0.396_337_78 * a + 0.215_803_76 * b), cube(l - 0.105_561_346 * a - 0.063_854_17 * b), cube(l - 0.089_484_18 * a - 1.291_485_5 * b));
    [
        4.076_741_7 * long - 3.307_711_6 * medium + 0.230_969_94 * short,
        -1.268_438 * long + 2.609_757_4 * medium - 0.341_319_4 * short,
        -0.004_196_086 * long - 0.703_418_6 * medium + 1.707_614_7 * short,
    ]
    .map(|part| if part <= 0.003_130_8 { (part * 12.92).max(0.0) } else { (1.055 * part.powf(1.0 / 2.4) - 0.055).min(1.0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(value: &str) -> Gradient {
        match fills(value).unwrap().unwrap().remove(0).ink {
            Ink::Gradient(gradient) => gradient,
            ink => panic!("{ink:?}"),
        }
    }

    #[test]
    fn colors_without_a_place_are_spread_evenly() {
        let places = |value: &str| one(value).stops.iter().map(|stop| (stop.0 * 100.0).round()).collect::<Vec<_>>();
        assert_eq!(places("linear 90 #000 #111 #222"), [0.0, 50.0, 100.0]);
        assert_eq!(places("linear #000 20% #111 #222 #333 80%"), [20.0, 40.0, 60.0, 80.0]);
        assert_eq!(places("radial #000, #111 30%, #222"), [0.0, 30.0, 100.0]);
        assert_eq!(one("linear #000 #fff"), one("linear 180deg #000 #fff"));
        assert_eq!(one("linear to right #000 #fff"), one("linear 90 #000 #fff"));
        assert_eq!(fills("#000").unwrap(), None);
        assert_eq!(fills("$Surface/Paper").unwrap(), None);
    }

    /// Where a point of a layer, in pixels, falls along a gradient that goes around or away.
    fn seen(value: &str, (w, h): (f64, f64), (x, y): (f64, f64)) -> f64 {
        let gradient = one(value);
        let to = (gradient.matrix(w, h) * kurbo::Point::new(x / w, y / h)).to_vec2() * 2.0 - Vec2::new(1.0, 1.0);
        if gradient.kind == GradientKind::Angular { (to.y.atan2(to.x) / std::f64::consts::TAU).rem_euclid(1.0) } else { to.hypot() }
    }

    #[test]
    fn a_center_a_reach_and_a_start_are_where_css_has_them() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} is not {b}");
        near(seen("radial at 25% 0% #000 #fff", (400.0, 200.0), (100.0, 0.0)), 0.0);
        near(seen("radial 50% at 25% 0% #000 #fff", (400.0, 200.0), (200.0, 0.0)), 1.0);
        near(seen("radial circle #000 #fff", (400.0, 200.0), (300.0, 100.0)), 1.0);
        near(seen("radial circle #000 #fff", (400.0, 200.0), (200.0, 0.0)), 1.0);
        // From the top, and on to the right.
        near(seen("conic #000 #fff", (400.0, 200.0), (200.0, 0.0)), 0.0);
        near(seen("conic #000 #fff", (400.0, 200.0), (400.0, 100.0)), 0.25);
        near(seen("conic #000 #fff", (400.0, 200.0), (300.0, 0.0)), 0.125);
        near(seen("conic from 90 at 0% 0% #000 #fff", (400.0, 200.0), (0.0, 200.0)), 0.25);
    }

    #[test]
    fn fills_lie_one_over_the_other_and_blend() {
        let made = fills("#0B0B12 + radial at 20% 10% #7C3AED #7C3AED00 screen + linear 90 #FFF0 #FFF").unwrap().unwrap();
        assert_eq!((made.len(), one("linear 90 #FFF0 #FFF").stops[0].1), (3, [1.0, 1.0, 1.0, 0.0]));
        assert!(matches!(made[0], Fill { ink: Ink::Color(_), blend: Blend::Normal }) && made[1].blend == Blend::Screen);
        assert_eq!(fills("#FFFFFF overlay").unwrap().unwrap()[0].blend, Blend::Overlay);
        for (wrong, told) in [("$A + #000", "one of several"), ("linear 45 #000", "two colors"), ("linear in lch #000 #fff", "no color space"), ("linear-gradient(#000, #fff)", "without the parentheses"), ("radial at 20 #000 #fff", "at takes"), ("#000 +", "is empty")] {
            assert!(fills(wrong).unwrap_err().to_string().contains(told), "{wrong}: {}", fills(wrong).unwrap_err());
        }
    }

    #[test]
    fn oklab_keeps_the_ends_and_goes_through_no_gray() {
        let stops = one("linear 90 in oklch #0000FF #FFFF00").stops;
        assert!(stops.len() == 8 && stops[0].1 == [0.0, 0.0, 1.0, 1.0] && stops[7].1 == [1.0, 1.0, 0.0, 1.0]);
        let [r, g, b, _] = stops[3].1;
        assert!(r.max(g).max(b) - r.min(g).min(b) > 0.4, "{:?}", stops[3]);
        let back = srgb(oklab([0.2, 0.5, 0.8, 1.0]));
        assert!(back.iter().zip([0.2, 0.5, 0.8]).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
