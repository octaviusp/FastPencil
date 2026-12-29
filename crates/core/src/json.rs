//! Just enough JSON to print results and to tell a browser what a page is made of.

use std::fmt::Write as _;

pub enum Json {
    Null,
    Bool(bool),
    /// To hundredths, for a person or an agent to read.
    Number(f64),
    /// As it is, for a program.
    Exact(f32),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(&'static str, Json)>),
}

impl Json {
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    pub fn count(value: usize) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "counts of layers stay far below 2^52")]
        let number = value as f64;
        Self::Number(number)
    }

    pub fn list<T>(items: impl IntoIterator<Item = T>, each: impl FnMut(T) -> Self) -> Self {
        Self::List(items.into_iter().map(each).collect())
    }

    pub fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            // JSON has no infinity and no NaN.
            Self::Number(value) if value.is_finite() => out.push_str(&crate::tokens::number(*value)),
            Self::Exact(value) if value.is_finite() => _ = write!(out, "{value}"),
            Self::Number(_) | Self::Exact(_) => out.push_str("null"),
            Self::Text(value) => string(value, out),
            Self::List(items) => {
                out.push('[');
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Object(fields) => {
                out.push('{');
                for (at, (name, value)) in fields.iter().enumerate() {
                    if at > 0 {
                        out.push(',');
                    }
                    string(name, out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

fn string(value: &str, out: &mut String) {
    out.push('"');
    for letter in value.chars() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_strings_and_nests() {
        let mut out = String::new();
        Json::Object(vec![("a\"", Json::list(["x\n\u{1}"], Json::text)), ("n", Json::Number(f64::NAN))]).write(&mut out);
        assert_eq!(out, "{\"a\\\"\":[\"x\\n\\u0001\"],\"n\":null}");
    }
}
