//! Everything drawn over the page that stays put: the tabs, the one strip of controls, and the
//! search. The start screen has a module of its own.

use std::path::Path;

use fastpencil_core::page::{Kind, Node, Paint};

use crate::agent::HOSTS;
use crate::away::{self, away};
use crate::crew::{on, summary};
use crate::doc::Doc;
use crate::icons::Icon;
use crate::motion::spring;
use crate::online::Standing;
use crate::paint::{corners, tool, tool_width};
use crate::palette::{Palette, ROWS, Scope};
use crate::start;
use crate::ui::{ALL, BONE, Box4, DIM, FAINT, GROUND, INK, INNER, Marks, OVER, PALE_INK, RAISED, ROUND, SIGNAL, TEXT, Ui, WRONG, faded, without};
use crate::viewer::{Action, BAR, COMES, COPIED, Say, Viewer};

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
    let (whole, h) = (viewer.size.0 as f32, viewer.size.1 as f32);
    // What is about the page keeps to its part of the window.
    let w = whole - viewer.panel_shown() as f32;
    match viewer.doc() {
        Some(doc) => {
            if doc.whole().is_none() {
                empty(viewer, doc, ui, w, h);
            }
            strip(viewer, doc, ui, w, h);
            if viewer.optional() {
                crate::variants::draw(viewer, ui, h);
            }
            crate::agent::draw::draw(viewer, ui);
        }
        None => start::home(viewer, ui, w, h),
    }
    bar(viewer, ui, whole);
    if viewer.palette.is_some() {
        palette(viewer, ui, whole, h);
    }
    // Under the bar, one below the other: clear of the strip and of the card of what is picked.
    // While something is searched the bar is under points, and the place of what is said.
    let searches = viewer.palette.is_some();
    let first = if searches { 22.0 } else { BAR as f32 + 14.0 };
    let gone = viewer.doc().filter(|doc| doc.gone && !searches).map(|_| "This file is gone from the disk. You see its last version");
    let toast = viewer.toast.as_ref().map(|(text, _)| text.as_str());
    for (line, text) in gone.into_iter().chain(toast).enumerate() {
        let width = ui.width(text, 13.0, false).min(w - 112.0) + 32.0;
        let (mut x, mut y) = ((w - width) / 2.0, first + line as f32 * 44.0);
        let told = viewer.toast.as_ref().filter(|(said, _)| said == text).map(|(_, since)| since.elapsed().as_secs_f32());
        let wrong = told.is_some() && viewer.wrong;
        if let Some(age) = told.filter(|_| !viewer.calm) {
            // It comes down into place; one that tells of trouble shakes its head too.
            y -= 16.0 * (1.0 - spring(age / 0.24));
            x += if wrong { (age * 48.0).sin() * 7.0 * (1.0 - age / COMES).max(0.0) } else { 0.0 };
        }
        let sign = if wrong { 24.0 } else { 0.0 };
        ui.float([x - sign, y, x + width, y + 36.0]);
        if wrong {
            ui.ring([x - sign, y, x + width, y + 36.0], ROUND, 1.0, WRONG, ALL);
            ui.fill([x - 12.0, y + 9.0, x + 6.0, y + 27.0], 1.0, WRONG, ALL);
            ui.fill([x - 4.0, y + 12.5, x - 2.0, y + 19.5], 0.0, INK, ALL);
            ui.fill([x - 4.0, y + 21.5, x - 2.0, y + 23.5], 0.0, INK, ALL);
        }
        ui.text(text, x + 16.0, y + 18.0, 13.0, false, TEXT, width - 32.0, ALL);
    }
}

fn button(ui: &mut Paper, icon: Icon, center: (f32, f32), action: Action) {
    let rect = [center.0 - 14.0, center.1 - 14.0, center.0 + 14.0, center.1 + 14.0];
    if ui.hovered(rect) {
        ui.fill(rect, INNER, RAISED, ALL);
    }
    ui.icon(icon, center, 14.0, DIM, ALL);
    ui.hit(rect, action);
}

fn bar(viewer: &Viewer, ui: &mut Paper, w: f32) {
    let bar = BAR as f32;
    // Nothing is behind it on the start screen, until that is scrolled.
    let solid = if viewer.active.is_some() { 0.94 } else { (viewer.scroll as f32 / 40.0).min(0.94) };
    ui.fill([0.0, 0.0, w, bar], 0.0, faded(GROUND, solid), ALL);
    let open = viewer.doc().is_some();
    // The tabs sit in the middle and give up width before they give up being centered.
    let titles: Vec<String> = viewer.docs.iter().map(Doc::title).collect();
    let room = (w - 340.0).max(120.0);
    let wants: Vec<f32> = titles.iter().zip(&viewer.docs).map(|(title, doc)| (ui.width(title, 12.5, false) + 26.0 + signs(viewer, &doc.path, 4)).min(220.0)).collect();
    // The one shown keeps its width; the rest share what is left.
    let shown = viewer.active.map_or(0.0, |at| wants[at]);
    let most = ((room - 72.0 - shown) / (titles.len().max(2) - 1) as f32 - 4.0).clamp(44.0, 220.0);
    let widths: Vec<f32> = wants.into_iter().enumerate().map(|(at, wants)| if viewer.active == Some(at) { wants } else { wants.min(most) }).collect();
    // Of more tabs than there is room for, those around the one shown.
    let hosts = if open { HOSTS_ROOM } else { 0.0 };
    let space = w - hosts - 124.0 - 36.0 - 32.0 - if viewer.crew.is_empty() { 8.0 } else { 44.0 };
    let run = around(&widths, viewer.active.unwrap_or(0), space);
    let (before, after) = (run.start, titles.len() - run.end);
    let more = [before, after].iter().filter(|count| **count > 0).count() as f32 * MORE;
    let total = 36.0 + widths[run.clone()].iter().map(|width| width + 4.0).sum::<f32>() + more + 32.0;
    let mut x = ((w - total) / 2.0).max(124.0);
    let middle = bar / 2.0;
    let pill = |ui: &mut Paper, rect: Box4, on: bool| {
        if on || ui.hovered(rect) {
            ui.fill(rect, INNER, RAISED, ALL);
        }
    };
    let home = [x, middle - 14.0, x + 32.0, middle + 14.0];
    pill(ui, home, !open);
    ui.icon(Icon::Home, (x + 16.0, middle), 14.0, if open { DIM } else { TEXT }, ALL);
    ui.hit(home, Action::Home);
    x += 36.0;
    if before > 0 {
        others(ui, before, x, middle, Action::Tab(run.start - 1));
        x += MORE;
    }
    for (at, (title, width)) in titles.iter().zip(widths).enumerate().skip(run.start).take(run.len()) {
        let shown = viewer.active == Some(at);
        let rect = [x, middle - 14.0, x + width, middle + 14.0];
        pill(ui, rect, shown);
        ui.hit(rect, Action::Tab(at));
        let tight = width < 72.0;
        let edge = if tight { 8.0 } else { 13.0 };
        // Signs of those at work come after the name, and give way to the way to close it.
        let closes = ui.hovered(rect);
        let most = if tight { 1 } else { 4 };
        let end = if closes { 24.0 } else { edge + signs(viewer, &viewer.docs[at].path, most) };
        ui.text(title, x + edge, middle, 12.5, false, if shown { TEXT } else { DIM }, (width - edge - end).max(0.0), ALL);
        if closes {
            let close = [x + width - 23.0, middle - 9.0, x + width - 5.0, middle + 9.0];
            if ui.hovered(close) {
                ui.fill(close, INNER, OVER, ALL);
            }
            ui.icon(Icon::Close, (x + width - 14.0, middle), 7.0 * 1.5, DIM, ALL);
            ui.hit(close, Action::CloseTab(at));
        } else {
            for (place, agent) in on(&viewer.crew, &viewer.docs[at].path).take(most).enumerate() {
                ui.sign(agent.marks(), (x + width - end + 13.0 + place as f32 * 15.0, middle), 12.0, agent.color(), agent.busy() && !viewer.calm, ALL);
            }
        }
        x += width + 4.0;
    }
    if after > 0 {
        others(ui, after, x, middle, Action::Tab(run.end));
        x += MORE;
    }
    button(ui, Icon::Plus, (x + 14.0, middle), Action::Canvas(None));
    if ui.hovered([x, middle - 14.0, x + 28.0, middle + 14.0]) {
        tip(ui, "New canvas   ⌘N", x + 14.0, middle, w);
    }
    crew(viewer, ui, x + 32.0, w - hosts, middle);
    if open {
        agents(viewer, ui, w, middle);
    }
}

/// The room of the ways to the agents of the panel, at the end of the bar.
const HOSTS_ROOM: f32 = 76.0;

/// The agents that work beside the canvas: a click opens one there.
fn agents(viewer: &Viewer, ui: &mut Paper, w: f32, middle: f32) {
    let mut told = None;
    for (at, host) in HOSTS.into_iter().enumerate() {
        let x = w - 58.0 + at as f32 * 32.0;
        let rect = [x - 15.0, middle - 15.0, x + 15.0, middle + 15.0];
        let shown = viewer.talks() && viewer.chat().is_some_and(|chat| chat.host == host);
        let over = ui.hovered(rect);
        if shown || over {
            ui.fill(rect, INNER, if shown { OVER } else { RAISED }, ALL);
        }
        ui.icon(host.icon(), (x, middle), 17.5, if shown || over { host.color() } else { DIM }, ALL);
        ui.hit(rect, Action::Talk(Say::Host(host)));
        let mine = || viewer.desk().into_iter().flat_map(|desk| &desk.chats).filter(|chat| chat.host == host);
        if mine().any(|chat| chat.works()) {
            ui.sign(2, (x + 10.0, middle + 10.0), 8.0, host.color(), !viewer.calm, ALL);
        } else if mine().any(|chat| chat.unread) {
            ui.fill([x + 7.0, middle + 7.0, x + 13.0, middle + 13.0], 1.0, SIGNAL, ALL);
        }
        if over && !shown {
            told = Some((host, x));
        }
    }
    if let Some((host, x)) = told {
        tip(ui, &format!("Design with {}   ⌘L", host.name()), x, middle, w);
    }
}

/// The room that says how many tabs are not shown on one side takes.
const MORE: f32 = 36.0;

/// How many tabs there are further on: a click goes to the next of them.
fn others(ui: &mut Paper, count: usize, x: f32, middle: f32, action: Action) {
    let rect = [x, middle - 14.0, x + MORE - 4.0, middle + 14.0];
    if ui.hovered(rect) {
        ui.fill(rect, INNER, RAISED, ALL);
    }
    let text = format!("+{count}");
    let took = ui.value_width(&text, 11.0).min(MORE - 6.0);
    ui.value(&text, x + (MORE - 4.0 - took) / 2.0, middle, 11.0, DIM, took + 1.0, ALL);
    ui.hit(rect, action);
}

/// The tabs that fit in `space` with the one at `on` among them, all if they do.
fn around(widths: &[f32], on: usize, space: f32) -> std::ops::Range<usize> {
    let takes = |run: &std::ops::Range<usize>| widths[run.clone()].iter().map(|width| width + 4.0).sum::<f32>();
    let all = 0..widths.len();
    if widths.is_empty() || takes(&all) <= space {
        return all;
    }
    let on = on.min(widths.len() - 1);
    let mut run = on..on + 1;
    loop {
        let (left, right) = (run.start.saturating_sub(1)..run.end, run.start..(run.end + 1).min(widths.len()));
        // The side with fewer of them grows first, so that the one shown stays in the middle.
        let sides = if on - run.start < run.end - on { [left, right] } else { [right, left] };
        match sides.into_iter().find(|wider| *wider != run && takes(wider) + MORE * 2.0 <= space) {
            Some(wider) => run = wider,
            None => return run,
        }
    }
}

/// What something in the bar is, under it.
pub fn tip(ui: &mut Paper, text: &str, x: f32, middle: f32, w: f32) {
    let wide = ui.width(text, 12.5, false).min(w - 48.0) + 25.0;
    let left = (x - wide / 2.0).min(w - wide - 12.0);
    ui.float([left, middle + 20.0, left + wide, middle + 48.0]);
    ui.text(text, left + 12.0, middle + 34.0, 12.5, false, TEXT, wide - 24.0, ALL);
}

/// The box on an empty page where an agent's first layer is about to be, if there is room.
pub fn easel(viewer: &Viewer) -> Option<Box4> {
    let (w, h) = (viewer.view().width() as f32, viewer.size.1 as f32);
    let side = (h - 440.0).min(w - 80.0).clamp(0.0, 460.0);
    let (left, top) = ((w - side) / 2.0, (h - side) / 2.0 - 40.0);
    (side > 100.0).then_some([left, top, left + side, top + side])
}

/// A page with nothing on it says so, and where there is something.
fn empty(viewer: &Viewer, doc: &Doc, ui: &mut Paper, w: f32, h: f32) {
    let busy = |at: usize| on(&viewer.crew, &doc.path).any(|agent| Some(agent.page) == doc.page_guid(at));
    let other = doc.pages.iter().map(|(at, name)| (busy(*at), doc.count(*at), *at, name)).filter(|(_, count, ..)| *count > 0).max_by_key(|&(busy, count, ..)| (busy, count));
    let here = viewer.arriving().map(|(_, agent)| agent);
    // Under the box and the agent's tag, which the marks draw.
    let y = here.and_then(|_| easel(viewer)).map_or(h / 2.0 - 20.0, |easel| easel[3] + 80.0);
    let mut middle = |text: &str, y: f32, size: f32, bold: bool, color| {
        let took = ui.width(text, size, bold).min(w - 32.0);
        ui.text(text, (w - took) / 2.0, y, size, bold, color, took + 1.0, ALL);
    };
    match (here, &other) {
        (Some(agent), _) => middle(&format!("{}. The first layer lands here", agent.status().text), y + 8.0, 16.0, false, DIM),
        (None, Some(_)) => middle("This page is empty", y - 14.0, 24.0, true, TEXT),
        (None, None) => middle("An empty canvas", y - 14.0, 24.0, true, TEXT),
    }
    let Some((_, count, at, name)) = other else {
        if here.is_some() {
            return;
        }
        middle("Tell your agent what to design. You see it here as it draws", y + 18.0, 14.0, false, DIM);
        // It says so where the person looks.
        let copied = viewer.toast.as_ref().is_some_and(|(text, _)| text == COPIED);
        let prompt = if copied { "Copied. Paste it to your agent" } else { "Copy a prompt for your agent" };
        return primary(ui, if copied { Icon::Check } else { Icon::Copy }, prompt, (w / 2.0, y + 62.0), copied, Action::CopyPrompt);
    };
    if here.is_some() {
        return primary(ui, Icon::Pages, &format!("See {name}"), (w / 2.0, y + 46.0), false, Action::Page(at));
    }
    middle(&format!("There {} in {name}", if count == 1 { "is 1 design".to_owned() } else { format!("are {count} designs") }), y + 18.0, 14.0, false, DIM);
    primary(ui, Icon::Pages, &format!("See {name}"), (w / 2.0, y + 62.0), false, Action::Page(at));
}

/// The one button there is to press, centered on a point.
fn primary(ui: &mut Paper, icon: Icon, text: &str, (x, middle): (f32, f32), done: bool, action: Action) {
    let took = ui.width(text, 13.0, true).min(260.0) + 51.0;
    let rect = [x - took / 2.0, middle - 18.0, x + took / 2.0, middle + 18.0];
    ui.fill(rect, INNER, if done || ui.hovered(rect) { SIGNAL } else { BONE }, ALL);
    ui.icon(icon, (rect[0] + 21.0, middle), 14.0, INK, ALL);
    ui.text(text, rect[0] + 37.0, middle, 13.0, true, INK, 261.0, ALL);
    ui.hit(rect, action);
}

/// Who is at work, in the corner that starts at `from`: a click goes there.
fn crew(viewer: &Viewer, ui: &mut Paper, from: f32, w: f32, middle: f32) {
    const STEP: f32 = 24.0;
    let most = (((w - 60.0 - from) / STEP) as usize).clamp(1, 8);
    let mut x = w - 28.0;
    if viewer.active.is_none() && !viewer.crew.is_empty() {
        // The pencil reaches this corner.
        let wide = viewer.crew.len().min(most) as f32 * STEP;
        ui.fill([x + STEP / 2.0 - wide - 3.0, middle - 15.0, x + STEP / 2.0 + 3.0, middle + 15.0], INNER, GROUND, ALL);
    }
    let mut told = None;
    for (at, agent) in viewer.crew.iter().enumerate().rev().take(most) {
        let rect = [x - STEP / 2.0, middle - 14.0, x + STEP / 2.0, middle + 14.0];
        if ui.hovered(rect) {
            told = Some((x, agent));
        }
        ui.sign(agent.marks(), (x, middle), 18.0, if agent.quiet() { faded(agent.color(), 0.6) } else { agent.color() }, agent.busy() && !viewer.calm, ALL);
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

/// The room the signs of a file's agents take in its tab.
fn signs(viewer: &Viewer, file: &Path, most: usize) -> f32 {
    match on(&viewer.crew, file).count().min(most) {
        0 => 0.0,
        count => count as f32 * 15.0 + 5.0,
    }
}

/// The room what is over the strip takes.
pub fn stacked(viewer: &Viewer) -> f32 {
    let noted = viewer.doc().is_some_and(|doc| away(viewer, doc).is_some());
    match (noted, viewer.marks().next().is_some()) {
        (false, false) => 0.0,
        (true, false) => away::ROOM,
        (false, true) => 60.0,
        (true, true) => away::ROOM * 2.0,
    }
}

/// The controls of a file, all of them: its pages, its components, search and zoom.
fn strip(viewer: &Viewer, doc: &Doc, ui: &mut Paper, w: f32, h: f32) {
    let page = doc.pages.iter().find(|(at, _)| *at == doc.at).map_or("", |(_, name)| name.as_str());
    let count = match doc.components.len() {
        1 => "1 component".to_owned(),
        count => format!("{count} components"),
    };
    let zoom = format!("{:.0}%", viewer.camera().zoom * 100.0);
    let mut tools = vec![
        (Icon::Pages, page, Action::Find(Scope::Pages)),
        (Icon::Component, count.as_str(), Action::Find(Scope::Components)),
        (Icon::Search, "Search", Action::Find(Scope::All)),
    ];
    if on(&viewer.crew, &doc.path).next().is_some() {
        tools.push((Icon::Cursor, if viewer.along { "Following" } else { "Follow" }, Action::Follow));
    }
    if !viewer.options.groups.is_empty() {
        tools.push((Icon::Variants, "Variants", Action::Variants));
    }
    // Online is for whoever has a server; without one nothing speaks of it.
    if let Some(online) = viewer.online.as_ref().filter(|online| online.served || online.link(&doc.path).is_some()) {
        let standing = online.standing(&doc.path);
        tools.push((Icon::Cloud, standing.label(), Action::Push));
        if online.link(&doc.path).is_some() {
            tools.push((Icon::Share, "Share", Action::Share));
        }
    }
    // The zoom's number changes on every frame of a pinch; its place does not.
    let number = 48.0;
    // In a narrow window the names of the page and the rest give up what they can.
    let fixed = number + 72.0 + 8.0;
    let mut widths: Vec<f32> = tools.iter().map(|(_, text, _)| tool_width(ui, text).min(210.0)).collect();
    // First the words that their icons say as well.
    for plain in [Icon::Share, Icon::Search, Icon::Variants, Icon::Cloud, Icon::Cursor] {
        if widths.iter().sum::<f32>() > w - 24.0 - fixed
            && let Some(at) = tools.iter().position(|(icon, ..)| *icon == plain)
        {
            widths[at] = 36.0;
        }
    }
    let room = ((w - 24.0 - fixed) / widths.iter().sum::<f32>()).min(1.0);
    let widths: Vec<f32> = widths.iter().map(|width| width * room).collect();
    let total = widths.iter().sum::<f32>() + fixed;
    let (left, top) = (ui.whole((w - total) / 2.0), h - 64.0);
    let rect = [left, top, left + total, top + 40.0];
    ui.float(rect);
    ui.hit(rect, Action::Nothing);
    let middle = top + 20.0;
    let mut x = left + 4.0;
    let away = away(viewer, doc);
    // The way to the components leads there when that is what is worked on.
    let leads = if away.as_ref().is_some_and(|away| away.parts) { Icon::Component } else { Icon::Pages };
    let mut lead = rect;
    for ((icon, text, action), width) in tools.into_iter().zip(widths) {
        if icon == leads {
            lead = [x, top + 4.0, x + width, top + 36.0];
        }
        let color = match icon {
            Icon::Cursor if viewer.along => SIGNAL,
            Icon::Variants if !viewer.optional() => DIM,
            Icon::Cloud if text == Standing::Live.label() => SIGNAL,
            Icon::Cloud if text == Standing::Trouble.label() => WRONG,
            _ => TEXT,
        };
        tool(ui, icon, text, (x, middle), width, color, action);
        x += width;
    }
    for (icon, wide, action) in [(Some(Icon::Minus), 36.0, Action::ZoomOut), (None, number, Action::ZoomFit), (Some(Icon::Plus), 36.0, Action::ZoomIn)] {
        let area = [x, top + 4.0, x + wide, top + 36.0];
        if ui.hovered(area) {
            ui.fill(area, INNER, OVER, ALL);
        }
        if let Some(icon) = icon {
            ui.icon(icon, (x + wide / 2.0, middle), 14.0, DIM, ALL);
        } else {
            let took = ui.value_width(&zoom, 11.0);
            ui.value(&zoom, x + (wide - took) / 2.0, middle, 11.0, TEXT, wide, ALL);
        }
        ui.hit(area, action);
        x += wide;
    }
    if let Some(away) = &away {
        away::draw(viewer, away, ui, lead, w);
    }
    handed(viewer, ui, w, top - if away.is_some() { away::ROOM + 8.0 } else { 24.0 });
}

/// What is highlighted, over the strip: how many layers, the command that tells an agent, and the
/// way to let go of them.
fn handed(viewer: &Viewer, ui: &mut Paper, w: f32, bottom: f32) {
    let count = viewer.marks().count();
    if count == 0 {
        return;
    }
    const COMMAND: &str = "fastpencil highlighted";
    let says = if count == 1 { "1 layer handed to your agents".to_owned() } else { format!("{count} layers handed to your agents") };
    let (said, told, clear) = (ui.width(&says, 13.0, true), ui.value_width(COMMAND, 11.0), ui.width("Clear", 12.5, true) + 24.0);
    let total = 14.0 + 14.0 + 12.0 + said + 12.0 + told + 12.0 + clear + 4.0;
    let (left, middle) = (ui.whole((w - total) / 2.0), bottom - 20.0);
    let rect = [left, bottom - 40.0, left + total, bottom];
    ui.fill(rect, ROUND, SIGNAL, ALL);
    ui.hit(rect, Action::Highlighted);
    ui.icon(Icon::Mark, (left + 21.0, middle), 14.0, INK, ALL);
    ui.text(&says, left + 40.0, middle, 13.0, true, INK, said + 1.0, ALL);
    ui.value(COMMAND, left + 52.0 + said, middle, 11.0, PALE_INK, told + 1.0, ALL);
    let button = [rect[2] - 4.0 - clear, rect[1] + 4.0, rect[2] - 4.0, bottom - 4.0];
    ui.fill(button, INNER, if ui.hovered(button) { OVER } else { INK }, ALL);
    ui.text("Clear", button[0] + 12.0, middle, 12.5, true, TEXT, clear, ALL);
    ui.hit(button, Action::ClearHighlights);
}

/// The page as points while something is searched, but for the layer the search is at.
fn screened(viewer: &Viewer, palette: &Palette, ui: &mut Paper, w: f32, h: f32) {
    let all = [0.0, 0.0, w, h];
    let found = viewer.doc().and_then(|doc| Some(viewer.to_screen(crate::doc::bounds(&doc.page, doc.place(palette.found()?)?))));
    let found = found.map(|rect| corners(rect.intersect(viewer.view()))).filter(|rect| rect[2] > rect[0] && rect[3] > rect[1]);
    let points = Marks { kind: 0, done: 0.0, down: false, runs: false, least: 0.0, hides: 1.0 };
    for part in without(all, found.as_slice()) {
        let clip = ui.clip(part, 0.0);
        ui.marks(all, points, BONE, clip);
    }
    if let Some([x0, y0, x1, y1]) = found {
        ui.ring([x0 - 3.0, y0 - 3.0, x1 + 3.0, y1 + 3.0], 0.0, 1.5, BONE, ALL);
    }
}

fn palette(viewer: &Viewer, ui: &mut Paper, w: f32, h: f32) {
    let Some(palette) = &viewer.palette else { return };
    screened(viewer, palette, ui, w, h);
    let [text_x, text_y, text_end, _] = viewer.palette_input();
    let (x, y) = (text_x - 48.0, text_y - 23.0);
    // As many as a low window has room for.
    let most = (((h - y - 68.0 - 6.0 - 12.0) / 42.0) as usize).clamp(1, ROWS);
    let rows = palette.shown.len().clamp(1, most);
    let rect = [x, y, x + 580.0, y + 68.0 + rows as f32 * 42.0 - 2.0 + 8.0];
    ui.float(rect);
    ui.hit(rect, Action::Nothing);
    let middle = y + 34.0;
    ui.icon(Icon::Search, (x + 29.0, middle), 14.0, DIM, ALL);
    // The text itself is drawn here: the text view over it only takes the keys.
    let caret = palette.caret(|text| ui.width(text, 18.0, false));
    let away = (caret - (text_end - text_x - 12.0)).max(0.0);
    let field = ui.clip([text_x - 1.0, y, text_end, y + 60.0], 0.0);
    if palette.query.is_empty() {
        ui.text(palette.hint, text_x + 14.0, middle, 18.0, false, FAINT, text_end - text_x - 14.0, field);
    }
    ui.text(&palette.query, text_x - away, middle, 18.0, false, TEXT, f32::MAX, field);
    let caret = ui.whole(text_x - away + caret + if palette.query.is_empty() { 0.0 } else { 2.0 });
    ui.fill([caret, middle - 9.0, caret + 9.0, middle + 9.0], 0.0, SIGNAL, field);
    if palette.shown.is_empty() {
        ui.text(palette.nothing(), x + 22.0, y + 88.0, 13.5, false, DIM, 536.0, ALL);
    }
    for (line, (row, choice)) in palette.rows(most).enumerate() {
        let top = y + 68.0 + line as f32 * 42.0;
        let area = [x + 8.0, top, rect[2] - 8.0, top + 40.0];
        let here = row == palette.at;
        if here || ui.hovered(area) {
            ui.fill(area, INNER, if here { BONE } else { RAISED }, ALL);
        }
        let (ink, pale) = if here { (INK, PALE_INK) } else { (TEXT, DIM) };
        let middle = top + 20.0;
        ui.icon(choice.icon, (x + 29.0, middle), 14.0, ink, ALL);
        let took = ui.value_width(&choice.detail, 11.0).min(200.0);
        ui.text(&choice.title, x + 48.0, middle, 13.5, here, ink, 580.0 - 48.0 - took - 38.0, ALL);
        ui.value(&choice.detail, rect[2] - 22.0 - took, middle, 11.0, pale, 201.0, ALL);
        ui.hit(area, Action::PaletteRow(row));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_that_do_not_fit_give_way_around_the_one_shown() {
        assert_eq!(around(&[], 0, 100.0), 0..0);
        assert_eq!(around(&[100.0; 3], 1, 400.0), 0..3);
        for on in 0..20 {
            let run = around(&[44.0; 20], on, 500.0);
            assert!(run.contains(&on) && run.len() == 8, "{on}: {run:?}");
        }
        // One that is wider than the window is there all the same.
        assert_eq!(around(&[44.0, 220.0, 44.0], 1, 100.0), 1..2);
    }
}
