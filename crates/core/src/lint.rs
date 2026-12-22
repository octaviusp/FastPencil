//! What is wrong with how a design shows, that an agent does not see and a person does at once.
//! Few checks, and only sure ones: a reply that cries wolf is not read.

use std::collections::HashMap;

use kurbo::Rect;
use open_pencil_scene_graph::Variables;
use open_pencil_scene_graph::variables::{Literal, VariableType};

use crate::edit::fits;
use crate::page::{Kind, NONE, Page, Paint, Rgba};

/// Something to fix, in words that say how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The layer it is about, and a short name for the kind of trouble.
    pub id: String,
    pub what: &'static str,
    pub says: String,
}

/// Text under this contrast is hard to read for anyone, whatever its size.
const FAINT: f32 = 3.0;
/// Text of a common size should have this much (WCAG 2.2, 1.4.3).
const CLEAR: f32 = 4.5;
/// Less than this over an edge cannot be seen.
const SEEN: f64 = 1.0;

/// All that is wrong on a page, or in one layer of it.
pub fn page(page: &Page, area: Option<u32>, variables: &Variables) -> Vec<Problem> {
    let nodes = area.map_or(0..page.nodes.len() as u32, |area| area..page.nodes[area as usize].end);
    let mut found = Vec::new();
    for node in nodes.clone().filter(|&node| shows(page, node)) {
        if let Some(says) = fits::trouble(page, node) {
            found.push(Problem { id: page.address(node), what: "cut-text", says });
        }
        look(page, node, CLEAR, &mut found);
    }
    by_hand(page, nodes, variables, &mut found);
    found
}

/// What is plainly wrong with some layers and what is in them, without the texts that do not fit,
/// which an edit tells of itself.
pub(crate) fn layers(page: &Page, changed: &[u32]) -> Vec<Problem> {
    let mut nodes: Vec<u32> = changed.iter().flat_map(|&node| node..page.nodes[node as usize].end).collect();
    nodes.sort_unstable();
    nodes.dedup();
    let mut found = Vec::new();
    nodes.into_iter().filter(|&node| shows(page, node)).for_each(|node| look(page, node, FAINT, &mut found));
    found
}

fn shows(page: &Page, node: u32) -> bool {
    page.ancestry(node).iter().all(|&at| page.nodes[at as usize].visible && page.nodes[at as usize].opacity > 0.0)
}

fn look(page: &Page, node: u32, least: f32, found: &mut Vec<Problem>) {
    let layer = &page.nodes[node as usize];
    // What is in a copy is told of once, in its component.
    if layer.inside {
        return;
    }
    let (id, name) = (page.address(node), &layer.name);
    let mut tell = |what, says| found.push(Problem { id: id.clone(), what, says });
    if layer.parent == NONE {
        let over = page.children(NONE).filter(|&other| other != node && page.nodes[other as usize].visible && !matches!(page.nodes[other as usize].kind, Kind::Section));
        let mine = layer.bounds();
        let covered = over.filter(|&other| layer.kind != Kind::Section && apart(mine, page.nodes[other as usize].bounds()).is_some());
        // Of two, the later one is told, which is the one over the other.
        if let Some(other) = covered.filter(|&other| other < node).last() {
            let right = page.children(NONE).map(|at| page.nodes[at as usize].bounds().x1).fold(f64::MIN, f64::max);
            tell("overlap", format!("\"{name}\" {id} is over \"{}\" {}: set {id} x={} puts it beside the rest", page.nodes[other as usize].name, page.address(other), (right + 80.0).round()));
        }
        return;
    }
    if let Some(text) = &layer.text {
        if text.chars.trim().is_empty() {
            return tell("empty-text", format!("text \"{name}\" {id} says nothing: give it text=, or rm it"));
        }
        if let Some(ratio) = contrast(page, node) {
            let large = text.style.size >= 24.0 || text.style.size >= 18.66 && crate::page::weight_of(&text.style.style) >= 700;
            let least = if large { least.min(FAINT) } else { least };
            if ratio < least {
                tell("contrast", format!("text \"{name}\" {id} is hard to read on what is behind it: contrast {ratio:.1}, and {least} is the least"));
            }
        }
        return;
    }
    let drawn = matches!(layer.kind, Kind::Frame | Kind::Rect | Kind::Ellipse | Kind::Instance | Kind::Component);
    if drawn && (layer.w < 0.5 || layer.h < 0.5) && layer.stroke.is_none() {
        let why = if layer.layout.is_some() { ": it hugs nothing, or fills a side with no room" } else { "" };
        return tell("no-size", format!("{} \"{name}\" {id} is {} × {}, so nobody sees it{why}", layer.kind.label(), layer.w.round(), layer.h.round()));
    }
    if drawn && let Some(by) = hidden_by(page, node) {
        tell("out-of-sight", format!("\"{name}\" {id} is outside \"{}\" {}, which clips it, so nobody sees it", page.nodes[by as usize].name, page.address(by)));
    }
}

/// Where two boxes cover each other, when that can be seen.
fn apart(a: Rect, b: Rect) -> Option<Rect> {
    let both = a.intersect(b);
    (both.width() > SEEN && both.height() > SEEN).then_some(both)
}

/// The frame above that clips a layer away whole.
fn hidden_by(page: &Page, node: u32) -> Option<u32> {
    let mut shown = page.nodes[node as usize].bounds();
    let mut at = page.nodes[node as usize].parent;
    while at != NONE {
        let above = &page.nodes[at as usize];
        let edge = Rect::new(0.0, 0.0, above.w.into(), above.h.into());
        if above.clips && above.kind != Kind::Group {
            // A line is thin and shows all the same.
            shown = shown.intersect(edge);
            if shown.width() <= 0.0 || shown.height() <= 0.0 {
                return Some(at);
            }
        }
        shown = above.local.transform_rect_bbox(shown);
        at = above.parent;
    }
    None
}

/// The contrast of a text with what is behind it, when both are one plain color.
fn contrast(page: &Page, node: u32) -> Option<f32> {
    let layer = &page.nodes[node as usize];
    let [Paint::Solid(ink)] = layer.fills[..] else { return None };
    if layer.text.as_ref().is_some_and(|text| !text.runs.is_empty()) {
        return None;
    }
    let mut alpha = ink[3] * layer.opacity;
    let (mut at, mut shown) = (node, layer.bounds());
    loop {
        let above = page.nodes[at as usize].parent;
        if above == NONE {
            // A page has no color of its own.
            return None;
        }
        // Whatever was drawn before it in the same frame can be behind it.
        for before in page.children(above).take_while(|&before| before != at).collect::<Vec<_>>().into_iter().rev() {
            let other = &page.nodes[before as usize];
            if !other.visible || apart(shown, other.bounds()).is_none() || other.fills.is_empty() && other.end == before + 1 {
                continue;
            }
            let whole = matches!(other.kind, Kind::Rect | Kind::Frame) && other.opacity == 1.0 && other.end == before + 1 && other.bounds().union(shown) == other.bounds();
            return match other.fills[..] {
                [Paint::Solid(ground)] if whole && ground[3] == 1.0 => Some(ratio(blend(ink, ground, alpha), ground)),
                _ => None,
            };
        }
        let frame = &page.nodes[above as usize];
        match frame.fills[..] {
            [] => {}
            [Paint::Solid(ground)] if ground[3] == 1.0 => return Some(ratio(blend(ink, ground, alpha), ground)),
            _ => return None,
        }
        alpha *= frame.opacity;
        shown = frame.local.transform_rect_bbox(shown);
        at = above;
    }
}

fn blend(ink: Rgba, ground: Rgba, alpha: f32) -> Rgba {
    std::array::from_fn(|at| ink[at] * alpha + ground[at] * (1.0 - alpha))
}

/// The contrast of two colors as WCAG measures it, from 1 to 21.
fn ratio(a: Rgba, b: Rgba) -> f32 {
    let light = |color: Rgba| {
        let part = |value: f32| if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) };
        0.2126 * part(color[0]) + 0.7152 * part(color[1]) + 0.0722 * part(color[2])
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn hex(color: Rgba) -> String {
    let [r, g, b, _] = color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Colors written by hand that are those of a token, which do not follow it when it changes.
fn by_hand(page: &Page, nodes: std::ops::Range<u32>, variables: &Variables, found: &mut Vec<Problem>) {
    let mut tokens: HashMap<String, Option<String>> = HashMap::new();
    for variable in variables.variables().filter(|variable| variable.ty == VariableType::Color && !variable.deleted) {
        let mode = |collection: &str| variables.default_mode(collection).to_owned();
        let Some(Literal::Color(color)) = variables.resolve_in(&variable.id, &mode, &mut Default::default()) else { continue };
        if color.a == 1.0 {
            // A color that two tokens have could be either.
            let color = hex([color.r, color.g, color.b, color.a].map(|part| part as f32));
            tokens.entry(color).and_modify(|name| *name = None).or_insert_with(|| Some(variable.name.clone()));
        }
    }
    let mut hand: Vec<(String, String, Vec<String>)> = Vec::new();
    for node in nodes {
        let layer = &page.nodes[node as usize];
        let [Paint::Solid(color)] = layer.fills[..] else { continue };
        if layer.inside || layer.kind == Kind::Instance || color[3] != 1.0 || layer.vars.iter().any(|(property, _)| *property == "fill") {
            continue;
        }
        let color = hex(color);
        let Some(Some(token)) = tokens.get(&color) else { continue };
        match hand.iter_mut().find(|(known, ..)| *known == color) {
            Some((.., ids)) => ids.push(page.address(node)),
            None => hand.push((color, token.clone(), vec![page.address(node)])),
        }
    }
    for (color, token, ids) in hand {
        let more = if ids.len() > 6 { format!(" and {} more", ids.len() - 6) } else { String::new() };
        let says = format!("{color} is written by hand in {}{more}, and is the token {token}: fill=${token} makes them follow it", ids[..ids.len().min(6)].join(", "));
        found.push(Problem { id: ids[0].clone(), what: "color-by-hand", says });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FigFile, edit, page as pages};

    fn found(script: &str) -> Vec<(&'static str, String)> {
        let path = std::env::temp_dir().join(format!("fastpencil-lint-{}-{:x}.fig", std::process::id(), script.len() * 31 + script.bytes().map(usize::from).sum::<usize>()));
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        let mut file = FigFile::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        edit::run(&mut file, script).unwrap();
        let variables = pages::variables(&file);
        let built = pages::build(&file, &variables, 0).unwrap();
        page(&built, None, &variables).into_iter().map(|problem| (problem.what, problem.says)).collect()
    }

    const HOME: &str = "new frame Home in \"Page 1\" w=400 h=300 fill=#FFFFFF; ";

    #[test]
    fn a_sound_design_has_nothing_to_tell() {
        let told = found(&format!(
            "token ink #101828; {HOME} new text Title in Home x=20 y=20 text=Hello fill=$ink fontSize=20; new frame Bar in Home x=20 y=80 w=200 h=40 fill=$ink;
             new text On in Bar x=8 y=8 text=Read fill=#FFFFFF; new rect Rule in Home x=0 y=200 w=400 h=1 fill=#DDDDDD; new frame Next in \"Page 1\" x=440 w=400 h=300"
        ));
        assert_eq!(told, []);
    }

    #[test]
    fn says_what_a_person_would_see_at_once() {
        for (script, what, says) in [
            ("new text T in Home text=Pale fill=#EEEEEE", "contrast", "contrast 1.2"),
            ("new text T in Home text=Gray fill=#8A8A8A", "contrast", "4.5 is the least"),
            ("new rect Ink in Home w=200 h=100 fill=#111111; new text T in Home text=Dark fill=#222222", "contrast", "hard to read"),
            ("new text T in Home text=\" \"", "empty-text", "says nothing"),
            ("new rect R in Home x=900 y=0 w=20 h=20", "out-of-sight", "outside \"Home\""),
            ("new rect R in Home w=0 h=20", "no-size", "0 × 20"),
            ("new frame Over in \"Page 1\" x=200 w=400 h=300", "overlap", "x=680"),
            ("token brand #4F46E5; new rect A in Home w=9 h=9 fill=#4F46E5; new rect B in Home w=9 h=9 fill=#4F46E5", "color-by-hand", "fill=$brand"),
            ("new text T in Home x=380 y=8 text=\"Goes past the edge\"", "cut-text", "is cut by"),
        ] {
            let told = found(&format!("{HOME}{script}"));
            assert_eq!(told.len(), 1, "{script}: {told:?}");
            assert!(told[0].0 == what && told[0].1.contains(says), "{script}: {told:?}");
        }
    }

    #[test]
    fn keeps_quiet_where_it_cannot_be_sure() {
        for script in [
            // On a gradient, on a picture of several layers, hidden, or large enough.
            "new rect G in Home w=200 h=100 fill=\"linear 90 #FFFFFF #000000\"; new text T in Home text=Any fill=#EEEEEE",
            "new text T in Home text=Pale fill=#EEEEEE visible=false",
            "new text T in Home text=Large fill=#8A8A8A fontSize=32",
            // White and black are in every kit, and two tokens may share a color.
            "token a #4F46E5; token b #4F46E5; new rect A in Home w=9 h=9 fill=#4F46E5",
        ] {
            assert_eq!(found(&format!("{HOME}{script}")), [], "{script}");
        }
    }
}
