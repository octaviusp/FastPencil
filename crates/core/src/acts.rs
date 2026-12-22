//! What a layer does: under the pointer, pressed, as it comes in, and for as long as it is seen.
//!
//! An act is words, much as in CSS: `y=-4 scale=1.03 200ms spring`. The layer as it was drawn is
//! how it rests, so an act only says what differs. `>` goes between steps, a `%` in front of one
//! says when, and a loop goes from the layer as drawn to its last step.

use crate::gradient::{self, Fill};
use crate::page::{Effect, Rgba};
use crate::{Error, Result};

/// When a layer does something. The order is the one they are laid over each other in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum On {
    Enter,
    Loop,
    Hover,
    Press,
}

impl On {
    pub const ALL: [Self; 4] = [Self::Enter, Self::Loop, Self::Hover, Self::Press];

    pub fn key(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Loop => "loop",
            Self::Hover => "hover",
            Self::Press => "press",
        }
    }

    pub fn named(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|on| on.key() == key)
    }

    fn example(self) -> &'static str {
        match self {
            Self::Enter => "opacity=0 y=24 500ms out",
            Self::Loop => "rotate=360 8s linear",
            Self::Hover => "y=-4 scale=1.03 200ms spring",
            Self::Press => "scale=0.97 80ms",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ease {
    Bezier([f32; 4]),
    /// How much it goes past the end, from 0 to 0.9.
    Spring(f32),
    Steps(u16),
}

pub const LINEAR: Ease = Ease::Bezier([0.0, 0.0, 1.0, 1.0]);

/// The names of the usual curves. `in`, `out` and `in-out` are Tailwind's.
const EASES: [(&str, Ease); 7] = [
    ("linear", LINEAR),
    ("ease", Ease::Bezier([0.25, 0.1, 0.25, 1.0])),
    ("in", Ease::Bezier([0.4, 0.0, 1.0, 1.0])),
    ("out", Ease::Bezier([0.0, 0.0, 0.2, 1.0])),
    ("in-out", Ease::Bezier([0.4, 0.0, 0.2, 1.0])),
    ("spring", Ease::Spring(0.25)),
    ("bounce", Ease::Spring(0.6)),
];

impl Ease {
    pub fn read(word: &str) -> Option<Self> {
        let name = word.strip_prefix("ease-").unwrap_or(word);
        if let Some((_, ease)) = EASES.iter().find(|(known, _)| *known == name) {
            return Some(*ease);
        }
        let (name, inside) = word.strip_suffix(')')?.split_once('(')?;
        let numbers: Vec<f32> = inside.split(',').map(|part| part.trim().parse().ok().filter(|number: &f32| number.is_finite())).collect::<Option<_>>()?;
        match (name, &numbers[..]) {
            ("bezier" | "cubic-bezier", &[a, b, c, d]) if (0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&c) => Some(Self::Bezier([a, b, c, d])),
            ("spring", &[bounce]) if (0.0..=0.9).contains(&bounce) => Some(Self::Spring(bounce)),
            ("steps", &[count]) if (1.0..=1000.0).contains(&count) => Some(Self::Steps(count as u16)),
            _ => None,
        }
    }

    /// How far along it is, `t` of the way through its time. A spring goes past 1.
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Bezier([a, b, c, d]) if a == b && c == d => t,
            Self::Bezier([x1, y1, x2, y2]) => {
                let curve = |a: f32, b: f32, s: f32| ((1.0 - 3.0 * b + 3.0 * a) * s + (3.0 * b - 6.0 * a)) * s * s + 3.0 * a * s;
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..18 {
                    let middle = (low + high) / 2.0;
                    if curve(x1, x2, middle) < t { low = middle } else { high = middle }
                }
                curve(y1, y2, (low + high) / 2.0)
            }
            Self::Spring(bounce) => {
                if t >= 1.0 {
                    return 1.0;
                }
                // Still by its end, whatever the bounce.
                let damping = 1.0 - bounce;
                let speed = 6.9 / damping;
                let fade = (-damping * speed * t).exp();
                let turn = speed * (1.0 - damping * damping).max(1e-6).sqrt();
                1.0 - fade * ((turn * t).cos() + damping * speed / turn * (turn * t).sin())
            }
            Self::Steps(count) => (t * f32::from(count)).floor() / f32::from(count),
        }
    }

    /// As CSS writes it.
    pub fn css(self) -> String {
        match self {
            Self::Bezier([a, b, c, d]) if a == b && c == d => "linear".into(),
            Self::Bezier([a, b, c, d]) => format!("cubic-bezier({a}, {b}, {c}, {d})"),
            Self::Steps(count) => format!("steps({count})"),
            Self::Spring(_) => {
                const POINTS: usize = 24;
                let points = (0..=POINTS).map(|at| crate::tokens::number((f64::from(self.at(at as f32 / POINTS as f32)) * 1000.0).round() / 1000.0));
                format!("linear({})", points.collect::<Vec<_>>().join(", "))
            }
        }
    }
}

/// The numbers a look can change, by their place in [`Look::numbers`]. Those before `OPACITY` add
/// to how the layer lies; the others take the place of its own.
pub mod number {
    pub const X: usize = 0;
    /// In parts of the layer's own width.
    pub const X_PART: usize = 1;
    pub const Y: usize = 2;
    pub const Y_PART: usize = 3;
    pub const SCALE_X: usize = 4;
    pub const SCALE_Y: usize = 5;
    pub const ROTATE: usize = 6;
    pub const ROTATE_X: usize = 7;
    pub const ROTATE_Y: usize = 8;
    pub const SKEW: usize = 9;
    /// Leans to the pointer by up to this many degrees.
    pub const TILT: usize = 10;
    pub const OPACITY: usize = 11;
    pub const BLUR: usize = 12;
    pub const RADIUS: usize = 13;
    pub const COUNT: usize = 14;
}
use number::*;

/// What a layer lies like when it does nothing.
pub const REST: [f32; OPACITY] = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];

/// How a layer looks at a step: only what is not as drawn.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub numbers: [Option<f32>; COUNT],
    pub fill: Option<Vec<Fill>>,
    pub stroke: Option<Rgba>,
    pub shadow: Option<Vec<Effect>>,
}

impl Look {
    /// Its fill, when that is one color and nothing else.
    pub fn color(&self) -> Option<Rgba> {
        match self.fill.as_deref()? {
            [Fill { ink: gradient::Ink::Color(color), blend: crate::page::Blend::Normal }] => Some(*color),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    pub on: On,
    /// Where along its time each look is reached, from 0 to 1.
    pub steps: Vec<(f32, Look)>,
    /// In seconds.
    pub time: f32,
    pub delay: f32,
    pub ease: Ease,
    /// It goes back the way it came.
    pub alternate: bool,
    /// How many times a loop runs; none is for ever.
    pub times: Option<f32>,
    /// It is the layers inside that come in, each this many seconds after the one before.
    pub stagger: Option<f32>,
    /// The pointer over the button, card or link around it counts as over it.
    pub group: bool,
}

/// All that a layer does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Acts(pub Vec<Act>);

/// The keys FastPencil has for what the format has no place for.
pub const KEPT: [&str; 5] = ["enter", "loop", "hover", "press", "shader"];

impl Acts {
    /// Reads what a layer keeps, its tokens written out by now. What this version cannot read is
    /// left out.
    pub fn of(kept: &[(&'static str, String)]) -> Option<Self> {
        let acts: Vec<Act> = kept.iter().filter_map(|(key, text)| Act::read(On::named(key)?, text).ok()).collect();
        (!acts.is_empty()).then_some(Self(acts))
    }

    pub fn on(&self, on: On) -> Option<&Act> {
        self.0.iter().find(|act| act.on == on)
    }
}

const KEYS: &str = "x y scale scaleX scaleY rotate rotateX rotateY skew tilt opacity blur radius fill stroke shadow delay stagger times";

fn fail<T>(message: String) -> Result<T> {
    Err(Error::Edit(message))
}

/// `200ms` or `0.2s`, in seconds.
fn seconds(word: &str) -> Option<f32> {
    let (number, scale) = word.strip_suffix("ms").map(|number| (number, 0.001)).or_else(|| Some((word.strip_suffix('s')?, 1.0)))?;
    number.parse::<f32>().ok().filter(|time| (0.0..=3_600_000.0).contains(time)).map(|time| time * scale)
}

/// Words split by spaces, but for those in quotes: `fill='linear 90 #F00 #00F'` is one, as is
/// `fill=linear_90_#F00_#00F`.
fn words(text: &str) -> Vec<String> {
    let (mut made, mut word, mut quote) = (Vec::new(), String::new(), None);
    for next in text.chars() {
        match (next, quote) {
            (_, Some(close)) if next == close => quote = None,
            ('"' | '\'', None) => quote = Some(next),
            (next, None) if next.is_whitespace() => made.push(std::mem::take(&mut word)),
            _ => word.push(next),
        }
    }
    made.push(word);
    made.retain(|word| !word.is_empty());
    made
}

impl Act {
    /// Reads an act as it is written after its key.
    pub fn read(on: On, text: &str) -> Result<Self> {
        let key = on.key();
        let form = || format!("write it as {key}=\"{}\"", on.example());
        let mut act = Self { on, steps: Vec::new(), time: if on == On::Loop { 2.0 } else { 0.0 }, delay: 0.0, ease: if on == On::Enter { EASES[3].1 } else { EASES[4].1 }, alternate: false, times: None, stagger: None, group: false };
        let mut times = 0;
        let mut steps: Vec<(Option<f32>, Look)> = vec![(None, Look::default())];
        for word in words(text) {
            let (at, look) = steps.last_mut().expect("there is one from the start");
            if word == ">" {
                steps.push((None, Look::default()));
            } else if let Some((name, value)) = word.split_once('=') {
                match name {
                    "delay" | "stagger" => {
                        let Some(time) = seconds(value) else { return fail(format!("{key}: {name}={value} is no time: write {name}=80ms")) };
                        if name == "delay" { act.delay = time } else { act.stagger = Some(time) }
                    }
                    "times" => match value.parse::<f32>().ok().filter(|times| *times > 0.0 && on == On::Loop) {
                        Some(times) => act.times = Some(times),
                        None => return fail(format!("{key}: times={value} is for a loop, as in times=3")),
                    },
                    _ => look.set(key, name, value)?,
                }
            } else if let Some(time) = seconds(&word) {
                if times == 0 { act.time = time } else { act.delay = time }
                times += 1;
            } else if let Some(place) = word.strip_suffix('%').and_then(|place| place.parse::<f32>().ok()).filter(|place| (0.0..=100.0).contains(place)) {
                *at = Some(place / 100.0);
            } else if let Some(ease) = Ease::read(&word) {
                act.ease = ease;
            } else {
                match word.as_str() {
                    "alternate" if on == On::Loop => act.alternate = true,
                    "infinite" if on == On::Loop => act.times = None,
                    "group" if matches!(on, On::Hover | On::Press) => act.group = true,
                    "alternate" | "group" | "infinite" => return fail(format!("{key}: {word} is not for {key}; {}", form())),
                    _ => return fail(format!("{key}: \"{word}\" means nothing here; {}. Curves are linear, in, out, in-out, spring, spring(0.4), bezier(.2,0,0,1), steps(8)", form())),
                }
            }
        }
        if times == 0 {
            act.time = match on {
                On::Enter => 0.5,
                On::Loop => 2.0,
                On::Hover => 0.2,
                On::Press => 0.1,
            };
        }
        act.time = act.time.max(0.001);
        if steps.iter().all(|(_, look)| *look == Look::default()) {
            return fail(format!("{key} changes nothing; {}", form()));
        }
        if steps.len() > 1 && matches!(on, On::Hover | On::Press) {
            return fail(format!("{key} goes to one look: steps with > are for loop and enter"));
        }
        if act.stagger.is_some() && on != On::Enter {
            return fail(format!("{key}: stagger is for enter; {}", form()));
        }
        let count = steps.len() as f32;
        // From the layer as drawn to the last step or, as it comes in, from the first one to it.
        let even = |at: usize| if on == On::Enter { at as f32 / count } else { (at + 1) as f32 / count };
        act.steps = steps.into_iter().enumerate().map(|(at, (place, look))| (place.unwrap_or_else(|| even(at)), look)).collect();
        if act.steps.windows(2).any(|pair| pair[1].0 < pair[0].0) {
            return fail(format!("{key}: the steps only go forward: 0% ... > 40% ... > 100% ..."));
        }
        Ok(act)
    }

    /// How it looks `t` of the way through its time, before its curve, which each step has anew.
    pub fn at(&self, t: f32) -> Sample {
        let rest = Look::default();
        let next = self.steps.iter().position(|(place, _)| *place > t);
        let (from, to) = match next {
            Some(0) => ((0.0, &rest), (self.steps[0].0, &self.steps[0].1)),
            Some(at) => ((self.steps[at - 1].0, &self.steps[at - 1].1), (self.steps[at].0, &self.steps[at].1)),
            None => {
                let (place, look) = &self.steps[self.steps.len() - 1];
                if *place >= 1.0 {
                    return Sample::between(look, look, 1.0);
                }
                ((*place, look), (1.0, &rest))
            }
        };
        Sample::between(from.1, to.1, self.ease.at((t - from.0) / (to.0 - from.0).max(1e-6)))
    }

    /// How long all of it takes, for one that ends.
    pub fn length(&self) -> f32 {
        self.delay + self.time * self.times.unwrap_or(1.0) * if self.alternate { 2.0 } else { 1.0 }
    }

    /// Where in its time a loop is, `age` seconds after it began.
    pub fn turn(&self, age: f32) -> f32 {
        let turns = ((age - self.delay) / self.time).max(0.0);
        let whole = if self.alternate { 2.0 } else { 1.0 };
        if self.times.is_some_and(|times| turns >= times * whole) {
            // It rests where CSS leaves it: as drawn.
            return 0.0;
        }
        let part = turns % whole;
        if part > 1.0 { 2.0 - part } else { part }
    }
}

/// What an act makes of a layer at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// How it lies, whole.
    pub lies: [f32; OPACITY],
    /// Opacity, blur and radius: the value and how much of it, over the layer's own.
    pub pulls: [(f32, f32); COUNT - OPACITY],
    pub fill: (Rgba, f32),
    pub stroke: (Rgba, f32),
    /// How much its other shadow shows, and its other fill where that is more than a color.
    pub shadow: f32,
    pub paint: f32,
}

impl Sample {
    pub const NONE: Self = Self { lies: REST, pulls: [(0.0, 0.0); COUNT - OPACITY], fill: ([0.0; 4], 0.0), stroke: ([0.0; 4], 0.0), shadow: 0.0, paint: 0.0 };

    /// From one look to another. A curve may go past the end: places do too, colors do not.
    fn between(from: &Look, to: &Look, t: f32) -> Self {
        let near = t.clamp(0.0, 1.0);
        let pull = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => (a + (b - a) * near, 1.0),
            (Some(a), None) => (a, 1.0 - near),
            (None, Some(b)) => (b, near),
            (None, None) => (0.0, 0.0),
        };
        let color = |a: Option<Rgba>, b: Option<Rgba>| match (a, b) {
            (Some(a), Some(b)) => (std::array::from_fn(|at| a[at] + (b[at] - a[at]) * near), 1.0),
            (Some(a), None) => (a, 1.0 - near),
            (None, Some(b)) => (b, near),
            (None, None) => ([0.0; 4], 0.0),
        };
        let there = |a: bool, b: bool| f32::from(u8::from(a)) * (1.0 - near) + f32::from(u8::from(b)) * near;
        let more = |look: &Look| look.fill.is_some() && look.color().is_none();
        Self {
            lies: std::array::from_fn(|at| {
                let (a, b) = (from.numbers[at].unwrap_or(REST[at]), to.numbers[at].unwrap_or(REST[at]));
                a + (b - a) * t
            }),
            pulls: std::array::from_fn(|at| pull(from.numbers[OPACITY + at], to.numbers[OPACITY + at])),
            fill: color(from.color(), to.color()),
            stroke: color(from.stroke, to.stroke),
            shadow: there(from.shadow.is_some(), to.shadow.is_some()),
            paint: there(more(from), more(to)),
        }
    }

    /// This much of it.
    pub fn part(mut self, by: f32) -> Self {
        let near = by.clamp(0.0, 1.0);
        self.lies = std::array::from_fn(|at| REST[at] + (self.lies[at] - REST[at]) * by);
        self.pulls.iter_mut().for_each(|(_, much)| *much *= near);
        for much in [&mut self.fill.1, &mut self.stroke.1, &mut self.shadow, &mut self.paint] {
            *much *= near;
        }
        self
    }
}

impl Look {
    fn set(&mut self, act: &str, key: &str, value: &str) -> Result<()> {
        let plain = |unit: &str| value.trim_end_matches(unit).parse::<f32>().ok().filter(|number| number.is_finite());
        let wrong = |told: &str| fail(format!("{act}: {key}={value} {told}"));
        // `_` stands for a space, as in Tailwind.
        let spaced = value.replace('_', " ");
        let (at, number) = match key {
            "x" | "y" => {
                let (whole, part) = if key == "x" { (X, X_PART) } else { (Y, Y_PART) };
                match value.strip_suffix('%').map(str::parse::<f32>) {
                    Some(Ok(number)) => (part, Some(number / 100.0)),
                    Some(Err(_)) => (part, None),
                    None => (whole, plain("px")),
                }
            }
            "scale" => {
                let Some(scale) = plain("").filter(|scale| scale.abs() <= 100.0) else { return wrong("is no number: write scale=1.05") };
                (self.numbers[SCALE_X], self.numbers[SCALE_Y]) = (Some(scale), Some(scale));
                return Ok(());
            }
            "scaleX" => (SCALE_X, plain("")),
            "scaleY" => (SCALE_Y, plain("")),
            "rotate" | "rotateZ" => (ROTATE, plain("deg")),
            "rotateX" => (ROTATE_X, plain("deg")),
            "rotateY" => (ROTATE_Y, plain("deg")),
            "skew" | "skewX" => (SKEW, plain("deg").filter(|skew| skew.abs() < 85.0)),
            "tilt" if act != "hover" => return wrong("leans to the pointer: it goes in hover"),
            "tilt" => (TILT, plain("deg").filter(|tilt| tilt.abs() <= 60.0)),
            "opacity" => match plain("").filter(|opacity| (0.0..=1.0).contains(opacity)) {
                None => return wrong("is out of range: write a number from 0 to 1"),
                found => (OPACITY, found),
            },
            "blur" => (BLUR, plain("px").filter(|blur| (0.0..=1000.0).contains(blur))),
            "radius" => (RADIUS, plain("px").filter(|radius| *radius >= 0.0)),
            "fill" => {
                self.fill = Some(match gradient::fills(&spaced)? {
                    Some(fills) => fills,
                    None => match crate::edit::hex(value) {
                        Some(color) => vec![Fill { ink: gradient::Ink::Color(color), blend: crate::page::Blend::Normal }],
                        None => return wrong("is not a color: write #RRGGBB, $variable or a gradient, as fill='linear 90 #F00 #00F'"),
                    },
                });
                return Ok(());
            }
            "stroke" => match crate::edit::hex(value) {
                Some(color) => {
                    self.stroke = Some(color);
                    return Ok(());
                }
                None => return wrong("is not a color: write #RRGGBB or $variable"),
            },
            "shadow" => {
                self.shadow = Some(if spaced == "none" { Vec::new() } else { spaced.split(',').map(shadow).collect::<Option<_>>().ok_or_else(|| Error::Edit(format!("{act}: shadow={value}: write it as shadow=0_12_32_#00000033, which is x y blur color")))? });
                return Ok(());
            }
            _ => {
                let told = match key {
                    "translateX" | "translateY" | "translate" => "it is x and y here",
                    "w" | "h" | "width" | "height" => "layers keep their size as they move: write scaleX or scaleY",
                    "backgroundColor" | "background" | "color" | "bg" => "it is fill here",
                    "duration" | "transition" => "write the time by itself: 200ms",
                    "ease" | "easing" => "write the curve by itself: spring",
                    "repeat" => "write times=3; with none a loop runs for ever",
                    _ => return Err(crate::select::unknown("key", key, KEYS.split(' '))),
                };
                return fail(format!("{act}: no key \"{key}\": {told}"));
            }
        };
        if number.is_none() {
            return wrong("is no number that fits here");
        }
        self.numbers[at] = number;
        Ok(())
    }
}

/// `0 12 32 #00000033`, with a spread before the color and `inset` in front where wanted.
fn shadow(text: &str) -> Option<Effect> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let inner = words.first() == Some(&"inset");
    if inner {
        words.remove(0);
    }
    let (color, lengths) = words.split_last()?;
    let lengths: Vec<f32> = lengths.iter().map(|word| word.trim_end_matches("px").parse().ok().filter(|length: &f32| length.is_finite())).collect::<Option<_>>()?;
    let (x, y, blur, spread) = match lengths[..] {
        [x, y, blur] => (x, y, blur, 0.0),
        [x, y, blur, spread] => (x, y, blur, spread),
        _ => return None,
    };
    (blur >= 0.0).then_some(Effect::Shadow { inner, color: crate::edit::hex(color)?, x, y, blur, spread })
}

/// The `$tokens` a text names, as `$color/accent`.
pub fn tokens(text: &str) -> Vec<&str> {
    let ends = |next: char| next.is_whitespace() || matches!(next, '_' | '\'' | '"' | ',' | '+' | '{' | ';');
    text.match_indices('$').map(|(at, _)| &text[at..at + text[at..].find(ends).unwrap_or(text.len() - at)]).filter(|token| token.len() > 1).collect()
}

/// A text with the color of each token it names in its place.
pub fn colored(text: &str, color: impl Fn(&str) -> Option<Rgba>) -> String {
    let mut named = tokens(text);
    // A longer name goes before one it starts with.
    named.sort_by_key(|name| std::cmp::Reverse(name.len()));
    named.iter().fold(text.to_owned(), |text, name| text.replace(name, &crate::ascii::hex(color(&name[1..]).unwrap_or([0.5, 0.5, 0.5, 1.0]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(on: On, text: &str) -> Act {
        Act::read(on, text).unwrap()
    }

    #[test]
    fn an_act_reads_as_css_does() {
        let lift = act(On::Hover, "y=-4 scale=1.03 shadow=0_12_32_#00000033 fill=#4F46E5 300ms 50ms spring");
        assert_eq!((lift.time, lift.delay, lift.ease, lift.steps.len()), (0.3, 0.05, Ease::Spring(0.25), 1));
        let there = lift.at(1.0);
        assert_eq!((there.lies[Y], there.lies[SCALE_X], there.shadow, there.fill.1), (-4.0, 1.03, 1.0, 1.0));
        assert_eq!(lift.at(0.0), Sample { fill: (there.fill.0, 0.0), ..Sample::NONE });
        let spin = act(On::Loop, "rotate=360 8s linear");
        assert!((spin.at(spin.turn(6.0)).lies[ROTATE] - 270.0).abs() < 0.01 && spin.turn(8.0) == 0.0);
        let float = act(On::Loop, "y=-10 1s linear alternate");
        assert!((float.at(float.turn(1.5)).lies[Y] + 5.0).abs() < 1e-3);
        assert_eq!(act(On::Loop, "scale=2 1s times=2").turn(2.5), 0.0);
        let gradient = act(On::Hover, "fill='linear 90 #F00 #00F'");
        assert!(gradient.at(1.0).paint == 1.0 && gradient == act(On::Hover, "fill=linear_90_#F00_#00F"));
    }

    #[test]
    fn steps_go_from_the_layer_as_drawn_and_back_to_it() {
        let pulse = act(On::Loop, "opacity=0.2 > 60% opacity=0.8 1s linear");
        // The first has no place of its own: half way of two.
        assert_eq!(pulse.at(0.25).pulls[0], (0.2, 0.5));
        assert!((pulse.at(0.55).pulls[0].0 - 0.5).abs() < 1e-4);
        assert!((pulse.at(0.8).pulls[0].1 - 0.5).abs() < 1e-4);
        let enter = act(On::Enter, "opacity=0 y=20 400ms linear");
        assert_eq!((enter.at(0.0).pulls[0], enter.at(0.0).lies[Y]), ((0.0, 1.0), 20.0));
        assert_eq!((enter.at(1.0).pulls[0].1, enter.at(1.0).lies[Y]), (0.0, 0.0));
    }

    #[test]
    fn curves_begin_and_end_where_they_should() {
        for (name, ease) in EASES {
            assert!(ease.at(0.0).abs() < 1e-3 && (ease.at(1.0) - 1.0).abs() < 1e-3, "{name}");
        }
        assert!((0..100).any(|at| Ease::Spring(0.6).at(at as f32 / 100.0) > 1.05));
        assert!((0..100).all(|at| Ease::Spring(0.0).at(at as f32 / 100.0) <= 1.0));
        assert!((Ease::Bezier([0.42, 0.0, 0.58, 1.0]).at(0.5) - 0.5).abs() < 1e-3);
        assert_eq!(Ease::Steps(4).at(0.6), 0.5);
        assert!(Ease::Spring(0.25).css().starts_with("linear(0, "));
    }

    #[test]
    fn what_is_wrong_is_told_with_what_to_write() {
        for (on, text, told) in [
            (On::Hover, "200ms", "changes nothing"),
            (On::Hover, "translateY=4", "x and y here"),
            (On::Hover, "wdith=4", "no key"),
            (On::Hover, "opacity=4", "from 0 to 1"),
            (On::Hover, "y=4 quick", "\"quick\" means nothing"),
            (On::Hover, "y=1 > y=2", "one look"),
            (On::Press, "tilt=4", "goes in hover"),
            (On::Loop, "y=4 stagger=20ms", "stagger is for enter"),
            (On::Loop, "60% y=4 > 20% y=2", "only go forward"),
            (On::Hover, "shadow=4", "shadow=0_12_32"),
        ] {
            let error = Act::read(on, text).unwrap_err().to_string();
            assert!(error.contains(told), "{text}: {error}");
        }
    }

    #[test]
    fn tokens_take_their_color() {
        let text = "fill=$color/accent-strong stroke=$color/accent 'linear 90 $a $b'";
        assert_eq!(tokens(text), ["$color/accent-strong", "$color/accent", "$a", "$b"]);
        let colored = colored(text, |name| Some(if name.ends_with("strong") { [1.0; 4] } else { [0.0, 0.0, 0.0, 1.0] }));
        assert_eq!(colored.to_lowercase(), "fill=#ffffff stroke=#000000 'linear 90 #000000 #000000'");
    }
}
