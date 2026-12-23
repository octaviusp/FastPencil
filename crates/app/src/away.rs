//! Work on a page that is not the one shown: a line runs around the control that leads there, and
//! a note over it says where and what. Once it is done the line rests, until the person goes to see.

use fastpencil_core::live::State;

use crate::crew::{Agent, STAY};
use crate::doc::Doc;
use crate::motion::spring;
use crate::palette::Scope;
use crate::ui::{ALL, BONE, Box4, DIM, INK, INNER, OVER, PANEL, ROUND, TEXT, Ui, faded};
use crate::viewer::{Action, COMES, Viewer};

/// The room the note takes over the strip.
pub const ROOM: f32 = 44.0;
const TALL: f32 = 36.0;
/// How many signs it shows.
const SIGNS: usize = 3;

pub struct Away<'a> {
    /// Those at work or, with none, those whose work nobody saw; the last heard of first.
    pub agents: Vec<&'a Agent>,
    /// Whether they still work.
    pub busy: bool,
    /// Whether all of it is on components.
    pub parts: bool,
    pub says: String,
    /// What it is about, where that is one thing.
    pub about: String,
    pub action: Action,
}

/// What goes on in a design apart from the page shown. An empty page says it itself.
pub fn away<'a>(viewer: &'a Viewer, doc: &Doc) -> Option<Away<'a>> {
    let mut agents: Vec<&Agent> = viewer.elsewhere().collect();
    let busy = agents.iter().any(|agent| agent.busy());
    agents.retain(|agent| agent.busy() == busy);
    agents.sort_by_key(|agent| std::cmp::Reverse(agent.seen));
    let last = *agents.first()?;
    doc.whole()?;
    let (at, page) = doc.pages.iter().find(|(at, _)| doc.page_guid(*at) == Some(last.page))?;
    let mut pages: Vec<u64> = agents.iter().map(|agent| agent.page).collect();
    pages.sort_unstable();
    pages.dedup();
    let place = if pages.len() > 1 { format!("{} pages", pages.len()) } else { page.clone() };
    let says = match agents.len() {
        count if busy && count > 1 => format!("{count} agents working in {place}"),
        _ if busy => format!("Working in {place}"),
        _ if agents.iter().all(|agent| agent.state == State::Done) => format!("Done in {place}"),
        _ => format!("New in {place}"),
    };
    let about = if agents.len() == 1 { last.part.as_ref().unwrap_or(&last.title).clone() } else { String::new() };
    let action = if pages.len() > 1 { Action::Find(Scope::Pages) } else { Action::Work(*at) };
    Some(Away { busy, parts: agents.iter().all(|agent| agent.part.is_some()), says, about: if about == *page { String::new() } else { about }, action, agents })
}

/// Draws it over `tool`, the control it is about.
pub fn draw(viewer: &Viewer, away: &Away, ui: &mut Ui<Action>, tool: Box4, w: f32) {
    let runs = away.busy && !viewer.calm;
    let color = away.agents[0].color();
    let age = viewer.away.map_or(STAY.as_secs_f32(), |(since, _)| since.elapsed().as_secs_f32());
    let come = if viewer.calm { 1.0 } else { spring((age / COMES).min(1.0)) };

    let signs = away.agents.len().min(SIGNS) as f32 * 20.0;
    let see = if matches!(away.action, Action::Work(_)) { "See" } else { "Choose" };
    let button = ui.width(see, 12.5, true) + 24.0;
    let fixed = 10.0 + signs + 5.0 + 14.0 + button + 4.0;
    let room = (w - 24.0 - fixed).max(40.0);
    let said = ui.width(&away.says, 13.0, true).min(room);
    // What it is about gives way first.
    let about = if away.about.is_empty() { 0.0 } else { ui.width(&away.about, 12.5, false).min(180.0).min(room - said - 10.0) };
    let about = if about < 24.0 { 0.0 } else { about + 10.0 };
    let total = fixed + said + about;
    let left = ui.whole(tool[0].min(w - 12.0 - total).max(12.0));
    let bottom = ui.whole(tool[1] - 4.0 - (ROOM - TALL) + 10.0 * (1.0 - come));
    let rect = [left, bottom - TALL, left + total, bottom];
    let middle = bottom - TALL / 2.0;

    // With no shadow, which would fall on the strip.
    ui.fill(rect, ROUND, PANEL, ALL);
    for around in [tool, rect] {
        ui.ring(around, ROUND, 1.5, faded(color, if runs { 0.4 } else { 0.9 }), ALL);
        if runs {
            ui.trail(around, ROUND, color);
        }
    }
    // All of it is the way there; the word says so.
    let over = ui.hovered(rect);
    ui.hit(rect, away.action.clone());
    for (at, agent) in away.agents.iter().take(SIGNS).enumerate() {
        ui.sign(agent.marks(), (left + 18.0 + at as f32 * 20.0, middle), 16.0, agent.color(), runs, ALL);
    }
    let x = left + 15.0 + signs;
    ui.text(&away.says, x, middle, 13.0, true, TEXT, said + 1.0, ALL);
    if about > 0.0 {
        ui.text(&away.about, x + said + 10.0, middle, 12.5, false, DIM, about - 9.0, ALL);
    }
    let end = [rect[2] - 4.0 - button, rect[1] + 4.0, rect[2] - 4.0, bottom - 4.0];
    ui.fill(end, INNER, if over { BONE } else { OVER }, ALL);
    ui.text(see, end[0] + 12.0, middle, 12.5, true, if over { INK } else { TEXT }, button, ALL);
}
