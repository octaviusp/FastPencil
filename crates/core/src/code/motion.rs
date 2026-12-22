//! What a layer does, in CSS: transitions to how it looks under the pointer and pressed, and
//! keyframes for how it comes in and goes round. The math is `rig`'s: acts add to each other and
//! turn about the layer's middle, in its own space.
//!
//! Declarations of a state or of a pseudo element are kept with the others of their layer, under a
//! name that says so (`hover:translate`, `before:opacity`). A copy or a variant that says otherwise
//! then differs in them as it does in anything else, and only what prints a rule takes them apart.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, PoisonError};

use kurbo::Vec2;

use super::element::Element;
use super::names::Unique;
use super::paints::piled;
use super::style::{Css, Sheet, px, shadows};
use super::tree::Layer;
use super::variants::Rule;
use crate::acts::{Act, Look, On, REST, number::*};
use crate::gradient::{Fill, Ink};
use crate::page::{Blend, Effect, Paint, Rgba};

/// The states an act may answer to, by the words their declarations begin with.
pub const CUES: [&str; 2] = ["hover:", "press:"];
/// What CSS calls them.
pub const STATES: [&str; 2] = [":hover", ":active"];
const PSEUDO: [&str; 2] = ["before:", "after:"];

/// The names of a list of properties in both states.
macro_rules! cued {
    ($($name:literal)*) => { &[$([$name, concat!("hover:", $name), concat!("press:", $name)]),*] };
}

const CUED: &[[&str; 3]] = cued!("translate" "rotate" "scale" "transform" "opacity" "filter" "border-radius" "background" "color" "border-color" "outline-color" "box-shadow" "before:background" "before:opacity" "transition-duration" "transition-timing-function" "transition-delay");

/// The name of a property in one of the states.
fn cued(cue: usize, property: &str) -> &'static str {
    CUED.iter().find(|names| names[0] == property).map_or("", |names| names[cue + 1])
}

/// Which state a declaration is of, and its name without that.
pub fn parted(name: &'static str) -> (Option<usize>, &'static str) {
    let cue = CUES.iter().position(|cue| name.starts_with(cue));
    (cue, cue.map_or(name, |cue| &name[CUES[cue].len()..]))
}

/// The pseudo element a declaration is of, and its name without that.
pub fn pseudo(name: &'static str) -> Option<(&'static str, &'static str)> {
    PSEUDO.iter().find_map(|pseudo| Some((*pseudo, name.strip_prefix(pseudo)?)))
}

/// Whether a declaration is there only for what a layer does: another look of the layer, such as
/// the one drawn for its hover, does not take it back by saying nothing of it.
pub fn is_act(name: &'static str, value: &str) -> bool {
    match name {
        "isolation" | "translate" | "rotate" | "scale" => true,
        "outline" | "box-shadow" => value.ends_with("transparent"),
        "outline-offset" => value == "-1px",
        "transform" => value.starts_with("perspective("),
        _ => parted(name).0.is_some() || pseudo(name).is_some() || name.starts_with("transition") || name.starts_with("animation"),
    }
}

/// Says again what a state does where a look at rest that is as strong would hide it.
pub fn restate(changed: &mut Css, all: &Css) {
    let hidden = |name: &'static str| {
        let (cue, base) = parted(name);
        cue.is_some() && changed.iter().any(|(rest, _)| *rest == base || base.strip_suffix("-color").is_some_and(|line| rest.starts_with(line) && *rest != "border-radius"))
    };
    let again: Css = all.iter().filter(|(name, _)| hidden(name) && !changed.iter().any(|(known, _)| known == name)).cloned().collect();
    changed.extend(again);
}

/// What a property of a state goes back to: how the layer rests, by what `held` finds it declares.
pub fn resting<'a>(property: &str, held: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    let line = |of: &str| held(of).and_then(|line| line.rsplit(' ').next());
    let value = match property {
        "border-color" => ["border", "border-top", "border-right", "border-bottom", "border-left"].into_iter().find_map(line).unwrap_or("transparent"),
        "outline-color" => line("outline").unwrap_or("transparent"),
        "background" => held(property).unwrap_or("transparent"),
        "opacity" => held(property).unwrap_or("1"),
        "border-radius" | "before:opacity" => held(property).unwrap_or("0"),
        "color" => held(property).unwrap_or("inherit"),
        "translate" | "rotate" | "scale" | "transform" | "filter" | "box-shadow" => held(property).unwrap_or("none"),
        _ => return held(property).map(str::to_owned),
    };
    Some(value.to_owned())
}

/// A number with what an eye can tell of a scale or an angle.
fn fine(value: f32) -> String {
    format!("{}", (f64::from(value) * 1e4).round() / 1e4 + 0.0)
}

/// `200ms`, or `1.5s` from a second on.
fn time(seconds: f32) -> String {
    if seconds == 0.0 || seconds >= 1.0 { format!("{}s", fine(seconds)) } else { format!("{}ms", fine((seconds * 1e4).round() / 10.0)) }
}

/// Keyframes: what they are called and the steps between their braces.
#[derive(Debug, Clone)]
struct Frame {
    called: &'static str,
    body: String,
}

/// The keyframes of a design by the mark an `animation` has in the place of their name. Components
/// are written on many threads, and what each is called must not hang on which came first.
#[derive(Default)]
pub struct Frames(Mutex<BTreeMap<String, Frame>>);

/// The keyframes by their name.
pub type Named = HashMap<String, String>;

const MARK: char = '\u{2}';

impl Frames {
    fn keep(&self, called: &'static str, body: String) -> String {
        let mut hasher = rustc_hash::FxHasher::default();
        body.hash(&mut hasher);
        let mark = format!("{MARK}{:016x}{MARK}", hasher.finish());
        self.0.lock().unwrap_or_else(PoisonError::into_inner).entry(mark.clone()).or_insert(Frame { called, body });
        mark
    }

    /// Names all that some rules play, in their order, and gives the names to the rules.
    pub fn name<'a>(&self, rules: impl Iterator<Item = &'a mut Rule>) -> Named {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut unique, mut names, mut named) = (Unique::default(), HashMap::new(), Named::new());
        for (_, value) in rules.flat_map(|rule| &mut rule.css).filter(|(property, _)| *property == "animation") {
            for (mark, frame) in known.iter().filter(|(mark, _)| value.contains(mark.as_str())).collect::<Vec<_>>() {
                let name = names.entry(mark.clone()).or_insert_with(|| unique.take(frame.called));
                named.entry(name.clone()).or_insert_with(|| frame.body.clone());
                *value = value.replace(mark.as_str(), name);
            }
        }
        named
    }
}

/// The names of the keyframes an `animation` plays.
fn played(value: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0;
    let parts = value.split(move |letter| {
        depth += i32::from(letter == '(') - i32::from(letter == ')');
        letter == ',' && depth == 0
    });
    parts.filter_map(|part| part.split_whitespace().next())
}

/// The keyframes that some rules play, as CSS has them.
pub fn keyframes<'a>(rules: impl Iterator<Item = &'a Rule>, named: &Named) -> String {
    let values = rules.flat_map(|rule| &rule.css).filter(|(property, _)| *property == "animation");
    let names: std::collections::BTreeSet<&str> = values.flat_map(|(_, value)| played(value)).collect();
    names.into_iter().filter_map(|name| Some(format!("@keyframes {name} {{\n{}}}\n", named.get(name)?))).collect::<Vec<_>>().join("\n")
}

/// Which ways of lying some looks change.
#[derive(Debug, Clone, Copy, Default)]
struct Ways {
    shift: bool,
    turn: bool,
    scale: bool,
    skew: bool,
    lean_x: bool,
    lean_y: bool,
}

impl Ways {
    fn of<'a>(looks: impl Iterator<Item = &'a Look>) -> Self {
        looks.fold(Self::default(), |ways, look| {
            let says = |numbers: &[usize]| numbers.iter().any(|&at| look.numbers[at].is_some());
            Self {
                shift: ways.shift || says(&[X, X_PART, Y, Y_PART]),
                turn: ways.turn || says(&[ROTATE]),
                scale: ways.scale || says(&[SCALE_X, SCALE_Y]),
                skew: ways.skew || says(&[SKEW]),
                lean_x: ways.lean_x || says(&[ROTATE_X, TILT]),
                lean_y: ways.lean_y || says(&[ROTATE_Y, TILT]),
            }
        })
    }

    /// Whether it leaves the plane, which takes a point to be seen from.
    fn leans(self) -> bool {
        self.lean_x || self.lean_y
    }

    /// Whether it takes a `transform`. What turns and scales then goes in it too, since the order
    /// matters.
    fn bends(self) -> bool {
        self.leans() || self.skew
    }

    fn any(self) -> bool {
        self.shift || self.turn || self.scale || self.bends()
    }

    /// Whether both write the same property.
    fn meets(self, other: Self) -> bool {
        let flat = |ways: Self| (ways.turn && !ways.bends(), ways.scale && !ways.bends());
        let ((turn, scale), (turns, scales)) = (flat(self), flat(other));
        self.shift && other.shift || turn && turns || scale && scales || self.bends() && other.bends()
    }
}

/// How a layer looks in a state, all acts of it counted.
#[derive(Clone)]
struct Pose<'a> {
    lies: [f32; OPACITY],
    opacity: Option<f32>,
    blur: Option<f32>,
    radius: Option<f32>,
    fill: Option<&'a [Fill]>,
    stroke: Option<Rgba>,
    /// The acts whose shadow shows in place of its own.
    shadows: Vec<On>,
}

impl<'a> Pose<'a> {
    fn of(on: On, look: &'a Look) -> Self {
        Self {
            lies: std::array::from_fn(|at| look.numbers[at].unwrap_or(REST[at])),
            opacity: look.numbers[OPACITY],
            blur: look.numbers[BLUR],
            radius: look.numbers[RADIUS],
            fill: look.fill.as_deref(),
            stroke: look.stroke,
            shadows: look.shadow.iter().map(|_| on).collect(),
        }
    }

    /// With another act laid over it, as `rig::poses` does.
    fn under(&self, over: &Self) -> Self {
        Self {
            lies: std::array::from_fn(|at| if matches!(at, SCALE_X | SCALE_Y) { self.lies[at] * over.lies[at] } else { self.lies[at] + over.lies[at] }),
            opacity: over.opacity.or(self.opacity),
            blur: over.blur.or(self.blur),
            radius: over.radius.or(self.radius),
            fill: over.fill.or(self.fill),
            stroke: over.stroke.or(self.stroke),
            shadows: self.shadows.iter().chain(&over.shadows).copied().collect(),
        }
    }
}

/// What a fill of a layer is to CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ground {
    /// One color, or none: it goes from one to another.
    Flat,
    /// Gradients and pictures do not mix with others, so another fill fades in over them.
    Layered,
    /// The letters of a text, or a drawing of one color.
    Ink,
    /// An image, or a drawing of many colors.
    None,
}

/// How a layer is turned as drawn. CSS puts `rotate` around `transform`, and an act turns within
/// what the layer has, so the turn of a layer that moves is a `rotate` about its middle too.
#[derive(Debug, Clone, Copy)]
struct Stance {
    turn: f32,
    /// -1 where it is seen in a mirror.
    flip: f32,
    /// What a turn about the middle leaves it off its place by.
    off: Vec2,
    /// From its own space to that around it, without its place.
    way: [f64; 4],
}

impl Stance {
    fn of(layer: &Layer) -> Self {
        let [a, b, c, d, ..] = layer.local.as_coeffs();
        let middle = Vec2::new(f64::from(layer.w), f64::from(layer.h)) / 2.0;
        let off = Vec2::new(a * middle.x + c * middle.y, b * middle.x + d * middle.y) - middle;
        Self { turn: layer.rotation, flip: if a * d - b * c < 0.0 { -1.0 } else { 1.0 }, off, way: [a, b, c, d] }
    }

    fn is_plain(&self) -> bool {
        self.turn.abs() <= 0.01 && self.flip > 0.0
    }

    fn turned(&self, by: Vec2) -> Vec2 {
        let [a, b, c, d] = self.way;
        Vec2::new(a * by.x + c * by.y, b * by.x + d * by.y)
    }
}

struct Mover<'a> {
    sheet: &'a Sheet,
    layer: &'a Layer,
    stance: Stance,
    ground: Ground,
    /// The property its stroke has its color in.
    line: Option<&'static str>,
    /// The shadow each act brings.
    casts: Vec<(On, &'a [Effect])>,
    /// What it declares at rest.
    rest: Css,
}

fn held<'a>(css: &'a Css, property: &str) -> Option<&'a str> {
    css.iter().rev().find(|(name, _)| *name == property).map(|(_, value)| value.as_str())
}

fn set(css: &mut Css, property: &'static str, value: String) {
    match css.iter_mut().find(|(name, _)| *name == property) {
        Some(found) => found.1 = value,
        None => css.push((property, value)),
    }
}

/// Makes a box what a pseudo element or a canvas of its own is placed by.
pub fn hold(css: &mut Css) {
    if held(css, "position").is_none() {
        css.push(("position", "relative".into()));
    }
}

/// The same for one that lies under what the box holds.
pub fn hold_under(css: &mut Css) {
    hold(css);
    set(css, "isolation", "isolate".into());
}

fn plain_color(fills: &[Fill]) -> Option<Rgba> {
    if let [Fill { ink: Ink::Color(color), blend: Blend::Normal }] = fills { Some(*color) } else { None }
}

impl<'a> Mover<'a> {
    fn new(sheet: &'a Sheet, layer: &'a Layer, element: &mut Element) -> Self {
        let rest = std::mem::take(&mut element.css);
        let layered = held(&rest, "background").is_some_and(|value| value.contains("gradient(") || value.contains("url(")) || element.children.iter().any(|child| child.shader.is_some());
        let ground = match element.tag {
            "svg" if element.drawing.as_ref().is_some_and(|drawing| drawing.color.is_some()) => Ground::Ink,
            "svg" | "img" | "video" => Ground::None,
            _ if layer.text.is_some() => Ground::Ink,
            _ if layered => Ground::Layered,
            _ => Ground::Flat,
        };
        let casts = |act: &'a Act| Some((act.on, act.steps.iter().find_map(|(_, look)| look.shadow.as_deref())?));
        let boxed = matches!(ground, Ground::Flat | Ground::Layered);
        let casts = layer.acts.iter().filter(|_| boxed).filter_map(casts).collect();
        let line = if held(&rest, "outline").is_some() { Some("outline-color") } else { rest.iter().any(|(name, _)| name.starts_with("border") && *name != "border-radius").then_some("border-color") };
        Self { sheet, layer, stance: Stance::of(layer), ground, line, casts, rest }
    }

    fn act(&self, on: On) -> Option<&'a Act> {
        self.layer.acts.iter().find(|act| act.on == on)
    }

    fn looks(&self, on: On) -> impl Iterator<Item = &'a Look> {
        self.act(on).into_iter().flat_map(|act| act.steps.iter().map(|(_, look)| look))
    }

    /// How far it is moved, in parts of itself where that is all there is to it.
    fn shift(&self, lies: &[f32; OPACITY], adds: bool) -> String {
        self.shift_in(self.stance, lies, adds)
    }

    fn shift_in(&self, stance: Stance, lies: &[f32; OPACITY], adds: bool) -> String {
        let (w, h) = (self.layer.w, self.layer.h);
        if !stance.is_plain() {
            let by = stance.turned(Vec2::new((lies[X] + w * lies[X_PART]).into(), (lies[Y] + h * lies[Y_PART]).into()));
            let to = if adds { by } else { by + stance.off };
            return format!("{} {}", px(to.x as f32), px(to.y as f32));
        }
        let one = |length: f32, part: f32| match (length != 0.0, part != 0.0) {
            (_, false) => px(length),
            (false, true) => format!("{}%", fine(part * 100.0)),
            (true, true) => format!("calc({}% + {})", fine(part * 100.0), px(length)),
        };
        format!("{} {}", one(lies[X], lies[X_PART]), one(lies[Y], lies[Y_PART]))
    }

    /// Seen from as far as `rig::lie` sees it.
    fn eye(&self) -> String {
        format!("perspective({})", px((self.layer.w.max(self.layer.h) * 2.5).max(500.0)))
    }

    /// How it lies, by the properties that say the ways it moves. With `adds`, only what an act
    /// adds to what there is.
    fn lying(&self, lies: &[f32; OPACITY], ways: Ways, adds: bool) -> Css {
        let mut css = Css::new();
        if ways.shift {
            css.push(("translate", self.shift(lies, adds)));
        }
        if ways.bends() {
            let mut list: Vec<String> = (ways.leans() && !adds).then(|| self.eye()).into_iter().collect();
            // The pointer goes from -1 to 1 across the layer, and a script says where it is.
            let lean = |angle: f32, name: &str, tilt: f32| match (tilt != 0.0, angle != 0.0) {
                (false, _) => format!("{}deg", fine(angle)),
                (true, false) => format!("calc(var({name}, 0) * {}deg)", fine(tilt)),
                (true, true) => format!("calc({}deg + var({name}, 0) * {}deg)", fine(angle), fine(tilt)),
            };
            list.extend(ways.lean_x.then(|| format!("rotateX({})", lean(lies[ROTATE_X], "--tilt-y", -lies[TILT]))));
            list.extend(ways.lean_y.then(|| format!("rotateY({})", lean(lies[ROTATE_Y], "--tilt-x", lies[TILT]))));
            list.extend(ways.turn.then(|| format!("rotate({}deg)", fine(lies[ROTATE]))));
            list.extend(ways.skew.then(|| format!("skewX({}deg)", fine(lies[SKEW]))));
            list.extend(ways.scale.then(|| format!("scale({})", sizes(lies[SCALE_X], lies[SCALE_Y]).replace(' ', ", "))));
            css.push(("transform", list.join(" ")));
            return css;
        }
        let Stance { turn, flip, .. } = if adds { Stance { turn: 0.0, flip: 1.0, ..self.stance } } else { self.stance };
        if ways.turn {
            css.push(("rotate", format!("{}deg", fine(turn + self.stance.flip * lies[ROTATE]))));
        }
        if ways.scale {
            css.push(("scale", sizes(lies[SCALE_X], flip * lies[SCALE_Y])));
        }
        css
    }

    /// Its shadows with those of some acts in their place. All are always there, seen or not, so
    /// that each fades where it is and none slides or grows.
    fn shadows(&self, shown: &[On]) -> String {
        let hidden = |_: Rgba| "transparent".to_owned();
        let own = |color: Rgba| self.sheet.hex(color);
        let pick = |seen: bool| if seen { &own as &dyn Fn(Rgba) -> String } else { &hidden };
        let mut list = shadows(&self.layer.effects, false, pick(shown.is_empty()));
        self.casts.iter().for_each(|(on, effects)| list.extend(shadows(effects, false, pick(shown.contains(on)))));
        if list.is_empty() { "none".into() } else { list.join(", ") }
    }

    fn fills(&self, fills: &[Fill]) -> String {
        if let Some(color) = plain_color(fills) {
            return self.sheet.hex(color);
        }
        let paints: Vec<Paint> = fills.iter().map(|fill| fill.paint(self.layer.w, self.layer.h)).collect();
        let mut css = Css::new();
        piled(self.sheet, &paints, (self.layer.w, self.layer.h), &mut css);
        css.swap_remove(0).1
    }

    /// Its paint in a state. A fill that cannot be mixed with the one at rest fades in over it.
    fn painted(&self, pose: &Pose) -> Css {
        let mut css = Css::new();
        css.extend(pose.opacity.map(|value| ("opacity", fine(value))));
        css.extend(pose.blur.map(|value| ("filter", format!("blur({})", px(value)))));
        // Past half its shorter side it is as round as it gets, and on the way there it counts.
        css.extend(pose.radius.map(|value| ("border-radius", px(value.min(self.layer.w.min(self.layer.h) / 2.0)))));
        if let Some(fills) = pose.fill {
            match (self.ground, plain_color(fills)) {
                (Ground::Ink, Some(color)) => css.push(("color", self.sheet.hex(color))),
                (Ground::Flat, Some(color)) => css.push(("background", self.sheet.hex(color))),
                (Ground::Ink | Ground::None, _) => {}
                (Ground::Flat | Ground::Layered, _) => css.extend([("before:background", self.fills(fills)), ("before:opacity", "1".into())]),
            }
        }
        css.extend(pose.stroke.and_then(|color| Some((self.line?, self.sheet.hex(color)))));
        if !pose.shadows.is_empty() && !self.casts.is_empty() {
            css.push(("box-shadow", self.shadows(&pose.shadows)));
        }
        css
    }

    /// Under the pointer and pressed. A press is over a hover, so it says both.
    fn cues(&mut self) -> Css {
        let ways = Ways::of(self.looks(On::Hover).chain(self.looks(On::Press)));
        let hover = self.act(On::Hover).map(|act| Pose::of(On::Hover, &act.steps[0].1));
        let press = self.act(On::Press).map(|act| Pose::of(On::Press, &act.steps[0].1));
        let pressed = press.map(|press| hover.as_ref().map_or_else(|| press.clone(), |hover| hover.under(&press)));
        let only = |on: On| Ways { lean_x: ways.lean_x, lean_y: ways.lean_y, skew: ways.skew, ..Ways::of(self.looks(on)) };
        // A press alone must not have the hover say what only it changes.
        let hovered = if ways.bends() { ways } else { only(On::Hover) };
        let said = |pose: Option<&Pose>, ways: Ways| pose.map_or_else(Css::new, |pose| self.lying(&pose.lies, ways, false).into_iter().chain(self.painted(pose)).collect());
        let states = [said(hover.as_ref(), hovered), said(pressed.as_ref(), ways)];

        let mut out = Css::new();
        // Each property goes by the act that changes it; one both do, by the hover.
        let mut by: Vec<(&'static str, &Act)> = Vec::new();
        for (state, on) in states.iter().zip([On::Hover, On::Press]) {
            let Some(act) = self.act(on) else { continue };
            for (property, _) in state {
                if !by.iter().any(|(known, _)| known == property) && *property != "before:background" {
                    by.push((property, act));
                }
            }
        }
        if by.iter().any(|(property, _)| *property == "before:opacity") {
            out.extend(self.overlay(&states));
        }
        by.retain(|(property, act)| {
            let over = *property == "before:opacity";
            if over {
                out.push(("before:transition", format!("opacity {} {}{}", time(act.time), act.ease.css(), if act.delay > 0.0 { format!(" {}", time(act.delay)) } else { String::new() })));
            }
            !over
        });
        if !by.is_empty() {
            let names: Vec<&str> = by.iter().map(|(property, _)| if *property == "background" { "background-color" } else { property }).collect();
            out.push(("transition-property", names.join(", ")));
            let acts: Vec<&Act> = by.iter().map(|(_, act)| *act).collect();
            let rest = pace(&acts);
            // Down it goes at the pace of the press, and back up at that of the hover.
            if let Some(press) = self.act(On::Press) {
                let changes = pressed.as_ref().map_or_else(Vec::new, |_| self.changed(press));
                let down: Vec<&Act> = by.iter().map(|(property, act)| if changes.contains(property) { press } else { *act }).collect();
                let differs = pace(&down).into_iter().zip(&rest).filter(|(down, rest)| down.1 != rest.1);
                out.extend(differs.map(|(down, _)| (cued(1, down.0), down.1)));
            }
            out.extend(
                rest.into_iter()
                    .filter(|(name, value)| *name != "transition-delay" || value.split(", ").any(|delay| delay != "0s") || out.iter().any(|(other, _)| *other == "press:transition-delay"))
                    .collect::<Vec<_>>(),
            );
        }
        for (cue, state) in states.into_iter().enumerate() {
            out.extend(state.into_iter().map(|(property, value)| (cued(cue, property), value)));
        }
        if ways.leans() {
            // Seen from there all along, so that it leans evenly on its way.
            let eye = self.eye();
            set(&mut self.rest, "transform", eye);
        }
        out
    }

    /// The properties an act changes itself.
    fn changed(&self, act: &Act) -> Vec<&'static str> {
        let Some((_, look)) = act.steps.first() else { return Vec::new() };
        let pose = Pose::of(act.on, look);
        let ways = Ways::of(self.looks(On::Hover).chain(self.looks(On::Press)));
        let own = Ways::of(std::iter::once(look));
        let own = if ways.bends() && (own.turn || own.scale || own.bends()) { Ways { shift: own.shift, ..ways } } else { own };
        self.lying(&pose.lies, own, false).into_iter().chain(self.painted(&pose)).map(|(property, _)| property).collect()
    }

    /// The box a fill fades in with, under what the layer holds.
    fn overlay(&self, states: &[Css; 2]) -> Css {
        let first = states.iter().find_map(|state| held(state, "before:background")).unwrap_or_default();
        // Inside a border the corners are rounder by as much.
        let border = held(&self.rest, "border").and_then(|line| line.split(' ').next()).and_then(|width| width.strip_suffix("px")?.parse::<f32>().ok());
        let radius = held(&self.rest, "border-radius").and_then(|radius| radius.strip_suffix("px")?.parse::<f32>().ok());
        let round = border.zip(radius).map_or_else(|| "inherit".to_owned(), |(border, radius)| px((radius - border).max(0.0)));
        vec![
            ("before:content", "\"\"".into()),
            ("before:position", "absolute".into()),
            ("before:inset", "0".into()),
            ("before:z-index", "-1".into()),
            ("before:border-radius", round),
            ("before:background", first.to_owned()),
            ("before:opacity", "0".into()),
        ]
    }

    /// How it goes round within how it lies when hovered, for what a hover moves as well: a browser
    /// has no way to a state for a property that an animation holds.
    fn lying_within(&self, lies: &[f32; OPACITY], ways: Ways) -> Css {
        let plain = Stance { turn: 0.0, flip: 1.0, off: Vec2::ZERO, way: [1.0, 0.0, 0.0, 1.0] };
        let shift = || self.shift_in(plain, lies, true).replacen(' ', ", ", 1);
        let list = [
            ways.shift.then(|| format!("translate({})", shift())),
            ways.turn.then(|| format!("rotate({}deg)", fine(lies[ROTATE]))),
            ways.scale.then(|| format!("scale({})", sizes(lies[SCALE_X], lies[SCALE_Y]).replace(' ', ", "))),
        ];
        vec![("transform", list.into_iter().flatten().collect::<Vec<_>>().join(" "))]
    }

    /// The steps of an act that plays by itself, and how it plays. It adds to what else moves the
    /// layer in the same way, where CSS would have it take its place.
    fn played(&self, act: &'a Act) -> (Vec<String>, bool) {
        let ways = Ways::of(self.looks(act.on));
        let cued = Ways::of(self.looks(On::Hover).chain(self.looks(On::Press)));
        let enter = Ways::of(self.looks(On::Enter));
        let round = act.on == On::Loop;
        let within = round && ways.meets(cued) && !ways.bends() && !cued.bends();
        let adds = round && if within { enter.bends() } else { ways.meets(cued) || ways.meets(enter) };
        let poses: Vec<(f32, Pose)> = act.steps.iter().map(|(place, look)| (*place, Pose::of(act.on, look))).collect();
        // One that says nothing of what another step changes is there as drawn.
        let told: Vec<Css> = poses.iter().map(|(_, pose)| self.kept(pose)).collect();
        let mut names: Vec<&'static str> = Vec::new();
        told.iter().flatten().for_each(|(name, _)| {
            if !names.contains(name) {
                names.push(name)
            }
        });
        let paint = |css: &Css| names.iter().map(|name| (*name, held(css, name).map_or_else(|| self.drawn(name), str::to_owned))).collect::<Css>();
        let lying: Vec<(f32, Css)> = poses.iter().map(|(place, pose)| (*place, if within { self.lying_within(&pose.lies, ways) } else { self.lying(&pose.lies, ways, adds) })).collect();
        let painted: Vec<(f32, Css)> = poses.iter().zip(&told).map(|((place, _), css)| (*place, paint(css))).collect();

        let name = called(act, ways);
        let mut marks = Vec::new();
        if adds && ways.any() {
            marks.push(self.sheet.frames.keep(name, steps(&lying)));
            if !names.is_empty() {
                marks.push(self.sheet.frames.keep(if act.on == On::Enter { "appear" } else { "glow" }, steps(&painted)));
            }
        } else {
            let whole: Vec<(f32, Css)> = painted.into_iter().zip(lying).map(|((place, paint), (_, lies))| (place, paint.into_iter().chain(lies).collect())).collect();
            marks.push(self.sheet.frames.keep(name, steps(&whole)));
        }
        (marks.into_iter().map(|mark| format!("{mark} {}", plays(act))).collect(), adds)
    }

    /// Its paint at a step of keyframes, which have no pseudo element to fade.
    fn kept(&self, pose: &Pose) -> Css {
        let mut css = self.painted(pose);
        css.retain(|(name, _)| *name != "before:opacity");
        for (name, value) in &mut css {
            match *name {
                "before:background" => *name = "background",
                "background" if !value.contains("gradient(") => *name = "background-color",
                _ => {}
            }
        }
        css
    }

    /// A property as the layer has it when it does nothing.
    fn drawn(&self, property: &str) -> String {
        match property {
            "box-shadow" => self.shadows(&[]),
            "filter" => held(&self.rest, "filter").unwrap_or("blur(0)").to_owned(),
            "background-color" => held(&self.rest, "background").unwrap_or("transparent").to_owned(),
            _ => resting(property, |name| held(&self.rest, name)).unwrap_or_default(),
        }
    }

    /// Makes the layer at rest one that its acts can start from.
    fn ready(&mut self) {
        let ways = Ways::of(On::ALL.into_iter().flat_map(|on| self.looks(on)));
        if ways.any() && !self.stance.is_plain() {
            self.rest.retain(|(name, _)| !matches!(*name, "transform" | "transform-origin"));
            let Stance { turn, flip, off, .. } = self.stance;
            let place = |rest: &mut Css, side: &str, by: f64| {
                rest.iter_mut().find(|(name, _)| *name == side).map(|(_, value)| *value = px(value.trim_end_matches("px").parse::<f32>().unwrap_or_default() + by as f32))
            };
            let placed = held(&self.rest, "position") == Some("absolute") && held(&self.rest, "left").is_some();
            if placed {
                // It is placed by its box before the turn.
                place(&mut self.rest, "left", off.x);
                place(&mut self.rest, "top", off.y);
                self.stance.off = Vec2::ZERO;
            } else {
                self.rest.push(("translate", format!("{} {}", px(off.x as f32), px(off.y as f32))));
            }
            self.rest.push(("rotate", format!("{}deg", fine(turn))));
            if flip < 0.0 {
                self.rest.push(("scale", "1 -1".into()));
            }
        }
        if !self.casts.is_empty() {
            let none = self.shadows(&[]);
            set(&mut self.rest, "box-shadow", none);
        }
        let boxed = matches!(self.ground, Ground::Flat | Ground::Layered);
        if self.line.is_none() && boxed && held(&self.rest, "after:background").is_none() && On::ALL.into_iter().flat_map(|on| self.looks(on)).any(|look| look.stroke.is_some()) {
            // The viewer gives one with no stroke a line of 1 px inside.
            self.rest.extend([("outline", "1px solid transparent".into()), ("outline-offset", "-1px".into())]);
            self.line = Some("outline-color");
        }
    }
}

fn sizes(x: f32, y: f32) -> String {
    if x == y { fine(x) } else { format!("{} {}", fine(x), fine(y)) }
}

/// How long, by which curve and after what the properties of a transition go; said once where all
/// go alike.
fn pace(acts: &[&Act]) -> Css {
    let list = |of: &dyn Fn(&Act) -> String| {
        let all: Vec<String> = acts.iter().map(|act| of(act)).collect();
        if all.windows(2).all(|pair| pair[0] == pair[1]) { all.into_iter().next().unwrap_or_default() } else { all.join(", ") }
    };
    vec![("transition-duration", list(&|act| time(act.time))), ("transition-timing-function", list(&|act| act.ease.css())), ("transition-delay", list(&|act| time(act.delay)))]
}

/// How keyframes play: the time, the curve of each step, and how often.
fn plays(act: &Act) -> String {
    let mut words = vec![time(act.time), act.ease.css()];
    if act.delay > 0.0 {
        words.push(time(act.delay));
    }
    if act.on == On::Enter {
        // It waits as it will come in.
        words.extend((act.delay > 0.0).then(|| "backwards".to_owned()));
    } else {
        // CSS counts there and back as two.
        words.push(act.times.map_or_else(|| "infinite".to_owned(), |times| fine(times * if act.alternate { 2.0 } else { 1.0 })));
        words.extend(act.alternate.then(|| "alternate".to_owned()));
    }
    words.join(" ")
}

/// What a person would call it, by what moves the most. Tailwind has names of its own (`spin`,
/// `pulse`, `ping`, `bounce`), which are left to it.
fn called(act: &Act, ways: Ways) -> &'static str {
    let first = &act.steps[0].1.numbers;
    let more = |a: usize, b: usize| first[a].or(first[b]).unwrap_or(0.0);
    let says = |at: usize| act.steps.iter().any(|(_, look)| look.numbers[at].is_some());
    let across = says(X) || says(X_PART);
    match act.on {
        On::Enter if ways.shift && !across => {
            if more(Y, Y_PART) < 0.0 {
                "drop"
            } else {
                "rise"
            }
        }
        On::Enter if ways.shift => "slide",
        On::Enter if ways.scale => "grow",
        On::Enter if ways.turn || ways.bends() => "unfold",
        On::Enter => "appear",
        _ if ways.turn => "turn",
        _ if ways.bends() => "sway",
        _ if ways.shift => {
            if across {
                "drift"
            } else {
                "float"
            }
        }
        _ if ways.scale => "swell",
        _ if says(OPACITY) => "fade",
        _ => "glow",
    }
}

fn steps(steps: &[(f32, Css)]) -> String {
    let one = |(place, css): &(f32, Css)| {
        let place = if *place <= 0.0 {
            "from".to_owned()
        } else if *place >= 1.0 {
            "to".to_owned()
        } else {
            format!("{}%", fine((*place * 1e6).round() / 1e4))
        };
        let lines: String = css.iter().map(|(name, value)| format!("    {name}: {value};\n")).collect();
        format!("  {place} {{\n{lines}  }}\n")
    };
    steps.iter().map(one).collect()
}

/// Whether a layer leans to the pointer, which takes a script to know where that is.
pub fn tilts(layer: &Layer) -> bool {
    layer.acts.iter().flat_map(|act| &act.steps).any(|(_, look)| look.numbers[TILT].is_some())
}

/// Has an element do what its layer does.
pub fn add(sheet: &Sheet, layer: &Layer, element: &mut Element) {
    if layer.acts.is_empty() {
        return;
    }
    let mut mover = Mover::new(sheet, layer, element);
    mover.ready();
    let cues = mover.cues();
    let (mut playing, mut adding) = (Vec::new(), Vec::new());
    for on in [On::Enter, On::Loop] {
        let Some(act) = mover.act(on) else { continue };
        let (marks, adds) = mover.played(act);
        adding.extend(marks.iter().enumerate().map(|(at, _)| if adds && at == 0 { "add" } else { "replace" }));
        playing.extend(marks);
        if Ways::of(mover.looks(act.on)).leans() {
            let eye = mover.eye();
            set(&mut mover.rest, "transform", eye);
        }
    }
    let mut css = mover.rest;
    if cues.iter().any(|(name, _)| *name == "before:z-index") {
        hold_under(&mut css);
    }
    css.extend(cues);
    if !playing.is_empty() {
        css.push(("animation", playing.join(", ")));
    }
    if adding.contains(&"add") {
        css.push(("animation-composition", if adding.iter().all(|adds| *adds == "add") { "add".into() } else { adding.join(", ") }));
    }
    element.css = css;
    element.tilts = tilts(layer);
}
