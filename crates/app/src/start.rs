//! The start screen: what is going on, in words, and the designs: the latest in a row, and below
//! them all there are, by workspace.

use std::path::{Path, PathBuf};

use fastpencil_core::page::Rgba;
use kurbo::Rect;

use crate::crew::{Agent, on, summary};
use crate::home::{Design, Project, ago, short};
use crate::icons::Icon;
use crate::motion::ease;
use crate::paint::{corners, dashes};
use crate::palette::Scope;
use crate::thumbs::{Card, SHAPE, Wanted, name};
use crate::ui::{BONE, Box4, DIM, FAINT, GROUND, INK, INNER, LINE, Marks, OVER, PALE_INK, PANEL, RAISED, ROUND, SIGNAL, TEXT, Ui, faded};
use crate::viewer::{Action, BAR, Viewer};
use crate::work::{tag, tag_width};

type Paper<'a> = Ui<'a, Action>;

/// Between cards, and around the picture in one.
const GAP: f32 = 16.0;
const EDGE: f32 = 6.0;
/// The name under the picture.
const FOOT: f32 = 46.0;
/// How tall a card is, and how wide at least.
const TALL: f32 = 204.0;
const NARROW: f32 = 240.0;
/// Under the first row, where the next heading shows that there is more.
const UNDER: f32 = 44.0;

/// What is going on: two lines to begin with, and the design they are about.
pub struct Now {
    pub title: [String; 2],
    pub about: Option<PathBuf>,
}

/// The designs of all workspaces, those worked on first and then the last that changed.
fn latest(viewer: &Viewer) -> Vec<(&Project, &Design)> {
    let mut all: Vec<_> = viewer.projects.iter().flat_map(|project| project.files.iter().map(move |file| (project, file))).collect();
    all.sort_by_key(|(_, file)| std::cmp::Reverse((heard(viewer, &file.path), file.modified)));
    all
}

/// When an agent at work on a file was last heard of.
fn heard(viewer: &Viewer, file: &Path) -> Option<std::time::Instant> {
    on(&viewer.crew, file).filter(|agent| agent.busy()).map(|agent| agent.seen).max()
}

/// What the start screen is about: ↵ opens the design.
pub fn now(viewer: &Viewer) -> Now {
    let busy: Vec<&Agent> = viewer.crew.iter().filter(|agent| agent.busy()).collect();
    let title = |path: &Path| path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if let Some(last) = busy.iter().max_by_key(|agent| agent.seen) {
        let one = busy.iter().all(|agent| agent.file == last.file);
        let files = busy.iter().map(|agent| &agent.file).collect::<std::collections::HashSet<_>>().len();
        let title = match busy.len() {
            1 => [format!("{} is", last.name), format!("drawing {}", title(&last.file))],
            count if one => [format!("{} agents", number(count)), format!("are drawing {}", title(&last.file))],
            count => [format!("{} agents are", number(count)), format!("drawing {files} designs")],
        };
        return Now { title, about: Some(last.file.clone()) };
    }
    match latest(viewer).first() {
        Some((_, file)) => Now { title: [file.name.clone(), format!("changed {}", ago(file.modified))], about: Some(file.path.clone()) },
        None => Now { title: ["Nothing".into(), "here yet".into()], about: None },
    }
}

fn number(count: usize) -> String {
    const WORDS: [&str; 13] = ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten", "Eleven", "Twelve"];
    WORDS.get(count).map_or_else(|| count.to_string(), |word| (*word).to_owned())
}

/// How much of the picture behind shows: it goes as the designs come up over it.
pub fn veil(viewer: &Viewer) -> f32 {
    1.0 - 0.85 * (viewer.scroll as f32 / 360.0).clamp(0.0, 1.0)
}

/// The columns of cards: how many there are and how wide each is.
#[derive(Clone, Copy)]
struct Columns {
    x: f32,
    count: usize,
    wide: f32,
}

impl Columns {
    fn of(x: f32, wide: f32) -> Self {
        let count = ((wide + GAP) / (NARROW + GAP)).floor().max(1.0);
        Self { x, count: count as usize, wide: ((wide - GAP * (count - 1.0)) / count).floor() }
    }

    /// The card at a column that is `span` of them wide.
    fn card(self, column: usize, span: usize, top: f32) -> Box4 {
        let left = self.x + column as f32 * (self.wide + GAP);
        [left, top, left + span as f32 * (self.wide + GAP) - GAP, top + TALL]
    }
}

pub fn home(viewer: &mut Viewer, ui: &mut Paper, w: f32, h: f32) {
    let top = BAR as f32;
    let clip = ui.clip([0.0, top, w, h], 0.0);
    let x = (w * 0.0445).clamp(24.0, 64.0).max((w - 1680.0) / 2.0);
    let wide = w - x * 2.0;
    let columns = Columns::of(x, wide);
    let row = greet(viewer, ui, (x, wide), h, clip);
    let mut cards = Vec::new();
    let first = first_row(viewer, columns.count);
    let begins = if first.is_empty() { row } else { row + TALL + 30.0 };
    // One more, to make a design with.
    let count = |project: &Project| if project.dir.is_dir() { project.files.len() + 1 } else { project.files.len() };
    let tall = |project: &Project| 28.0 + if count(project) == 0 { 26.0 } else { count(project).div_ceil(columns.count) as f32 * (TALL + GAP) } + 30.0;
    let all: f32 = viewer.projects.iter().map(tall).sum();
    // What is above does not depend on how far it is scrolled.
    let end = begins + viewer.scroll as f32 + all;
    let most = if viewer.projects.is_empty() { 0.0 } else { f64::from(end - h).max(0.0) };
    if viewer.scroll > most {
        viewer.scroll = most;
        return home(viewer, ui, w, h);
    }
    let mut column = 0;
    for (project, file, span) in first {
        let rect = columns.card(column, span, row);
        column += span;
        if rect[3] > top && rect[1] < h {
            cards.push(design(viewer, project, file, ui, rect, clip));
        }
    }
    let mut y = begins;
    for project in &viewer.projects {
        heading(project, ui, (x, y + 8.0), wide, h, clip);
        for at in 0..count(project) {
            let rect = columns.card(at % columns.count, 1, y + 28.0 + (at / columns.count) as f32 * (TALL + GAP));
            if rect[3] < top || rect[1] > h {
                continue;
            }
            match project.files.get(at) {
                Some(file) => cards.push(design(viewer, project, file, ui, rect, clip)),
                None => ghost(ui, rect, top, h, &project.dir, clip),
            }
        }
        y += tall(project);
    }
    viewer.cards = cards;
}

/// The latest designs, as many as go in a row: one that is worked on takes two places.
fn first_row(viewer: &Viewer, columns: usize) -> Vec<(&Project, &Design, usize)> {
    let mut left = columns;
    let mut row = Vec::new();
    for (project, file) in latest(viewer) {
        let live = row.is_empty() && columns > 2 && heard(viewer, &file.path).is_some();
        let span = if live { 2 } else { 1 };
        if left < span {
            break;
        }
        left -= span;
        row.push((project, file, span));
    }
    row
}

fn heading(project: &Project, ui: &mut Paper, (x, y): (f32, f32), wide: f32, h: f32, clip: u32) {
    if y < 0.0 || y > h + 12.0 {
        return;
    }
    let took = ui.text(&project.name, x, y, 14.0, true, TEXT, wide * 0.6, clip);
    ui.value(&short(&project.dir), x + took + 12.0, y, 11.0, FAINT, wide - took - 12.0, clip);
    if !project.dir.is_dir() && project.files.is_empty() {
        ui.text("Its folder is gone", x, y + 26.0, 13.0, false, DIM, wide, clip);
    }
}

/// The name, what is going on, who is at it and the ways to begin; where the cards start under
/// them.
fn greet(viewer: &Viewer, ui: &mut Paper, (x, wide): (f32, f32), h: f32, clip: u32) -> f32 {
    const WHO: f32 = 24.0;
    let scrolled = viewer.scroll as f32;
    let size = (viewer.size.0 as f32 * 0.0417).min(h * 0.0667).clamp(32.0, 60.0).round();
    let step = (size * 1.02).round();
    let block = step * 2.0 + 20.0 + WHO + 32.0 + 36.0;
    let over = BAR as f32 + (h * 0.0533).clamp(16.0, 48.0);
    let row = (over + 30.0 + 24.0 + block + 28.0).max(h - UNDER - TALL).round();
    let top = over + 30.0 + ((row - over - 30.0 - block) * 0.427).max(20.0).round() - scrolled;
    ui.wordmark([x, over - scrolled, x + 282.0, over + 30.0 - scrolled], clip);
    let middle = top + step * 2.0 + 20.0 + WHO / 2.0;
    if !viewer.looked && viewer.crew.is_empty() {
        ui.text("Looking through your workspaces. If macOS asks, allow FastPencil to see the folder", x, middle, 14.0, false, DIM, wide, clip);
        return row - scrolled;
    }
    let now = now(viewer);
    for (line, text) in now.title.iter().enumerate() {
        ui.text(text, x - size * 0.04, top + step * (line as f32 + 0.5), size, true, TEXT, (wide * 0.56).max(420.0).min(wide), clip);
    }
    let busy = viewer.crew.iter().enumerate().filter(|(_, agent)| agent.busy()).collect::<Vec<_>>();
    if busy.is_empty() {
        let says = if now.about.is_some() { "No agent is at work" } else { "Make an empty canvas, or ask your agent for a design: it shows up here as it is drawn" };
        ui.text(says, x, middle, 14.0, false, DIM, wide, clip);
    }
    let mut left = x;
    for (at, (number, agent)) in busy.iter().enumerate() {
        let took = tag_width(ui, &agent.name);
        if left + took + if at + 1 < busy.len() { 40.0 } else { 0.0 } > x + wide {
            ui.value(&format!("+{}", busy.len() - at), left + 4.0, middle, 12.0, DIM, 40.0, clip);
            break;
        }
        let area = tag(ui, agent, (left, middle - WHO / 2.0), 1.0, !viewer.calm, clip);
        ui.hit(area, Action::Agent(*number));
        left += took + 6.0;
    }
    starts(ui, now.about.filter(|_| !viewer.projects.is_empty() || !busy.is_empty()), !busy.is_empty(), (x, wide), middle + WHO / 2.0 + 32.0 + 18.0, clip);
    row - scrolled
}

/// The ways to begin, the likeliest first. Those with no room for their shortcut leave it out.
fn starts(ui: &mut Paper, about: Option<PathBuf>, live: bool, (x, wide): (f32, f32), middle: f32, clip: u32) {
    let mut ways = Vec::new();
    if let Some(file) = about {
        ways.push(if live { (Icon::Play, "Watch", "↵", Action::Open(file)) } else { (Icon::Play, "Continue", "↵", Action::Open(file)) });
    }
    ways.extend([
        (Icon::Plus, "New canvas", "⌘N", Action::Canvas(None)),
        (Icon::Folder, "New workspace", "", Action::Find(Scope::Workspace)),
        (Icon::Open, "Open", "⌘O", Action::Ask),
        (Icon::Search, "Search", "⌘K", Action::Find(Scope::All)),
    ]);
    let widths: Vec<(f32, f32)> = ways.iter().map(|(_, text, keys, _)| (ui.width(text, 13.0, true), if keys.is_empty() { 0.0 } else { ui.value_width(keys, 11.0) + 9.0 })).collect();
    let whole: f32 = widths.iter().map(|(text, keys)| text + keys + 51.0 + 8.0).sum::<f32>() - 8.0;
    let keyed = whole <= wide;
    let mut left = x;
    for (at, ((icon, text, keys, action), (took, keys_took))) in ways.into_iter().zip(widths).enumerate() {
        let rect = [left, middle - 18.0, left + took + 51.0 + if keyed { keys_took } else { 0.0 }, middle + 18.0];
        let over = ui.hovered(rect);
        let (color, ink, pale) = match at {
            0 => (if over { SIGNAL } else { BONE }, INK, PALE_INK),
            _ => (if over { OVER } else { RAISED }, TEXT, DIM),
        };
        ui.fill(rect, INNER, color, clip);
        ui.icon(icon, (left + 21.0, middle), 14.0, ink, clip);
        ui.text(text, left + 37.0, middle, 13.0, true, ink, 200.0, clip);
        if keyed {
            ui.value(keys, left + 46.0 + took, middle, 11.0, pale, 60.0, clip);
        }
        ui.hit(rect, action);
        left = rect[2] + 8.0;
    }
}

/// All of a design's picture: a wide card shows it from the top, where screens begin.
fn whole(picture: Box4) -> Box4 {
    let [x0, y0, x1, y1] = picture;
    let tall = (x1 - x0) / SHAPE;
    let top = y0 + ((y1 - y0 - tall) / 2.0).max(0.0);
    [x0, top, x1, top + tall]
}

/// A design on the start screen: its picture, its name, and who works on it or when it changed.
/// What moves on it is drawn with the marks.
fn design(viewer: &Viewer, project: &Project, file: &Design, ui: &mut Paper, rect: Box4, clip: u32) -> Card {
    let [x0, y0, x1, y1] = rect;
    let over = ui.hovered(rect) && ui.mouse.1 > BAR;
    let picture = [x0 + EDGE, y0 + EDGE, x1 - EDGE, y1 - FOOT];
    let mine: Vec<&Agent> = on(&viewer.crew, &file.path).collect();
    let live = mine.iter().any(|agent| agent.busy());
    ui.fill(rect, ROUND, if over { RAISED } else { PANEL }, clip);
    ui.ring(rect, ROUND, 1.0, if live { SIGNAL } else if over { FAINT } else { LINE }, clip);
    ui.fill(picture, 0.0, GROUND, clip);
    match viewer.album.thumbs.get(&file.path) {
        Some(thumb) if thumb.texture.is_some() => {
            let inside = ui.clip_in(picture, 0.0, clip);
            ui.picture(&name(&file.path), whole(picture), 0.0, inside);
        }
        Some(_) => {
            let took = ui.width("Empty canvas", 12.5, false);
            ui.text("Empty canvas", (x0 + x1 - took) / 2.0, (picture[1] + picture[3]) / 2.0, 12.5, false, FAINT, took + 1.0, clip);
        }
        None => {}
    }
    let latest = mine.iter().filter(|agent| agent.page != 0).max_by_key(|agent| agent.seen);
    let card = Card { wanted: Wanted { path: file.path.clone(), modified: file.modified, page: latest.map(|agent| agent.page) }, rect, picture };
    let (y, right) = (y1 - FOOT / 2.0, x1 - 14.0);
    // Of one that is worked on the marks say how it goes, beside its name.
    let said = if live {
        String::new()
    } else {
        let done = summary(&viewer.crew, Some(&file.path));
        let open = if viewer.docs.iter().any(|doc| doc.path == file.path) { "open" } else { "" };
        [done.as_str(), open, &ago(file.modified)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
    };
    let took = ui.value_width(&said, 11.0).min((x1 - x0) * 0.6);
    ui.value(&said, right - took, y, 11.0, DIM, took + 1.0, clip);
    let room = right - x0 - 14.0 - if live { (x1 - x0) * 0.55 } else { took + 12.0 };
    let signs = if live { 0.0 } else { (mine.len().min(3) * 18) as f32 };
    let named = ui.text(&file.name, x0 + 14.0, y, 13.5, true, TEXT, (room - signs).max(40.0), clip);
    for (at, agent) in mine.iter().take(3).enumerate().filter(|_| !live) {
        ui.sign(agent.marks(), (x0 + 30.0 + named + at as f32 * 18.0, y), 14.0, agent.color(), false, clip);
    }
    if over && !live && project.name != file.name && room - signs - named > 60.0 {
        ui.text(&project.name, x0 + 24.0 + named + signs, y, 12.0, false, DIM, room - signs - named - 10.0, clip);
    }
    ui.hit([x0, y0.max(BAR as f32), x1, y1], Action::Open(file.path.clone()));
    card
}

/// The place of a design that is not there yet: a click makes it.
fn ghost(ui: &mut Paper, rect: Box4, top: f32, h: f32, dir: &Path, clip: u32) {
    let [x0, y0, x1, y1] = rect;
    let over = ui.hovered(rect) && ui.mouse.1 > BAR;
    ui.fill(rect, ROUND, if over { RAISED } else { GROUND }, clip);
    let edge = Rect::new(x0.into(), y0.into(), x1.into(), y1.into()).inset(-0.5);
    dashes(ui, edge, Rect::new(0.0, top.into(), 1e6, h.into()), if over { BONE } else { FAINT });
    let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    ui.fill([x - 18.0, y - 32.0, x + 18.0, y + 4.0], INNER, if over { BONE } else { RAISED }, clip);
    ui.icon(Icon::Plus, (x, y - 14.0), 14.0, if over { INK } else { TEXT }, clip);
    let took = ui.width("New canvas", 13.0, false);
    ui.text("New canvas", x - took / 2.0, y + 22.0, 13.0, false, if over { TEXT } else { DIM }, took + 1.0, clip);
    ui.hit([x0, y0.max(BAR as f32), x1, y1], Action::Canvas(Some(dir.to_path_buf())));
}

/// Over the cards: the marks of whoever works on a board, over its place in the picture, and how
/// it goes in words.
pub fn marks(viewer: &Viewer, ui: &mut Paper) {
    if viewer.palette.is_some() {
        return;
    }
    let view = viewer.view();
    let clip = ui.clip(corners(view), 0.0);
    for card in &viewer.cards {
        let boards = viewer.album.thumbs.get(&card.wanted.path).map_or(&[][..], |thumb| &thumb.boards);
        let inside = ui.clip_in(card.picture, 0.0, clip);
        let [x0, y0, x1, y1] = whole(card.picture);
        for agent in on(&viewer.crew, &card.wanted.path) {
            let Some((_, rect)) = boards.iter().find(|(guid, _)| Some(*guid) == agent.board) else { continue };
            let [left, top, right, bottom] = corners(*rect);
            let rect = [x0 + left * (x1 - x0), y0 + top * (y1 - y0), x0 + right * (x1 - x0), y0 + bottom * (y1 - y0)];
            // On a few points there is no telling marks from a stain.
            if rect[2] - rect[0] > 16.0 && rect[3] - rect[1] > 12.0 {
                board(viewer, ui, agent, rect, inside);
            }
        }
        let Some(agent) = on(&viewer.crew, &card.wanted.path).filter(|agent| agent.busy()).max_by_key(|agent| agent.seen) else { continue };
        caption(viewer, ui, card, agent, clip);
    }
}

/// An agent's board in a picture: its marks where it has not drawn yet, as far as it is known.
fn board(viewer: &Viewer, ui: &mut Paper, agent: &Agent, rect: Box4, clip: u32) {
    let marks = Marks { kind: agent.marks(), done: 0.0, down: false, runs: false, least: 0.4, hides: 1.0 };
    let all = agent.touched.len();
    match () {
        () if agent.state == fastpencil_core::live::State::Waiting => ui.marks(rect, marks, agent.color(), clip),
        () if agent.building() && all > 2 => {
            let done = (all - agent.pending().count()) as f32 / all as f32;
            ui.marks(rect, Marks { done: done.max(0.001), runs: !viewer.calm, ..marks }, agent.color(), clip);
        }
        () if agent.works() => ui.ring(rect, 0.0, 1.5, faded(agent.color(), if agent.busy() { 1.0 } else { 0.5 }), clip),
        () => {}
    }
}

/// How the work goes, at the end of a card's name.
fn caption(viewer: &Viewer, ui: &mut Paper, card: &Card, agent: &Agent, clip: u32) {
    let busy: Vec<&Agent> = on(&viewer.crew, &card.wanted.path).filter(|agent| agent.busy()).collect();
    let [x0, _, x1, y1] = card.rect;
    let (y, status) = (y1 - FOOT / 2.0, agent.status());
    let signs = busy.len().min(4);
    let room = (x1 - x0) * 0.55 - 14.0 - signs as f32 * 18.0;
    let took = ui.width(&status.text, 12.0, false).min(room);
    let come = if viewer.calm { 1.0 } else { ease(status.age / 0.35) };
    let color: Rgba = faded(TEXT, come);
    ui.text(&status.text, x1 - 14.0 - took, y, 12.0, false, color, took + 1.0, clip);
    for (at, agent) in busy.iter().take(signs).enumerate() {
        let x = x1 - 14.0 - took - 7.0 - (signs - at) as f32 * 18.0 + 11.0;
        ui.sign(agent.marks(), (x, y), 14.0, agent.color(), !viewer.calm, clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_fill_the_row_and_keep_a_width_to_see() {
        for wide in [652.0, 1312.0, 1552.0] {
            let columns = Columns::of(64.0, wide);
            let last = columns.card(columns.count - 1, 1, 0.0);
            assert!(columns.wide >= NARROW && (64.0 + wide - last[2]).abs() < columns.count as f32 + 1.0, "{wide}: {last:?}");
        }
        assert_eq!(Columns::of(0.0, 100.0).count, 1);
    }

    #[test]
    fn small_counts_are_said_in_words() {
        assert_eq!((number(3), number(12), number(13)), ("Three".into(), "Twelve".into(), "13".into()));
    }
}
