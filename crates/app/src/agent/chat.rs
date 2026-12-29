//! The conversations about a design. Each belongs to one agent, and goes on where it was when the
//! app is opened again: the agent keeps its own memory of it, and here is what the person saw.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use fastpencil_core::page::Rgba;
use serde_json::{Value, json};

use super::prose::{self, Laid};
use super::run::{LOST, Run};
use super::{Deed, Host, Said, State, Todo, boxes};

/// What is kept of a conversation, and of one text in it.
const KEPT: usize = 200;
const LONG: usize = 40_000;
/// How long something new takes to come in.
pub const COMES: f32 = 0.26;

pub enum What {
    You(String),
    Agent(String),
    /// What it did between two messages.
    Work(Work),
    Trouble(String),
}

pub struct Work {
    pub deeds: Vec<Deed>,
    /// What it told of its thinking.
    pub thought: String,
    pub open: bool,
    began: Instant,
    /// Once it is over.
    pub took: Option<Duration>,
}

impl Work {
    fn new() -> Self {
        Self { deeds: Vec::new(), thought: String::new(), open: false, began: Instant::now(), took: None }
    }

    pub fn age(&self) -> Duration {
        self.took.unwrap_or_else(|| self.began.elapsed())
    }
}

pub struct Entry {
    pub what: What,
    pub born: Option<Instant>,
    laid: RefCell<Option<(u64, usize, Rc<Laid>)>>,
}

impl Entry {
    fn new(what: What) -> Self {
        Self { what, born: Some(Instant::now()), laid: RefCell::default() }
    }

    fn old(what: What) -> Self {
        Self { born: None, ..Self::new(what) }
    }

    /// How much of it has come in, from 0 to 1.
    pub fn come(&self) -> f32 {
        self.born.map_or(1.0, |born| (born.elapsed().as_secs_f32() / COMES).min(1.0))
    }

    /// Its text in lines of a width, set once for each length it has.
    pub fn laid(&self, text: &str, width: f64, ink: Rgba) -> Rc<Laid> {
        let mut known = self.laid.borrow_mut();
        if let Some((at, length, laid)) = &*known
            && (*at, *length) == (width.to_bits(), text.len())
        {
            return Rc::clone(laid);
        }
        // The plan is told beside: twice would be once too many.
        let steps = matches!(self.what, What::Agent(_)) && boxes(text).len() > 1;
        let laid = Rc::new(if steps { prose::set(&text.lines().filter(|line| prose::boxed(line).is_none()).collect::<Vec<_>>().join("\n"), width, ink) } else { prose::set(text, width, ink) });
        *known = Some((width.to_bits(), text.len(), Rc::clone(&laid)));
        laid
    }
}

pub struct Chat {
    /// No two are alike while the app runs.
    pub number: u64,
    pub host: Host,
    pub session: Option<String>,
    /// What the person first asked, in short.
    pub title: String,
    /// What it goes by on the canvas.
    pub name: String,
    pub entries: Vec<Entry>,
    pub todos: Vec<Todo>,
    /// Whether the steps show as a list or as a line.
    pub listed: bool,
    pub draft: String,
    /// Where the next letter goes in it, counted as AppKit does.
    pub letter: usize,
    pub run: Option<Run>,
    /// Said while it worked: it goes when that is over.
    pub queued: Option<String>,
    /// It said something while another was shown.
    pub unread: bool,
    /// How far up it is scrolled from its end, and how far it can be.
    pub scroll: f32,
    pub most: Cell<f32>,
    /// How tall all of it was when last drawn, and what is left to glide after it grew.
    pub tall: Cell<f32>,
    pub lag: Cell<f32>,
    /// What came in below while the person read further up.
    pub kept: Cell<f32>,
    draft_laid: RefCell<Option<(u64, String, Rc<Laid>)>>,
}

/// What came of hearing an agent.
#[derive(Default, PartialEq, Eq, Debug)]
pub struct Heard {
    pub news: bool,
    pub over: bool,
}

impl Chat {
    pub fn new(number: u64, host: Host, name: String) -> Self {
        Self { number, host, session: None, title: host.name().into(), name, entries: Vec::new(), todos: Vec::new(), listed: false, draft: String::new(), letter: 0, run: None, queued: None, unread: false, scroll: 0.0, most: Cell::new(0.0), tall: Cell::new(0.0), lag: Cell::new(0.0), kept: Cell::new(0.0), draft_laid: RefCell::default() }
    }

    pub fn works(&self) -> bool {
        self.run.is_some()
    }

    /// What is being written, in lines of a width.
    pub fn written(&self, width: f64) -> Rc<Laid> {
        let mut known = self.draft_laid.borrow_mut();
        if let Some((at, text, laid)) = &*known
            && (*at, text) == (width.to_bits(), &self.draft)
        {
            return Rc::clone(laid);
        }
        let laid = Rc::new(prose::bare(&self.draft, width));
        *known = Some((width.to_bits(), self.draft.clone(), Rc::clone(&laid)));
        laid
    }

    pub fn fresh(&self) -> bool {
        self.entries.is_empty()
    }

    /// Writes down what the person says, and that the agent is about to answer.
    pub fn ask(&mut self, words: &str) {
        if self.fresh() {
            let line: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
            self.title = if line.chars().count() > 28 { line.chars().take(27).chain(['…']).collect() } else { line };
        }
        // A plan that is done was about something else.
        if self.todos.iter().all(|todo| todo.state == State::Done) {
            self.todos.clear();
        }
        self.scroll = 0.0;
        self.kept.set(0.0);
        self.entries.push(Entry::new(What::You(words.to_owned())));
        self.entries.push(Entry::new(What::Work(Work::new())));
    }

    pub fn trouble(&mut self, says: &str) {
        self.rest();
        self.entries.push(Entry::new(What::Trouble(says.to_owned())));
    }

    fn work(&mut self) -> &mut Work {
        if !matches!(self.entries.last(), Some(Entry { what: What::Work(Work { took: None, .. }), .. })) {
            self.entries.push(Entry::new(What::Work(Work::new())));
        }
        match self.entries.last_mut() {
            Some(Entry { what: What::Work(work), .. }) => work,
            _ => unreachable!("it was just put there"),
        }
    }

    /// Ends the work under way. One in which nothing was done leaves no trace.
    fn rest(&mut self) {
        if let Some(Entry { what: What::Work(work), .. }) = self.entries.last_mut()
            && work.took.is_none()
        {
            work.took = Some(work.began.elapsed());
            work.deeds.iter_mut().filter(|deed| deed.state == State::Doing).for_each(|deed| deed.state = State::Done);
            if work.deeds.is_empty() && work.thought.trim().is_empty() {
                self.entries.pop();
            }
        }
    }

    pub fn take(&mut self, said: Said) {
        match said {
            Said::Session(session) => self.session = Some(session),
            Said::Thinks(piece) => {
                let thought = &mut self.work().thought;
                if thought.len() < LONG {
                    thought.push_str(&piece);
                }
            }
            Said::Speaks => {
                self.rest();
                self.entries.push(Entry::new(What::Agent(String::new())));
            }
            Said::Text(piece) => {
                if let Some(Entry { what: What::Agent(text), .. }) = self.entries.last_mut() {
                    text.push_str(&piece);
                    // A list of boxes in its words is a plan, for those with no tool for one.
                    if text.contains("[ ]") || text.contains("[x]") {
                        let todos = boxes(text);
                        if todos.len() > 1 {
                            self.listed |= self.todos.is_empty();
                            self.todos = todos;
                        }
                    }
                }
            }
            Said::Does(deed) => self.work().deeds.push(deed),
            Said::Did(id, well) => {
                let deeds = self.entries.iter_mut().rev().filter_map(|entry| if let What::Work(work) = &mut entry.what { Some(&mut work.deeds) } else { None });
                if let Some(deed) = deeds.flatten().find(|deed| deed.id == id) {
                    deed.state = if well { State::Done } else { State::Failed };
                }
            }
            Said::Plans(todos) => {
                self.listed |= self.todos.is_empty();
                self.todos = todos;
            }
            Said::Ends(how) => {
                let stopped = self.run.take().is_some_and(|run| run.stopped());
                self.rest();
                // One that is done folds by itself.
                self.listed &= self.todos.iter().any(|todo| todo.state != State::Done);
                self.entries.retain(|entry| !matches!(&entry.what, What::Agent(text) if text.trim().is_empty()));
                if stopped {
                    self.entries.push(Entry::new(What::Trouble("Stopped".into())));
                } else if let Err(why) = how {
                    if why == LOST {
                        self.session = None;
                    }
                    self.entries.push(Entry::new(What::Trouble(why)));
                }
            }
        }
    }

    /// Takes in what its agent said since.
    pub fn hear(&mut self) -> Heard {
        let said = self.run.as_ref().map(Run::hear).unwrap_or_default();
        let heard = Heard { news: !said.is_empty(), over: said.iter().any(|said| matches!(said, Said::Ends(_))) };
        said.into_iter().for_each(|said| self.take(said));
        heard
    }

    /// Whether some of it is still coming in.
    pub fn moves(&self) -> bool {
        self.lag.get().abs() > 0.3 || self.entries.iter().rev().take(6).any(|entry| entry.come() < 1.0)
    }

    /// The last thing the person said, to say it again.
    pub fn last_asked(&self) -> Option<&str> {
        self.entries.iter().rev().find_map(|entry| if let What::You(text) = &entry.what { Some(text.as_str()) } else { None })
    }

    fn save(&self) -> Value {
        let step = |says: &str, detail: &str, state: State| json!([says, detail, state == State::Done]);
        let entries: Vec<Value> = self.entries[self.entries.len().saturating_sub(KEPT)..]
            .iter()
            .map(|entry| match &entry.what {
                What::You(text) => json!({ "you": text }),
                What::Agent(text) => json!({ "agent": text }),
                What::Trouble(text) => json!({ "trouble": text }),
                What::Work(work) => json!({ "work": work.deeds.iter().map(|deed| step(&deed.says, &deed.detail, deed.state)).collect::<Vec<_>>(), "ms": work.age().as_millis() as u64 }),
            })
            .collect();
        let todos: Vec<Value> = self.todos.iter().map(|todo| step(&todo.text, "", todo.state)).collect();
        json!({ "host": self.host.program(), "session": self.session, "title": self.title, "name": self.name, "draft": self.draft, "todos": todos, "entries": entries })
    }

    fn read(number: u64, from: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let mut chat = Self::new(number, Host::named(from["host"].as_str()?)?, text(&from["name"]));
        chat.session = from["session"].as_str().map(str::to_owned);
        (chat.title, chat.draft) = (text(&from["title"]), text(&from["draft"]));
        chat.letter = chat.draft.encode_utf16().count();
        let state = |step: &Value, not: State| if step[2] == true { State::Done } else { not };
        chat.todos = from["todos"].as_array()?.iter().map(|step| Todo { text: text(&step[0]), state: state(step, State::Waiting) }).collect();
        for entry in from["entries"].as_array()? {
            let what = if entry["you"].is_string() {
                What::You(text(&entry["you"]))
            } else if entry["agent"].is_string() {
                What::Agent(text(&entry["agent"]))
            } else if entry["trouble"].is_string() {
                What::Trouble(text(&entry["trouble"]))
            } else {
                let deeds = entry["work"].as_array()?.iter().map(|step| Deed { id: String::new(), says: text(&step[0]), detail: text(&step[1]), state: state(step, State::Failed) }).collect();
                What::Work(Work { deeds, took: Some(Duration::from_millis(entry["ms"].as_u64()?)), ..Work::new() })
            };
            chat.entries.push(Entry::old(what));
        }
        Some(chat)
    }
}

/// The conversations about one design.
#[derive(Default)]
pub struct Desk {
    pub chats: Vec<Chat>,
    pub at: usize,
}

impl Desk {
    pub fn chat(&self) -> Option<&Chat> {
        self.chats.get(self.at)
    }

    pub fn chat_mut(&mut self) -> Option<&mut Chat> {
        self.chats.get_mut(self.at)
    }

    /// Begins another. The second of one agent has a number to its name, so that their hands on the
    /// canvas are told apart.
    pub fn begin(&mut self, number: u64, host: Host) {
        let names = std::iter::once(host.hand().to_owned()).chain((2..).map(|nth| format!("{} {nth}", host.hand())));
        let name = names.into_iter().find(|name| !self.chats.iter().any(|chat| chat.name == *name)).unwrap_or_default();
        self.chats.push(Chat::new(number, host, name));
        self.at = self.chats.len() - 1;
    }

    fn file(folder: &Path, design: &Path) -> PathBuf {
        let name = fastpencil_core::media::sha256(design.as_os_str().as_encoded_bytes());
        folder.join(format!("{}.json", &name[..24]))
    }

    /// Keeps them for this person alone. Those in which nothing was said are not worth it.
    pub fn save(&self, folder: &Path, design: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        let to = Self::file(folder, design);
        let chats: Vec<Value> = self.chats.iter().filter(|chat| !chat.fresh() || !chat.draft.trim().is_empty()).map(Chat::save).collect();
        if chats.is_empty() {
            return match std::fs::remove_file(&to) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        std::fs::create_dir_all(folder)?;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
        let part = to.with_extension(format!("{}.part", std::process::id()));
        let _ = std::fs::remove_file(&part);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
        std::io::Write::write_all(&mut file, json!({ "design": design.to_string_lossy(), "at": self.at, "chats": chats }).to_string().as_bytes())?;
        std::fs::rename(&part, &to)
    }

    /// Those kept about a design. What cannot be read is as if it were not there.
    pub fn open(folder: &Path, design: &Path, number: &mut u64) -> Self {
        let read = || serde_json::from_slice::<Value>(&std::fs::read(Self::file(folder, design)).ok()?).ok();
        let Some(kept) = read() else { return Self::default() };
        let mut next = || {
            *number += 1;
            *number
        };
        let chats: Vec<Chat> = kept["chats"].as_array().into_iter().flatten().filter_map(|chat| Chat::read(next(), chat)).collect();
        let at = (kept["at"].as_u64().unwrap_or(0) as usize).min(chats.len().saturating_sub(1));
        Self { chats, at }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deed(id: &str) -> Said {
        Said::Does(Deed { id: id.into(), says: "Drawing".into(), detail: "edit".into(), state: State::Doing })
    }

    fn kinds(chat: &Chat) -> String {
        chat.entries.iter().map(|entry| match entry.what { What::You(_) => 'y', What::Agent(_) => 'a', What::Work(_) => 'w', What::Trouble(_) => 't' }).collect()
    }

    #[test]
    fn a_turn_reads_as_it_was_said() {
        let mut chat = Chat::new(1, Host::Claude, "Claude".into());
        chat.ask("Make the title of this screen shorter, please");
        assert_eq!((chat.title.as_str(), kinds(&chat).as_str()), ("Make the title of this scre…", "yw"));
        for said in [Said::Session("s".into()), Said::Thinks(String::new()), Said::Speaks, Said::Text("On it.\n- [x] a\n- [ ".into()), Said::Text("] b".into()), deed("1"), deed("2"), Said::Did("1".into(), false), Said::Speaks, Said::Text("Done".into()), Said::Ends(Ok(()))] {
            chat.take(said);
        }
        assert_eq!(kinds(&chat), "yawa", "what did nothing leaves no trace");
        assert_eq!(chat.todos.iter().map(|todo| todo.state).collect::<Vec<_>>(), [State::Done, State::Doing]);
        let What::Work(work) = &chat.entries[2].what else { panic!() };
        assert_eq!(work.deeds.iter().map(|deed| deed.state).collect::<Vec<_>>(), [State::Failed, State::Done]);
        chat.ask("More");
        chat.take(Said::Ends(Err(LOST.into())));
        assert_eq!((kinds(&chat).as_str(), chat.session.as_deref()), ("yawayt", None));
        assert_eq!(chat.last_asked(), Some("More"));
    }

    #[test]
    fn conversations_are_there_the_next_time() {
        let folder = std::env::temp_dir().join(format!("fastpencil-chats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let design = Path::new("/a/shop.fig");
        let mut desk = Desk::default();
        desk.begin(1, Host::Codex);
        desk.begin(2, Host::Claude);
        desk.begin(3, Host::Claude);
        assert_eq!(desk.chats.iter().map(|chat| chat.name.as_str()).collect::<Vec<_>>(), ["OpenAI Codex", "Claude Code", "Claude Code 2"]);
        desk.save(&folder, design).unwrap();
        assert!(!folder.exists(), "nothing was said");
        let chat = &mut desk.chats[1];
        chat.ask("Hola ñ");
        for said in [Said::Session("s1".into()), deed("1"), Said::Did("1".into(), true), Said::Speaks, Said::Text("**Sí**".into()), Said::Ends(Err("no".into()))] {
            chat.take(said);
        }
        chat.draft = "más".into();
        desk.save(&folder, design).unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(Desk::file(&folder, design)).unwrap().permissions().mode() & 0o777, 0o600);
        let back = Desk::open(&folder, design, &mut 10);
        let chat = back.chat().unwrap();
        assert_eq!((back.chats.len(), chat.host, chat.session.as_deref(), kinds(chat).as_str()), (1, Host::Claude, Some("s1"), "ywat"));
        assert_eq!((chat.draft.as_str(), chat.letter, chat.title.as_str(), chat.number), ("más", 3, "Hola ñ", 11));
        std::fs::write(Desk::file(&folder, design), "{\"chats\":[3,{\"host\":\"other\"}]").unwrap();
        assert!(Desk::open(&folder, design, &mut 0).chats.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
