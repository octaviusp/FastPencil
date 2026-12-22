//! Declarations as Tailwind 4 utilities. Shorthands are read into the longhands they set, each
//! longhand is spelled with the utility people write for it, and what has none is written
//! `[property:value]`, so a declaration is never lost. This says how a look is spelled; which
//! class wins where several style one layer is `cascade`'s to settle.

use super::style::Css;
use crate::tokens::{Space, Theme, number};

/// A longhand, or one of the parts Tailwind composes a property from, and its value.
pub type Atom = (&'static str, String);

const PADDING: [&str; 4] = ["padding-top", "padding-right", "padding-bottom", "padding-left"];
const WIDTHS: [&str; 4] = ["border-top-width", "border-right-width", "border-bottom-width", "border-left-width"];
pub const COLORS: [&str; 4] = ["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"];
const CORNERS: [&str; 4] = ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"];

/// The utilities that set these longhands behind a `variant` (`hover:`, or nothing), in the order
/// Tailwind's own formatter gives them. For a list of declarations, give its [`atoms`]. `alone`
/// says that no other class sets the same on the element.
pub fn classes(atoms: Vec<Atom>, variant: &str, important: bool, alone: bool, theme: &Theme) -> Vec<String> {
    let mark = if important { "!" } else { "" };
    let written = |utility: String| {
        // Who asks for less motion gets what is at its end, and no way there.
        let still = (utility.starts_with("transition-") && utility != "transition-none").then(|| format!("{variant}motion-reduce:transition-none{mark}"));
        let safe = if utility.starts_with("animate-[") { "motion-safe:" } else { "" };
        std::iter::once(format!("{variant}{safe}{utility}{mark}")).chain(still)
    };
    spell(atoms, theme, alone).into_iter().flat_map(written).collect()
}

/// What a longhand holds when nothing sets it, over Tailwind's own reset. Empty where that is up
/// to the element.
pub fn initial(atom: &str) -> &'static str {
    match atom {
        "width" | "height" | "min-width" | "min-height" | "top" | "left" | "align-self" => "auto",
        "max-width" | "shadow" | "inset-shadow" | "text-shadow" | "blur" | "backdrop-blur" | "rotate" | "scale" | "transform" | "text-decoration" | "background-image" | "animation" | "transition-property" => "none",
        "translate-x" | "translate-y" => "0",
        "mix-blend-mode" | "background-blend-mode" => "normal",
        "background-clip" => "border-box",
        "background-repeat" => "repeat",
        "position" => "static",
        "flex" => "0 1 auto",
        "flex-shrink" | "opacity" => "1",
        "flex-direction" => "row",
        "flex-wrap" => "nowrap",
        "align-items" | "justify-content" | "font-style" | "letter-spacing" | "white-space" => "normal",
        "overflow" => "visible",
        "background-color" => "transparent",
        "border-style" | "outline-style" => "solid",
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" | "outline-color" => "currentcolor",
        "transform-origin" => "50% 50%",
        "text-align" => "start",
        "color" => "inherit",
        "font-weight" => "400",
        "object-fit" => "fill",
        "background-position" => "0 0",
        "background-size" => "auto",
        _ if PADDING.contains(&atom) || WIDTHS.contains(&atom) || CORNERS.contains(&atom) => "0",
        "margin-top" | "margin-bottom" | "margin-left" | "row-gap" | "column-gap" | "outline-width" | "outline-offset" => "0",
        _ => "",
    }
}

/// The value that takes back what another rule set.
fn undone(atom: &str) -> String {
    match (atom, initial(atom)) {
        ("display", _) => "block",
        ("line-height", _) => "normal",
        (_, "") => "unset",
        (_, initial) => initial,
    }
    .into()
}

/// Splits at a separator outside parentheses and quotes.
fn split(value: &str, separator: char) -> Vec<&str> {
    let (mut depth, mut quote, mut from) = (0usize, None, 0);
    let mut parts = Vec::new();
    for (at, letter) in value.char_indices() {
        match (quote, letter) {
            (Some(open), _) if open == letter => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(letter),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, _) if letter == separator && depth == 0 => {
                parts.push(value[from..at].trim());
                from = at + letter.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(value[from..].trim());
    parts.retain(|part| !part.is_empty());
    parts
}

/// The four sides of a shorthand that leaves out the ones it repeats.
fn sides(value: &str) -> [&str; 4] {
    match split(value, ' ')[..] {
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        [a, ..] => [a; 4],
        [] => ["0"; 4],
    }
}

struct Atoms(Vec<Atom>);

impl Atoms {
    /// The last declaration of a property holds.
    fn set(&mut self, name: &'static str, value: impl Into<String>) {
        self.0.retain(|(other, _)| *other != name);
        self.0.push((name, value.into()));
    }

    fn all(&mut self, names: [&'static str; 4], values: [&str; 4]) {
        names.into_iter().zip(values).for_each(|(name, value)| self.set(name, value));
    }

    /// A border or an outline: its width, style, and color. One of no width has no more to say.
    fn line(&mut self, widths: &[&'static str], style: &'static str, colors: &[&'static str], value: &str) {
        if let [width, dashes, color] = split(value, ' ')[..] {
            widths.iter().for_each(|name| self.set(name, width));
            self.set(style, dashes);
            colors.iter().for_each(|name| self.set(name, color));
        } else {
            widths.iter().for_each(|name| self.set(name, "0"));
        }
    }

    /// CSS resets the color and image a background does not name, and so do these.
    fn background(&mut self, value: &str) {
        let layers = split(value, ',');
        let images: Vec<&str> = layers.iter().filter(|layer| layer.contains("gradient(") || layer.starts_with("url(")).copied().collect();
        if images.is_empty() {
            self.set("background-color", if matches!(value, "" | "unset") { "transparent" } else { value });
            return self.set("background-image", "none");
        }
        self.set("background-color", "transparent");
        // `url(…) center / cover`: an image, where it goes, and its size.
        let read = |layer: &&str| {
            let parts = split(layer, ' ');
            let slash = parts.iter().position(|part| *part == "/");
            let place = slash.map_or_else(|| "0 0".to_owned(), |at| parts[1..at].join(" "));
            // To repeat is what a background does unless told.
            let size = slash.map_or_else(|| "auto".to_owned(), |at| parts[at + 1..].iter().filter(|part| !part.ends_with("repeat")).copied().collect::<Vec<_>>().join(" "));
            (parts[0].to_owned(), place, size)
        };
        let read: Vec<(String, String, String)> = images.iter().map(read).collect();
        let list = |of: fn(&(String, String, String)) -> &String| read.iter().map(|layer| of(layer).as_str()).collect::<Vec<_>>().join(", ");
        self.set("background-image", list(|layer| &layer.0));
        if images.iter().any(|layer| split(layer, ' ').contains(&"/")) {
            self.set("background-position", list(|layer| &layer.1));
            self.set("background-size", list(|layer| &layer.2));
        }
        if images.iter().any(|layer| layer.ends_with(" no-repeat")) {
            self.set("background-repeat", images.iter().map(|layer| if layer.ends_with(" no-repeat") { "no-repeat" } else { "repeat" }).collect::<Vec<_>>().join(", "));
        }
    }

    fn declare(&mut self, property: &'static str, value: &str) {
        match property {
            "padding" if value != "unset" => self.all(PADDING, sides(value)),
            "padding" => self.all(PADDING, ["0"; 4]),
            "border-radius" if value != "unset" => self.all(CORNERS, sides(value)),
            "border-radius" => self.all(CORNERS, ["0"; 4]),
            "border" => self.line(&WIDTHS, "border-style", &COLORS, value),
            "border-top" => self.line(&WIDTHS[..1], "border-style", &COLORS[..1], value),
            "border-right" => self.line(&WIDTHS[1..2], "border-style", &COLORS[1..2], value),
            "border-bottom" => self.line(&WIDTHS[2..3], "border-style", &COLORS[2..3], value),
            "border-left" => self.line(&WIDTHS[3..], "border-style", &COLORS[3..], value),
            "border-color" => self.all(COLORS, [value; 4]),
            "translate" => {
                let (x, y) = if let [x, y] = split(value, ' ')[..] { (x, y) } else { ("0", "0") };
                self.set("translate-x", x);
                self.set("translate-y", y);
            }
            "transition" => {
                let parts = split(value, ' ');
                let names = ["transition-property", "transition-duration", "transition-timing-function", "transition-delay"];
                names.into_iter().zip(parts).for_each(|(name, part)| self.set(name, part));
            }
            // What makes a pseudo element be there comes with its variant.
            "content" if value == "\"\"" => {}
            "outline" => self.line(&["outline-width"], "outline-style", &["outline-color"], value),
            "background" => self.background(value),
            "gap" => {
                let value = if value == "unset" { "0" } else { value };
                self.set("row-gap", value);
                self.set("column-gap", value);
            }
            "flex" => {
                let value = if value == "unset" { initial("flex") } else { value };
                self.set("flex", value);
                // The shorthand sets this too, over what another class may say.
                self.set("flex-shrink", split(value, ' ').get(1).copied().unwrap_or("1"));
            }
            "box-shadow" => {
                let layers = if value == "unset" { Vec::new() } else { split(value, ',') };
                let list = |inner: bool| {
                    let kept: Vec<&str> = layers.iter().filter(|layer| layer.starts_with("inset ") == inner).copied().collect();
                    if kept.is_empty() { "none".to_owned() } else { kept.join(", ") }
                };
                self.set("shadow", list(false));
                self.set("inset-shadow", list(true));
            }
            "filter" | "backdrop-filter" => {
                let blur = value.strip_prefix("blur(").and_then(|rest| rest.strip_suffix(')')).filter(|radius| !radius.contains('('));
                let name = if property == "filter" { "blur" } else { "backdrop-blur" };
                match blur {
                    Some(radius) => self.set(name, radius),
                    None if matches!(value, "unset" | "none") => self.set(name, "none"),
                    None => self.set(property, value),
                }
            }
            "transform" => {
                let turned = value.strip_prefix("rotate(").and_then(|rest| rest.strip_suffix(')')).filter(|angle| !angle.contains('('));
                // What an act does is besides the turn a layer has.
                if turned.is_some() || value == "unset" || value.starts_with("matrix(") {
                    self.set("rotate", turned.unwrap_or("none"));
                }
                self.set("transform", if turned.is_some() || value == "unset" { "none" } else { value });
            }
            _ if value == "unset" => self.set(property, undone(property)),
            _ => self.set(property, value),
        }
    }
}

/// Every longhand the declarations set, those a shorthand resets included.
pub fn atoms(css: &Css) -> Vec<Atom> {
    let mut atoms = Atoms(Vec::new());
    css.iter().for_each(|(property, value)| atoms.declare(property, value));
    atoms.0
}

/// A value inside `[…]`, where an underscore is a space.
fn arbitrary(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.find("url(") {
        // Tailwind leaves an address as it is.
        let end = rest[at..].find(')').map_or(rest.len(), |close| at + close + 1);
        out.push_str(&spaced(&rest[..at]));
        out.push_str(&rest[at..end].replace('"', ""));
        rest = &rest[end..];
    }
    out + &spaced(rest)
}

fn spaced(value: &str) -> String {
    // A class sits between double quotes in the code.
    value.replace(", ", ",").replace('_', "\\_").replace(' ', "_").replace('\'', "\\'").replace('"', "'")
}

/// `var(--name)` as `--name`.
fn variable(value: &str) -> Option<&str> {
    value.strip_prefix("var(")?.strip_suffix(')').filter(|name| name.starts_with("--") && !name.contains([',', '(']))
}

fn pixels(value: &str) -> Option<f32> {
    if value == "0" { Some(0.0) } else { value.strip_suffix("px")?.parse().ok() }
}

/// The step of a Tailwind scale that is this many pixels.
fn step(scale: &[(&'static str, f32)], value: &str) -> Option<&'static str> {
    let wanted = pixels(value)?;
    scale.iter().find(|(_, size)| (size - wanted).abs() < 0.001).map(|(name, _)| *name)
}

const RADII: [(&str, f32); 8] = [("xs", 2.0), ("sm", 4.0), ("md", 6.0), ("lg", 8.0), ("xl", 12.0), ("2xl", 16.0), ("3xl", 24.0), ("4xl", 32.0)];
const TEXTS: [(&str, f32); 13] =
    [("xs", 12.0), ("sm", 14.0), ("base", 16.0), ("lg", 18.0), ("xl", 20.0), ("2xl", 24.0), ("3xl", 30.0), ("4xl", 36.0), ("5xl", 48.0), ("6xl", 60.0), ("7xl", 72.0), ("8xl", 96.0), ("9xl", 128.0)];
const BLURS: [(&str, f32); 7] = [("xs", 4.0), ("sm", 8.0), ("md", 12.0), ("lg", 16.0), ("xl", 24.0), ("2xl", 40.0), ("3xl", 64.0)];
const WEIGHTS: [(&str, &str); 9] =
    [("100", "thin"), ("200", "extralight"), ("300", "light"), ("400", "normal"), ("500", "medium"), ("600", "semibold"), ("700", "bold"), ("800", "extrabold"), ("900", "black")];

/// The curves Tailwind has a word for.
const EASES: [(&str, &str); 4] = [("ease-linear", "linear"), ("ease-in", "cubic-bezier(0.4, 0, 1, 1)"), ("ease-out", "cubic-bezier(0, 0, 0.2, 1)"), ("ease-in-out", "cubic-bezier(0.4, 0, 0.2, 1)")];

/// The utilities written so far, and the longhands still to write.
struct Speller<'a> {
    left: Vec<Atom>,
    theme: &'a Theme,
    out: Vec<String>,
}

impl Speller<'_> {
    fn take(&mut self, name: &str) -> Option<String> {
        let at = self.left.iter().position(|(other, _)| *other == name)?;
        Some(self.left.remove(at).1)
    }

    /// Writes a longhand whose values are words, or the longhand itself where the value is not one.
    fn words(&mut self, name: &'static str, known: &[(&str, &str)]) {
        let Some(value) = self.take(name) else { return };
        match known.iter().find(|(word, _)| *word == value) {
            Some((_, utility)) => self.out.push((*utility).to_owned()),
            None => self.property(name, &value),
        }
    }

    fn property(&mut self, name: &str, value: &str) {
        self.out.push(format!("[{name}:{}]", arbitrary(value)));
    }

    /// A length on the spacing scale, a token, or as it is.
    fn length(&self, prefix: &str, value: &str) -> String {
        if let Some(name) = variable(value) {
            return self.token(prefix, Space::Spacing, name, "");
        }
        match (value, pixels(value)) {
            ("100%", _) => format!("{prefix}-full"),
            ("auto", _) => format!("{prefix}-auto"),
            (_, Some(size)) => {
                let sign = if size < 0.0 { "-" } else { "" };
                let size = size.abs();
                if (size - 1.0).abs() < 0.001 {
                    format!("{sign}{prefix}-px")
                } else if (size - size.round()).abs() < 0.001 {
                    // A step is 4 px, and a quarter of one is the finest there is.
                    format!("{sign}{prefix}-{}", number(f64::from(size) / 4.0))
                } else {
                    format!("{prefix}-[{value}]")
                }
            }
            _ => format!("{prefix}-[{}]", arbitrary(value)),
        }
    }

    /// A variable by its name in the theme, or by its own where it is not of that namespace.
    fn token(&self, prefix: &str, space: Space, name: &str, hint: &str) -> String {
        match self.theme.key(space, name) {
            Some(key) => format!("{prefix}-{key}"),
            None => format!("{prefix}-({hint}{name})"),
        }
    }

    fn color(&self, prefix: &str, value: &str) -> String {
        if let Some(name) = variable(value) {
            // `text-base` is a size, whatever color a design calls that.
            let size = |key: &str| prefix == "text" && (TEXTS.iter().any(|(text, _)| *text == key) || self.theme.sets(&format!("--text-{key}")));
            let named = self.theme.key(Space::Color, name).filter(|key| !size(key));
            return named.map_or_else(|| format!("{prefix}-({name})"), |key| format!("{prefix}-{key}"));
        }
        match value {
            "transparent" | "inherit" => format!("{prefix}-{value}"),
            "currentcolor" => format!("{prefix}-current"),
            "#ffffff" | "#FFFFFF" if !self.theme.sets("--color-white") => format!("{prefix}-white"),
            "#000000" if !self.theme.sets("--color-black") => format!("{prefix}-black"),
            _ => format!("{prefix}-[{}]", arbitrary(value)),
        }
    }

    /// A step of one of Tailwind's named scales, unless the design gave that name another value.
    fn named(&self, scale: &[(&'static str, f32)], space: &str, value: &str) -> Option<&'static str> {
        step(scale, value).filter(|name| !self.theme.sets(&format!("--{space}-{name}")))
    }

    fn radius(&self, prefix: &str, value: &str) -> String {
        match (variable(value), self.named(&RADII, "radius", value)) {
            (Some(name), _) => self.token(prefix, Space::Radius, name, ""),
            (None, Some(name)) => format!("{prefix}-{name}"),
            (None, None) if value == "0" => format!("{prefix}-none"),
            // A radius past any side is how a design says a pill.
            (None, None) if pixels(value).is_some_and(|radius| radius >= 999.0) => format!("{prefix}-full"),
            (None, None) => format!("{prefix}-[{}]", arbitrary(value)),
        }
    }

    /// Widths in whole pixels have their number; `border` alone is one.
    fn width(prefix: &str, value: &str) -> String {
        match pixels(value) {
            Some(width) if (width - 1.0).abs() < 0.001 => prefix.to_owned(),
            Some(width) if width >= 0.0 && (width - width.round()).abs() < 0.001 => format!("{prefix}-{}", number(f64::from(width))),
            _ => format!("{prefix}-[{}]", arbitrary(value)),
        }
    }

    /// Four sides on the fewest utilities: all, across and down, or one by one.
    fn four(&mut self, names: [&'static str; 4], pairs: &[(&str, [usize; 2])], ones: [&str; 4], spell: impl Fn(&Self, &str, &str) -> String) {
        let mut values = names.map(|name| self.take(name));
        if let [Some(a), Some(b), Some(c), Some(d)] = &values
            && a == b
            && b == c
            && c == d
        {
            let utility = spell(self, "", a);
            return self.out.push(utility);
        }
        for &(name, [a, b]) in pairs {
            if values[a].is_some() && values[a] == values[b] {
                let value = values[a].take().unwrap_or_default();
                values[b] = None;
                let utility = spell(self, name, &value);
                self.out.push(utility);
            }
        }
        for (name, value) in ones.into_iter().zip(values) {
            if let Some(value) = value {
                let utility = spell(self, name, &value);
                self.out.push(utility);
            }
        }
    }

    fn sides(&mut self, names: [&'static str; 4], spell: impl Fn(&Self, &str, &str) -> String) {
        self.four(names, &[("x", [1, 3]), ("y", [0, 2])], ["t", "r", "b", "l"], spell);
    }

    fn place(&mut self) {
        self.words("position", &[("absolute", "absolute"), ("relative", "relative"), ("static", "static"), ("fixed", "fixed"), ("sticky", "sticky")]);
        self.words("isolation", &[("isolate", "isolate")]);
        if let Some(value) = self.take("z-index") {
            self.out.push(value.strip_prefix('-').map_or_else(|| format!("z-{value}"), |under| format!("-z-{under}")));
        }
        for (name, prefix) in [("inset", "inset"), ("top", "top"), ("left", "left"), ("margin-top", "mt"), ("margin-bottom", "mb"), ("margin-left", "ml")] {
            if let Some(value) = self.take(name) {
                self.out.push(self.length(prefix, &value));
            }
        }
        self.words("display", &[("flex", "flex"), ("inline-flex", "inline-flex"), ("block", "block"), ("inline-block", "inline-block"), ("contents", "contents"), ("grid", "grid"), ("none", "hidden")]);
    }

    fn size(&mut self) {
        let same = |left: &[Atom]| {
            let value = |name: &str| left.iter().find(|atom| atom.0 == name).map(|atom| atom.1.clone());
            value("width").filter(|width| value("height").as_ref() == Some(width))
        };
        if let Some(side) = same(&self.left) {
            self.left.retain(|(name, _)| !matches!(*name, "width" | "height"));
            self.out.push(self.length("size", &side));
        }
        for (name, prefix) in [("height", "h"), ("min-height", "min-h"), ("width", "w"), ("max-width", "max-w"), ("min-width", "min-w")] {
            match self.take(name) {
                Some(value) if value == "none" => self.out.push(format!("{prefix}-none")),
                Some(value) => self.out.push(self.length(prefix, &value)),
                None => {}
            }
        }
        match self.take("flex").as_deref() {
            Some("1 1 0") => self.out.push("flex-1".into()),
            Some("0 1 auto") => self.out.push("flex-initial".into()),
            Some(value) => self.out.push(format!("flex-[{}]", arbitrary(value))),
            None => {}
        }
        self.words("flex-shrink", &[("0", "shrink-0"), ("1", "shrink")]);
    }

    /// Milliseconds as Tailwind counts them, or a list of times as it is.
    fn time(prefix: &str, value: &str) -> String {
        let whole = value.strip_suffix("ms").map(|time| (time, 1.0)).or_else(|| value.strip_suffix('s').map(|time| (time, 1000.0)));
        let whole = whole.and_then(|(time, by)| Some(time.parse::<f64>().ok()? * by)).filter(|time| (time - time.round()).abs() < 1e-6);
        whole.map_or_else(|| format!("{prefix}-[{}]", arbitrary(value)), |time| format!("{prefix}-{}", number(time)))
    }

    /// How it goes from one state to another.
    fn transition(&mut self) {
        if let Some(value) = self.take("transition-property") {
            self.out.push(if matches!(value.as_str(), "opacity" | "none") { format!("transition-{value}") } else { format!("transition-[{}]", arbitrary(&value)) });
        }
        if let Some(value) = self.take("transition-duration") {
            self.out.push(Self::time("duration", &value));
        }
        if let Some(value) = self.take("transition-timing-function") {
            let word = EASES.iter().find(|(name, curve)| *curve == value && !self.theme.sets(&format!("--{name}"))).map(|(name, _)| (*name).to_owned());
            self.out.push(word.unwrap_or_else(|| format!("ease-[{}]", arbitrary(&value))));
        }
        if let Some(value) = self.take("transition-delay") {
            self.out.push(Self::time("delay", &value));
        }
    }

    fn motion(&mut self) {
        self.words("transform-origin", &[("0 0", "origin-top-left"), ("50% 50%", "origin-center")]);
        if let Some(turn) = self.take("rotate") {
            let whole = turn.strip_suffix("deg").and_then(|degrees| degrees.parse::<i32>().ok());
            self.out.push(match whole {
                _ if turn == "none" => "rotate-none".into(),
                Some(degrees) if degrees < 0 => format!("-rotate-{}", -degrees),
                Some(degrees) => format!("rotate-{degrees}"),
                None => format!("rotate-[{turn}]"),
            });
        }
        for (name, prefix) in [("translate-x", "translate-x"), ("translate-y", "translate-y")] {
            if let Some(value) = self.take(name) {
                self.out.push(self.length(prefix, &value));
            }
        }
        if let Some(size) = self.take("scale") {
            let percent = size.parse::<f64>().ok().map(|size| size * 100.0).filter(|percent| *percent >= 0.0 && (percent - percent.round()).abs() < 1e-6);
            self.out.push(match percent {
                _ if size == "none" => "scale-none".into(),
                Some(percent) => format!("scale-{}", number(percent)),
                None => format!("scale-[{}]", arbitrary(&size)),
            });
        }
        for (name, prefix) in [("transform", "transform"), ("animation", "animate")] {
            match self.take(name) {
                Some(value) if value == "none" => self.out.push(format!("{prefix}-none")),
                Some(value) => self.out.push(format!("{prefix}-[{}]", arbitrary(&value))),
                None => {}
            }
        }
        self.words("cursor", &[("pointer", "cursor-pointer")]);
    }

    fn layout(&mut self) {
        self.words("flex-direction", &[("column", "flex-col"), ("row", "flex-row")]);
        self.words("flex-wrap", &[("wrap", "flex-wrap"), ("nowrap", "flex-nowrap")]);
        // A flex container stretches its items unless told, and `normal` has no utility.
        self.words("align-items", &[("flex-start", "items-start"), ("center", "items-center"), ("flex-end", "items-end"), ("baseline", "items-baseline"), ("normal", "items-stretch")]);
        self.words("justify-content", &[("flex-start", "justify-start"), ("center", "justify-center"), ("flex-end", "justify-end"), ("space-between", "justify-between"), ("normal", "justify-normal")]);
        match (self.take("column-gap"), self.take("row-gap")) {
            (Some(across), Some(down)) if across == down => self.out.push(self.length("gap", &across)),
            (across, down) => {
                self.out.extend(across.map(|value| self.length("gap-x", &value)));
                self.out.extend(down.map(|value| self.length("gap-y", &value)));
            }
        }
        self.words("align-self", &[("stretch", "self-stretch"), ("auto", "self-auto")]);
        self.words("overflow", &[("hidden", "overflow-hidden"), ("visible", "overflow-visible")]);
    }

    fn line(&mut self) {
        let corners = [("t", [0, 1]), ("r", [1, 2]), ("b", [2, 3]), ("l", [3, 0])];
        self.four(CORNERS, &corners, ["tl", "tr", "br", "bl"], |own, side, value| own.radius(&dashed("rounded", side), value));
        self.sides(WIDTHS, |_, side, value| Self::width(&dashed("border", side), value));
        self.words("border-style", &[("solid", "border-solid"), ("dashed", "border-dashed")]);
        self.sides(COLORS, |own, side, value| own.color(&dashed("border", side), value));
    }

    /// A gradient `alone` is written stop by stop. Those stops compose through variables on the element,
    /// which a class from elsewhere would not replace, so such a class sets the image whole.
    fn background(&mut self, alone: bool) {
        if let Some(value) = self.take("background-color") {
            self.out.push(self.color("bg", &value));
        }
        if let Some(value) = self.take("background-image") {
            match gradient(&value).filter(|_| alone) {
                _ if value == "none" => self.out.push("bg-none".into()),
                Some(utilities) => self.out.extend(utilities),
                None => self.out.push(format!("bg-[{}]", arbitrary(&value))),
            }
        }
        match self.take("background-size").as_deref() {
            Some(word @ ("cover" | "contain" | "auto")) => self.out.push(format!("bg-{word}")),
            Some(value) => self.out.push(format!("bg-size-[{}]", arbitrary(value))),
            None => {}
        }
        match self.take("background-position").as_deref() {
            Some("center") => self.out.push("bg-center".into()),
            Some(value) => self.out.push(format!("bg-position-[{}]", arbitrary(value))),
            None => {}
        }
        self.words("background-repeat", &[("no-repeat", "bg-no-repeat"), ("repeat", "bg-repeat"), ("no-repeat, no-repeat, no-repeat, no-repeat", "bg-no-repeat")]);
        self.words("background-clip", &[("text", "bg-clip-text"), ("border-box", "bg-clip-border")]);
        if let Some(value) = self.take("background-blend-mode") {
            if value.contains(',') { self.property("background-blend-mode", &value) } else { self.out.push(format!("bg-blend-{value}")) }
        }
        self.words("object-fit", &[("cover", "object-cover"), ("contain", "object-contain"), ("fill", "object-fill")]);
    }

    fn text(&mut self) {
        self.sides(PADDING, |own, side, value| own.length(&format!("p{side}"), value));
        self.words("text-align", &[("left", "text-left"), ("center", "text-center"), ("right", "text-right"), ("start", "text-start")]);
        match self.take("font-family") {
            Some(value) if value == "inherit" => self.property("font-family", &value),
            Some(value) => self.out.push(format!("font-[{}]", arbitrary(&value))),
            None => {}
        }
        // A named size brings a line height of its own unless the element says one.
        let leads = self.left.iter().any(|(name, _)| *name == "line-height");
        if let Some(value) = self.take("font-size") {
            let clear = |key: &str| !self.theme.sets(&format!("--color-{key}"));
            let own = |name: &str| self.theme.key(Space::Text, name).filter(|key| clear(key) && (leads || !TEXTS.iter().any(|(text, _)| text == key)));
            let named = self.named(&TEXTS, "text", &value).filter(|key| leads && clear(key));
            self.out.push(match (variable(&value), named) {
                (Some(name), _) => own(name).map_or_else(|| format!("text-(length:{name})"), |key| format!("text-{key}")),
                (None, Some(name)) => format!("text-{name}"),
                (None, None) => format!("text-[{}]", arbitrary(&value)),
            });
        }
        if let Some(value) = self.take("line-height") {
            self.out.push(match (variable(&value), pixels(&value)) {
                (Some(name), _) => self.token("leading", Space::Leading, name, ""),
                (None, Some(height)) if height > 1.0 && (height - height.round()).abs() < 0.001 => format!("leading-{}", number(f64::from(height) / 4.0)),
                _ => format!("leading-[{}]", arbitrary(&value)),
            });
        }
        if let Some(value) = self.take("font-weight") {
            let named = WEIGHTS.iter().find(|(weight, _)| *weight == value).map(|(_, name)| *name);
            let named = named.filter(|name| !self.theme.sets(&format!("--font-weight-{name}")) && !self.theme.sets(&format!("--font-{name}")));
            match (variable(&value), named) {
                (Some(name), _) => self.out.push(self.token("font", Space::Weight, name, "weight:")),
                (None, Some(name)) => self.out.push(format!("font-{name}")),
                (None, None) if value.parse::<u16>().is_ok() => self.out.push(format!("font-[{value}]")),
                (None, None) => self.property("font-weight", &value),
            }
        }
        if let Some(value) = self.take("letter-spacing") {
            self.out.push(match variable(&value) {
                Some(name) => self.token("tracking", Space::Tracking, name, ""),
                None if value == "normal" && !self.theme.sets("--tracking-normal") => "tracking-normal".into(),
                None => format!("tracking-[{}]", arbitrary(&value)),
            });
        }
        self.words("white-space", &[("nowrap", "whitespace-nowrap"), ("pre", "whitespace-pre"), ("pre-line", "whitespace-pre-line"), ("normal", "whitespace-normal")]);
        if let Some(value) = self.take("color") {
            self.out.push(self.color("text", &value));
        }
        self.words("font-style", &[("italic", "italic"), ("normal", "not-italic")]);
        self.words("text-decoration", &[("underline", "underline"), ("line-through", "line-through"), ("none", "no-underline")]);
    }

    fn effects(&mut self) {
        if let Some(value) = self.take("mix-blend-mode") {
            self.out.push(format!("mix-blend-{value}"));
        }
        self.words("pointer-events", &[("none", "pointer-events-none")]);
        if let Some(value) = self.take("opacity") {
            let percent = value.parse::<f64>().ok().map(|share| share * 100.0).filter(|percent| (percent - percent.round()).abs() < 0.001);
            self.out.push(percent.map_or_else(|| format!("opacity-[{}]", arbitrary(&value)), |percent| format!("opacity-{}", number(percent))));
        }
        for name in ["shadow", "inset-shadow"] {
            match self.take(name) {
                Some(value) if value == "none" => self.out.push(format!("{name}-none")),
                // The utility says `inset` for each of them.
                Some(value) => self.out.push(format!("{name}-[{}]", arbitrary(&value.replace("inset ", "")))),
                None => {}
            }
        }
        if let Some(value) = self.take("outline-width") {
            self.out.push(Self::width("outline", &value));
        }
        if let Some(value) = self.take("outline-offset") {
            self.out.push(match (pixels(&value), value.strip_prefix('-')) {
                (Some(offset), Some(_)) if (offset - offset.round()).abs() < 0.001 => format!("-outline-offset-{}", number(f64::from(-offset))),
                (Some(offset), None) if (offset - offset.round()).abs() < 0.001 => format!("outline-offset-{}", number(f64::from(offset))),
                _ => format!("outline-offset-[{}]", arbitrary(&value)),
            });
        }
        if let Some(value) = self.take("outline-color") {
            self.out.push(self.color("outline", &value));
        }
        for name in ["blur", "backdrop-blur"] {
            let Some(value) = self.take(name) else { continue };
            self.out.push(match self.named(&BLURS, "blur", &value) {
                _ if value == "none" => format!("{name}-none"),
                Some(step) => format!("{name}-{step}"),
                None => format!("{name}-[{}]", arbitrary(&value)),
            });
        }
        if let Some(value) = self.take("content") {
            self.out.push(if value == "none" { "content-none".into() } else { format!("content-[{}]", arbitrary(&value)) });
        }
        self.words("outline-style", &[("solid", "outline-solid"), ("dashed", "outline-dashed")]);
        match self.take("text-shadow") {
            Some(value) if value == "none" => self.out.push("text-shadow-none".into()),
            Some(value) => self.out.push(format!("text-shadow-[{}]", arbitrary(&value))),
            None => {}
        }
    }
}

fn dashed(prefix: &str, side: &str) -> String {
    if side.is_empty() { prefix.to_owned() } else { format!("{prefix}-{side}") }
}

/// A gradient as its direction and stops, `bg-linear-135/srgb from-[…] to-[…]`. Colors are mixed
/// in sRGB, as designed, where Tailwind would in Oklab. Four stops or more go in one utility.
fn gradient(image: &str) -> Option<Vec<String>> {
    if split(image, ',').len() != 1 {
        return None;
    }
    let (kind, inside) = image.strip_suffix(')')?.split_once("-gradient(")?;
    let parts = split(inside, ',');
    let shaped = ["from ", "at "].iter().any(|start| parts.first().is_some_and(|first| first.starts_with(start)));
    let (shape, stops) = if kind == "conic" && !shaped { ("", &parts[..]) } else { (*parts.first()?, &parts[1..]) };
    let read: Vec<(&str, &str)> = stops.iter().filter_map(|stop| stop.split_once(' ')).collect();
    let head = match kind {
        "linear" => match shape.strip_suffix("deg")? {
            degrees if degrees.contains('.') => format!("bg-linear-[{shape}]"),
            degrees => format!("bg-linear-{degrees}/srgb"),
        },
        "radial" => format!("bg-radial-[{}]", arbitrary(shape)),
        "conic" if shaped => format!("bg-conic-[{}]", arbitrary(shape)),
        "conic" => "bg-conic/srgb".into(),
        _ => return None,
    };
    let names: &[(&str, &str)] = match read.len() {
        2 => &[("from", "0%"), ("to", "100%")],
        3 => &[("from", "0%"), ("via", "50%"), ("to", "100%")],
        _ => return Some(vec![format!("bg-{kind}-[{}]", arbitrary(inside))]),
    };
    let mut out = vec![head];
    for ((name, usual), (color, place)) in names.iter().zip(read) {
        out.push(format!("{name}-[{color}]"));
        if place != *usual {
            let whole = place.strip_suffix('%').is_some_and(|share| share.parse::<u32>().is_ok());
            out.push(if whole { format!("{name}-{place}") } else { format!("{name}-[{place}]") });
        }
    }
    Some(out)
}

fn spell(atoms: Vec<Atom>, theme: &Theme, alone: bool) -> Vec<String> {
    let mut speller = Speller { left: atoms, theme, out: Vec::new() };
    speller.place();
    speller.size();
    speller.motion();
    speller.layout();
    speller.line();
    speller.background(alone);
    speller.text();
    speller.effects();
    speller.transition();
    // Whatever has no utility is still said.
    for (name, value) in std::mem::take(&mut speller.left) {
        speller.property(name, &value);
    }
    speller.out
}

/// What Tailwind's reset leaves otherwise than the design has it, for each tag. Said on the
/// element, so code pasted in any project looks the same.
pub fn over_reset(tag: &str, text: bool) -> Css {
    match tag {
        "button" => vec![("cursor", "pointer".into()), ("text-align", "start".into())],
        "svg" => vec![("overflow", "visible".into())],
        "img" | "video" => vec![("max-width", "none".into())],
        _ if text => vec![("line-height", "normal".into())],
        _ => Css::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(css: &[(&'static str, &str)]) -> String {
        let css: Css = css.iter().map(|(name, value)| (*name, (*value).to_owned())).collect();
        let atoms = atoms(&css).into_iter().filter(|(name, value)| *value != initial(name)).collect();
        classes(atoms, "", false, true, &Theme::default()).join(" ")
    }

    #[test]
    fn lengths_on_the_scale_have_their_step_and_others_are_as_they_are() {
        for (value, says) in [("0", "0"), ("1px", "px"), ("2px", "0.5"), ("13px", "3.25"), ("16px", "4"), ("1440px", "360"), ("40.5px", "[40.5px]"), ("100%", "full"), ("var(--x)", "(--x)")] {
            assert_eq!(written(&[("width", value)]), format!("w-{says}"));
        }
        assert_eq!(written(&[("width", "40px"), ("height", "40px")]), "size-10");
        assert_eq!(written(&[("position", "absolute"), ("left", "-3.5px"), ("top", "-6px")]), "absolute -top-1.5 left-[-3.5px]");
        assert_eq!(written(&[("gap", "24px")]), "gap-6");
    }

    #[test]
    fn padding_and_borders_take_the_fewest_utilities() {
        assert_eq!(written(&[("padding", "16px")]), "p-4");
        assert_eq!(written(&[("padding", "8px 16px")]), "px-4 py-2");
        assert_eq!(written(&[("padding", "8px 16px 0 4px")]), "pt-2 pr-4 pl-1");
        assert_eq!(written(&[("border", "1px solid #ff0000")]), "border border-[#ff0000]");
        assert_eq!(written(&[("border", "1.5px dashed var(--c)")]), "border-[1.5px] border-dashed border-(--c)");
        assert_eq!(written(&[("border-top", "2px solid #ff0000"), ("border-left", "1px solid #ff0000")]), "border-t-2 border-l border-t-[#ff0000] border-l-[#ff0000]");
        assert_eq!(written(&[("border-radius", "8px 8px 0 0")]), "rounded-t-lg");
        assert_eq!(written(&[("border-radius", "5px")]), "rounded-[5px]");
        assert_eq!(written(&[("outline", "2px solid #ffffff"), ("outline-offset", "-2px")]), "outline-2 -outline-offset-2 outline-white");
    }

    #[test]
    fn gradients_keep_their_colors_angle_and_places() {
        assert_eq!(written(&[("background", "linear-gradient(135deg, #4f46e5 0%, #ec4899 100%)")]), "bg-linear-135/srgb from-[#4f46e5] to-[#ec4899]");
        assert_eq!(written(&[("background", "linear-gradient(90deg, #111111 10%, #222222 50%, #333333 87.5%)")]), "bg-linear-90/srgb from-[#111111] from-10% via-[#222222] to-[#333333] to-[87.5%]");
        assert_eq!(written(&[("background", "radial-gradient(closest-side, #ffffff 0%, #ffffff00 100%)")]), "bg-radial-[closest-side] from-[#ffffff] to-[#ffffff00]");
        assert_eq!(written(&[("background", "conic-gradient(#111111 0%, #222222 100%)")]), "bg-conic/srgb from-[#111111] to-[#222222]");
        let four = written(&[("background", "linear-gradient(0deg, #111111 0%, #222222 20%, #333333 40%, #444444 100%)")]);
        assert_eq!(four, "bg-linear-[0deg,#111111_0%,#222222_20%,#333333_40%,#444444_100%]");
        let layered = written(&[("background", "linear-gradient(#11111180, #11111180), url(\"./assets/a_b\") center / cover")]);
        assert_eq!(layered, "bg-[linear-gradient(#11111180,#11111180),url(./assets/a_b)] bg-size-[auto,cover] bg-position-[0_0,center]");
    }

    #[test]
    fn a_text_says_its_line_height_with_a_named_size_or_does_not_name_it() {
        let text = [("font-family", "\"Open Sans\", sans-serif"), ("font-size", "14px"), ("font-weight", "600"), ("line-height", "20px"), ("letter-spacing", "-0.2px"), ("color", "#111111")];
        assert_eq!(written(&text), "font-['Open_Sans',sans-serif] text-sm leading-5 font-semibold tracking-[-0.2px] text-[#111111]");
        assert_eq!(written(&[("font-size", "14px")]), "text-[14px]");
        assert_eq!(written(&[("font-size", "13px"), ("line-height", "17.5px"), ("font-weight", "450")]), "text-[13px] leading-[17.5px] font-[450]");
        assert_eq!(written(&[("font-family", "\"Levi's_A\", serif")]), "font-['Levi\\'s\\_A',serif]");
    }

    #[test]
    fn shadows_blurs_and_turns_have_their_own_utilities() {
        let shadow = written(&[("box-shadow", "0 8px 24px #00000033, inset 0 1px 2px #00000022, inset 0 -1px 0 #ff0000")]);
        assert_eq!(shadow, "shadow-[0_8px_24px_#00000033] inset-shadow-[0_1px_2px_#00000022,0_-1px_0_#ff0000]");
        assert_eq!(written(&[("filter", "blur(3px)"), ("backdrop-filter", "blur(12px)")]), "blur-[3px] backdrop-blur-md");
        assert_eq!(written(&[("transform", "rotate(-12deg)"), ("transform-origin", "0 0")]), "origin-top-left -rotate-12");
        assert_eq!(written(&[("transform", "matrix(-1, 0, 0, 1, 0, 0)")]), "transform-[matrix(-1,0,0,1,0,0)]");
        assert_eq!(written(&[("text-shadow", "0 1px 2px #000000")]), "text-shadow-[0_1px_2px_#000000]");
    }

    #[test]
    fn nothing_declared_is_lost_and_any_variant_goes_in_front() {
        assert_eq!(written(&[("mix-blend-mode", "multiply"), ("display", "table cell")]), "[display:table_cell] mix-blend-multiply");
        let css: Css = vec![("animation", "spin 1s linear infinite".into()), ("opacity", "0.5".into())];
        assert_eq!(classes(atoms(&css), "hover:", true, false, &Theme::default()), ["hover:motion-safe:animate-[spin_1s_linear_infinite]!", "hover:opacity-50!"]);
    }
}
