//! What a person does to a design from the window: things dropped and pasted on the canvas, and
//! layers highlighted for an agent.

use std::path::{Path, PathBuf};
use std::time::Instant;

use fastpencil_core::{edit, highlight, select};
use kurbo::{Point, Vec2};

use super::{Action, Mods, Viewer, hit};
use crate::carry::{self, Carry, Phase};
use crate::doc::modified;
use crate::intake::{Done, Item, MOST, News, Source};

/// A highlighted layer of the page shown.
pub struct Light {
    pub node: u32,
    /// Its place in the list, by which a script can call it.
    pub number: usize,
    /// When it was, if somebody saw it.
    pub since: Option<Instant>,
}

/// How long the lights run around what is highlighted when nobody moves anything.
const AWAKE: std::time::Duration = std::time::Duration::from_secs(20);
/// How many things done here ⌘Z can take back.
const BACK: usize = 50;

fn is_design(path: &Path) -> bool {
    path.is_dir() || path.extension().is_some_and(|end| end.eq_ignore_ascii_case("fig"))
}

impl Viewer {
    /// Something is held over the window: whether it can be let go there.
    pub fn held(&mut self, items: Vec<Item>, x: f64, y: f64, mods: Mods) -> bool {
        // It goes on the page, which a board that plays covers.
        self.quit();
        self.mouse = (x, y);
        if self.over_panel(x, y) {
            // There it is something to show the agent.
            self.away();
            return true;
        }
        let pointer = Point::new(x, y);
        if let Some(at) = self.carries.iter().position(|carry| carry.phase == Phase::Held) {
            let aimed = self.doc().map(|doc| carry::aim(doc, self.to_page(x, y), mods.option));
            aimed.into_iter().for_each(|aimed| self.carries[at].aim(aimed, pointer));
            (self.stale, self.hover) = (true, None);
            return true;
        }
        if items.is_empty() || items.len() > MOST {
            return false;
        }
        let design = |item: &Item| matches!(&item[..], [Source::File(path), ..] if is_design(path));
        if items.iter().any(design) {
            return true;
        }
        let Some(doc) = self.doc().filter(|doc| !doc.gone) else { return true };
        let aimed = carry::aim(doc, self.to_page(x, y), mods.option);
        let carry = Carry::new(self.count(), doc.path.clone(), doc.page.guid, items, aimed, pointer);
        let carry = carry_with(carry, self);
        self.palette = None;
        self.carries.push(carry);
        self.refresh();
        true
    }

    fn count(&self) -> u64 {
        self.carries.iter().map(|carry| carry.number).max().unwrap_or(self.carried) + 1
    }

    /// What was held left the window.
    pub fn away(&mut self) {
        for carry in self.carries.iter_mut().filter(|carry| carry.phase == Phase::Held) {
            carry.turn(Phase::Left);
        }
        self.stale = true;
    }

    /// Lets go of what is held: designs open, the rest goes on the canvas.
    pub fn dropped(&mut self, items: Vec<Item>, x: f64, y: f64, mods: Mods) {
        self.held(items.clone(), x, y, mods);
        if items.is_empty() {
            return self.fail("Nothing to place: drop a picture, a video or a .fig file");
        }
        let paths = |item: &Item| if let [Source::File(path), ..] = &item[..] { Some(path.clone()) } else { None };
        if self.over_panel(x, y) {
            let files: Vec<PathBuf> = items.iter().filter_map(paths).collect();
            return if files.is_empty() { self.fail("Drop files here, or put this on the canvas") } else { self.attach(&files) };
        }
        let designs: Vec<PathBuf> = items.iter().filter_map(paths).filter(|path| is_design(path)).collect();
        if !designs.is_empty() {
            return designs.iter().for_each(|path| self.open(path));
        }
        if items.len() > MOST {
            return self.fail(format!("That is {} at once: {MOST} is the most", items.len()));
        }
        let Some(at) = self.carries.iter().position(|carry| carry.phase == Phase::Held) else {
            return self.fail(if self.doc().is_some() { "This file is gone from the disk" } else { "Open a design first, then drop it on the canvas" });
        };
        self.land(at);
    }

    /// Puts what the clipboard holds where the pointer is or, with one empty shape picked, in it.
    pub fn paste(&mut self, items: Vec<Item>) {
        if items.is_empty() {
            return self.fail("Nothing to paste: copy a picture, a video or the address of one");
        }
        if items.iter().any(|item| matches!(&item[..], [Source::File(path), ..] if is_design(path))) {
            return self.dropped(items, self.mouse.0, self.mouse.1, Mods::default());
        }
        let Some(doc) = self.doc().filter(|doc| !doc.gone) else { return self.fail("Open a design first, then paste it on the canvas") };
        let (x, y) = self.mouse;
        let free = self.clear().contains((x, y)) && hit(&self.hits, (x, y)).is_none();
        let middle = self.clear().center();
        let pointer = if free { Point::new(x, y) } else { middle };
        let aimed = match doc.selection[..] {
            [node] if items.len() == 1 && carry::fillable(doc, node) && !carry::pictured(doc, node) => carry::fills(doc, node),
            _ => carry::aim(doc, self.to_page(pointer.x, pointer.y), true),
        };
        let carry = Carry::new(self.count(), doc.path.clone(), doc.page.guid, items, aimed, pointer);
        let carry = carry_with(carry, self);
        self.carries.push(carry);
        self.land(self.carries.len() - 1);
    }

    fn land(&mut self, at: usize) {
        let carry = &mut self.carries[at];
        // A shape takes one: of several the rest would be lost.
        if carry.place.fills && carry.items.len() > 1 {
            let (file, pointer) = (carry.file.clone(), carry.pointer);
            let point = self.to_page(pointer.x, pointer.y);
            if let Some(aimed) = self.docs.iter().find(|doc| doc.path == file).map(|doc| carry::aim(doc, point, true)) {
                self.carries[at].aim(aimed, pointer);
            }
        }
        let carry = &mut self.carries[at];
        carry.turn(Phase::Landing);
        self.intake.put(carry.number, &carry.file, &carry.place, &carry.items);
        self.refresh();
    }

    /// Keeps what was done, to take it back.
    fn keep(&mut self, done: Done) {
        self.done.push(done);
        if self.done.len() > BACK {
            self.done.remove(0);
        }
    }

    /// Whether what is picked is under a point of the page, on top or in what is.
    pub(super) fn grabs(&self, point: Point) -> bool {
        let Some(doc) = self.doc().filter(|doc| !doc.gone) else { return false };
        let Some(top) = doc.pick(point, false) else { return false };
        let nodes = &doc.page.nodes;
        let covers = |node: u32| {
            let (layer, at) = (&nodes[node as usize], nodes[node as usize].world.inverse() * point);
            at.x >= 0.0 && at.y >= 0.0 && at.x <= layer.w.into() && at.y <= layer.h.into()
        };
        let within = |inner: u32, outer: u32| (outer..nodes[outer as usize].end).contains(&inner);
        doc.selection.iter().any(|&node| covers(node) && (within(top, node) || within(node, top)))
    }

    /// Moves what is picked along with the pointer, `by` over the page since it was pressed.
    pub(super) fn haul(&mut self, by: Vec2, first: bool) {
        let Some(at) = self.active.filter(|&at| at < self.docs.len()) else { return };
        if first {
            let why = self.docs[at].lift(&self.gpu);
            match why {
                Some(why) if self.docs[at].lift.is_some() => self.say(format!("{why}, so it stays")),
                Some(why) => self.fail(why),
                None => {}
            }
            self.let_go();
        }
        self.docs[at].carry(by);
        (self.hover, self.stale) = (None, true);
    }

    /// Leaves what is in the hand where it is by now or, not `there`, where it was.
    pub(super) fn set_down(&mut self, there: bool) {
        for doc in self.docs.iter_mut().filter(|doc| doc.lift.is_some()) {
            (self.stale, self.panels_stale) = (true, true);
            if !there {
                doc.carry(Vec2::ZERO);
            }
            let shifts = doc.set_down(&self.gpu);
            if !shifts.is_empty() {
                self.sent.push(doc.path.clone());
                self.intake.shift(&doc.path, shifts);
            }
        }
    }

    /// Whether another version of a file has to wait: what a hand moves would jump back in it.
    pub(super) fn waits(&self, at: usize) -> bool {
        self.docs[at].lift.is_some() || self.sent.contains(&self.docs[at].path)
    }

    /// Hears what became of what was dropped, pasted and taken back.
    pub(super) fn receive(&mut self) {
        for news in self.intake.take() {
            self.stale = true;
            match news {
                News::Peek(number, at, peek) => {
                    let texture = peek.pixels.and_then(|pixels| crate::images::upload(&self.gpu, &pixels));
                    if let Some(carry) = self.carries.iter_mut().find(|carry| carry.number == number) {
                        (carry.seen[at].size, carry.seen[at].texture) = (Some(peek.size), texture);
                    }
                }
                News::Moved(file, done) => {
                    if let Some(at) = self.sent.iter().position(|sent| *sent == file) {
                        self.sent.remove(at);
                    }
                    match done {
                        Ok(done) => {
                            self.changed_here(done.file());
                            self.keep(done);
                        }
                        Err(error) => {
                            // It shows where it is not: the file has the last word.
                            self.docs.iter_mut().filter(|doc| doc.path == file).for_each(|doc| doc.reread(&self.gpu));
                            self.fail(format!("Could not move it: {error}"));
                        }
                    }
                }
                News::Put(number, Ok(done)) => {
                    self.changed_here(done.file());
                    self.keep(done.clone());
                    self.landed.push((number, done));
                }
                News::Put(number, Err(error)) => {
                    self.carries.iter_mut().filter(|carry| carry.number == number).for_each(|carry| carry.turn(Phase::Refused));
                    self.fail(error);
                }
                News::Picked(to, done) => {
                    self.option_picked(to, done.is_ok());
                    match done {
                        Ok(done) => {
                            self.changed_here(done.file());
                            self.keep(done);
                        }
                        Err(error) => self.fail(format!("Could not show it: {error}")),
                    }
                    self.refresh();
                }
                News::Undone(Ok(done)) => {
                    self.changed_here(done.file());
                    self.say(match done {
                    Done::Put { layers, .. } if layers.len() > 1 => "Took them out again",
                    Done::Put { .. } => "Took it out again",
                    Done::Filled { .. } => "Put back what it had",
                    Done::Moved { .. } => "Moved back",
                    Done::Picked { .. } => "Back to the variant before",
                    });
                }
                News::Undone(Err(error)) => self.fail(format!("Could not undo: {error}")),
            }
        }
    }

    /// Picks what was put in the design once this version of it is here, and lets go of the rest.
    pub(super) fn settle_down(&mut self) {
        let mut waiting = Vec::new();
        for (number, done) in std::mem::take(&mut self.landed) {
            let Some(at) = self.docs.iter().position(|doc| doc.path == done.file()) else { continue };
            let doc = &mut self.docs[at];
            let nodes: Vec<u32> = match &done {
                Done::Put { layers, .. } => layers.iter().filter_map(|&layer| doc.place(layer)).collect(),
                Done::Filled { layer, after, .. } => doc.place(*layer).filter(|_| edit::record(&doc.file, *layer).as_ref() == Some(after)).into_iter().collect(),
                Done::Moved { .. } | Done::Picked { .. } => continue,
            };
            if nodes.is_empty() {
                // It is in the next version, unless its page is no longer shown.
                let shown = self.carries.iter().any(|carry| carry.number == number && carry.page == doc.page.guid && !carry.over());
                if shown { waiting.push((number, done)) } else { self.carries.retain(|carry| carry.number != number) }
                continue;
            }
            doc.selection = nodes;
            self.carries.iter_mut().filter(|carry| carry.number == number).for_each(|carry| carry.turn(Phase::Landed));
            self.refresh();
        }
        self.landed = waiting;
    }

    /// Whether the next version of a file brings what was just put there, already in its place.
    pub(super) fn brings(&self, file: &Path) -> bool {
        self.carries.iter().any(|carry| carry.phase == Phase::Landing && carry.file == file)
    }

    /// Takes back the last thing done from this window.
    pub(super) fn undo(&mut self) {
        let here = self.doc().map(|doc| doc.path.clone());
        match self.done.iter().rposition(|done| Some(done.file()) == here.as_deref()) {
            Some(at) => self.intake.undo(self.done.remove(at)),
            None => self.say("Nothing done here by hand to undo"),
        }
    }

    /// Reads the list of what is highlighted, if it is another than the last one read.
    pub(super) fn reread(&mut self) {
        let Some(list) = &self.list else { return };
        let now = modified(list);
        if self.listed != Some(now) {
            self.marked = highlight::read(list);
            self.listed = Some(now);
            self.relight();
        }
    }

    /// The layers highlighted in the file shown, on all of its pages.
    pub fn marks(&self) -> impl Iterator<Item = &str> {
        let path = self.doc().map(|doc| &doc.path);
        self.marked.iter().filter(move |mark| Some(&mark.file) == path).map(|mark| mark.id.as_str())
    }

    /// Finds what is highlighted on the page shown.
    pub(super) fn relight(&mut self) {
        let Some(doc) = self.doc() else { return self.lights.clear() };
        let find = |id: &str| match select::split_id(id) {
            Some(_) => select::find(std::slice::from_ref(&doc.page), id).ok().map(|(_, node)| node),
            None => doc.place(select::parse_id(id)?),
        };
        let lights = self.marks().enumerate().filter_map(|(at, id)| Some(Light { node: find(id)?, number: at + 1, since: self.lit_since.get(id).copied() })).collect();
        self.lights = lights;
        self.refresh();
    }

    /// Whether the lights around what is highlighted run: they rest when nobody is there.
    pub fn glows(&self) -> bool {
        !self.lights.is_empty() && !self.calm && (self.hand.elapsed() < AWAKE || self.lights.iter().any(|light| light.since.is_some_and(|since| since.elapsed() < AWAKE)))
    }

    /// Highlights what is picked or, when all of it is, no longer.
    pub(super) fn highlight(&mut self) {
        let (Some(doc), Some(list)) = (self.doc(), self.list.clone()) else { return };
        if doc.selection.is_empty() {
            return self.say("Click a screen or a component first, then H highlights it");
        }
        let picked: Vec<String> = doc.selection.iter().map(|&node| doc.page.address(node)).collect();
        let index = &doc.file.doc.index;
        let there = |id: &String| select::parse_id(select::holder(id)).is_some_and(|guid| index.find(guid).is_some());
        let (mut added, mut left) = (Vec::new(), 0);
        let done = highlight::change(&list, &doc.path, |ids| {
            ids.retain(there);
            if picked.iter().all(|id| ids.contains(id)) {
                return ids.retain(|id| !picked.contains(id));
            }
            added = picked.iter().filter(|id| !ids.contains(id)).cloned().collect();
            let room = highlight::MOST - ids.len().min(highlight::MOST);
            left = added.len().saturating_sub(room);
            added.truncate(room);
            ids.extend(added.iter().cloned());
        });
        match done {
            Err(error) => return self.fail(format!("Could not highlight it: {error}")),
            Ok(_) if left > 0 => self.fail(format!("{} is the most: {left} left out", highlight::MOST)),
            Ok(ids) if !added.is_empty() => self.say(match ids.len() {
                1 => "Highlighted. Tell your agent: work on what is highlighted".to_owned(),
                count => format!("{count} highlighted. Tell your agent: work on what is highlighted"),
            }),
            Ok(_) => {}
        }
        self.lit_since.extend(added.into_iter().map(|id| (id, Instant::now())));
        self.reread();
    }

    pub(super) fn darken(&mut self) {
        let (Some(doc), Some(list)) = (self.doc(), self.list.clone()) else { return };
        if let Err(error) = highlight::change(&list, &doc.path, Vec::clear) {
            return self.fail(format!("Could not clear them: {error}"));
        }
        self.lit_since.clear();
        self.reread();
    }

    /// Shows and picks what is highlighted: here or, with nothing here, on the page of the first.
    pub(super) fn meet_lights(&mut self) {
        if self.lights.is_empty() {
            let first = self.marks().next().and_then(|id| select::parse_id(select::holder(id)));
            first.into_iter().for_each(|guid| self.reveal(guid));
        }
        let nodes: Vec<u32> = self.lights.iter().map(|light| light.node).collect();
        let Some(doc) = self.doc_mut().filter(|_| !nodes.is_empty()) else { return };
        doc.selection = nodes;
        self.act(Action::ZoomSelection);
    }

    /// Whether all that is picked is highlighted.
    pub fn picked_glows(&self) -> bool {
        self.doc().is_some_and(|doc| !doc.selection.is_empty() && doc.selection.iter().all(|node| self.lights.iter().any(|light| light.node == *node)))
    }
}

/// Asks for a look at what is carried, whatever comes of it.
fn carry_with(carry: Carry, viewer: &mut Viewer) -> Carry {
    viewer.carried = carry.number;
    viewer.intake.peek(carry.number, &carry.items);
    carry
}
