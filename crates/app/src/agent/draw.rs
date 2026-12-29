//! The panel of agents: conversations as tabs, what was said, the plan, and where to write.

use std::rc::Rc;
use std::time::Duration;

use fastpencil_core::page::Rgba;

use super::chat::{Chat, Entry, What, Work};
use super::prose::{Laid, Shape};
use super::{State, prose};
use crate::crew::Agent;
use crate::icons::Icon;
use crate::motion::spring;
use crate::ui::{ALL, BONE, Box4, DIM, FAINT, INK, INNER, LINE, OVER, PANEL, RAISED, ROUND, SIGNAL, TEXT, Ui, WRONG, faded};
use crate::viewer::{Action, BAR, Say, Viewer};

type Paper<'a> = Ui<'a, Action>;

const TABS: f32 = 40.0;
const EDGE: f32 = 16.0;
/// Between one thing said and the next.
const APART: f32 = 16.0;
/// What was done, shown while it is folded.
const LAST: usize = 3;
const STEP: f32 = 22.0;
/// The most lines written that show at once.
const LINES: f32 = 8.0;
pub const LEADING: f32 = 19.0;

fn faint(color: Rgba, come: f32) -> Rgba {
    faded(color, come)
}

/// A time as it is said: `8 s`, `2 min 5 s`.
fn lasted(time: Duration) -> String {
    match time.as_secs() {
        seconds @ 0..60 => format!("{} s", seconds.max(1)),
        seconds if seconds.is_multiple_of(60) => format!("{} min", seconds / 60),
        seconds => format!("{} min {} s", seconds / 60, seconds % 60),
    }
}

/// How tall the box to write in is, with its words set in lines `wide`.
fn written(chat: &Chat, wide: f32) -> (Rc<Laid>, f32) {
    let laid = chat.written(wide.into());
    let lines = (laid.height as f32 / LEADING).round().clamp(1.0, LINES);
    (laid, lines * LEADING)
}

/// Where the words are written: what a text view of the system lies over.
pub fn field(viewer: &Viewer) -> Option<Box4> {
    let chat = viewer.chat().filter(|_| viewer.talks())?;
    let (x0, x1, h) = (viewer.view().x1 as f32, viewer.size.0 as f32, viewer.size.1 as f32);
    let (left, right) = (x0 + 12.0 + 12.0, x1 - 12.0 - 12.0);
    let (_, tall) = written(chat, right - left);
    let bottom = h - 12.0 - 40.0;
    Some([left, bottom - tall, right, bottom])
}

pub fn draw(viewer: &Viewer, ui: &mut Paper) {
    let shown = viewer.panel_shown() as f32;
    if shown < 0.5 {
        return;
    }
    let (w, h, wide) = (viewer.size.0 as f32, viewer.size.1 as f32, viewer.panel_width() as f32);
    let left = ui.whole(w - shown);
    let all = [left, BAR as f32, left + wide, h];
    ui.fill(all, 0.0, PANEL, ALL);
    ui.fill([left, all[1], left + 1.0, h], 0.0, LINE, ALL);
    ui.hit(all, Action::Nothing);
    let clip = ui.clip(all, 0.0);
    let Some(chat) = viewer.chat() else { return };
    let runs = chat.works() && !viewer.calm;
    let hand = viewer.crew.iter().find(|agent| agent.is_named(&chat.name) && viewer.doc().is_some_and(|doc| doc.path == agent.file));
    let foot = composer(viewer, chat, ui, all, clip, runs);
    let foot = plan(chat, ui, all, foot, clip, runs.then_some(hand).flatten());
    let body = [left + 1.0, all[1] + TABS, all[2], foot];
    if chat.fresh() { welcome(viewer, chat, ui, body, clip) } else { said(viewer, chat, ui, body, hand) }
    tabs(viewer, ui, all, clip);
}

fn small(ui: &mut Paper, icon: Icon, center: (f32, f32), action: Action, clip: u32) -> bool {
    let rect = [center.0 - 13.0, center.1 - 13.0, center.0 + 13.0, center.1 + 13.0];
    let over = ui.hovered(rect);
    if over {
        ui.fill(rect, INNER, RAISED, clip);
    }
    ui.icon(icon, center, 10.5, if over { TEXT } else { DIM }, clip);
    ui.hit(rect, action);
    over
}

fn tabs(viewer: &Viewer, ui: &mut Paper, all: Box4, clip: u32) {
    let Some(desk) = viewer.desk() else { return };
    let middle = all[1] + TABS / 2.0;
    ui.fill([all[0] + 1.0, all[1] + TABS - 1.0, all[2], all[1] + TABS], 0.0, LINE, clip);
    let mut tip = None;
    let mut end = all[2] - 22.0;
    if small(ui, Icon::Close, (end, middle), Action::Talk(Say::Hide), clip) {
        tip = Some(("Put away   ⌘L", end));
    }
    end -= 28.0;
    if viewer.chat().is_some_and(|chat| chat.session.is_some()) {
        if small(ui, Icon::Terminal, (end, middle), Action::Talk(Say::Terminal), clip) {
            tip = Some(("Go on in a terminal", end));
        }
        end -= 28.0;
    }
    let mut x = all[0] + 8.0;
    let room = end - 14.0 - x - 28.0;
    let wants: Vec<f32> = desk.chats.iter().map(|chat| (ui.width(&chat.title, 12.5, false) + 46.0).min(170.0)).collect();
    // The one shown keeps its width; the rest share what is left, down to their icon.
    let own = wants.get(desk.at).copied().unwrap_or(0.0).min(room);
    let most = ((room - own) / (wants.len().max(2) - 1) as f32 - 2.0).max(28.0);
    for (at, chat) in desk.chats.iter().enumerate() {
        let on = at == desk.at;
        let width = if on { own } else { wants[at].min(most) };
        if x + width > end - 14.0 && !on {
            break;
        }
        let rect = [x, middle - 14.0, x + width, middle + 14.0];
        let over = ui.hovered(rect);
        if on || over {
            ui.fill(rect, INNER, RAISED, clip);
        }
        ui.icon(chat.host.icon(), (x + 14.0, middle), 14.0, faded(chat.host.color(), if on || over { 1.0 } else { 0.7 }), clip);
        ui.hit(rect, Action::Talk(Say::Show(at)));
        let closes = over && width > 60.0;
        ui.text(&chat.title, x + 27.0, middle, 12.5, false, if on { TEXT } else { DIM }, (width - 27.0 - if closes || chat.works() || chat.unread { 24.0 } else { 9.0 }).max(0.0), clip);
        let spot = (x + width - 13.0, middle);
        if closes {
            let close = [spot.0 - 9.0, middle - 9.0, spot.0 + 9.0, middle + 9.0];
            if ui.hovered(close) {
                ui.fill(close, INNER, OVER, clip);
            }
            ui.icon(Icon::Close, spot, 7.0, DIM, clip);
            ui.hit(close, Action::Talk(Say::Close(at)));
        } else if chat.works() && width > 44.0 {
            ui.sign(2, spot, 9.0, chat.host.color(), !viewer.calm, clip);
        } else if chat.unread {
            ui.fill([spot.0 - 3.0, middle - 3.0, spot.0 + 3.0, middle + 3.0], 1.0, SIGNAL, clip);
        }
        x += width + 2.0;
    }
    if small(ui, Icon::Plus, (x + 14.0, middle), Action::Talk(Say::Another), clip) {
        tip = viewer.chat().map(|chat| (if chat.host == super::Host::Claude { "Another with Claude Code" } else { "Another with Codex" }, x + 14.0));
    }
    if let Some((text, x)) = tip {
        crate::panels::tip(ui, text, x, middle, all[2]);
    }
}

/// Nothing said yet: who listens, where it works, and how it does.
fn welcome(viewer: &Viewer, chat: &Chat, ui: &mut Paper, body: Box4, clip: u32) {
    let center = (body[0] + body[2]) / 2.0;
    let middle = (body[1] + body[3]) / 2.0 - 40.0;
    let folder = viewer.doc().and_then(|doc| doc.path.parent()).and_then(|folder| folder.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let room = body[2] - body[0] - 48.0;
    ui.icon(chat.host.icon(), (center, middle - 40.0), 35.0, chat.host.color(), clip);
    let mut line = |text: &str, y: f32, size: f32, bold: bool, color: Rgba| {
        let took = ui.width(text, size, bold).min(room);
        ui.text(text, center - took / 2.0, y, size, bold, color, took + 1.0, clip);
    };
    line("What should we design?", middle + 8.0, 17.0, true, TEXT);
    line(&format!("{} works in the folder {folder}", chat.host.name()), middle + 34.0, 12.5, false, DIM);
    line("It edits files there without asking first", middle + 53.0, 12.5, false, FAINT);
}

/// What was said, from its end up. Only what is in view is drawn.
fn said(viewer: &Viewer, chat: &Chat, ui: &mut Paper, body: Box4, hand: Option<&Agent>) {
    let clip = ui.clip(body, 0.0);
    let (x, wide) = (body[0] + EDGE, body[2] - body[0] - EDGE * 2.0);
    let heights: Vec<f32> = chat.entries.iter().map(|entry| height(entry, wide)).collect();
    let tall = heights.iter().map(|height| height + APART).sum::<f32>() + 8.0;
    let room = body[3] - body[1];
    chat.most.set((tall - room).max(0.0));
    // What grows pushes the rest up at a pace that can be followed.
    let before = chat.tall.replace(tall);
    if before > 0.0 && before != tall && tall > room {
        if chat.scroll > 1.0 {
            // Someone reads further up: that stays where it is.
            chat.kept.set(chat.kept.get() + tall - before);
        } else {
            chat.lag.set((chat.lag.get() + tall - before.max(room)).clamp(0.0, 160.0));
        }
    }
    let scroll = (chat.scroll + chat.kept.get()).clamp(0.0, chat.most.get());
    let mut y = if tall <= room { body[1] + 14.0 } else { body[3] - tall + scroll + chat.lag.get() + 14.0 };
    for (at, (entry, height)) in chat.entries.iter().zip(heights).enumerate() {
        if y + height > body[1] && y < body[3] {
            let come = if viewer.calm { 1.0 } else { entry.come() };
            let top = ui.whole(y + 10.0 * (1.0 - spring(come)));
            one(viewer, chat, ui, at, entry, [x, top, x + wide, top + height], (clip, come), hand);
        }
        y += height + APART;
    }
    if scroll > 4.0 {
        ui.fill([body[0], body[3] - 1.0, body[2], body[3]], 0.0, LINE, ALL);
    }
}

const TRY: f32 = 30.0;

fn height(entry: &Entry, wide: f32) -> f32 {
    match &entry.what {
        What::You(text) => entry.laid(text, f64::from(wide - 26.0), TEXT).height as f32 + 18.0,
        What::Agent(text) => entry.laid(text, wide.into(), TEXT).height as f32,
        What::Trouble(text) => entry.laid(text, f64::from(wide - 14.0), DIM).height as f32 + TRY,
        What::Work(work) => {
            let rows = rows(work).len() as f32 * STEP;
            let thought = if work.open && !work.thought.trim().is_empty() { entry.laid(&work.thought, f64::from(wide - 14.0), FAINT).height as f32 + 8.0 } else { 0.0 };
            20.0 + rows + thought + if rows + thought > 0.0 { 4.0 } else { 0.0 }
        }
    }
}

/// The things done that show: all of them, the last while it works, or none.
fn rows(work: &Work) -> std::ops::Range<usize> {
    let count = work.deeds.len();
    match (work.open, work.took) {
        (true, _) => 0..count,
        (false, None) => count.saturating_sub(LAST)..count,
        (false, Some(_)) => 0..0,
    }
}

#[allow(clippy::too_many_arguments)]
fn one(viewer: &Viewer, chat: &Chat, ui: &mut Paper, at: usize, entry: &Entry, rect: Box4, (clip, come): (u32, f32), hand: Option<&Agent>) {
    let [x, y, x1, y1] = rect;
    let wide = x1 - x;
    match &entry.what {
        What::You(text) => {
            ui.fill(rect, ROUND, faint(RAISED, come), clip);
            ui.fill([x, y, x + 2.0, y1], 0.0, faint(BONE, come), clip);
            lay(viewer, ui, &entry.laid(text, f64::from(wide - 26.0), TEXT), (x + 14.0, y + 9.0), clip, come);
        }
        What::Agent(text) => {
            lay(viewer, ui, &entry.laid(text, wide.into(), TEXT), (x, y), clip, come);
            if ui.hovered([x - EDGE, y, x1 + EDGE, y1]) && !(chat.works() && at + 1 == chat.entries.len()) {
                let spot = [x1 - 14.0, y - 5.0, x1 + 12.0, y + 21.0];
                ui.fill(spot, INNER, if ui.hovered(spot) { OVER } else { RAISED }, clip);
                ui.icon(Icon::Copy, (x1 - 1.0, y + 8.0), 10.5, TEXT, clip);
                ui.hit(spot, Action::Talk(Say::Copy(at)));
            }
        }
        What::Trouble(text) => {
            ui.fill([x, y + 2.0, x + 2.0, y1 - TRY], 0.0, if text == "Stopped" { FAINT } else { WRONG }, clip);
            lay(viewer, ui, &entry.laid(text, f64::from(wide - 14.0), DIM), (x + 14.0, y), clip, come);
            if at + 1 == chat.entries.len() && !chat.works() {
                let took = ui.width("Send it again", 12.5, false);
                let button = [x + 14.0, y1 - 24.0, x + 34.0 + took, y1];
                ui.fill(button, INNER, if ui.hovered(button) { OVER } else { RAISED }, clip);
                ui.text("Send it again", x + 24.0, y1 - 12.0, 12.5, false, TEXT, took + 1.0, clip);
                ui.hit(button, Action::Talk(Say::Again));
            }
        }
        What::Work(work) => done(viewer, chat, ui, (at, entry, work), rect, (clip, come), hand),
    }
}

/// What an agent did between two messages: a line that says it, and each thing under it.
fn done(viewer: &Viewer, chat: &Chat, ui: &mut Paper, (at, entry, work): (usize, &Entry, &Work), [x, y, x1, _]: Box4, (clip, come): (u32, f32), hand: Option<&Agent>) {
    let going = work.took.is_none() && chat.works();
    let middle = y + 10.0;
    let head = [x - 6.0, y - 2.0, x1 + 6.0, y + 22.0];
    let folds = !work.deeds.is_empty() || !work.thought.trim().is_empty();
    let over = folds && ui.hovered(head);
    let mut left = x;
    if going {
        // Its marks are those of its hand on the canvas.
        let (marks, color) = hand.map_or((2, chat.host.color()), |agent| (agent.marks(), agent.color()));
        ui.sign(marks, (x + 6.0, middle), 12.0, faint(color, come), !viewer.calm, clip);
        left += 20.0;
    }
    let count = work.deeds.len();
    let says = match () {
        () if going && count == 0 => "Thinking".to_owned(),
        () if going => "Working".to_owned(),
        () if count == 0 => format!("Thought for {}", lasted(work.age())),
        () => format!("{count} {} in {}", if count == 1 { "step" } else { "steps" }, lasted(work.age())),
    };
    let took = ui.text(&says, left, middle, 12.5, false, faint(if over || going { TEXT } else { DIM }, come), x1 - left - 20.0, clip);
    if going {
        ui.value(&lasted(work.age()), left + took + 10.0, middle, 11.0, FAINT, 90.0, clip);
    }
    if folds {
        ui.icon(if work.open { Icon::Unfolded } else { Icon::Folded }, (x1 - 6.0, middle), 10.5, if over { TEXT } else { FAINT }, clip);
        ui.hit(head, Action::Talk(Say::Unfold(at)));
    }
    let rows = rows(work);
    let mut top = y + 24.0;
    let from = top;
    if work.open && !work.thought.trim().is_empty() {
        let laid = entry.laid(&work.thought, f64::from(x1 - x - 14.0), FAINT);
        lay(viewer, ui, &laid, (x + 14.0, top), clip, come);
        top += laid.height as f32 + 8.0;
    }
    for deed in &work.deeds[rows] {
        let middle = top + STEP / 2.0;
        let color = match deed.state {
            State::Failed => WRONG,
            State::Doing if going => TEXT,
            _ => DIM,
        };
        let took = ui.text(&deed.says, x + 14.0, middle, 12.5, false, faint(color, come), x1 - x - 14.0, clip);
        let room = x1 - x - 14.0 - took - 10.0;
        if room > 40.0 {
            ui.value(&deed.detail, x + 24.0 + took, middle, 11.0, faint(FAINT, come), room, clip);
        }
        top += STEP;
    }
    if top > from {
        ui.fill([x + 5.0, from, x + 6.0, top], 0.0, LINE, clip);
    }
}

/// Puts a text set in lines somewhere, as strong as `come`.
fn lay(viewer: &Viewer, ui: &mut Paper, laid: &Laid, (x, y): (f32, f32), clip: u32, come: f32) {
    for (shape, color) in &laid.shapes {
        let place = |rect: &[f64; 4]| [x + rect[0] as f32, y + rect[1] as f32, x + rect[2] as f32, y + rect[3] as f32];
        match shape {
            Shape::Ground(rect) => ui.fill(place(rect), INNER, faint(if *color == RAISED { OVER } else { *color }, come * 0.7), clip),
            Shape::Dot(rect) => ui.fill(place(rect), 0.0, faint(*color, come), clip),
            Shape::Tick(rect, done) => tick(ui, place(rect), if *done { State::Done } else { State::Waiting }, false, clip),
        }
    }
    for (rect, layer) in &laid.links {
        let rect = [x + rect[0] as f32, y + rect[1] as f32, x + rect[2] as f32, y + rect[3] as f32];
        if viewer.has_layer(*layer) {
            if ui.hovered(rect) {
                ui.ring(rect, INNER, 1.0, SIGNAL, clip);
            }
            ui.hit(rect, Action::Reveal(*layer));
        }
    }
    for placed in &laid.lines {
        ui.set_line(&placed.line, x + placed.x as f32, y + placed.baseline as f32, &placed.colors, come, clip);
    }
}

/// The box of a step.
fn tick(ui: &mut Paper, rect: Box4, state: State, runs: bool, clip: u32) {
    let center = ((rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0);
    match state {
        State::Done => {
            ui.fill(rect, INNER, SIGNAL, clip);
            ui.icon(Icon::Check, center, 7.0, INK, clip);
        }
        State::Doing if runs => ui.sign(2, center, rect[2] - rect[0], BONE, true, clip),
        State::Doing => ui.ring(rect, INNER, 1.5, BONE, clip),
        _ => ui.ring(rect, INNER, 1.0, FAINT, clip),
    }
}

/// The steps of the plan over the box to write in; where what is above them ends.
fn plan(chat: &Chat, ui: &mut Paper, all: Box4, foot: f32, clip: u32, hand: Option<&Agent>) -> f32 {
    const ROW: f32 = 25.0;
    /// More would leave no room to read.
    const MOST: usize = 8;
    if chat.todos.is_empty() {
        return foot;
    }
    let (done, count) = (chat.todos.iter().filter(|todo| todo.state == State::Done).count(), chat.todos.len());
    // Of a long plan, those around the one it is at.
    let at = chat.todos.iter().position(|todo| todo.state != State::Done).unwrap_or(count);
    let first = at.saturating_sub(2).min(count.saturating_sub(MOST));
    let shown = if chat.listed { &chat.todos[first..(first + MOST).min(count)] } else { &[] };
    let tall = 34.0 + shown.len() as f32 * ROW + if shown.is_empty() { 0.0 } else { 7.0 };
    let rect = [all[0] + 12.0, foot - tall - 8.0, all[2] - 12.0, foot - 8.0];
    ui.fill(rect, ROUND, RAISED, clip);
    ui.ring(rect, ROUND, 1.0, LINE, clip);
    let head = [rect[0], rect[1], rect[2], rect[1] + 34.0];
    let over = ui.hovered(head);
    let middle = rect[1] + 17.0;
    let says = if done == count { format!("All {count} done") } else { format!("{done} of {count} done") };
    let took = ui.text(&says, rect[0] + 12.0, middle, 12.5, true, TEXT, 140.0, clip);
    if let (true, Some(todo)) = (shown.is_empty(), chat.todos.get(at)) {
        ui.text(&todo.text, rect[0] + 22.0 + took, middle, 12.5, false, DIM, rect[2] - rect[0] - took - 54.0, clip);
    }
    ui.icon(if chat.listed { Icon::Unfolded } else { Icon::Folded }, (rect[2] - 16.0, middle), 10.5, if over { TEXT } else { FAINT }, clip);
    ui.hit(head, Action::Talk(Say::Steps));
    // How far it is.
    let share = done as f32 / count as f32;
    ui.fill([rect[0] + 1.0, rect[1] + 33.0, rect[2] - 1.0, rect[1] + 34.0], 0.0, LINE, clip);
    ui.fill([rect[0] + 1.0, rect[1] + 33.0, rect[0] + 1.0 + (rect[2] - rect[0] - 2.0) * share, rect[1] + 34.0], 0.0, SIGNAL, clip);
    let mut y = rect[1] + 38.0;
    for todo in shown {
        let middle = y + ROW / 2.0;
        tick(ui, [rect[0] + 12.0, middle - 6.0, rect[0] + 24.0, middle + 6.0], todo.state, hand.is_some(), clip);
        let color = match todo.state {
            State::Done => FAINT,
            State::Doing => TEXT,
            _ => DIM,
        };
        let took = ui.text(&todo.text, rect[0] + 34.0, middle, 12.5, false, color, rect[2] - rect[0] - 46.0, clip);
        if todo.state == State::Done {
            ui.fill([rect[0] + 34.0, middle, rect[0] + 34.0 + took, middle + 1.0], 0.0, FAINT, clip);
        }
        y += ROW;
    }
    rect[1] - 8.0
}

/// Where the person writes; where what is above it ends.
fn composer(viewer: &Viewer, chat: &Chat, ui: &mut Paper, all: Box4, clip: u32, runs: bool) -> f32 {
    let (left, right) = (all[0] + 12.0, all[2] - 12.0);
    let (laid, tall) = written(chat, right - left - 24.0);
    let bottom = all[3] - 12.0;
    let rect = [left, bottom - 40.0 - tall - 12.0, right, bottom];
    let types = viewer.talk.typing;
    ui.fill(rect, ROUND, RAISED, clip);
    ui.ring(rect, ROUND, 1.0, if types { faded(BONE, 0.55) } else { LINE }, clip);
    if runs {
        ui.trail(rect, ROUND, chat.host.color());
    }
    ui.hit(rect, Action::Talk(Say::Write));
    let top = rect[1] + 12.0;
    if chat.draft.is_empty() {
        let says = if chat.works() { "Say what comes next" } else if chat.fresh() { "A landing page for…" } else { "Ask for a change" };
        ui.text(says, left + 12.0, top + LEADING / 2.0, prose::SIZE as f32, false, FAINT, right - left - 24.0, clip);
    }
    if !viewer.talk.native {
        // Without a text view of the system over it, as in checks.
        let field = ui.clip_in([left, top, right, top + tall], 0.0, clip);
        let up = (laid.height as f32 - tall).max(0.0);
        lay(viewer, ui, &laid, (left + 12.0, top - up), field, 1.0);
    }
    let middle = bottom - 20.0;
    // What of the design goes along with the words.
    let picked = viewer.doc().is_some_and(|doc| !doc.selection.is_empty());
    let color = if picked { BONE } else { FAINT };
    ui.icon(if picked { Icon::Frame } else { Icon::Pages }, (left + 18.0, middle), 10.5, color, clip);
    ui.text(&viewer.context(), left + 31.0, middle, 12.0, false, if picked { TEXT } else { FAINT }, right - left - 31.0 - 48.0, clip);
    let empty = chat.draft.trim().is_empty();
    let button = [right - 34.0, middle - 14.0, right - 6.0, middle + 14.0];
    let (icon, action) = if chat.works() && empty { (Icon::Stop, Say::Stop) } else { (Icon::Send, Say::Send) };
    let ready = chat.works() || !empty;
    let over = ui.hovered(button);
    ui.fill(button, INNER, if !ready { OVER } else if over { SIGNAL } else { BONE }, clip);
    ui.icon(icon, (right - 20.0, middle), 14.0, if ready { INK } else { FAINT }, clip);
    ui.hit(button, Action::Talk(action));
    if over && ready {
        crate::panels::tip(ui, if icon == Icon::Stop { "Stop   ⌘." } else if chat.works() { "Say it next   ↵" } else { "Send   ↵" }, right - 20.0, middle - 70.0, all[2]);
    }
    let Some(waits) = &chat.queued else { return rect[1] };
    let line = [left, rect[1] - 34.0, right, rect[1] - 6.0];
    let middle = line[1] + 14.0;
    let took = ui.text("Next", left + 12.0, middle, 12.0, true, DIM, 60.0, clip);
    ui.text(waits, left + 22.0 + took, middle, 12.0, false, DIM, right - left - took - 60.0, clip);
    small(ui, Icon::Close, (right - 14.0, middle), Action::Talk(Say::Unsay), clip);
    line[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_as_people_say_them() {
        assert_eq!([0, 59, 60, 125].map(|seconds| lasted(Duration::from_secs(seconds))), ["1 s", "59 s", "1 min", "2 min 5 s"].map(str::to_owned));
    }
}
