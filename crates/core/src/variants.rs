//! Variants: several versions of one layer in the same place, one of them shown. Each is a layer
//! like any other, and those that are not shown are hidden, so a file reads the same elsewhere.

use crate::page::{Kind, NONE, Page};

/// The key a layer keeps its [`Mark`] under.
pub const KEY: &str = "variant";

/// What makes a layer one of the versions of something.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mark {
    /// What the versions are of. Those of one title in one parent are a group.
    pub title: String,
    /// What this one is called.
    pub option: String,
    /// A few words beside it, as "Recommended".
    pub note: String,
}

impl Mark {
    pub fn read(text: &str) -> Option<Self> {
        let mut parts = text.split('\t').map(str::to_owned);
        let mark = Self { title: parts.next()?, option: parts.next()?, note: parts.next().unwrap_or_default() };
        (!mark.option.is_empty()).then_some(mark)
    }

    pub fn save(&self) -> String {
        format!("{}\t{}\t{}", self.title, self.option, self.note)
    }
}

/// One version, where it is on its page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub node: u32,
    pub guid: u64,
    pub option: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    /// The layer they are in, or `NONE` for the page.
    pub parent: u32,
    /// Two or more, in the order they were made.
    pub choices: Vec<Choice>,
    /// Which of them is seen.
    pub shown: usize,
}

impl Group {
    pub fn now(&self) -> &Choice {
        &self.choices[self.shown]
    }

    /// The version that many places after the one shown, around the end.
    pub fn step(&self, by: isize) -> usize {
        (self.shown as isize + by).rem_euclid(self.choices.len() as isize) as usize
    }
}

/// The groups of a page, in the order their layers come. What a copy shows is its component's.
pub fn groups(page: &Page) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut seen: Vec<Option<usize>> = Vec::new();
    for (at, node) in page.nodes.iter().enumerate().filter(|(_, node)| !node.inside) {
        let Some(mark) = &node.variant else { continue };
        let choice = Choice { node: at as u32, guid: node.guid, option: mark.option.clone(), note: mark.note.clone() };
        let known = groups.iter().position(|group| group.parent == node.parent && group.title == mark.title);
        let group = known.unwrap_or_else(|| {
            groups.push(Group { title: mark.title.clone(), parent: node.parent, choices: Vec::new(), shown: 0 });
            seen.push(None);
            groups.len() - 1
        });
        if node.visible && seen[group].is_none() {
            seen[group] = Some(groups[group].choices.len());
        }
        groups[group].choices.push(choice);
    }
    for (group, seen) in groups.iter_mut().zip(seen) {
        group.shown = seen.unwrap_or(0);
    }
    groups.retain(|group| group.choices.len() > 1);
    groups
}

/// Where a group is, for a person to read: the layers around it.
pub fn place(page: &Page, group: &Group) -> String {
    if group.parent == NONE { page.name.clone() } else { format!("{}/{}", page.name, page.path(group.parent)) }
}

/// Whether a layer can have versions. A component is one thing everywhere: its copies can.
pub fn can(kind: Kind) -> bool {
    !matches!(kind, Kind::Component | Kind::ComponentSet)
}
