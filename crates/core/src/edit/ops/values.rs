//! Values as a script writes them, and as the file does.

use open_pencil_scene_graph::variables::{Literal, Variable, VariableType};

use super::{Run, fail, meant};
use crate::kiwi::Val;
use crate::media::{self, Media};
use crate::select;
use crate::Result;

impl Run<'_, '_> {
    /// The variable a value names, as `$accent` or `$color/accent`.
    pub(super) fn token(&self, value: &str, ty: VariableType) -> Result<Option<&Variable>> {
        let Some(name) = value.strip_prefix('$') else { return Ok(None) };
        let of_type = || self.edit.variables.variables().filter(|variable| variable.ty == ty && !variable.deleted);
        let folded = select::fold(name);
        let exact: Vec<&Variable> = of_type().filter(|variable| variable.name == name).collect();
        let found = if exact.is_empty() {
            of_type().filter(|variable| select::ends_path(&select::fold(&variable.name), &folded)).collect()
        } else {
            exact
        };
        match found[..] {
            [one] => Ok(Some(one)),
            [] => Err(select::unknown("variable", name, of_type().map(|variable| variable.name.as_str()))),
            _ => Err(select::ambiguous(name, found.iter().map(|variable| variable.name.clone()).collect())),
        }
    }

    fn resolved(&self, variable: &Variable) -> Option<Literal> {
        let mode = |collection: &str| self.edit.variables.default_mode(collection).to_owned();
        self.edit.variables.resolve_in(&variable.id, &mode, &mut Default::default())
    }

    /// A paint list from a color, a variable or `none`, with the variable it is bound to.
    pub(super) fn paint(&self, value: &str) -> Result<(Val, Option<u64>)> {
        if value == "none" {
            return Ok((Val::List(Vec::new()), None));
        }
        if let Some(variable) = self.token(value, VariableType::Color)? {
            let color = match self.resolved(variable) {
                Some(Literal::Color(color)) => [color.r, color.g, color.b, color.a].map(|part| part as f32),
                _ => [0.0, 0.0, 0.0, 1.0],
            };
            let Some(id) = select::parse_id(&variable.id) else { return fail(format!("{value} is from a library and cannot be bound here")) };
            return Ok((Val::List(vec![solid(color, Some(id))]), Some(id)));
        }
        let Some(color) = hex(value) else {
            return fail(format!("{value} is not a color: write #RRGGBB, #RRGGBBAA, $variable or none"));
        };
        Ok((Val::List(vec![solid(color, None)]), None))
    }

    /// A picture or a video by its path or address.
    pub(super) fn media(&self, from: &str) -> Result<std::borrow::Cow<'_, Media>> {
        let told = |says: &str| fail(format!("{from}: {says}"));
        match self.shelf.get(from) {
            Some(Ok(media)) => Ok(std::borrow::Cow::Borrowed(media)),
            Some(Err(says)) => told(says),
            None => match media::load(from).and_then(|bytes| Media::new(bytes).map_err(|refused| refused.says)) {
                Ok(media) => Ok(std::borrow::Cow::Owned(media)),
                Err(says) => told(&says),
            },
        }
    }

    pub(super) fn number(&self, key: &str, value: &str) -> Result<(f32, Option<u64>)> {
        if let Some(variable) = self.token(value, VariableType::Float)? {
            let number = match self.resolved(variable) {
                Some(Literal::Number(number)) => number as f32,
                _ => 0.0,
            };
            return near(key, value, number).map(|number| (number, select::parse_id(&variable.id)));
        }
        match value.trim_end_matches("px").parse::<f32>() {
            Ok(number) if number.is_finite() => near(key, value, number).map(|number| (number, None)),
            _ => Err(meant::number(key, value)),
        }
    }

    /// A number for a key that no variable can drive.
    pub(super) fn plain_number(&self, key: &str, value: &str) -> Result<f32> {
        match self.number(key, value)? {
            (number, None) => Ok(number),
            _ => fail(format!("{key} cannot follow a variable here: write a number")),
        }
    }
}

/// The largest number a layer takes, either way: past it the file's numbers have no fractions of a
/// pixel left, and what is there is drawn wrong or not at all.
pub(super) const FARTHEST: f32 = 1_000_000.0;

/// A number that is not too large. Any radius is good: a huge one is how a pill is written.
fn near(key: &str, value: &str, number: f32) -> Result<f32> {
    if number.abs() > FARTHEST && key != "radius" {
        return fail(format!("{key}={value} is too large: {FARTHEST} is the most"));
    }
    Ok(number)
}

/// A number in the range its key takes, whose end is `f32::MAX` where there is none.
pub(super) fn within(key: &str, value: &str, number: f32, range: std::ops::RangeInclusive<f32>) -> Result<f32> {
    if range.contains(&number) {
        return Ok(number);
    }
    let (from, to) = (range.start(), range.end());
    if *to == f32::MAX { fail(format!("{key}={value} is too small: write {from} or more")) } else { fail(format!("{key}={value} is out of range: write a number from {from} to {to}")) }
}

/// A length, which is not less than nothing. A token's value is not this op's to refuse.
pub(super) fn positive(key: &str, value: &str, number: f32, variable: Option<u64>) -> Result<f32> {
    if number < 0.0 && variable.is_none() {
        return fail(format!("{key}={value} is less than nothing"));
    }
    Ok(number.max(0.0))
}

/// `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA`; the `#` may be left out where a shell would eat it.
pub fn hex(text: &str) -> Option<[f32; 4]> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let wide: String = match digits.len() {
        // Four digits with no # are a number.
        3 | 4 if digits.len() == 3 || digits.len() < text.len() => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        6 | 8 => digits.into(),
        _ => return None,
    };
    let part = |at: usize| wide.get(at..at + 2).and_then(|pair| u8::from_str_radix(pair, 16).ok()).map(|value| f32::from(value) / 255.0);
    Some([part(0)?, part(2)?, part(4)?, part(6).unwrap_or(1.0)])
}

/// The paint that shows a picture or a video.
pub fn picture(media: &Media, fit: &'static str) -> Val {
    let hash = || Val::Msg(vec![("hash", Val::Bytes(media.hash.to_vec()))]);
    let (kind, shown) = if media.kind == media::Kind::Video { ("VIDEO", ("video", hash())) } else { ("IMAGE", ("image", hash())) };
    Val::Msg(vec![
        ("type", Val::Enum(kind)),
        ("opacity", Val::Num(1.0)),
        ("visible", Val::Bool(true)),
        ("blendMode", Val::Enum("NORMAL")),
        shown,
        ("imageScaleMode", Val::Enum(fit)),
        ("originalImageWidth", Val::Int(media.size.0.into())),
        ("originalImageHeight", Val::Int(media.size.1.into())),
    ])
}

pub fn solid([r, g, b, a]: [f32; 4], variable: Option<u64>) -> Val {
    let color = Val::Msg(vec![("r", Val::Num(r)), ("g", Val::Num(g)), ("b", Val::Num(b)), ("a", Val::Num(1.0))]);
    let mut fields = vec![
        ("type", Val::Enum("SOLID")),
        ("color", color),
        ("opacity", Val::Num(a)),
        ("visible", Val::Bool(true)),
        ("blendMode", Val::Enum("NORMAL")),
    ];
    fields.extend(variable.map(|variable| ("colorVar", alias(variable, "COLOR"))));
    Val::Msg(fields)
}

pub(super) fn alias(variable: u64, ty: &'static str) -> Val {
    let value = Val::Msg(vec![("alias", Val::Msg(vec![("guid", Val::Guid(variable))]))]);
    Val::Msg(vec![("value", value), ("dataType", Val::Enum("ALIAS")), ("resolvedDataType", Val::Enum(ty))])
}

pub(super) fn text_data(chars: &str) -> Val {
    let line = || Val::Msg(vec![("lineType", Val::Enum("PLAIN")), ("styleId", Val::Int(0)), ("indentationLevel", Val::Int(0)), ("listStartOffset", Val::Int(0)), ("isFirstLineOfList", Val::Bool(false))]);
    Val::Msg(vec![("characters", Val::Str(chars.into())), ("lines", Val::List(chars.split('\n').map(|_| line()).collect()))])
}

pub(super) fn style_of(weight: u16, italic: bool) -> String {
    let name = match weight {
        0..=149 => "Thin",
        150..=249 => "Extra Light",
        250..=349 => "Light",
        350..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "Semi Bold",
        650..=749 => "Bold",
        750..=849 => "Extra Bold",
        _ => "Black",
    };
    match (name, italic) {
        ("Regular", true) => "Italic".into(),
        (name, true) => format!("{name} Italic"),
        (name, false) => name.into(),
    }
}
