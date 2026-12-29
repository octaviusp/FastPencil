//! `vary` and `pick`: versions of a layer in the same place, and which one is shown.

use super::find::Layer;
use super::{Run, Word, fail};
use crate::edit::Target;
use crate::kiwi::Val;
use crate::page;
use crate::select;
use crate::variants::{self, KEY, Mark};
use crate::Result;

/// The words of a mark: one line each, and short enough to read in a list.
fn words(key: &str, value: &str) -> Result<String> {
    let value = value.trim();
    if value.chars().any(char::is_control) || value.chars().count() > 80 {
        return fail(format!("{key} is one line of 80 characters at most"));
    }
    Ok(value.to_owned())
}

impl Run<'_, '_> {
    fn mark(&self, guid: u64) -> Result<Option<Mark>> {
        Ok(page::kept(&self.edit.now(guid)?, KEY).and_then(Mark::read))
    }

    /// The versions beside a layer, itself included, in order.
    fn versions(&self, guid: u64, title: &str) -> Result<Vec<(u64, Mark)>> {
        let index = &self.edit.file.doc.index;
        let parent = index.find(guid).map(|record| index.records[record].parent);
        let siblings = parent.and_then(|parent| index.find(parent)).map(|record| index.children(record)).unwrap_or_default();
        let mut found = Vec::new();
        for guid in siblings.iter().map(|&child| index.records[child].guid) {
            found.extend(self.mark(guid)?.filter(|mark| mark.title == title).map(|mark| (guid, mark)));
        }
        Ok(found)
    }

    fn show_only(&mut self, versions: &[(u64, Mark)], shown: u64) -> Result<()> {
        for &(guid, _) in versions {
            let visible = self.edit.now(guid)?.visible() != Some(false);
            if visible != (guid == shown) {
                self.edit.set(&Target::from(guid), vec![("visible", Some(Val::Bool(guid == shown)))]);
                self.edit.touch(guid);
            }
        }
        Ok(())
    }

    /// `vary <node> "<option>" [title=] [note=] [now=] key=value ...`: a copy in the same place, which is
    /// shown instead. Without an option it changes the words of the one there is.
    pub(super) fn vary(&mut self, node: &str, option: Option<&str>, pairs: &[&Word]) -> Result<()> {
        self.slant()?;
        if self.edit.pending() {
            self.write()?;
        }
        let layer = self.inner(node)?;
        if !variants::can(layer.kind) {
            return fail(format!("{node} is a component, one thing wherever it is used: vary a copy of it, or the frame around one"));
        }
        let (own, plain): (Vec<&Word>, Vec<&Word>) = pairs.iter().partition(|word| !word.prop && matches!(word.key.as_deref(), Some("title" | "note" | "now")));
        let given = |key: &str| own.iter().find(|word| word.key.as_deref() == Some(key)).map(|word| words(key, &word.value)).transpose();
        let (title, note, now) = (given("title")?, given("note")?, given("now")?);
        let from = layer.target.guid;
        let known = self.mark(from)?;
        if option.is_none() && known.is_none() {
            return fail(format!("{node} has no variants yet: name the new one, as vary \"{node}\" \"Longer title\""));
        }
        if option.is_none() && !plain.is_empty() {
            return fail(format!("vary {node} without a new variant changes only title, note and now: use set for the rest"));
        }
        let mut first = known.clone().unwrap_or(Mark { title: self.name(&layer.target)?.replace(char::is_control, " "), option: "Now".into(), note: String::new() });
        let mut versions = self.versions(from, &first.title)?;
        if let Some(now) = now.filter(|now| !now.is_empty()) {
            if versions.iter().any(|(guid, mark)| *guid != from && select::fold(&mark.option) == select::fold(&now)) {
                return fail(format!("there is a variant \"{now}\" already"));
            }
            first.option = now;
        }
        if option.is_none()
            && let Some(note) = &note
        {
            first.note.clone_from(note);
        }
        let titled = title.unwrap_or_else(|| first.title.clone());
        if titled != first.title && !self.versions(from, &titled)?.is_empty() {
            return fail(format!("there are variants called \"{titled}\" here already"));
        }
        first.title.clone_from(&titled);
        // All of a group say its title.
        versions.retain(|(guid, _)| *guid != from);
        versions.push((from, first.clone()));
        for (guid, mark) in &mut versions {
            mark.title.clone_from(&titled);
            self.write_mark(*guid, Some(mark))?;
        }
        let Some(option) = option else {
            let name = self.name(&layer.target)?;
            self.done("set", from, name);
            return Ok(());
        };
        let option = words("a variant's name", option)?;
        if option.is_empty() {
            return fail("a variant needs a name: vary \"Hero\" \"Longer title\"");
        }
        if versions.iter().any(|(_, mark)| select::fold(&mark.option) == select::fold(&option)) {
            return fail(format!("there is a variant \"{option}\" already: change it with set, or name this one differently"));
        }
        self.write()?;
        // After the last of them, so that they stay in the order they were made.
        let last = self.versions(from, &titled)?.last().map(|(guid, _)| *guid);
        let copy = self.edit.duplicate(from)?;
        if let Some(parent) = self.edit.now(from)?.parent_index().map(|index| index.guid.packed()) {
            let place = self.edit.place(parent, last);
            self.edit.set(&Target::from(copy), vec![("parentIndex", Some(place))]);
        }
        let mark = Mark { title: titled.clone(), option: option.clone(), note: note.unwrap_or_default() };
        self.write_mark(copy, Some(&mark))?;
        self.edit.set(&Target::from(copy), vec![("name", Some(Val::Str(format!("{titled}: {option}"))))]);
        let copied = Layer { target: copy.into(), ..layer };
        self.apply(&copied, &plain, false)?;
        versions.push((copy, mark));
        self.show_only(&versions, copy)?;
        let name = self.name(&copied.target)?;
        self.done("vary", copy, name);
        Ok(())
    }

    /// `pick <node> ["<option>"]`: shows one version, by any of its group and its name, or itself.
    pub(super) fn pick(&mut self, node: &str, option: Option<&str>) -> Result<()> {
        self.settled()?;
        let layer = self.inner(node)?;
        let from = layer.target.guid;
        let Some(mark) = self.mark(from)? else {
            return fail(format!("{node} has no variants: fastpencil variants lists those there are"));
        };
        let versions = self.versions(from, &mark.title)?;
        let shown = match option {
            None => from,
            Some(option) => match versions.iter().find(|(_, mark)| select::fold(&mark.option) == select::fold(option)) {
                Some((guid, _)) => *guid,
                None => return Err(select::unknown("variant", option, versions.iter().map(|(_, mark)| mark.option.as_str()))),
            },
        };
        self.show_only(&versions, shown)?;
        let name = self.name(&shown.into())?;
        self.done("pick", shown, name);
        Ok(())
    }

    /// Before a version goes: the first of those left is shown in its place, if it was.
    pub(super) fn leave(&mut self, guid: u64) -> Result<()> {
        let Some(mark) = self.mark(guid)? else { return Ok(()) };
        let mut left = self.versions(guid, &mark.title)?;
        left.retain(|(other, _)| *other != guid);
        let mut seen = false;
        for (other, _) in &left {
            seen |= self.edit.now(*other)?.visible() != Some(false);
        }
        match left.first() {
            Some(&(next, _)) if !seen => self.show_only(&left, next),
            _ => Ok(()),
        }
    }

    /// A version taken elsewhere is a layer of its own there: seen, and a version of nothing.
    pub(super) fn part(&mut self, guid: u64) -> Result<()> {
        if self.mark(guid)?.is_none() {
            return Ok(());
        }
        self.settled()?;
        self.leave(guid)?;
        self.write_mark(guid, None)?;
        self.edit.set(&Target::from(guid), vec![("visible", Some(Val::Bool(true)))]);
        Ok(())
    }

    /// Says what version a layer is, or that it is none.
    pub(super) fn write_mark(&mut self, guid: u64, mark: Option<&Mark>) -> Result<()> {
        let layer = self.record(guid)?;
        if mark.is_none() && self.mark(guid)?.is_none() {
            return Ok(());
        }
        self.keep(&layer, &[(KEY, mark.map(Mark::save))])
    }
}
