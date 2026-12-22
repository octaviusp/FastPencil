//! Identifiers from layer names. Designers write anything; TypeScript and CSS do not, so every
//! name is reduced to ASCII words and collisions are numbered in a stable order.

use std::collections::HashSet;

use crate::select::plain;

/// The ASCII words of a name, split at punctuation and at a lower-to-upper case change.
pub fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = vec![String::new()];
    let mut lower = false;
    for letter in name.chars() {
        let upper = letter.is_uppercase();
        let ascii = letter.to_lowercase().map(plain).next().filter(char::is_ascii_alphanumeric);
        let Some(ascii) = ascii else {
            words.push(String::new());
            lower = false;
            continue;
        };
        if upper && lower {
            words.push(String::new());
        }
        lower = letter.is_lowercase() || letter.is_ascii_digit();
        if let Some(word) = words.last_mut() {
            word.push(ascii);
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| first.to_ascii_uppercase().to_string() + chars.as_str())
}

/// A component's name: `PascalCase`, never starting with a digit, never empty.
pub fn pascal(name: &str) -> String {
    let joined: String = words(name).iter().map(|word| capital(word)).collect();
    match joined.chars().next() {
        None => "Component".into(),
        Some(first) if first.is_ascii_digit() => format!("C{joined}"),
        // Names of globals and of the React namespace would shadow them in the module.
        Some(_) if matches!(joined.as_str(), "React" | "Object" | "String" | "Number" | "Boolean" | "Array" | "Component") => {
            format!("{joined}View")
        }
        Some(_) => joined,
    }
}

const RESERVED: [&str; 45] = [
    "arguments", "await", "break", "case", "catch", "children", "class", "className", "const", "continue", "debugger", "default",
    "delete", "do", "else", "enum", "eval", "export", "extends", "false", "finally", "for", "function", "if", "implements",
    "import", "in", "instanceof", "interface", "key", "let", "new", "null", "ref", "return", "static", "styles", "super", "switch",
    "this", "throw", "true", "try", "var", "yield",
];

/// A prop, variable, or class name: `camelCase`, or `fallback` where the name holds no word or
/// too many to read.
pub fn camel(name: &str, fallback: &str) -> String {
    let words = words(name);
    if words.is_empty() || words.iter().map(String::len).sum::<usize>() > 32 {
        return fallback.into();
    }
    let joined: String = words.iter().enumerate().map(|(at, word)| if at == 0 { word.clone() } else { capital(word) }).collect();
    if joined.starts_with(|c: char| c.is_ascii_digit()) {
        format!("{fallback}{joined}")
    } else if RESERVED.contains(&joined.as_str()) {
        format!("{joined}Value")
    } else {
        joined
    }
}

/// Hands out each name once, numbering repeats. Case is ignored: files on macOS do.
#[derive(Default)]
pub struct Unique(HashSet<String>);

impl Unique {
    pub fn take(&mut self, wanted: &str) -> String {
        let mut name = wanted.to_owned();
        for at in 2.. {
            if self.0.insert(name.to_ascii_lowercase()) {
                break;
            }
            name = format!("{wanted}{at}");
        }
        name
    }
}

/// A single-quoted JavaScript string.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for letter in text.chars() {
        match letter {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' | '\u{2028}' | '\u{2029}' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Text safe between tags or inside a double-quoted attribute.
pub fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_any_name_into_a_valid_identifier() {
        assert_eq!(pascal("Navegación/Sidebar de proyecto"), "NavegacionSidebarDeProyecto");
        assert_eq!(pascal("Cuenta/Sofía Renz · 34"), "CuentaSofiaRenz34");
        assert_eq!(pascal("24 px"), "C24Px");
        assert_eq!(pascal("日本語 ✨"), "Component");
        assert_eq!(pascal("Object"), "ObjectView");
        assert_eq!(camel("Class", "x"), "classValue");
        assert_eq!(camel("showIcon", "x"), "showIcon");
        assert_eq!(camel("", "label"), "label");
    }

    #[test]
    fn numbers_collisions_without_regard_to_case() {
        let mut unique = Unique::default();
        assert_eq!(unique.take("Card"), "Card");
        assert_eq!(unique.take("card"), "card2");
        assert_eq!(unique.take("Card"), "Card3");
    }

    #[test]
    fn escapes_literals() {
        assert_eq!(quoted("it's\na \\"), "'it\\'s\\na \\\\'");
        assert_eq!(escaped("a<b & \"c\""), "a&lt;b &amp; &quot;c&quot;");
    }
}
