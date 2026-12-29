//! The person's own agents, Claude Code and Codex, at work in the panel beside a design. Each is
//! the program they have installed, run with no terminal in the folder of the design: here is what
//! both have in common, and which one is meant.

pub mod chat;
mod claude;
mod codex;
pub mod draw;
pub mod prose;
pub mod run;

use std::path::{Path, PathBuf};

use fastpencil_core::page::Rgba;
use serde_json::Value;

use crate::icons::Icon;
use crate::ui::{BONE, rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Host {
    Claude,
    Codex,
}

pub const HOSTS: [Host; 2] = [Host::Claude, Host::Codex];

/// What an agent says, whichever it is.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// What to call this conversation to go on with it.
    Session(String),
    /// It thinks, and what it tells of that.
    Thinks(String),
    /// Another message begins; what follows is its text.
    Speaks,
    Text(String),
    Does(Deed),
    /// What became of something it did, by its id.
    Did(String, bool),
    /// Its plan, whole.
    Plans(Vec<Todo>),
    /// The turn is over.
    Ends(Result<(), String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Doing,
    Done,
    Failed,
}

/// One thing an agent did with a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deed {
    pub id: String,
    /// What it is, in words.
    pub says: String,
    /// The command or the file.
    pub detail: String,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Todo {
    pub text: String,
    pub state: State,
}

/// Turns what a program prints into what it says. One is made for each turn.
pub trait Reads: Send {
    fn read(&mut self, line: &Value) -> Vec<Said>;
}

impl Host {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// What it goes by on the canvas. Another than those of [`fastpencil_core::live::HOSTS`], which
    /// stand for agents that gave no name: this one is known.
    pub fn hand(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "OpenAI Codex",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Claude => Icon::Claude,
            Self::Codex => Icon::Codex,
        }
    }

    pub fn color(self) -> Rgba {
        match self {
            Self::Claude => rgb(0xE88A6A),
            Self::Codex => BONE,
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    pub fn named(program: &str) -> Option<Self> {
        HOSTS.into_iter().find(|host| host.program() == program)
    }

    /// What it is started with. It asks nobody before it acts, and is told what to do on its
    /// standard input, where no other program can read it.
    fn arguments(self, session: Option<&str>) -> Vec<String> {
        let words: Vec<&str> = match (self, session) {
            (Self::Claude, None) => claude::ARGUMENTS.to_vec(),
            (Self::Claude, Some(session)) => [claude::ARGUMENTS, &["--resume", session]].concat(),
            (Self::Codex, None) => [&["exec"], codex::ARGUMENTS, &["-"]].concat(),
            (Self::Codex, Some(session)) => [&["exec", "resume"], codex::ARGUMENTS, &[session, "-"]].concat(),
        };
        words.into_iter().map(str::to_owned).collect()
    }

    fn reader(self) -> Box<dyn Reads> {
        match self {
            Self::Claude => Box::<claude::Claude>::default(),
            Self::Codex => Box::<codex::Codex>::default(),
        }
    }

    /// The line that goes on with a conversation in a terminal.
    pub fn resumes(self, session: &str) -> String {
        match self {
            Self::Claude => format!("claude --resume {session}"),
            Self::Codex => format!("codex resume {session}"),
        }
    }

    /// Claude Code takes a file into what it reads by its name after an @; Codex reads the notes of
    /// the folder by itself.
    pub fn notes(self) -> &'static str {
        match self {
            Self::Claude => "@AGENTS.md",
            Self::Codex => "AGENTS.md",
        }
    }

    /// Where its program is: an app that Finder started has not the PATH of a terminal.
    pub fn find(self) -> Result<PathBuf, String> {
        let given = std::env::var_os(format!("FASTPENCIL_{}", self.program().to_uppercase())).map(PathBuf::from);
        let there = |path: &PathBuf| path.is_file();
        given.or_else(|| folders().into_iter().map(|folder| folder.join(self.program())).find(there)).filter(there).ok_or_else(|| {
            let from = match self {
                Self::Claude => "https://claude.com/claude-code",
                Self::Codex => "https://developers.openai.com/codex/cli",
            };
            format!("{} is not on this Mac. Install it from {from}, sign in once in a terminal, and send this again", self.name())
        })
    }
}

/// Where programs of the person's are: on the PATH, then where installers put them.
pub fn folders() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        all.extend([".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin", ".cargo/bin", "Library/pnpm"].map(|folder| home.join(folder)));
        // The newest node first.
        let mut nodes: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node")).into_iter().flatten().flatten().map(|entry| entry.path().join("bin")).collect();
        nodes.sort();
        all.extend(nodes.into_iter().rev());
    }
    all.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    let mut seen = std::collections::HashSet::new();
    all.retain(|folder| folder.is_absolute() && seen.insert(folder.clone()));
    all
}

/// What a command does, for whoever watches: those of FastPencil by what shows on the canvas.
fn told(command: &str, described: Option<&str>) -> String {
    let words = command.split(|c: char| c.is_whitespace() || "'\";|&()".contains(c)).skip_while(|word| word.rsplit('/').next() != Some("fastpencil")).skip(1);
    let mut takes = false;
    let verb = words.filter(|word| !word.is_empty()).find(|word| {
        let value = std::mem::replace(&mut takes, matches!(*word, "-w" | "-f" | "--as" | "--in"));
        !value && !word.starts_with('-')
    });
    let says = match verb {
        Some("edit" | "e") if command.contains("vary ") => "Making variants",
        Some("edit" | "e") => "Drawing on the canvas",
        Some("shot" | "i") => "Looking at the picture",
        Some("lint" | "l") => "Checking the design",
        Some("tree" | "t" | "show" | "s" | "find" | "f" | "components" | "c" | "tokens" | "k" | "pages" | "p" | "variants" | "v") => "Reading the design",
        Some("highlighted" | "h") => "Seeing what you highlighted",
        Some("team" | "m" | "brief" | "b") => "Sharing out the work",
        Some("done" | "d") => "Finishing an area",
        Some("export" | "x") => "Writing the code",
        Some("push" | "pull" | "sync" | "live" | "share" | "online") => "Going online",
        Some("help") => "Reading how FastPencil works",
        _ => return described.filter(|says| !says.trim().is_empty()).map_or_else(|| "Running a command".into(), str::to_owned),
    };
    says.into()
}

/// The first line of something, short enough for a row.
fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().chars().take(200).collect()
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// The steps in a text that has a list of boxes, as `- [x] Header`. The first left is the one it is at.
pub fn boxes(text: &str) -> Vec<Todo> {
    let mut todos: Vec<Todo> = text.lines().filter_map(prose::boxed).map(|(done, text)| Todo { text: prose::plain(text), state: if done { State::Done } else { State::Waiting } }).collect();
    if let Some(next) = todos.iter_mut().find(|todo| todo.state == State::Waiting) {
        next.state = State::Doing;
    }
    todos
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All that a recorded turn says.
    pub fn heard(host: Host, stream: &str) -> Vec<Said> {
        let mut reader = host.reader();
        stream.lines().filter_map(|line| serde_json::from_str(line).ok()).flat_map(|line| reader.read(&line)).collect()
    }

    pub fn spoken(said: &[Said]) -> Vec<String> {
        let mut texts: Vec<String> = Vec::new();
        for said in said {
            match said {
                Said::Speaks => texts.push(String::new()),
                Said::Text(piece) => texts.last_mut().unwrap().push_str(piece),
                _ => {}
            }
        }
        texts
    }

    #[test]
    fn a_program_is_known_by_its_name_and_no_other() {
        assert_eq!(HOSTS.map(|host| Host::named(host.program())), HOSTS.map(Some));
        assert_eq!(Host::named("gemini"), None);
        assert!(HOSTS.iter().all(|host| !fastpencil_core::live::HOSTS.contains(&host.hand())));
    }

    #[test]
    fn both_go_on_with_a_conversation_and_ask_nobody() {
        for host in HOSTS {
            let (first, next) = (host.arguments(None).join(" "), host.arguments(Some("abc")).join(" "));
            assert!(!first.contains("resume") && next.contains("resume") && next.contains("abc"), "{next}");
            assert!(first.contains("--dangerously") && next.contains("--dangerously"));
        }
    }

    #[test]
    fn a_command_is_told_by_what_it_does() {
        assert_eq!(told("fastpencil -w shop -f shop edit -o /tmp/a.png - <<'END'\nset A x=1\nEND", Some("Set A")), "Drawing on the canvas");
        assert_eq!(told("cd /x && /a/bin/fastpencil -f a.fig edit 'vary \"Hero\" \"Long\"'", None), "Making variants");
        assert_eq!(told("fastpencil --as Ana shot Home -o a.png", None), "Looking at the picture");
        assert_eq!(told("ls -la", Some("List files")), "List files");
        assert_eq!(told("ls -la", None), "Running a command");
        assert_eq!(told("cat fastpencil.md", None), "Running a command");
    }

    #[test]
    fn boxes_in_a_text_are_a_plan() {
        let todos = boxes("Here:\n- [x] **Header**\n- [ ] Cards\n* [ ] Footer\n- a point");
        assert_eq!(todos.iter().map(|todo| (todo.text.as_str(), todo.state)).collect::<Vec<_>>(), [("Header", State::Done), ("Cards", State::Doing), ("Footer", State::Waiting)]);
    }
}
