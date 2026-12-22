//! Variables as design tokens: every mode's value, and the CSS custom property sheet the
//! generated code reads.

mod theme;

pub use theme::{Space, Theme};

use std::collections::{BTreeMap, HashMap};

use open_pencil_scene_graph::Variables;
use open_pencil_scene_graph::variables::{Collection, Color, Literal, Memo, Value, Variable};

use crate::select::plain;

/// Variables in a stable order: the reader keeps them in hash maps.
pub fn sorted(variables: &Variables) -> Vec<(&Collection, Vec<&Variable>)> {
    let mut collections: Vec<&Collection> = variables.collections().filter(|c| !c.deleted).collect();
    collections.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    let group = |collection: &Collection| {
        let mut own: Vec<&Variable> = variables.variables().filter(|v| !v.deleted && v.collection_id == collection.id).collect();
        own.sort_by_cached_key(|v| (natural(&v.name), v.id.clone()));
        own
    };
    collections.into_iter().map(|collection| (collection, group(collection))).collect()
}

/// A key that sorts `Space/8` before `Space/16`.
fn natural(name: &str) -> Vec<(String, u64)> {
    let mut parts: Vec<(String, u64)> = vec![(String::new(), 0)];
    for letter in name.chars() {
        let last = parts.len() - 1;
        match letter.to_digit(10) {
            Some(digit) => parts[last].1 = parts[last].1.saturating_mul(10).saturating_add(u64::from(digit)),
            None if parts[last].1 > 0 => parts.push((letter.to_string(), 0)),
            None => parts[last].0.push(letter),
        }
    }
    parts
}

/// A lower-case ASCII word with dashes, safe in a CSS identifier or an attribute value.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for letter in name.chars().flat_map(char::to_lowercase).map(plain) {
        if letter.is_ascii_alphanumeric() {
            out.push(letter);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    out
}

/// A number as CSS and people write it: two decimals at most, never `12.000001`.
pub fn number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    // Adding zero turns a negative zero into zero.
    format!("{}", rounded + 0.0)
}

fn byte(channel: f64) -> u8 {
    #[expect(clippy::cast_possible_truncation, reason = "clamped to a byte's range first")]
    let byte = (channel * 255.0).round().clamp(0.0, 255.0) as u8;
    byte
}

pub fn color(color: &Color) -> String {
    let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(byte);
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

/// Whether a number variable is a plain ratio and takes no unit.
fn unitless(name: &str) -> bool {
    let name = slug(name);
    ["weight", "opacity", "ratio", "z-index", "scale-factor", "count"].iter().any(|word| name.contains(word))
}

fn literal(name: &str, value: &Literal) -> String {
    match value {
        Literal::Color(value) => color(value),
        Literal::Number(value) if unitless(name) => number(*value),
        Literal::Number(value) => format!("{}px", number(*value)),
        Literal::String(value) => format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ")),
        Literal::Boolean(on) => u8::from(*on).to_string(),
        Literal::Easing(_) => String::new(),
    }
}

/// What a variable shows in one of its modes: the alias it names, or its value.
pub fn shown(variables: &Variables, variable: &Variable, mode: &str) -> String {
    if let Some(Value::Alias(target)) = variables.value_in_mode(variable, mode)
        && let Some(target) = variables.variable(target)
    {
        return format!("→ {}", target.name);
    }
    variables.resolve(&variable.id, Some(mode)).map_or_else(|| "?".into(), |value| literal(&variable.name, &value))
}

/// The custom property of each variable id. Names shared between collections take the
/// collection's too.
pub fn css_names(variables: &Variables) -> HashMap<String, String> {
    let groups = sorted(variables);
    let mut count: HashMap<String, usize> = HashMap::new();
    for variable in groups.iter().flat_map(|(_, own)| own) {
        *count.entry(slug(&variable.name)).or_insert(0) += 1;
    }
    let mut taken: HashMap<String, usize> = HashMap::new();
    let mut names = HashMap::new();
    for (collection, own) in &groups {
        for variable in own {
            let mut name = slug(&variable.name);
            if count[&name] > 1 || name.is_empty() {
                name = format!("{}-{name}", slug(&collection.name));
            }
            let seen = taken.entry(name.clone()).or_insert(0);
            *seen += 1;
            if *seen > 1 {
                name = format!("{name}-{seen}");
            }
            names.insert(variable.id.clone(), format!("--{name}"));
        }
    }
    names
}

/// Every variable's CSS value with each collection in its mode called `theme`, or its default.
fn values(variables: &Variables, names: &HashMap<String, String>, theme: Option<&str>) -> BTreeMap<String, String> {
    let mode_for = |id: &str| {
        let named = theme.and_then(|theme| variables.collection(id)?.modes.iter().find(|mode| slug(&mode.name) == theme));
        named.map_or_else(|| variables.default_mode(id).to_owned(), |mode| mode.id.clone())
    };
    let mut memo = Memo::new();
    names
        .iter()
        .filter_map(|(id, name)| {
            let value = variables.resolve_in(id, &mode_for, &mut memo)?;
            let text = literal(&variables.variable(id)?.name, &value);
            (!text.is_empty()).then(|| (name.clone(), text))
        })
        .collect()
}

fn block(selector: &str, values: &BTreeMap<String, String>) -> String {
    let mut lines: Vec<(&String, &String)> = values.iter().collect();
    lines.sort_by_cached_key(|(name, _)| natural(name));
    let body: String = lines.into_iter().map(|(name, value)| format!("  {name}: {value};\n")).collect();
    format!("{selector} {{\n{body}}}\n")
}

/// `:root` holds the default modes; each other mode name is a `[data-theme]` block holding what
/// changes, resolved as a whole so aliases across collections follow the theme.
pub fn css(variables: &Variables) -> String {
    sheet(variables, &css_names(variables))
}

/// The sheet with each variable under the custom property `names` gives it.
fn sheet(variables: &Variables, names: &HashMap<String, String>) -> String {
    let base = values(variables, names, None);
    if base.is_empty() {
        return String::new();
    }
    let mut themes: Vec<String> = Vec::new();
    for (collection, _) in sorted(variables) {
        for mode in collection.modes.iter().filter(|mode| mode.id != collection.default_mode_id) {
            let theme = slug(&mode.name);
            if !theme.is_empty() && !themes.contains(&theme) {
                themes.push(theme);
            }
        }
    }
    // A default mode is named too, so a light part of a dark screen can go back to it.
    let mut selector = ":root".to_owned();
    if !themes.is_empty() {
        let mut defaults: Vec<String> = sorted(variables).iter().filter(|(collection, _)| collection.modes.len() > 1).flat_map(|(collection, _)| collection.modes.iter().filter(|mode| mode.id == collection.default_mode_id)).map(|mode| slug(&mode.name)).collect();
        defaults.sort();
        defaults.dedup();
        if let [only] = &defaults[..]
            && !only.is_empty()
            && !themes.contains(only)
        {
            selector.push_str(&format!(",\n[data-theme=\"{only}\"]"));
        }
    }
    let mut out = block(&selector, &base);
    for theme in themes {
        let mut changed = values(variables, names, Some(&theme));
        changed.retain(|name, value| base.get(name) != Some(value));
        if !changed.is_empty() {
            out.push('\n');
            out.push_str(&block(&format!("[data-theme=\"{theme}\"]"), &changed));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_names_and_numbers_css_can_take() {
        assert_eq!(slug("Color / Ñandú 500!"), "color-nandu-500");
        assert_eq!(number(12.000_001), "12");
        assert_eq!(number(-0.001), "0");
        assert!(natural("Space/8") < natural("Space/16"));
    }
}
