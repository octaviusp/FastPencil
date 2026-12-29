//! The panel of agents beside the canvas: which conversation shows, what the person writes in it,
//! and what each message tells of the design.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fastpencil_core::{project, workspace};

use super::{Clip, Key, Mods, Viewer};
use crate::agent::chat::{Chat, Desk, What};
use crate::agent::run::{Run, Turn};
use crate::agent::Host;

/// How wide the panel is, and the least it leaves for the canvas.
const WIDE: f64 = 380.0;
const LEAST: f64 = 440.0;
/// How long it takes to come in.
pub const SLIDES: f32 = 0.26;
/// Layers named to the agent; of more it hears how many there are.
const NAMED: usize = 12;

/// What a person does in the panel.
#[derive(Debug, Clone, PartialEq)]
pub enum Say {
    /// Shows a conversation with this agent, begins one, or puts the panel away.
    Host(Host),
    /// Begins another with the same agent.
    Another,
    Show(usize),
    Close(usize),
    Hide,
    /// Takes the keys to where words are written.
    Write,
    Send,
    Stop,
    /// Says the last thing again.
    Again,
    /// Shows all of what was done, or less.
    Unfold(usize),
    /// Shows the steps of the plan, or only how many are done.
    Steps,
    /// Takes back what waits to be said.
    Unsay,
    Copy(usize),
    /// Copies the line that goes on with it in a terminal.
    Terminal,
}

pub struct Talk {
    pub open: bool,
    /// When it was opened or closed.
    pub turned: Option<Instant>,
    /// The keys go to what is written there.
    pub typing: bool,
    pub desks: HashMap<PathBuf, Desk>,
    /// Counts the times the words were changed by other than typing.
    pub rewritten: u64,
    number: u64,
    /// Where conversations are kept; with none they are not.
    pub kept: Option<PathBuf>,
    /// The program to run in place of an agent's own, for checks.
    pub stand_in: Option<PathBuf>,
    wake: Arc<dyn Fn() + Send + Sync>,
    pub ticked: Instant,
    /// A text view of the system shows what is written.
    pub native: bool,
}

impl Default for Talk {
    fn default() -> Self {
        // Checks that press everything never start the agent of whoever runs them.
        let stand_in = cfg!(test).then(|| PathBuf::from("/no/agent"));
        Self { open: false, turned: None, typing: false, desks: HashMap::new(), rewritten: 0, number: 0, kept: None, stand_in, wake: Arc::new(|| {}), ticked: Instant::now(), native: false }
    }
}

impl Talk {
    /// One that keeps what is said, and calls `wake` on another thread when an agent says something.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { wake: Arc::new(wake), kept: fastpencil_core::live::folder().map(|folder| folder.join("chats")), ..Self::default() }
    }

    pub fn wake_with(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.wake = Arc::new(wake);
    }

    pub fn works(&self) -> bool {
        self.desks.values().any(|desk| desk.chats.iter().any(Chat::works))
    }

    /// Keeps all of it, and stops who is at work: the app ends.
    pub fn end(&mut self) {
        for (design, desk) in self.desks.drain() {
            if let Some(folder) = &self.kept {
                let _ = desk.save(folder, &design);
            }
        }
    }
}

impl Viewer {
    pub fn desk(&self) -> Option<&Desk> {
        self.talk.desks.get(&self.doc()?.path)
    }

    fn desk_mut(&mut self) -> Option<&mut Desk> {
        let at = self.active?;
        self.talk.desks.get_mut(&self.docs.get(at)?.path)
    }

    pub fn chat(&self) -> Option<&Chat> {
        self.desk()?.chat()
    }

    pub fn chat_mut(&mut self) -> Option<&mut Chat> {
        self.desk_mut()?.chat_mut()
    }

    /// Whether the panel is there: beside a design that does not play.
    pub fn talks(&self) -> bool {
        self.talk.open && self.playing.is_none() && self.doc().is_some()
    }

    /// The room the panel has when it is there.
    pub fn panel_width(&self) -> f64 {
        WIDE.min(self.size.0 - LEAST).max(280.0)
    }

    /// How much of it is on screen by now.
    pub fn panel_shown(&self) -> f64 {
        let on = self.talk.turned.map_or(1.0, |turned| (turned.elapsed().as_secs_f32() / SLIDES).min(1.0));
        let eased = if self.calm { 1.0 } else { 1.0 - (1.0 - f64::from(on)).powi(4) };
        let there = self.playing.is_none() && self.doc().is_some();
        self.panel_width() * if !there { 0.0 } else if self.talk.open { eased } else { 1.0 - eased }
    }

    /// Reads what was said about the design shown, the first time it is.
    pub(super) fn sit(&mut self) {
        let Some(path) = self.doc().map(|doc| doc.path.clone()) else { return };
        let talk = &mut self.talk;
        if let (false, Some(kept)) = (talk.desks.contains_key(&path), &talk.kept) {
            let desk = Desk::open(kept, &path, &mut talk.number);
            talk.desks.insert(path, desk);
        }
        self.see();
    }

    /// What is on screen has been read.
    fn see(&mut self) {
        if self.talks() {
            self.chat_mut().into_iter().for_each(|chat| chat.unread = false);
        }
        self.talk.rewritten += 1;
    }

    fn turn_panel(&mut self, open: bool) {
        self.talk.typing = open;
        if self.talk.open != open {
            (self.talk.open, self.talk.turned) = (open, Some(Instant::now()));
            self.refit();
        }
    }

    fn save_desk(&mut self, design: &Path) {
        let (Some(folder), Some(desk)) = (&self.talk.kept, self.talk.desks.get(design)) else { return };
        if let Err(error) = desk.save(folder, design) {
            self.fail(format!("Could not keep this conversation: {}", fastpencil_core::said(&error)));
        }
    }

    fn begin(&mut self, host: Host) {
        let Some(path) = self.doc().map(|doc| doc.path.clone()) else { return };
        self.talk.number += 1;
        let number = self.talk.number;
        self.talk.desks.entry(path).or_default().begin(number, host);
    }

    /// Opens the panel where the keys are, or takes them back to the canvas.
    pub(super) fn talk_key(&mut self) {
        if self.talks() && self.talk.typing {
            return self.say_so(Say::Hide);
        }
        let host = self.chat().map_or(Host::Claude, |chat| chat.host);
        if self.talks() && self.chat().is_some() { self.talk.typing = true } else { self.say_so(Say::Host(host)) }
    }

    pub(super) fn say_so(&mut self, say: Say) {
        self.refresh();
        match say {
            Say::Host(host) => {
                let shown = self.chat().is_some_and(|chat| chat.host == host);
                if self.talks() && shown {
                    return self.turn_panel(false);
                }
                let known = self.desk().and_then(|desk| desk.chats.iter().rposition(|chat| chat.host == host));
                match (known, self.desk_mut()) {
                    (Some(at), Some(desk)) if !shown => desk.at = at,
                    (Some(_), _) => {}
                    (None, _) => self.begin(host),
                }
                self.turn_panel(true);
                self.see();
            }
            Say::Another => {
                if let Some(host) = self.chat().map(|chat| chat.host) {
                    self.begin(host);
                    self.turn_panel(true);
                    self.see();
                }
            }
            Say::Show(at) => {
                self.desk_mut().filter(|desk| at < desk.chats.len()).into_iter().for_each(|desk| desk.at = at);
                self.talk.typing = true;
                self.see();
            }
            Say::Close(at) => {
                let Some(path) = self.doc().map(|doc| doc.path.clone()) else { return };
                let Some(desk) = self.desk_mut().filter(|desk| at < desk.chats.len()) else { return };
                // One at work stops: it is dropped.
                desk.chats.remove(at);
                desk.at = if desk.at > at { desk.at - 1 } else { desk.at.min(desk.chats.len().saturating_sub(1)) };
                let left = desk.chats.len();
                self.save_desk(&path);
                if left == 0 {
                    self.turn_panel(false);
                }
                self.see();
            }
            Say::Hide => self.turn_panel(false),
            Say::Write => self.talk.typing = true,
            Say::Send => self.send(),
            Say::Stop => {
                if let Some(chat) = self.chat_mut() {
                    chat.queued = None;
                    chat.run.iter().for_each(Run::stop);
                }
            }
            Say::Again => {
                if let Some(words) = self.chat().filter(|chat| !chat.works()).and_then(Chat::last_asked).map(str::to_owned) {
                    self.tell(&words);
                }
            }
            Say::Unfold(at) => {
                if let Some(What::Work(work)) = self.chat_mut().and_then(|chat| chat.entries.get_mut(at)).map(|entry| &mut entry.what) {
                    work.open = !work.open;
                }
            }
            Say::Steps => self.chat_mut().into_iter().for_each(|chat| chat.listed = !chat.listed),
            Say::Unsay => {
                if let Some(chat) = self.chat_mut()
                    && let Some(words) = chat.queued.take()
                {
                    // Back where it was written, before what is there by now.
                    chat.draft = if chat.draft.trim().is_empty() { words } else { format!("{words}\n{}", chat.draft) };
                    chat.letter = chat.draft.encode_utf16().count();
                    self.talk.rewritten += 1;
                    self.talk.typing = true;
                }
            }
            Say::Copy(at) => {
                if let Some(What::Agent(text) | What::You(text)) = self.chat().and_then(|chat| chat.entries.get(at)).map(|entry| &entry.what) {
                    self.clip = Some(Clip::Text(text.trim().to_owned()));
                    self.say("Copied");
                }
            }
            Say::Terminal => {
                let folder = self.doc().and_then(|doc| doc.path.parent()).map(Path::to_path_buf).unwrap_or_default();
                let Some((host, session)) = self.chat().and_then(|chat| Some((chat.host, chat.session.clone()?))) else { return };
                self.clip = Some(Clip::Text(format!("cd {} && {}", quoted(&folder), host.resumes(&session))));
                self.say("Copied: paste it in a terminal to go on there");
            }
        }
    }

    /// Sends what is written or, while the agent works, keeps it for when it is done.
    fn send(&mut self) {
        let Some(chat) = self.chat_mut() else { return };
        let words = chat.draft.trim().to_owned();
        if words.is_empty() {
            return;
        }
        (chat.draft, chat.letter) = (String::new(), 0);
        if chat.works() {
            chat.queued = Some(chat.queued.take().map_or(words.clone(), |before| format!("{before}\n{words}")));
            self.talk.rewritten += 1;
            return;
        }
        self.talk.rewritten += 1;
        self.tell(&words);
    }

    /// Starts a turn of the conversation shown.
    fn tell(&mut self, words: &str) {
        let Some(at) = self.active else { return };
        let path = self.docs[at].path.clone();
        let Some(number) = self.chat().map(|chat| chat.number) else { return };
        self.start(&path, number, words);
    }

    /// Starts a turn of a conversation about a design, which need not be the one shown.
    fn start(&mut self, path: &Path, number: u64, words: &str) {
        let folder = path.parent().unwrap_or(Path::new("/")).to_path_buf();
        // A repository named as a workspace is not FastPencil's to write in.
        if !folder.join(".git").exists() && workspace::list().is_ok_and(|all| all.iter().any(|known| known.dir == folder)) {
            // A design of a workspace has notes; elsewhere the folder is somebody's own.
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let _ = project::begin(&folder, &name);
        }
        let about = self.about(path);
        let (wake, stand_in) = (Arc::clone(&self.talk.wake), self.talk.stand_in.clone());
        let Some(chat) = self.talk.desks.get_mut(path).and_then(|desk| desk.chats.iter_mut().find(|chat| chat.number == number)) else { return };
        let first = chat.session.is_none();
        let notes = folder.join(project::NOTES).is_file();
        let whole = if first { format!("{}\n\n{about}\n\n{words}", chat.host.begins(path, notes)) } else { format!("{about}\n\n{words}") };
        chat.ask(words);
        let program = stand_in.map_or_else(|| chat.host.find(), Ok);
        let turn = |program| Turn { host: chat.host, program, session: chat.session.as_deref(), folder: &folder, name: &chat.name, words: whole };
        match program.and_then(|program| Run::start(turn(program), wake)) {
            Ok(run) => chat.run = Some(run),
            Err(why) => chat.trouble(&why),
        }
        self.save_desk(path);
        self.refresh();
    }

    /// What the person has before them, for an agent to know what "this" is.
    fn about(&self, path: &Path) -> String {
        let Some(doc) = self.docs.iter().find(|doc| doc.path == path) else { return String::new() };
        let mut says = format!("[On screen in FastPencil: page \"{}\"", doc.page.name.trim());
        let layers: Vec<String> = doc.selection.iter().take(NAMED).map(|&node| format!("\"{}\" {}", doc.page.nodes[node as usize].name, doc.page.address(node))).collect();
        if !layers.is_empty() {
            says += &format!(". Picked by the person: {}", layers.join(", "));
            if doc.selection.len() > NAMED {
                says += &format!(" and {} more", doc.selection.len() - NAMED);
            }
        }
        if self.doc().is_some_and(|shown| shown.path == path) {
            let lit = self.marks().count();
            if lit > 0 {
                says += &format!(". Highlighted: {lit}, which `fastpencil highlighted` lists");
            }
            for (group, at) in self.options.groups.iter().zip(0..) {
                says += &format!(". Variants of \"{}\": \"{}\" shows", group.title, group.choices[self.option_shown(at)].option);
            }
        }
        says + "]"
    }

    /// Hears the agents, and says to each what waited for it.
    pub(super) fn listen(&mut self) {
        let mut over: Vec<(PathBuf, u64, String)> = Vec::new();
        let shown = self.doc().filter(|_| self.talks()).map(|doc| doc.path.clone());
        let (mut news, mut next) = (false, Vec::new());
        for (path, desk) in &mut self.talk.desks {
            for (at, chat) in desk.chats.iter_mut().enumerate() {
                let heard = chat.hear();
                news |= heard.news;
                if !heard.over {
                    continue;
                }
                let seen = shown.as_ref() == Some(path) && at == desk.at;
                chat.unread |= !seen;
                over.push((path.clone(), chat.number, if seen { String::new() } else { chat.name.clone() }));
                next.extend(chat.queued.take().map(|words| (path.clone(), chat.number, words)));
            }
        }
        if news {
            self.refresh();
        }
        for (path, number, name) in over {
            self.save_desk(&path);
            if !name.is_empty() && !next.iter().any(|(_, waits, _)| *waits == number) {
                self.say(format!("{name} is done in {}", path.file_stem().unwrap_or_default().to_string_lossy()));
            }
        }
        for (path, number, words) in next {
            self.start(&path, number, &words);
        }
    }

    /// Moves what moves in the panel; whether it goes on.
    pub(super) fn talk_moves(&mut self, step: f32) -> bool {
        let slides = self.talk.turned.is_some_and(|turned| turned.elapsed().as_secs_f32() < SLIDES);
        if !slides && self.talk.turned.take().is_some() {
            self.refresh();
        }
        let calm = self.calm;
        let mut moves = slides && !calm;
        let mut works = false;
        if self.talks()
            && let Some(chat) = self.chat()
        {
            let left = if calm { 0.0 } else { chat.lag.get() * (-step * 14.0).exp() };
            chat.lag.set(if left.abs() < 0.3 { 0.0 } else { left });
            moves |= !calm && chat.moves();
            works = chat.works();
        }
        self.panels_stale |= moves;
        if self.talk.works() && self.talk.ticked.elapsed() >= Duration::from_secs(1) {
            // The seconds it has been at it.
            self.talk.ticked = Instant::now();
            self.refresh();
        }
        moves || works && !calm
    }

    /// Scrolls the conversation; the end of it is at 0.
    pub(super) fn talk_wheel(&mut self, dy: f64) {
        if let Some(chat) = self.chat_mut() {
            chat.scroll = (chat.scroll + chat.kept.take() + dy as f32).clamp(0.0, chat.most.get());
        }
        self.refresh();
    }

    /// Whether a point is over the panel.
    pub fn over_panel(&self, x: f64, y: f64) -> bool {
        self.talks() && y >= super::BAR && x >= self.view().x1
    }

    /// The words being written changed.
    pub fn written(&mut self, words: &str, letter: usize) {
        if let Some(chat) = self.chat_mut().filter(|chat| chat.draft != words || chat.letter != letter) {
            (chat.draft, chat.letter) = (words.to_owned(), letter);
            self.refresh();
        }
    }

    /// Keys that do something other than write there: whether this one did.
    pub fn write_key(&mut self, key: Key, mods: Mods) -> bool {
        match key {
            Key::Enter if !mods.shift && !mods.option => self.say_so(Say::Send),
            Key::Escape => self.talk.typing = false,
            // With nothing written, the last thing said comes back to be changed.
            Key::Up => {
                let Some(chat) = self.chat_mut().filter(|chat| chat.draft.is_empty()) else { return false };
                let Some(words) = chat.last_asked().map(str::to_owned) else { return false };
                (chat.letter, chat.draft) = (words.encode_utf16().count(), words);
                self.talk.rewritten += 1;
            }
            _ => return false,
        }
        self.refresh();
        true
    }

    /// Writes where files are, for the agent to look at them.
    pub fn attach(&mut self, files: &[PathBuf]) {
        let Some(chat) = self.chat_mut() else { return };
        for file in files {
            if !chat.draft.is_empty() && !chat.draft.ends_with(char::is_whitespace) {
                chat.draft.push(' ');
            }
            chat.draft += &format!("\"{}\" ", file.display());
        }
        chat.letter = chat.draft.encode_utf16().count();
        (self.talk.rewritten, self.talk.typing) = (self.talk.rewritten + 1, true);
        self.refresh();
    }

    /// What of the design the next message is about, in short.
    pub fn context(&self) -> String {
        let Some(doc) = self.doc() else { return String::new() };
        match doc.selection[..] {
            [] => doc.page.name.trim().to_owned(),
            [node] => doc.page.nodes[node as usize].name.clone(),
            _ => format!("{} layers", doc.selection.len()),
        }
    }

    /// A layer by the id an agent wrote, if this design has it.
    pub fn has_layer(&self, layer: u64) -> bool {
        self.doc().is_some_and(|doc| doc.page_of(layer).is_some())
    }
}

/// A path as a shell takes it.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

impl Host {
    /// What an agent has to know once, before the first thing the person says.
    fn begins(self, design: &Path, notes: bool) -> String {
        let read = if notes {
            format!("Read {} here: what this project is for, its taste and its lessons. When a task ends, .agents/skills/learn/SKILL.md says what is worth adding.\n", self.notes())
        } else {
            String::new()
        };
        format!(
            "[You are in a panel of FastPencil, beside the canvas, where a person watches \"{}\" and sees every edit as it lands. \
             Work on it with the `fastpencil` CLI: by your fastpencil skill or, without one, start at `fastpencil help`.\n{read}\
             For alternatives make variants with `vary`: the person switches between them in the app. \
             The panel is narrow: answer in a few short lines, with no tables. Name layers by id in backticks, as `1:23`: a click goes there. \
             Work of several steps starts with a list of `- [ ]` steps, unless you have a tool for plans. \
             Do not open the app or send pictures of the result: it is on screen.]",
            design.display()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_a_quote_is_one_word_for_a_shell() {
        assert_eq!(quoted(Path::new("/a b/it's")), "'/a b/it'\\''s'");
    }
}
