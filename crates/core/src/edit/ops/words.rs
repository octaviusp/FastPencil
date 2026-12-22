//! The words of a script: what is written, before what it means.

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

/// One op: its words, and the way it was written, for the errors about it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Op<'s> {
    pub words: Vec<Word>,
    pub line: &'s str,
}

/// What is left to read of a script.
struct Rest<'s>(&'s str);

impl Rest<'_> {
    fn peek(&self) -> Option<char> {
        self.0.chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.0 = &self.0[next.len_utf8()..];
        Some(next)
    }
}

/// The ops of a script. A line that starts with `#` or `//` is a note.
pub(super) fn ops(script: &str) -> Result<Vec<Op<'_>>> {
    let mut ops: Vec<Op> = Vec::new();
    let mut rest = Rest(script);
    loop {
        while rest.peek().is_some_and(|next| next.is_whitespace() || next == ';') {
            rest.next();
        }
        let from = rest.0;
        if from.is_empty() {
            return Ok(ops);
        }
        if from.starts_with('#') || from.starts_with("//") {
            rest.0 = from.find('\n').map_or("", |end| &from[end..]);
            continue;
        }
        let mut words = Vec::new();
        while let Some(next) = rest.peek().filter(|&next| next != ';' && next != '\n') {
            if next.is_whitespace() {
                rest.next();
                continue;
            }
            // What is not closed here takes in all that follows, so where it began is the news.
            words.push(word(&mut rest).map_err(|error| crate::Error::Edit(format!("op {}: {error}", ops.len() + 1)))?);
        }
        ops.push(Op { words, line: from[..from.len() - rest.0.len()].trim_end() });
    }
}

fn word(rest: &mut Rest) -> Result<Word> {
    let mut word = Word { key: None, prop: false, quoted: false, value: String::new() };
    while let Some(next) = rest.peek() {
        match next {
            '"' | '\'' if word.value.is_empty() => {
                rest.next();
                word.quoted = true;
                word.value = quote(rest, next)?;
            }
            '=' if word.key.is_none() => {
                rest.next();
                word = Word { key: Some(word.value), prop: word.quoted, quoted: false, value: String::new() };
            }
            next if next.is_whitespace() || next == ';' => break,
            _ => {
                rest.next();
                word.value.push(next);
            }
        }
    }
    Ok(word)
}

/// What is in quotes, up to and past the one that closes them.
fn quote(rest: &mut Rest, close: char) -> Result<String> {
    let mut text = String::new();
    loop {
        match rest.next() {
            Some(end) if end == close => return Ok(text),
            Some('\\') => match rest.next() {
                Some('n') => text.push('\n'),
                Some(escaped) => text.push(escaped),
                None => return fail("a quote is not closed"),
            },
            Some(inside) => text.push(inside),
            None => return fail(format!("the quote before “{}” is not closed; inside a quote write \\{close}", text.chars().take(30).collect::<String>())),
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

/// What a script gives a key, in order.
fn values(script: &str, key: &str) -> Vec<String> {
    // Most scripts name none, and are not read twice for it.
    let named = if script.contains(&format!("{key}=")) { ops(script).unwrap_or_default() } else { Vec::new() };
    named.into_iter().flat_map(|op| op.words).filter(|word| !word.prop && word.key.as_deref() == Some(key)).map(|word| word.value).collect()
}

/// The font families a script names, each once.
pub fn fonts(script: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for family in values(script, "font") {
        if !found.iter().any(|known| known.to_lowercase() == family.to_lowercase()) {
            found.push(family);
        }
    }
    found
}

/// The files and addresses a script puts in the design, each once.
pub fn sources(script: &str) -> Vec<String> {
    let mut found = values(script, "src");
    found.sort_unstable();
    found.dedup();
    found
}

/// The highlighted layer a word stands for: all of them with `*`, the second with `*2`; and the
/// path below it, as in `*/Label`.
fn star(word: &Word) -> Option<(Option<usize>, &str)> {
    let rest = word.value.strip_prefix('*').filter(|_| word.key.is_none() && !word.quoted)?;
    let (number, below) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    match number {
        "" => Some((None, below)),
        number => Some((Some(number.parse().ok().filter(|number| *number > 0)?), below)),
    }
}

/// An op once for each highlighted layer it is about, or as it is when it names none. Pairs alone
/// are set on all of them.
pub(super) fn starred(words: &[Word], marked: &[String]) -> Result<Vec<Vec<Word>>> {
    let bare = |value: &str| Word { key: None, prop: false, quoted: false, value: value.into() };
    let mut words = words.to_vec();
    if let (Some(key), false) = (&words[0].key, marked.is_empty()) {
        if key.is_empty() {
            return fail("a key comes before the =, with no space between: gap=8");
        }
        words.splice(0..0, [bare("set"), bare("*")]);
    }
    if !words.iter().any(|word| star(word).is_some()) {
        return Ok(vec![words]);
    }
    if marked.is_empty() {
        return fail("* is each highlighted layer, and goes with --highlight: fastpencil edit --highlight 'set * radius=8'");
    }
    if let Some((Some(number), _)) = words.iter().filter_map(star).find(|(number, _)| number.is_some_and(|number| number > marked.len())) {
        return fail(format!("there is no *{number}: {} highlighted; fastpencil highlighted lists them", if marked.len() == 1 { "1 layer is".to_owned() } else { format!("{} layers are", marked.len()) }));
    }
    let of = |each: &String| words.iter().map(|word| star(word).map_or_else(|| word.clone(), |(number, below)| bare(&format!("{}{below}", number.map_or(each, |number| &marked[number - 1]))))).collect::<Vec<_>>();
    let all = words.iter().any(|word| matches!(star(word), Some((None, _))));
    Ok(if all { marked.iter().map(of).collect() } else { vec![of(&marked[0])] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quotes_pairs_and_properties() {
        let script = "# the header\nset \"My Title\" text=\"a; b=c\" x=4 \n\nuse Button in $1 \"Label\"='Save it'; // done; rm A";
        let ops = ops(script).unwrap();
        assert_eq!(ops.len(), 2);
        assert_eq!((ops[0].line, ops[1].line), ("set \"My Title\" text=\"a; b=c\" x=4", "use Button in $1 \"Label\"='Save it'"));
        let (first, second) = (&ops[0].words, &ops[1].words);
        assert_eq!(first[1].value, "My Title");
        assert_eq!((first[2].key.as_deref(), first[2].value.as_str(), first[2].prop), (Some("text"), "a; b=c", false));
        assert_eq!((second[4].key.as_deref(), second[4].value.as_str(), second[4].prop), (Some("Label"), "Save it", true));
    }

    #[test]
    fn a_quote_left_open_is_told_by_its_op() {
        let error = ops("rm A\nset \"open\nrm B").unwrap_err().to_string();
        assert!(error.starts_with("op 2: the quote before “open"), "{error}");
    }
}
