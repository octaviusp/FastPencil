//! What an agent writes, set in lines: enough of Markdown for a narrow column, and the ids of
//! layers in it, which lead to them.

use fastpencil_core::coretext::{Font, Line, Span, paragraph};
use fastpencil_core::page::Rgba;
use fastpencil_core::select;

use crate::ui::{BONE, DIM, FAINT, RAISED, SIGNAL, TEXT};

pub const SIZE: f64 = 13.0;
const LEADING: f64 = 19.0;
const MONO: f64 = 11.5;
const GAP: f64 = 9.0;

/// A line where it goes, from the corner of its text.
pub struct Placed {
    pub line: Line,
    pub x: f64,
    pub baseline: f64,
    /// By the span of each letter.
    pub colors: Vec<Rgba>,
}

pub enum Shape {
    /// What is behind code.
    Ground([f64; 4]),
    /// The box of a step, and whether it is done.
    Tick([f64; 4], bool),
    Dot([f64; 4]),
}

#[derive(Default)]
pub struct Laid {
    pub lines: Vec<Placed>,
    pub shapes: Vec<(Shape, Rgba)>,
    /// Where layers are named, and which.
    pub links: Vec<([f64; 4], u64)>,
    pub height: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    Bold,
    Code,
}

/// The step in a line as `- [x] Header`, and whether it is done.
pub fn boxed(line: &str) -> Option<(bool, &str)> {
    let rest = line.trim_start().strip_prefix(['-', '*', '+'])?.trim_start().strip_prefix('[')?;
    let (mark, rest) = (rest.chars().next()?, rest.get(1..)?.strip_prefix(']')?);
    matches!(mark, ' ' | 'x' | 'X').then(|| (mark != ' ', rest.trim()))
}

/// A line without its marks.
pub fn plain(text: &str) -> String {
    pieces(text).into_iter().map(|(piece, _)| piece).collect()
}

/// A line in pieces of one style each.
fn pieces(text: &str) -> Vec<(String, Style)> {
    let mut made: Vec<(String, Style)> = Vec::new();
    let mut add = |text: &str, style: Style| match made.last_mut() {
        _ if text.is_empty() => {}
        Some((last, known)) if *known == style && style != Style::Code => last.push_str(text),
        _ => made.push((text.to_owned(), style)),
    };
    let (mut rest, mut bold) = (text, false);
    while let Some(at) = rest.find(['`', '*', '[']) {
        let now = if bold { Style::Bold } else { Style::Plain };
        let (before, from) = rest.split_at(at);
        add(before, now);
        if let Some((code, after)) = from.strip_prefix('`').and_then(|inner| inner.split_once('`')) {
            add(code, Style::Code);
            rest = after;
        } else if let Some(after) = from.strip_prefix("**") {
            // Two that nothing closes are only letters, unless more may come: they are left out.
            bold = !bold;
            rest = after;
        } else if let Some((words, after)) = from.strip_prefix('*').and_then(|inner| inner.split_once('*')).filter(|(words, _)| !words.is_empty() && !words.starts_with(' ') && !words.ends_with(' ')) {
            add(words, now);
            rest = after;
        } else if let Some((words, after)) = from.strip_prefix('[').and_then(|inner| inner.split_once("](")).filter(|(words, after)| !words.contains(['[', '\n']) && after.contains(')')) {
            add(words, now);
            rest = after.split_once(')').map_or("", |(_, after)| after);
        } else {
            let end = from.chars().next().map_or(0, char::len_utf8);
            add(&from[..end], now);
            rest = &from[end..];
        }
    }
    add(rest, if bold { Style::Bold } else { Style::Plain });
    made
}

struct Setter {
    plain: Font,
    bold: Font,
    code: Font,
    width: f64,
    laid: Laid,
}

impl Setter {
    fn text(&mut self, text: &str, x: f64, ink: Rgba, heavy: bool) {
        let pieces = pieces(text);
        let font = |style: Style| match style {
            Style::Code => &self.code,
            Style::Bold => &self.bold,
            Style::Plain if heavy => &self.bold,
            Style::Plain => &self.plain,
        };
        let spans: Vec<Span> = pieces.iter().map(|(text, style)| Span { text, font: font(*style), tracking: 0.0 }).collect();
        let layer = |at: usize| pieces.get(at).filter(|(_, style)| *style == Style::Code).and_then(|(text, _)| select::parse_id(select::split_id(text).map_or(text, |(copy, _)| copy)));
        let colors: Vec<Rgba> = pieces.iter().enumerate().map(|(at, (_, style))| if layer(at).is_some() { SIGNAL } else if *style == Style::Code { BONE } else { ink }).collect();
        for line in paragraph(&spans, (self.width - x).max(40.0)) {
            let top = self.laid.height;
            let baseline = top + LEADING / 2.0 + SIZE * 0.355;
            for at in (0..pieces.len()).filter(|&at| pieces[at].1 == Style::Code) {
                let from = line.glyphs.iter().filter(|glyph| glyph.span == at).map(|glyph| glyph.x).reduce(f64::min);
                let Some(from) = from else { continue };
                let to = line.glyphs.iter().filter(|glyph| glyph.span > at).map(|glyph| glyph.x).reduce(f64::min).unwrap_or(line.width).max(from);
                let rect = [x + from - 3.0, top + 1.5, x + to + 3.0, top + LEADING - 1.5];
                self.laid.shapes.push((Shape::Ground(rect), RAISED));
                self.laid.links.extend(layer(at).map(|layer| (rect, layer)));
            }
            self.laid.lines.push(Placed { line, x, baseline, colors: colors.clone() });
            self.laid.height += LEADING;
        }
    }

    fn code(&mut self, lines: &[&str]) {
        let top = self.laid.height;
        self.laid.height += 7.0;
        // Its ground is under the letters, so it comes before them.
        let ground = self.laid.shapes.len();
        for text in lines {
            let shown = if text.is_empty() { " " } else { text };
            for line in paragraph(&[Span { text: shown, font: &self.code, tracking: 0.0 }], (self.width - 20.0).max(40.0)) {
                let baseline = self.laid.height + 8.0 + MONO * 0.355;
                self.laid.lines.push(Placed { line, x: 10.0, baseline, colors: vec![DIM] });
                self.laid.height += 16.0;
            }
        }
        self.laid.height += 7.0;
        self.laid.shapes.insert(ground, (Shape::Ground([0.0, top, self.width, self.laid.height]), RAISED));
    }
}

/// How far a line is set in, in steps of a list.
fn depth(line: &str) -> f64 {
    let spaces: usize = line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
    (spaces / 2).min(3) as f64
}

/// `1. ` and `12) ` before the text of a point.
fn numbered(line: &str) -> Option<(&str, &str)> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = line.get(digits..)?;
    ((1..=3).contains(&digits) && (rest.starts_with(". ") || rest.starts_with(") "))).then(|| (&line[..digits], rest[2..].trim_start()))
}

/// Sets a text as it is written, letter by letter, every line of it as tall.
pub fn bare(text: &str, width: f64) -> Laid {
    let font = Font::system(SIZE, false);
    let mut laid = Laid::default();
    for line in text.split('\n') {
        let lines = paragraph(&[Span { text: line, font: &font, tracking: 0.0 }], width);
        if line.is_empty() || lines.is_empty() {
            laid.height += LEADING;
            continue;
        }
        for line in lines {
            laid.lines.push(Placed { line, x: 0.0, baseline: laid.height + LEADING / 2.0 + SIZE * 0.355, colors: vec![TEXT] });
            laid.height += LEADING;
        }
    }
    laid
}

/// Sets a text in a column.
pub fn set(text: &str, width: f64, ink: Rgba) -> Laid {
    let mut set = Setter { plain: Font::system(SIZE, false), bold: Font::system(SIZE, true), code: Font::new("Menlo", 400, false, MONO), width, laid: Laid::default() };
    let mut lines = text.lines().peekable();
    let mut apart = false;
    while let Some(line) = lines.next() {
        let bare = line.trim();
        if bare.is_empty() {
            apart |= set.laid.height > 0.0;
            continue;
        }
        if std::mem::take(&mut apart) {
            set.laid.height += GAP;
        }
        let inset = depth(line) * 14.0;
        if let Some(fence) = ["```", "~~~"].into_iter().find(|fence| bare.starts_with(fence)) {
            let mut code = Vec::new();
            for line in lines.by_ref().take_while(|line| !line.trim().starts_with(fence)) {
                code.push(line);
            }
            set.code(&code);
            continue;
        }
        if let Some((done, step)) = boxed(line) {
            let top = set.laid.height + (LEADING - 11.0) / 2.0;
            set.laid.shapes.push((Shape::Tick([inset, top, inset + 11.0, top + 11.0], done), if done { SIGNAL } else { FAINT }));
            set.text(step, inset + 19.0, if done { DIM } else { ink }, false);
        } else if let Some(point) = ["- ", "* ", "+ ", "• "].iter().find_map(|mark| bare.strip_prefix(mark)) {
            let top = set.laid.height + LEADING / 2.0 - 1.5;
            set.laid.shapes.push((Shape::Dot([inset + 3.0, top, inset + 6.0, top + 3.0]), FAINT));
            set.text(point.trim(), inset + 15.0, ink, false);
        } else if let Some((number, point)) = numbered(bare) {
            let baseline = set.laid.height + LEADING / 2.0 + SIZE * 0.355;
            let mark = paragraph(&[Span { text: number, font: &set.code, tracking: 0.0 }], f64::MAX).into_iter().next();
            set.laid.lines.extend(mark.map(|line| Placed { line, x: inset, baseline, colors: vec![FAINT] }));
            set.text(point, inset + 8.0 + 7.5 * number.len() as f64, ink, false);
        } else if let Some(title) = bare.strip_prefix('#') {
            set.text(title.trim_start_matches('#').trim(), 0.0, TEXT, true);
        } else if bare.len() >= 3 && ["-", "*", "_"].iter().any(|mark| bare.replace(mark, "").trim().is_empty()) {
            let y = set.laid.height + 6.0;
            set.laid.shapes.push((Shape::Ground([0.0, y, width, y + 1.0]), RAISED));
            set.laid.height += 13.0;
        } else {
            set.text(bare.trim_start_matches("> "), inset.min(0.0), if bare.starts_with("> ") { DIM } else { ink }, false);
        }
    }
    set.laid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_in_pieces() {
        let read = |text: &str| pieces(text).into_iter().map(|(text, style)| format!("{}{text}", match style { Style::Plain => "", Style::Bold => "!", Style::Code => "`" })).collect::<Vec<_>>();
        assert_eq!(read("a **b** `c` d"), ["a ", "!b", " ", "`c", " d"]);
        assert_eq!(read("*so* it is, 2 * 3 [here](https://a.b)."), ["so it is, 2 * 3 here."]);
        assert_eq!(read("half **bold"), ["half ", "!bold"]);
        assert_eq!(read("a [list], `half and ñ*"), ["a [list], `half and ñ*"]);
        assert_eq!(plain("**A** `b`"), "A b");
        assert_eq!((boxed("  - [X] go"), boxed("- [ ] "), boxed("- [y] no"), boxed("- [")), (Some((true, "go")), Some((false, "")), None, None));
    }

    #[test]
    fn a_text_takes_the_room_it_needs() {
        let long = "word ".repeat(60);
        let (wide, narrow) = (set(&long, 600.0, TEXT), set(&long, 200.0, TEXT));
        assert!(narrow.height > wide.height && narrow.lines.iter().all(|placed| placed.x + placed.line.width <= 200.5));
        let laid = set("# T\n\nSee `1:12` and `x`.\n\n- a\n  - b\n- [x] c\n1. d\n\n```sh\nls\n\n```\n---\n> q", 300.0, TEXT);
        assert_eq!(laid.links.iter().map(|(_, layer)| *layer).collect::<Vec<_>>(), [select::parse_id("1:12").unwrap()]);
        assert!(laid.shapes.iter().any(|(shape, _)| matches!(shape, Shape::Tick(_, true))));
        assert!(laid.lines.windows(2).all(|pair| pair[1].baseline >= pair[0].baseline));
        assert!(set("", 300.0, TEXT).height == 0.0);
    }
}
