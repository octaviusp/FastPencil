//! The variants of the page shown, and the person's picks among them. A pick is an edit like
//! those of an agent: it goes to the file, and what shows is what comes back.

use std::path::PathBuf;
use std::time::Instant;

use fastpencil_core::variants::{self, Group};

use super::Viewer;

/// The view is this wide at least for the list to show by itself.
const ROOMY: f64 = 860.0;

/// What a group is known by in any version of its design: its title, and the layer it is in.
type Known = (String, Option<u64>);

struct Going {
    file: PathBuf,
    group: Known,
    to: u64,
    /// Picked while that was on its way.
    next: Option<u64>,
}

#[derive(Default)]
pub struct Options {
    /// The groups of the page shown, as it is now.
    pub groups: Vec<Group>,
    /// Whether the person asked for the list or against it.
    asked: Option<bool>,
    /// The group the arrows change.
    at: Option<Known>,
    going: Option<Going>,
    /// When the last pick was made.
    since: Option<Instant>,
}

impl Viewer {
    fn known(&self, group: &Group) -> Known {
        let parent = self.doc().and_then(|doc| doc.page.nodes.get(group.parent as usize)).map(|node| node.guid);
        (group.title.clone(), parent)
    }

    /// Finds the variants of the page shown.
    pub(super) fn sort_options(&mut self) {
        self.options.groups = self.doc().map(|doc| variants::groups(&doc.page)).unwrap_or_default();
    }

    /// Whether the list of variants is there.
    pub fn optional(&self) -> bool {
        !self.options.groups.is_empty() && self.playing.is_none() && self.options.asked.unwrap_or(self.view().width() >= ROOMY)
    }

    pub(super) fn show_options(&mut self) {
        if self.options.groups.is_empty() {
            return self.say("No variants on this page yet: ask your agent for some");
        }
        self.options.asked = Some(!self.optional());
        self.refit();
    }

    /// The group the arrows change: the last one touched, or the first.
    pub fn option_group(&self) -> usize {
        let at = self.options.at.as_ref();
        self.options.groups.iter().position(|group| at == Some(&self.known(group))).unwrap_or(0)
    }

    /// Which version of a group shows or, picked a moment ago, is about to.
    pub fn option_shown(&self, group: usize) -> usize {
        let group = &self.options.groups[group];
        let going = self.options.going.as_ref().filter(|going| self.doc().is_some_and(|doc| doc.path == going.file) && going.group == self.known(group));
        going.and_then(|going| group.choices.iter().position(|choice| choice.guid == going.next.unwrap_or(going.to))).unwrap_or(group.shown)
    }

    pub(super) fn step_option(&mut self, by: isize) {
        let group = self.option_group();
        let Some(count) = self.options.groups.get(group).map(|group| group.choices.len()) else { return };
        let to = (self.option_shown(group) as isize + by).rem_euclid(count as isize) as usize;
        self.pick_option(group, to);
    }

    /// Goes to the next group, for the arrows to change.
    pub(super) fn next_group(&mut self) {
        let next = (self.option_group() + 1) % self.options.groups.len().max(1);
        self.options.at = self.options.groups.get(next).map(|group| self.known(group));
    }

    pub(super) fn pick_option(&mut self, group: usize, choice: usize) {
        // The list may be of a moment ago, before an agent removed some.
        let Some((known, to)) = self.options.groups.get(group).and_then(|group| Some((self.known(group), group.choices.get(choice)?.guid))) else { return };
        let shown = self.option_shown(group);
        self.options.at = Some(known.clone());
        if shown == choice {
            return;
        }
        self.options.since = Some(Instant::now());
        let Some(doc) = self.doc() else { return };
        if doc.gone {
            return self.fail("This file is gone from the disk");
        }
        let (file, from) = (doc.path.clone(), self.options.groups[group].now().guid);
        match &mut self.options.going {
            Some(going) if going.to != 0 && going.file == file && going.group == known => going.next = Some(to),
            // Another group's is on its way: this one waits for no answer of its own.
            Some(going) if going.to != 0 => self.intake.pick(&file, from, to),
            going => {
                *going = Some(Going { file: file.clone(), group: known, to, next: None });
                self.intake.pick(&file, from, to);
            }
        }
    }

    /// How long ago the last pick was, in seconds.
    pub fn option_age(&self) -> f32 {
        self.options.since.map_or(f32::MAX, |since| since.elapsed().as_secs_f32())
    }

    /// Hears that a pick is in its file, or is not.
    pub(super) fn option_picked(&mut self, to: u64, well: bool) {
        let Some(going) = self.options.going.take_if(|going| going.to == to) else { return };
        if let Some(next) = going.next.filter(|&next| well && next != to) {
            self.intake.pick(&going.file, to, next);
            self.options.going = Some(Going { to: next, next: None, ..going });
        } else if well {
            // It stays told until the version that shows it is here.
            self.options.going = Some(Going { to: 0, next: Some(to), ..going });
        }
    }

    /// Lets go of a pick that the page shows by now.
    pub(super) fn option_landed(&mut self) {
        let there = |going: &mut Going| going.to == 0;
        self.options.going.take_if(there);
    }
}
