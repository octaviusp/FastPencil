//! Everything drawn over the page that stays put: the tabs, the one strip of controls, the start
//! screen, and the search.

use std::path::Path;

use fastpencil_core::page::{Kind, Node, Paint, Rgba};
use kurbo::Rect;

use crate::crew::{Agent, colors_in, summary};
use crate::doc::Doc;
use crate::home::{Design, Project, ago, short};
use crate::icons::Icon;
use crate::motion::spring;
use crate::over::AMBER;
use crate::paint::dashes;
use crate::palette::{ROWS, Scope};
use crate::thumbs::{Card, SHAPE, Wanted};
use crate::ui::{ACCENT, ALL, Box4, COMPONENT, DIM, FAINT, GROUND, HAIRLINE, PANEL, RAISED, TEXT, Ui, white};
use crate::viewer::{Action, BAR, COMES, COPIED, Viewer};

type Paper<'a> = Ui<'a, Action>;

pub fn layer_icon(node: &Node) -> Icon {
    match node.kind {
        Kind::Component | Kind::ComponentSet => Icon::Component,
        Kind::Instance => Icon::Instance,
        Kind::Text => Icon::Text,
        Kind::Group => Icon::Group,
        Kind::Ellipse => Icon::Ellipse,
        Kind::Vector => Icon::Vector,
        Kind::Rect if node.fills.iter().any(|fill| matches!(fill, Paint::Image { .. })) => Icon::Image,
        Kind::Rect => Icon::Rect,
        _ => match node.layout.as_deref() {
            Some(layout) if layout.column => Icon::Column,
            Some(_) => Icon::Row,
            None => Icon::Frame,
        },
    }
}

pub fn draw(viewer: &mut Viewer, ui: &mut Paper) {
    let (w, h) = (viewer.size.0 as f32, viewer.size.1 as f32);
    match viewer.doc() {
        Some(doc) => {
            if doc.whole().is_none() {
                empty(viewer, doc, ui, w, h);
            }
            strip(viewer, doc, ui, w, h);
        }
        None => home(viewer, ui, w, h),
    }
    bar(viewer, ui, w);
    if viewer.palette.is_some() {
        palette(viewer, ui, w, h);
    }
    // Under the bar, one below the other: clear of the strip and of the card of what is picked.
    let gone = viewer.doc().filter(|doc| doc.gone).map(|_| "This file is gone from the disk. You see its last version");
    let toast = viewer.toast.as_ref().map(|(text, _)| text.as_str());
    for (line, text) in gone.into_iter().chain(toast).enumerate() {
        let width = ui.width(text, 13.0, false).min(w - 112.0) + 32.0;
        let (mut x, mut y) = ((w - width) / 2.0, BAR as f32 + 14.0 + line as f32 * 44.0);
        let told = viewer.toast.as_ref().filter(|(said, _)| said == text).map(|(_, since)| since.elapsed().as_secs_f32());
        let wrong = told.is_some() && viewer.wrong;
        if let Some(age) = told.filter(|_| !viewer.calm) {
            // It comes down into place; one that tells of trouble shakes its head too.
            y -= 16.0 * (1.0 - spring(age / 0.24));
            x += if wrong { (age * 48.0).sin() * 7.0 * (1.0 - age / COMES).max(0.0) } else { 0.0 };
        }
        let sign = if wrong { 22.0 } else { 0.0 };
        ui.float([x - sign, y, x + width, y + 36.0], 18.0);
        if wrong {
            ui.ring([x - sign, y, x + width, y + 36.0], 18.0, 1.0, [1.0, 0.36, 0.36, 0.55], ALL);
            ui.fill([x - 9.0, y + 10.0, x + 7.0, y + 26.0], 8.0, [1.0, 0.36, 0.36, 1.0], ALL);
            ui.fill([x - 2.0, y + 13.5, x, y + 19.5], 1.0, white(1.0), ALL);
            ui.fill([x - 2.0, y + 21.0, x, y + 23.0], 1.0, white(1.0), ALL);
        }
        ui.text(text, x + 16.0, y + 18.0, 13.0, false, TEXT, width - 32.0, ALL);
    }
}

fn button(ui: &mut Paper, icon: Icon, center: (f32, f32), action: Action) {
    let rect = [center.0 - 14.0, center.1 - 14.0, center.0 + 14.0, center.1 + 14.0];
    if ui.hovered(rect) {
        ui.fill(rect, 8.0, white(0.08), ALL);
    }
    ui.icon(icon, center, 16.0, white(0.72), ALL);
    ui.hit(rect, action);
}

fn bar(viewer: &Viewer, ui: &mut Paper, w: f32) {
    let bar = BAR as f32;
    ui.fill([0.0, 0.0, w, bar], 0.0, GROUND, ALL);
    ui.fill([0.0, bar - 1.0, w, bar], 0.0, HAIRLINE, ALL);
    let open = viewer.doc().is_some();
    // The tabs sit in the middle and give up width before they give up being centered.
    let titles: Vec<String> = viewer.docs.iter().map(Doc::title).collect();
    let room = (w - 300.0).max(120.0);
    let wants: Vec<f32> = titles.iter().zip(&viewer.docs).map(|(title, doc)| (ui.width(title, 12.5, false) + 44.0 + if colors_in(&viewer.crew, &doc.path).is_empty() { 0.0 } else { 40.0 }).min(200.0)).collect();
    // The one shown keeps its width; the rest share what is left.
    let shown = viewer.active.map_or(0.0, |at| wants[at]);
    let most = ((room - 72.0 - shown) / (titles.len().max(2) - 1) as f32 - 4.0).clamp(44.0, 200.0);
    let widths: Vec<f32> = wants.into_iter().enumerate().map(|(at, wants)| if viewer.active == Some(at) { wants } else { wants.min(most) }).collect();
    let total = 36.0 + widths.iter().map(|width| width + 4.0).sum::<f32>() + 32.0;
    let mut x = ((w - total) / 2.0).max(124.0);
    let middle = bar / 2.0;
    let pill = |ui: &mut Paper, rect: Box4, on: bool| {
        if on {
            ui.fill(rect, 14.0, RAISED, ALL);
        } else if ui.hovered(rect) {
            ui.fill(rect, 14.0, white(0.06), ALL);
        }
    };
    let home = [x, middle - 14.0, x + 32.0, middle + 14.0];
    pill(ui, home, !open);
    ui.icon(Icon::Home, (x + 16.0, middle), 16.0, if open { DIM } else { TEXT }, ALL);
    ui.hit(home, Action::Home);
    x += 36.0;
    for (at, (title, width)) in titles.iter().zip(widths).enumerate() {
        let on = viewer.active == Some(at);
        let rect = [x, middle - 14.0, x + width, middle + 14.0];
        pill(ui, rect, on);
        ui.hit(rect, Action::Tab(at));
        let tight = width < 100.0;
        let edge = if tight { 9.0 } else { 14.0 };
        let took = dots(viewer, &viewer.docs[at].path, ui, x + edge, middle, if tight { 1 } else { 4 }, ALL);
        let end = if ui.hovered(rect) || !tight { 28.0 } else { edge };
        ui.text(title, x + edge + took, middle, 12.5, false, if on { TEXT } else { DIM }, width - edge - end - took, ALL);
        let close = [x + width - 25.0, middle - 9.0, x + width - 7.0, middle + 9.0];
        if ui.hovered(rect) {
            if ui.hovered(close) {
                ui.fill(close, 9.0, white(0.12), ALL);
            }
            ui.icon(Icon::Close, (x + width - 16.0, middle), 13.0, DIM, ALL);
            ui.hit(close, Action::CloseTab(at));
        }
        x += width + 4.0;
    }
    button(ui, Icon::Plus, (x + 14.0, middle), Action::Canvas(None));
    if ui.hovered([x, middle - 14.0, x + 28.0, middle + 14.0]) {
        tip(ui, "New canvas   ⌘N", x + 14.0, middle, w);
    }
    crew(viewer, ui, x + 32.0, w, middle);
}

/// What something in the bar is, under it.
fn tip(ui: &mut Paper, text: &str, x: f32, middle: f32, w: f32) {
    let wide = ui.width(text, 12.5, false).min(w - 48.0) + 24.0;
    let left = (x - wide / 2.0).min(w - wide - 12.0);
    ui.float([left, middle + 20.0, left + wide, middle + 48.0], 8.0);
    ui.text(text, left + 12.0, middle + 34.0, 12.5, false, TEXT, wide - 24.0, ALL);
}

/// Where an agent sketches on an empty page, over the words, if there is room.
pub fn easel(viewer: &Viewer) -> Option<Box4> {
    let (w, h) = (viewer.size.0 as f32, viewer.size.1 as f32);
    let tall = (h - 400.0).min(320.0);
    let left = (w - tall * 1.5) / 2.0;
    (tall > 120.0).then(|| [left, h / 2.0 - tall / 2.0 - 70.0, left + tall * 1.5, h / 2.0 + tall / 2.0 - 70.0])
}

/// A page with nothing on it says so, and where there is something.
fn empty(viewer: &Viewer, doc: &Doc, ui: &mut Paper, w: f32, h: f32) {
    let busy = |at: usize| viewer.crew.iter().any(|agent| agent.file == doc.path && Some(agent.page) == doc.page_guid(at));
    let other = doc.pages.iter().map(|(at, name)| (busy(*at), doc.count(*at), *at, name)).filter(|(_, count, ..)| *count > 0).max_by_key(|&(busy, count, ..)| (busy, count));
    let here = viewer.arriving();
    let y = here.and_then(|_| easel(viewer)).map_or(h / 2.0 - 20.0, |easel| easel[3] + 54.0);
    let mut middle = |text: &str, y: f32, size: f32, bold: bool, color| {
        let took = ui.width(text, size, bold);
        ui.text(text, (w - took) / 2.0, y, size, bold, color, w, ALL);
    };
    match (here, &other) {
        (Some(agent), _) => middle(&format!("{} is about to draw", agent.name), y - 14.0, 20.0, true, agent.color()),
        (None, Some(_)) => middle("This page is empty", y - 14.0, 20.0, true, TEXT),
        (None, None) => middle("An empty canvas", y - 14.0, 20.0, true, TEXT),
    }
    let Some((_, count, at, name)) = other else {
        if here.is_some() {
            return middle("You see it here, layer by layer", y + 16.0, 13.5, false, DIM);
        }
        middle("Tell your agent what to design. You see it here as it draws", y + 16.0, 13.5, false, DIM);
        // It says so where the person looks.
        let copied = viewer.toast.as_ref().is_some_and(|(text, _)| text == COPIED);
        let prompt = if copied { "Copied. Paste it to your agent" } else { "Copy a prompt for your agent" };
        let took = ui.width(prompt, 13.0, false) + 46.0;
        let rect = [(w - took) / 2.0, y + 38.0, (w + took) / 2.0, y + 72.0];
        ui.fill(rect, 9.0, if copied { [0.2, 0.62, 0.38, 1.0] } else { ACCENT }, ALL);
        if ui.hovered(rect) {
            ui.fill(rect, 9.0, white(0.1), ALL);
        }
        ui.icon(if copied { Icon::Check } else { Icon::Copy }, (rect[0] + 19.0, y + 55.0), 15.0, white(0.9), ALL);
        ui.text(prompt, rect[0] + 32.0, y + 55.0, 13.0, false, TEXT, took, ALL);
        return ui.hit(rect, Action::CopyPrompt);
    };
    middle(&format!("There {} in {name}", if count == 1 { "is 1 design".to_owned() } else { format!("are {count} designs") }), y + 16.0, 13.5, false, DIM);
    let text = format!("See {name}");
    let took = ui.width(&text, 13.0, true).min(260.0) + 36.0;
    let button = [(w - took) / 2.0, y + 38.0, (w + took) / 2.0, y + 72.0];
    ui.fill(button, 8.0, ACCENT, ALL);
    ui.text(&text, button[0] + 18.0, y + 55.0, 13.0, true, white(1.0), 260.0, ALL);
    ui.hit(button, Action::Page(at));
}

/// Who is at work, in the corner that starts at `from`: a click goes there.
fn crew(viewer: &Viewer, ui: &mut Paper, from: f32, w: f32, middle: f32) {
    const STEP: f32 = 20.0;
    let most = (((w - 60.0 - from) / STEP) as usize).clamp(1, 8);
    let mut x = w - 28.0;
    let mut told = None;
    for (at, agent) in viewer.crew.iter().enumerate().rev().take(most) {
        let rect = [x - 12.0, middle - 12.0, x + 12.0, middle + 12.0];
        // The next one covers a part of it.
        if ui.hovered([x - 8.0, rect[1], x + 12.0, rect[3]]) {
            told = Some((x, agent));
        }
        face(ui, agent, (x, middle), 12.0, GROUND, ALL);
        ui.hit(rect, Action::Agent(at));
        x -= STEP;
    }
    if let Some((x, agent)) = told {
        let status = agent.status();
        let text = format!("{} · {} {}", agent.full(), status.text, status.ago);
        tip(ui, text.trim_end(), x, middle, w);
    }
    // The start screen says it itself.
    let mut text = viewer.doc().map(|doc| summary(&viewer.crew, Some(&doc.path))).unwrap_or_default();
    let more = viewer.crew.len().saturating_sub(most);
    if more > 0 {
        text = if text.is_empty() { format!("+{more}") } else { format!("{text}   +{more}") };
    }
    // Beside the tabs only where they leave it room.
    let took = ui.width(&text, 12.0, false);
    if took > 0.0 && x - took > from {
        ui.text(&text, x - took, middle, 12.0, false, DIM, took + 1.0, ALL);
    }
}

/// A dot for each agent at work on a file, and the room they took.
fn dots(viewer: &Viewer, file: &Path, ui: &mut Paper, x: f32, middle: f32, most: usize, clip: u32) -> f32 {
    let colors = colors_in(&viewer.crew, file);
    for (at, color) in colors.iter().take(most).enumerate() {
        let left = x + at as f32 * 9.0;
        ui.fill([left, middle - 3.0, left + 6.0, middle + 3.0], 3.0, *color, clip);
    }
    if colors.is_empty() { 0.0 } else { colors.len().min(most) as f32 * 9.0 + 3.0 }
}

/// The controls of a file, all of them: its pages, its components, search and zoom.
fn strip(viewer: &Viewer, doc: &Doc, ui: &mut Paper, w: f32, h: f32) {
    let page = doc.pages.iter().find(|(at, _)| *at == doc.at).map_or("", |(_, name)| name.as_str());
    let count = match doc.components.len() {
        1 => "1 component".to_owned(),
        count => format!("{count} components"),
    };
    let marks = viewer.marks().count();
    let highlighted = format!("{marks} highlighted");
    let zoom = format!("{:.0}%", viewer.camera().zoom * 100.0);
    let here = viewer.crew.iter().any(|agent| agent.file == doc.path);
    let mut parts = vec![
        (Some(Icon::Layers), page, Action::Find(Scope::Pages)),
        (Some(Icon::Component), count.as_str(), Action::Find(Scope::Components)),
        (Some(Icon::Search), "", Action::Find(Scope::All)),
        (None, "−", Action::ZoomOut),
        (None, zoom.as_str(), Action::ZoomFit),
        (None, "+", Action::ZoomIn),
    ];
    if here {
        parts.push((Some(Icon::Cursor), if viewer.along { "Following" } else { "Follow" }, Action::Follow));
    }
    if marks > 0 {
        parts.push((Some(Icon::Spark), highlighted.as_str(), Action::Highlighted));
        parts.push((Some(Icon::Close), "", Action::ClearHighlights));
    }
    // The zoom's number changes on every frame of a pinch; its place does not.
    let wide = |ui: &mut Paper, (icon, text, _): &(Option<Icon>, &str, Action)| match (icon, *text) {
        (Some(_), "") | (None, "−" | "+") => 36.0,
        (Some(_), text) => ui.width(text, 12.5, false).min(180.0) + 46.0,
        (None, text) => if text.len() > 5 { 60.0 } else { 48.0 },
    };
    let widths: Vec<f32> = parts.iter().map(|part| wide(ui, part)).collect();
    let total: f32 = widths.iter().sum::<f32>() + 8.0;
    let (left, top, bottom) = ((w - total) / 2.0, h - 56.0, h - 16.0);
    let rect = [left, top, left + total, bottom];
    ui.float(rect, 12.0);
    ui.hit(rect, Action::Nothing);
    let middle = (top + bottom) / 2.0;
    let mut x = left + 4.0;
    for ((icon, text, action), width) in parts.into_iter().zip(widths) {
        let area = [x, top + 4.0, x + width, bottom - 4.0];
        if ui.hovered(area) {
            ui.fill(area, 8.0, white(0.08), ALL);
        }
        if let Some(icon) = icon {
            let tint = match icon {
                Icon::Component => COMPONENT,
                Icon::Spark => AMBER,
                Icon::Cursor if viewer.along => ACCENT,
                _ => DIM,
            };
            ui.icon(icon, (x + 18.0, middle), 15.0, tint, ALL);
            ui.text(text, x + 32.0, middle, 12.5, false, TEXT, 180.0, ALL);
        } else {
            let took = ui.width(text, 12.5, false);
            ui.text(text, x + (width - took) / 2.0, middle, 12.5, false, TEXT, width, ALL);
        }
        ui.hit(area, action);
        x += width;
    }
}

/// The ways to begin, and the room they took.
fn starts(ui: &mut Paper, x: f32, middle: f32, clip: u32) -> f32 {
    let mut left = x;
    let ways = [
        (Icon::Plus, "New canvas", "⌘N", Action::Canvas(None), ACCENT),
        (Icon::Folder, "New workspace", "", Action::Find(Scope::Workspace), RAISED),
        (Icon::Export, "Open", "⌘O", Action::Ask, RAISED),
        (Icon::Search, "Search", "⌘K", Action::Find(Scope::All), RAISED),
    ];
    for (icon, text, keys, action, color) in ways {
        let took = ui.width(text, 13.0, false);
        let keyed = if keys.is_empty() { 0.0 } else { ui.width(keys, 12.0, false) + 9.0 };
        let rect = [left, middle - 17.0, left + took + keyed + 46.0, middle + 17.0];
        ui.fill(rect, 9.0, color, clip);
        if ui.hovered(rect) {
            ui.fill(rect, 9.0, white(0.08), clip);
        }
        ui.icon(icon, (left + 19.0, middle), 15.0, white(0.9), clip);
        ui.text(text, left + 32.0, middle, 13.0, false, white(1.0), 200.0, clip);
        ui.text(keys, left + 41.0 + took, middle, 12.0, false, white(0.5), 60.0, clip);
        ui.hit(rect, action);
        left = rect[2] + 8.0;
    }
    left - x
}

/// The room the agents' initials take at the end of a card.
pub fn faces(count: usize) -> f32 {
    if count == 0 { 0.0 } else { 20.0 + (count.min(5) - 1) as f32 * 14.0 }
}

/// Where the words under a card's name begin.
pub fn caption(card: &Card) -> (f32, f32) {
    (card.rect[0] + 14.0, card.rect[3] - 17.0)
}

/// Whether anyone is at work, at the end of the line the start screen begins with.
fn pulse(viewer: &Viewer, ui: &mut Paper, right: f32, middle: f32, from: f32, clip: u32) {
    let (color, text) = match viewer.crew.iter().filter(|agent| agent.busy()).count() {
        0 => (white(0.25), "No agent at work".to_owned()),
        1 => (LIVE, "1 agent at work".to_owned()),
        count => (LIVE, format!("{count} agents at work")),
    };
    let left = right - ui.width(&text, 12.5, false);
    if left - 16.0 < from {
        return;
    }
    ui.fill([left - 14.0, middle - 3.5, left - 7.0, middle + 3.5], 3.5, color, clip);
    ui.text(&text, left, middle, 12.5, false, if color == LIVE { TEXT } else { FAINT }, 200.0, clip);
}

const LIVE: Rgba = [0.38, 0.86, 0.55, 1.0];
/// Between cards, and around the picture in one.
const GAP: f32 = 18.0;
const EDGE: f32 = 6.0;
/// The name and the words under the picture.
const FOOT: f32 = 52.0;

fn home(viewer: &mut Viewer, ui: &mut Paper, w: f32, h: f32) {
    let top = BAR as f32;
    let clip = ui.clip([0.0, top, w, h], 0.0);
    let wide = (w - 96.0).min(1120.0);
    let x = (w - wide) / 2.0;
    viewer.cards.clear();
    if viewer.projects.is_empty() {
        let y = h / 2.0 - 70.0;
        if !viewer.looked {
            ui.text("Looking through your workspaces. If macOS asks, allow FastPencil to see the folder", x, y, 13.0, false, FAINT, wide, clip);
            return;
        }
        ui.text("Nothing here yet", x, y, 24.0, true, TEXT, wide, clip);
        ui.text("Make an empty canvas, or ask your agent for a design: it shows up here as it is drawn.", x, y + 34.0, 13.5, false, DIM, wide, clip);
        starts(ui, x, y + 80.0, clip);
        return;
    }
    let columns = ((wide + GAP) / 300.0).floor().max(1.0);
    let card = ((wide - GAP * (columns - 1.0)) / columns).floor();
    let tall = ((card - EDGE * 2.0) / SHAPE).round() + EDGE + FOOT;
    // One more, to make a design with.
    let count = |project: &Project| if project.dir.is_dir() { project.files.len() + 1 } else { project.files.len() };
    let rows = |project: &Project| (count(project) as f32 / columns).ceil();
    let all: f32 = viewer.projects.iter().map(|project| 58.0 + rows(project) * (tall + GAP) + if count(project) == 0 { 26.0 } else { 0.0 }).sum();
    viewer.scroll = viewer.scroll.min(f64::from(all + 120.0 - (h - top)).max(0.0));
    let scrolled = viewer.scroll as f32;
    let took = starts(ui, x, top + 42.0 - scrolled, clip);
    pulse(viewer, ui, x + wide, top + 42.0 - scrolled, x + took + 8.0, clip);
    let mut cards = Vec::new();
    let mut y = top + 106.0 - scrolled;
    for project in &viewer.projects {
        let took = ui.text(&project.name, x, y, 17.0, true, TEXT, wide * 0.6, clip);
        ui.text(&short(&project.dir), x + took + 12.0, y + 1.0, 12.0, false, FAINT, wide - took - 12.0, clip);
        y += 28.0;
        if count(project) == 0 {
            ui.text("Its folder is gone", x, y + 6.0, 13.0, false, DIM, wide, clip);
            y += 26.0;
        }
        for at in 0..count(project) {
            let (row, column) = ((at / columns as usize) as f32, (at % columns as usize) as f32);
            let (left, over) = (x + column * (card + GAP), y + row * (tall + GAP));
            let rect = [left, over, left + card, over + tall];
            if rect[3] < top || rect[1] > h {
                continue;
            }
            match project.files.get(at) {
                Some(file) => cards.push(design(viewer, file, ui, rect, clip)),
                None => ghost(ui, rect, top, h, &project.dir, clip),
            }
        }
        y += rows(project) * (tall + GAP) + 30.0;
    }
    viewer.cards = cards;
}

/// A design on the start screen: its picture, its name, and who works on it or when it changed.
/// What moves on it is drawn with the marks.
fn design(viewer: &Viewer, file: &Design, ui: &mut Paper, rect: Box4, clip: u32) -> Card {
    let [x0, y0, x1, y1] = rect;
    let over = ui.hovered(rect) && ui.mouse.1 > BAR;
    let picture = [x0 + EDGE, y0 + EDGE, x1 - EDGE, y1 - FOOT];
    ui.fill(rect, 12.0, if over { RAISED } else { PANEL }, clip);
    ui.ring(rect, 12.0, 1.0, if over { white(0.2) } else { HAIRLINE }, clip);
    ui.fill(picture, 7.0, [0.07, 0.07, 0.078, 1.0], clip);
    match viewer.album.thumbs.get(&file.path) {
        Some(thumb) if thumb.texture.is_some() => ui.picture(&crate::thumbs::name(&file.path), picture, 7.0, clip),
        Some(_) => {
            let took = ui.width("Empty canvas", 12.5, false);
            ui.text("Empty canvas", (x0 + x1 - took) / 2.0, (picture[1] + picture[3]) / 2.0, 12.5, false, FAINT, took + 1.0, clip);
        }
        None => {}
    }
    let mine: Vec<&Agent> = viewer.crew.iter().filter(|agent| agent.file == file.path).collect();
    for (at, agent) in mine.iter().take(5).enumerate() {
        face(ui, agent, (x1 - 24.0 - at as f32 * 14.0, y1 - 26.0), 10.0, if over { RAISED } else { PANEL }, clip);
    }
    let latest = mine.iter().filter(|agent| agent.page != 0).max_by_key(|agent| agent.seen);
    let card = Card { wanted: Wanted { path: file.path.clone(), modified: file.modified, page: latest.map(|agent| agent.page) }, rect, picture };
    let (x, y) = caption(&card);
    let room = card.rect[2] - x - 14.0 - faces(mine.len());
    ui.text(&file.name, x, y - 18.0, 13.5, true, TEXT, room, clip);
    if !mine.iter().any(|agent| agent.busy()) {
        let since = ago(file.modified);
        let done = summary(&viewer.crew, Some(&file.path));
        let open = if viewer.docs.iter().any(|doc| doc.path == file.path) { "Open" } else { "" };
        let said = [done.as_str(), open, &since].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        ui.text(&said, x, y, 11.5, false, if mine.is_empty() { FAINT } else { DIM }, room, clip);
    }
    ui.hit([x0, y0.max(BAR as f32), x1, y1], Action::Open(file.path.clone()));
    card
}

/// The place of a design that is not there yet: a click makes it.
fn ghost(ui: &mut Paper, rect: Box4, top: f32, h: f32, dir: &Path, clip: u32) {
    let [x0, y0, x1, y1] = rect;
    let over = ui.hovered(rect) && ui.mouse.1 > BAR;
    if over {
        ui.fill(rect, 12.0, white(0.04), clip);
    }
    let edge = Rect::new(x0.into(), y0.into(), x1.into(), y1.into()).inset(-1.0);
    dashes(ui, edge, Rect::new(0.0, top.into(), 1e6, h.into()), if over { ACCENT } else { white(0.16) });
    let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    ui.fill([x - 20.0, y - 34.0, x + 20.0, y + 6.0], 20.0, if over { ACCENT } else { RAISED }, clip);
    ui.icon(Icon::Plus, (x, y - 14.0), 18.0, white(0.92), clip);
    let took = ui.width("New canvas", 13.0, false);
    ui.text("New canvas", x - took / 2.0, y + 24.0, 13.0, false, if over { TEXT } else { DIM }, took + 1.0, clip);
    ui.hit([x0, y0.max(BAR as f32), x1, y1], Action::Canvas(Some(dir.to_path_buf())));
}

/// An agent's initial on its color, apart from what is behind it.
fn face(ui: &mut Paper, agent: &Agent, (x, y): (f32, f32), half: f32, behind: Rgba, clip: u32) {
    let edge = half + 2.0;
    ui.fill([x - edge, y - edge, x + edge, y + edge], edge, behind, clip);
    ui.fill([x - half, y - half, x + half, y + half], half, agent.color(), clip);
    let letter: String = agent.name.chars().next().into_iter().flat_map(char::to_uppercase).collect();
    let took = ui.width(&letter, half * 0.96, true);
    ui.text(&letter, x - took / 2.0, y, half * 0.96, true, [0.07, 0.07, 0.09, 1.0], 24.0, clip);
}

fn palette(viewer: &Viewer, ui: &mut Paper, w: f32, h: f32) {
    let Some(palette) = &viewer.palette else { return };
    ui.fill([0.0, 0.0, w, h], 0.0, [0.0, 0.0, 0.0, 0.32], ALL);
    let input = viewer.palette_input();
    let (x, y) = (input[0] - 44.0, input[1] - 14.0);
    let rows = palette.shown.len().clamp(1, ROWS);
    let rect = [x, y, x + 560.0, y + 52.0 + rows as f32 * 38.0 + 12.0];
    ui.float(rect, 14.0);
    ui.hit(rect, Action::Nothing);
    ui.icon(Icon::Search, (x + 24.0, y + 26.0), 17.0, DIM, ALL);
    if palette.query.is_empty() {
        ui.text(palette.hint, x + 46.0, y + 26.0, 15.0, false, FAINT, 480.0, ALL);
    }
    ui.fill([x, y + 52.0, rect[2], y + 53.0], 0.0, HAIRLINE, ALL);
    if palette.shown.is_empty() {
        ui.text(palette.nothing(), x + 20.0, y + 76.0, 13.0, false, DIM, 400.0, ALL);
    }
    for (line, (row, choice)) in palette.rows().enumerate() {
        let top = y + 59.0 + line as f32 * 38.0;
        let area = [x + 7.0, top, rect[2] - 7.0, top + 37.0];
        if row == palette.at {
            ui.fill(area, 8.0, white(0.1), ALL);
        } else if ui.hovered(area) {
            ui.fill(area, 8.0, white(0.04), ALL);
        }
        let middle = top + 18.5;
        let tint = if matches!(choice.icon, Icon::Component) { COMPONENT } else { DIM };
        ui.icon(choice.icon, (x + 26.0, middle), 15.0, tint, ALL);
        let took = ui.width(&choice.detail, 12.0, false).min(180.0);
        ui.text(&choice.title, x + 46.0, middle, 13.5, false, TEXT, 560.0 - 46.0 - took - 40.0, ALL);
        ui.text(&choice.detail, rect[2] - 20.0 - took, middle, 12.0, false, FAINT, 180.0, ALL);
        ui.hit(area, Action::PaletteRow(row));
    }
}
