//! Variables as a Tailwind 4 theme. Every mode's values stay in plain custom properties, as in the
//! CSS sheet, and `@theme inline` names them for utilities: `bg-accent` then reads the variable
//! where the element is, so a dark part of a light screen is dark.

use std::collections::{BTreeMap, HashMap, HashSet};

use open_pencil_scene_graph::Variables;
use open_pencil_scene_graph::variables::{Variable, VariableType};

use super::{css_names, natural, sheet, slug, sorted};

/// The kind of utility a theme variable makes: its namespace in `@theme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Space {
    Color,
    Spacing,
    Radius,
    Text,
    Weight,
    Leading,
    Tracking,
    Blur,
    Font,
}

impl Space {
    fn prefix(self) -> &'static str {
        match self {
            Self::Color => "--color-",
            Self::Spacing => "--spacing-",
            Self::Radius => "--radius-",
            Self::Text => "--text-",
            Self::Weight => "--font-weight-",
            Self::Leading => "--leading-",
            Self::Tracking => "--tracking-",
            Self::Blur => "--blur-",
            Self::Font => "--font-",
        }
    }

    /// How a variable's own name may begin and say the namespace twice.
    fn openings(self) -> &'static [&'static str] {
        match self {
            Self::Color => &["colors-", "color-"],
            Self::Spacing => &["spacing-", "space-"],
            Self::Radius => &["border-radius-", "corner-radius-", "radius-", "radii-"],
            Self::Text => &["font-size-", "text-size-", "text-"],
            Self::Weight => &["font-weight-", "weight-"],
            Self::Leading => &["line-height-", "leading-"],
            Self::Tracking => &["letter-spacing-", "tracking-"],
            Self::Blur => &["blur-"],
            Self::Font => &["font-family-", "font-"],
        }
    }

    /// Words that already mean something after the utilities of this namespace.
    fn reserved(self) -> &'static [&'static str] {
        match self {
            Self::Color => &[
                "transparent", "current", "inherit", "none", "auto", "fixed", "local", "scroll", "top", "bottom", "left", "right", "center", "cover", "contain", "repeat", "solid", "dashed", "dotted", "double", "hidden",
                "collapse", "separate", "start", "end", "justify", "wrap", "nowrap", "balance", "pretty", "clip", "ellipsis",
            ],
            Self::Spacing => &["full", "auto", "px", "screen", "fit", "min", "max", "none", "svw", "lvw", "dvw", "svh", "lvh", "dvh", "lh"],
            Self::Radius | Self::Leading | Self::Blur => &["none", "full"],
            Self::Text => &["left", "right", "center", "justify", "start", "end", "wrap", "nowrap", "balance", "pretty", "clip", "ellipsis", "current", "transparent", "inherit"],
            Self::Weight => &["sans", "serif", "mono"],
            Self::Font => &["thin", "extralight", "light", "normal", "medium", "semibold", "bold", "extrabold", "black"],
            Self::Tracking => &[],
        }
    }

    /// First words that make it another utility: `border-t-…`, `rounded-tl-…`, `text-shadow-…`.
    fn openers(self) -> &'static [&'static str] {
        match self {
            Self::Color => &["x", "y", "t", "r", "b", "l", "s", "e", "bs", "be", "spacing", "offset", "shadow", "linear", "radial", "conic", "size", "position", "blend", "clip", "origin"],
            Self::Radius => &["t", "r", "b", "l", "s", "e", "tl", "tr", "bl", "br", "ss", "se", "es", "ee"],
            Self::Text => &["shadow"],
            Self::Font => &["weight", "stretch", "features"],
            _ => &[],
        }
    }

    /// The namespace a variable belongs to, by its type and the words of its name.
    fn of(variable: &Variable) -> Option<Self> {
        let name = format!("-{}-", slug(&variable.name));
        let says = |words: &[&str]| words.iter().any(|word| name.contains(&format!("-{word}-")));
        match variable.ty {
            VariableType::Color => Some(Self::Color),
            VariableType::String if says(&["font", "fonts", "family", "typeface"]) => Some(Self::Font),
            // The most telling words first: a line height is no height, nor a border width a width.
            VariableType::Float if says(&["weight"]) => Some(Self::Weight),
            VariableType::Float if says(&["line-height", "leading"]) => Some(Self::Leading),
            VariableType::Float if says(&["letter-spacing", "tracking"]) => Some(Self::Tracking),
            VariableType::Float if says(&["font-size", "text-size", "text", "type"]) => Some(Self::Text),
            VariableType::Float if says(&["radius", "radii", "corner", "rounded"]) => Some(Self::Radius),
            VariableType::Float if says(&["blur"]) => Some(Self::Blur),
            VariableType::Float if says(&["border", "stroke", "opacity", "breakpoint", "ratio", "count", "z-index", "scale-factor"]) => None,
            VariableType::Float if says(&["spacing", "space", "gap", "padding", "margin", "inset", "size", "width", "height"]) => Some(Self::Spacing),
            _ => None,
        }
    }

    /// What a utility calls a variable; none where that would be read as something else. `p-16` is
    /// 64 px to everyone, so a token of 16 px called `spacing/16` cannot take its name.
    fn key(self, slug: &str) -> Option<String> {
        let key = self.openings().iter().find_map(|opening| slug.strip_prefix(opening)).unwrap_or(slug);
        let first = key.split('-').next().unwrap_or_default();
        let number = key.chars().all(|c| c.is_ascii_digit());
        let taken = key.is_empty() || (number && self != Self::Radius) || self.reserved().contains(&key) || self.openers().contains(&first);
        (!taken).then(|| key.to_owned())
    }
}

/// What the utilities of a design are called.
#[derive(Default)]
pub struct Theme {
    /// The custom property of each variable id.
    pub names: HashMap<String, String>,
    /// The namespace and key each custom property has in the theme.
    keys: HashMap<String, (Space, String)>,
    /// Every custom property the sheet sets, those of Tailwind's own theme it replaces included.
    taken: HashSet<String>,
}

impl Theme {
    pub fn new(variables: &Variables) -> Self {
        let mut names = css_names(variables);
        let known: HashSet<String> = names.values().cloned().collect();
        for name in names.values_mut() {
            // Every step of Tailwind's scale is a multiple of `--spacing`, and `--tw-` is its own.
            if name == "--spacing" || name.starts_with("--tw-") {
                *name = name.replacen("--", "--design-", 1);
                while known.contains(name.as_str()) {
                    name.push_str("-2");
                }
            }
        }
        let mut taken: HashSet<String> = names.values().cloned().collect();
        let mut keys = HashMap::new();
        for variable in sorted(variables).into_iter().flat_map(|(_, own)| own) {
            let Some(name) = names.get(&variable.id) else { continue };
            let Some((space, key)) = Space::of(variable).and_then(|space| Some((space, space.key(name.trim_start_matches('-'))?))) else { continue };
            let full = format!("{}{key}", space.prefix());
            // The first of two that would share a name has it, unless it is another variable's own.
            if full == *name || taken.insert(full) {
                keys.insert(name.clone(), (space, key));
            }
        }
        Self { names, keys, taken }
    }

    /// What the utilities of a namespace call a custom property, if it is in it.
    pub fn key(&self, space: Space, property: &str) -> Option<&str> {
        self.keys.get(property).filter(|(own, _)| *own == space).map(|(_, key)| key.as_str())
    }

    /// Whether the design sets this property, so Tailwind's own value for it is gone.
    pub fn sets(&self, property: &str) -> bool {
        self.taken.contains(property)
    }

    /// The style sheet an app imports: Tailwind, the variables in every mode, and their names.
    pub fn css(&self, variables: &Variables) -> String {
        let mut out = "@import \"tailwindcss\";\n".to_owned();
        let values = sheet(variables, &self.names);
        if values.is_empty() {
            return out;
        }
        out.push_str(&format!("\n{values}"));
        // An easing has no value in the sheet, and no namespace either.
        let named: BTreeMap<String, &String> = self.keys.iter().map(|(property, (space, key))| (format!("{}{key}", space.prefix()), property)).collect();
        if !named.is_empty() {
            let mut lines: Vec<(&String, &&String)> = named.iter().collect();
            lines.sort_by_cached_key(|(name, _)| natural(name));
            let body: String = lines.into_iter().map(|(name, property)| format!("  {name}: var({property});\n")).collect();
            out.push_str(&format!("\n@theme inline {{\n{body}}}\n"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_what_people_would_type() {
        assert_eq!(Space::Color.key("color-accent").as_deref(), Some("accent"));
        assert_eq!(Space::Color.key("surface-paper").as_deref(), Some("surface-paper"));
        assert_eq!(Space::Radius.key("radius-card").as_deref(), Some("card"));
        assert_eq!(Space::Text.key("font-size-title").as_deref(), Some("title"));
    }

    #[test]
    fn a_key_that_means_something_else_is_left_out() {
        for (space, slug) in [(Space::Spacing, "spacing-16"), (Space::Spacing, "space-full"), (Space::Color, "color-center"), (Space::Color, "color-t-bar"), (Space::Color, "color-500"), (Space::Radius, "radius-none")] {
            assert_eq!(space.key(slug), None, "{slug}");
        }
    }
}
