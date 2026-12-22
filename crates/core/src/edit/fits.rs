//! Whether a text shows whole where it ended up: what a person sees at a glance and an agent does
//! not, so the reply of an edit says it.

use kurbo::Rect;

use crate::page::{Kind, NONE, Page, Text};
use crate::scene::lay_out;

/// Less than this over an edge cannot be seen.
const SEEN: f64 = 1.0;

/// What is wrong with how a text shows, in words for the reply. Letters its saved glyphs draw were
/// not changed, so there is nothing to say of them.
pub(crate) fn trouble(page: &Page, node: u32) -> Option<String> {
    let layer = &page.nodes[node as usize];
    let text = layer.text.as_ref().filter(|text| text.saved.is_empty() && !text.chars.trim().is_empty())?;
    if page.ancestry(node).iter().any(|&above| !page.nodes[above as usize].visible) {
        return None;
    }
    let name = format!("text \"{}\" {}", layer.name, page.address(node));
    if let Some(word) = broken(text, layer.w) {
        return Some(format!("{name} breaks inside the word \"{word}\": make it wider or its fontSize smaller"));
    }
    let by = clipper(page, node, letters(text, layer.w, layer.h)?)?;
    Some(format!("{name} is cut by \"{}\" {}, which clips what passes its edge", page.nodes[by as usize].name, page.address(by)))
}

/// The box around the letters themselves, in the text's own space.
fn letters(text: &Text, w: f32, h: f32) -> Option<Rect> {
    use crate::page::Place;
    let laid = lay_out(text, w);
    let (first, last) = (laid.lines.first()?, laid.lines.last()?);
    let extra = f64::from(h) - laid.height;
    let top = match text.vertical {
        Place::Center => extra / 2.0,
        Place::End => extra,
        _ => 0.0,
    };
    let left = laid.lines.iter().map(|line| line.x).fold(f64::MAX, f64::min);
    let right = laid.lines.iter().map(|line| line.x + line.width).fold(f64::MIN, f64::max);
    // From the height of a capital to the line the letters stand on.
    Some(Rect::new(left, top + first.baseline - f64::from(text.style.size) * 0.7, right, top + last.baseline))
}

/// The nearest frame that hides part of a box in a layer's own space.
fn clipper(page: &Page, node: u32, mut shown: Rect) -> Option<u32> {
    let mut at = node;
    loop {
        let layer = &page.nodes[at as usize];
        shown = layer.local.transform_rect_bbox(shown);
        at = layer.parent;
        if at == NONE {
            return None;
        }
        let above = &page.nodes[at as usize];
        let past = shown.x0 < -SEEN || shown.y0 < -SEEN || shown.x1 > f64::from(above.w) + SEEN || shown.y1 > f64::from(above.h) + SEEN;
        if above.clips && above.kind != Kind::Group && past {
            return Some(at);
        }
    }
}

/// The first word too long for a line of its own. Scripts written without spaces break anywhere.
fn broken(text: &Text, w: f32) -> Option<String> {
    if text.hug_width || !text.runs.is_empty() || lay_out(text, w).lines.len() < 2 {
        return None;
    }
    let words: Vec<&str> = text.chars.split(|c: char| !c.is_alphanumeric()).filter(|word| word.chars().count() > 1 && word.chars().all(|c| c < '\u{0E00}')).collect();
    let alone = Text { chars: words.join("\n"), hug_width: true, ..text.clone() };
    let laid = lay_out(&alone, w);
    let at = laid.lines.iter().position(|line| line.width > f64::from(w) + 0.01)?;
    words.get(at).map(|word| (*word).to_owned())
}
