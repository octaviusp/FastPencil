//! The words of a script: what is written, before what it means.

use std::iter::Peekable;
use std::str::Chars;

use super::fail;
use crate::Result;

/// One word of an op: `name`, `"a name"`, `key=value` or `"Prop"="value"`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Word {
    pub key: Option<String>,
    /// A quoted key names a component's property, never one of ours.
    pub prop: bool,
    /// Whether the value was written in quotes.
    pub quoted: bool,
    pub value: String,
}

/// The ops of a script, each as its words.
pub(super) fn words(script: &str) -> Result<Vec<Vec<Word>>> {
    let mut ops = vec![Vec::new()];
    let mut chars = script.chars().peekable();
    while let Some(&next) = chars.peek() {
        if next == ';' || next == '\n' {
            chars.next();
            ops.push(Vec::new());
        } else if next.is_whitespace() {
            chars.next();
        } else {
            let word = word(&mut chars)?;
            if let Some(op) = ops.last_mut() {
                op.push(word);
            }
        }
    }
    ops.retain(|op| !op.is_empty());
    Ok(ops)
}

fn word(chars: &mut Peekable<Chars>) -> Result<Word> {
    let mut word = Word { key: None, prop: false, quoted: false, value: String::new() };
    while let Some(&next) = chars.peek() {
        match next {
            '"' | '\'' if word.value.is_empty() => {
                chars.next();
                word.quoted = true;
                word.value = quote(chars, next)?;
            }
            '=' if word.key.is_none() => {
                chars.next();
                word = Word { key: Some(word.value), prop: word.quoted, quoted: false, value: String::new() };
            }
            next if next.is_whitespace() || next == ';' => break,
            _ => {
                chars.next();
                word.value.push(next);
            }
        }
    }
    Ok(word)
}

/// What is in quotes, up to and past the one that closes them.
fn quote(chars: &mut Peekable<Chars>, close: char) -> Result<String> {
    let mut text = String::new();
    loop {
        match chars.next() {
            Some(end) if end == close => return Ok(text),
            Some('\\') => match chars.next() {
                Some('n') => text.push('\n'),
                Some(escaped) => text.push(escaped),
                None => return fail("a quote is not closed"),
            },
            Some(inside) => text.push(inside),
            None => return fail(format!("the quote before “{}” is not closed", text.chars().take(30).collect::<String>())),
        }
    }
}

/// A layer this call made, by its number, and the path below it: `@1`, `@2/Label`. `$1` is the
/// same, though a skill's text cannot say it: Claude Code puts the person's words there.
pub(super) fn numbered(query: &str) -> Option<(usize, Option<&str>)> {
    let query = query.strip_prefix(['@', '$'])?;
    let (number, below) = query.split_once('/').map_or((query, None), |(number, below)| (number, Some(below)));
    number.bytes().all(|byte| byte.is_ascii_digit()).then(|| Some((number.parse().ok()?, below)))?
}

/// The font families a script names, each once.
pub fn fonts(script: &str) -> Vec<String> {
    // Most scripts name none, and are not read twice for it.
    let named = if script.contains("font=") { words(script).unwrap_or_default() } else { Vec::new() };
    let mut found: Vec<String> = Vec::new();
    for word in named.into_iter().flatten().filter(|word| !word.prop && word.key.as_deref() == Some("font")) {
        if !found.iter().any(|known| known.to_lowercase() == word.value.to_lowercase()) {
            found.push(word.value);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quotes_pairs_and_properties() {
        let ops = words("set \"My Title\" text=\"a; b=c\" x=4\nuse Button in $1 \"Label\"='Save it'").unwrap();
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0][1].value, "My Title");
        assert_eq!((ops[0][2].key.as_deref(), ops[0][2].value.as_str(), ops[0][2].prop), (Some("text"), "a; b=c", false));
        assert_eq!((ops[1][4].key.as_deref(), ops[1][4].value.as_str(), ops[1][4].prop), (Some("Label"), "Save it", true));
        assert!(words("set \"open").is_err());
    }
}
