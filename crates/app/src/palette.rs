//! The search: every page, component, layer and file, found by a few letters.

use fastpencil_core::page::Kind;
use fastpencil_core::select::fold;

use crate::icons::Icon;
use crate::panels::layer_icon;
use crate::viewer::{Action, Viewer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Pages,
    Components,
    /// Only the name of a workspace to make.
    Workspace,
}

pub struct Choice {
    pub title: String,
    pub detail: String,
    pub icon: Icon,
    action: Action,
    /// The title and detail as they are searched.
    folded: String,
}

pub struct Palette {
    all: Vec<Choice>,
    /// What matches, best first.
    pub shown: Vec<usize>,
    pub at: usize,
    pub hint: &'static str,
    pub query: String,
    /// Where the next letter goes, in letters of the query as UTF-16 counts them.
    pub at_letter: usize,
    /// Whether a name nothing has can become a workspace.
    makes: bool,
}

/// Rows on screen at once.
pub const ROWS: usize = 8;
const MOST: usize = 60;

fn choice(title: impl Into<String>, detail: impl Into<String>, icon: Icon, action: Action) -> Choice {
    let (title, detail) = (title.into(), detail.into());
    let folded = fold(&format!("{title} {detail}"));
    Choice { title, detail, icon, action, folded }
}

impl Palette {
    pub fn new(viewer: &Viewer, scope: Scope) -> Self {
        let hint = match scope {
            Scope::All => "Search components, layers, pages, files",
            Scope::Pages => "Go to a page",
            Scope::Components => "Go to a component",
            Scope::Workspace => "Name the new workspace",
        };
        let mut palette = Self { all: choices(viewer, scope), shown: Vec::new(), at: 0, hint, query: String::new(), at_letter: 0, makes: matches!(scope, Scope::All | Scope::Workspace) };
        palette.filter("");
        palette
    }

    pub fn filter(&mut self, query: &str) {
        query.clone_into(&mut self.query);
        self.at_letter = query.encode_utf16().count();
        let query = fold(query.trim());
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<(usize, usize)> = Vec::new();
        for (at, choice) in self.all.iter().enumerate() {
            if !words.iter().all(|word| choice.folded.contains(word)) {
                continue;
            }
            // The start of a name beats the start of a word, which beats the middle of one.
            let rank = match words.first() {
                Some(word) if choice.folded.starts_with(word) => 0,
                Some(word) if choice.folded.contains(&format!(" {word}")) => 1,
                Some(_) => 2,
                None => 0,
            };
            found.push((rank, at));
        }
        found.sort_unstable();
        self.shown = found.into_iter().take(MOST).map(|(_, at)| at).collect();
        self.all.retain(|choice| !matches!(choice.action, Action::Workspace(_)));
        let name = self.query.trim();
        if self.makes && trouble(name).is_none() {
            self.shown.push(self.all.len());
            self.all.push(choice(format!("New workspace “{name}”"), "↩", Icon::Plus, Action::Workspace(name.to_owned())));
        }
        self.at = 0;
    }

    /// What to say when there is no row to choose.
    pub fn nothing(&self) -> &'static str {
        match trouble(self.query.trim()) {
            Some(why) if self.all.is_empty() => why,
            _ => "Nothing by that name",
        }
    }

    /// How far into the query the next letter goes, as `wide` measures a text.
    pub fn caret(&self, wide: impl FnOnce(&str) -> f32) -> f32 {
        let units: Vec<u16> = self.query.encode_utf16().take(self.at_letter).collect();
        wide(&String::from_utf16_lossy(&units))
    }

    /// The layer the chosen row is about, if it is one.
    pub fn found(&self) -> Option<u64> {
        match self.all[*self.shown.get(self.at)?].action {
            Action::Reveal(guid) => Some(guid),
            _ => None,
        }
    }

    pub fn step(&mut self, down: bool) {
        let count = self.shown.len().max(1);
        self.at = (self.at + if down { 1 } else { count - 1 }) % count;
    }

    /// The rows in view, `most` at once, which follow the chosen one.
    pub fn rows(&self, most: usize) -> impl Iterator<Item = (usize, &Choice)> {
        let first = self.at.saturating_sub(most - 1);
        self.shown.iter().enumerate().skip(first).take(most).map(|(row, &at)| (row, &self.all[at]))
    }

    pub fn chosen(self) -> Option<Action> {
        let at = *self.shown.get(self.at)?;
        self.all.into_iter().nth(at).map(|choice| choice.action)
    }
}

/// Why a workspace cannot have this name.
fn trouble(name: &str) -> Option<&'static str> {
    match name {
        "" => Some("Type a name: it gets a folder and an empty design"),
        _ if name.contains('/') || name.starts_with('.') => Some("A name has no / and does not start with a dot"),
        _ if name.len() > 100 => Some("That name is too long"),
        _ => None,
    }
}

fn choices(viewer: &Viewer, scope: Scope) -> Vec<Choice> {
    let mut list = Vec::new();
    if scope == Scope::Workspace {
        return list;
    }
    if let Some(doc) = viewer.doc() {
        if scope != Scope::Components {
            let detail = |at: usize| {
                let names: Vec<&str> = viewer.crew.iter().filter(|agent| agent.file == doc.path && Some(agent.page) == doc.page_guid(at) && agent.busy()).map(|agent| agent.name.as_str()).collect();
                let unseen = viewer.elsewhere().any(|agent| agent.unseen && Some(agent.page) == doc.page_guid(at));
                match names[..] {
                    [] if unseen => "New work".to_owned(),
                    [] => "Page".to_owned(),
                    [one] => format!("{one} at work"),
                    [one, two] => format!("{one} and {two} at work"),
                    _ => format!("{} agents at work", names.len()),
                }
            };
            list.extend(doc.pages.iter().map(|(at, name)| choice(name.as_str(), detail(*at), Icon::Pages, Action::Page(*at))));
        }
        if scope != Scope::Pages {
            let detail = |uses: usize| if uses == 1 { "1 use".to_owned() } else { format!("{uses} uses") };
            list.extend(doc.components.iter().map(|component| choice(component.name.as_str(), detail(component.uses), Icon::Component, Action::Reveal(component.guid))));
        }
    }
    if scope != Scope::All {
        return list;
    }
    if let Some(doc) = viewer.doc() {
        let layers = doc.page.nodes.iter().filter(|node| !node.inside && !matches!(node.kind, Kind::Vector | Kind::Component | Kind::ComponentSet));
        for node in layers.take(4000) {
            // A text is remembered by what it says, which is rarely its layer's name.
            let said = node.text.as_ref().and_then(|text| text.chars.lines().next()).filter(|said| *said != node.name);
            let detail = said.map_or_else(|| "Layer".to_owned(), |said| said.chars().take(40).collect());
            list.push(choice(node.name.as_str(), detail, layer_icon(node), Action::Reveal(node.guid)));
        }
    }
    list.extend(viewer.crew.iter().enumerate().map(|(at, agent)| choice(agent.name.as_str(), format!("Agent · {}", agent.status().text), Icon::Cursor, Action::Agent(at))));
    for project in &viewer.projects {
        for file in &project.files {
            list.push(choice(file.name.as_str(), project.name.as_str(), Icon::Folder, Action::Open(file.path.clone())));
        }
    }
    list.push(choice("New canvas", "⌘N", Icon::Plus, Action::Canvas(None)));
    list.push(choice("Add folder or open file…", "⌘O", Icon::Plus, Action::Ask));
    list
}
