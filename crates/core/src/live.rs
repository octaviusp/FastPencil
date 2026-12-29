//! Who is working on what, for a viewer to show: each command that changes a design, or reads
//! the brief of an area, adds a line to a file on this Mac. It never leaves it.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Past this the file starts over; readers are at its end by then.
const MOST: u64 = 256 * 1024;
/// The layers one line names. More than that is one change to a person.
const LAYERS: usize = 400;

/// How far the work on an area is, as far as it has been told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The area is there and nobody has come yet.
    Waiting,
    /// An agent read its brief.
    Starting,
    Designing,
    Done,
}

const STATES: [(State, &str); 4] = [(State::Waiting, "waiting"), (State::Starting, "starting"), (State::Designing, "designing"), (State::Done, "done")];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Milliseconds since 1970.
    pub when: u64,
    pub state: State,
    pub file: PathBuf,
    /// What the agent calls itself, or the program it runs in.
    pub who: String,
    /// The area it keeps to, as it named it.
    pub area: Option<String>,
    /// The ids of the layers it made or changed, in order; none when it only arrived.
    pub layers: Vec<String>,
}

/// The folder of what the CLI and the viewer share.
pub fn folder() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let base = base.or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")));
    Some(base?.join("fastpencil"))
}

/// What [`host`] can answer, which names a program and not an agent.
pub const HOSTS: [&str; 5] = ["Claude", "Codex", "Cursor", "Gemini", "Terminal"];

/// The program an agent runs in, by what it leaves in the environment.
pub fn host() -> &'static str {
    let set = |name: &str| std::env::var_os(name).is_some();
    match () {
        () if set("CLAUDECODE") => "Claude",
        () if set("CODEX_THREAD_ID") || set("CODEX_SANDBOX") || set("CODEX_CI") => "Codex",
        () if set("CURSOR_AGENT") => "Cursor",
        () if set("GEMINI_CLI") => "Gemini",
        () => "Terminal",
    }
}

/// The time as events tell it: milliseconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

impl Event {
    pub fn new(state: State, file: PathBuf, who: String, area: Option<String>, layers: Vec<String>) -> Self {
        Self { when: now(), state, file, who, area, layers }
    }

    /// How long ago it was told.
    pub fn age(&self) -> Duration {
        Duration::from_millis(now().saturating_sub(self.when))
    }

    fn line(&self) -> String {
        let clean = |text: &str| text.replace(['\t', '\n', '\r'], " ");
        let layers = &self.layers[..self.layers.len().min(LAYERS)];
        let state = STATES.iter().find(|(state, _)| *state == self.state).map_or("", |(_, name)| name);
        format!("{}\t{state}\t{}\t{}\t{}\t{}\n", self.when, clean(&self.file.to_string_lossy()), clean(&self.who), clean(self.area.as_deref().unwrap_or("")), layers.join(","))
    }

    fn read(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let (when, state) = (parts.next()?.parse().ok()?, parts.next()?);
        let (file, who, area, layers) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        Some(Self {
            when,
            state: STATES.iter().find(|(_, name)| *name == state)?.0,
            file: file.into(),
            who: who.to_owned(),
            area: Some(area.to_owned()).filter(|area| !area.is_empty()),
            layers: layers.split(',').filter(|id| !id.is_empty()).map(str::to_owned).collect(),
        })
    }

    /// Adds the event. A viewer is a convenience, so what goes wrong here fails nothing.
    pub fn tell(&self) {
        if let Some(folder) = folder() {
            let _ = std::fs::create_dir_all(&folder).and_then(|()| self.add(&folder.join("live")));
        }
    }

    pub fn add(&self, to: &Path) -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(to)?;
        if file.metadata()?.len() > MOST {
            file.set_len(0)?;
        }
        // One write, so lines of agents that finish together do not mix.
        file.write_all(self.line().as_bytes())
    }
}

/// Reads the events added since the last time.
pub struct Tail {
    path: PathBuf,
    at: u64,
}

impl Tail {
    /// From the start of the file, so one who comes late hears what was told before.
    pub fn new(path: PathBuf) -> Self {
        Self { path, at: 0 }
    }

    pub fn news(&mut self) -> Vec<Event> {
        let Ok(mut file) = std::fs::File::open(&self.path) else { return Vec::new() };
        let size = file.metadata().map_or(0, |data| data.len());
        if size < self.at {
            self.at = 0;
        }
        let mut text = Vec::new();
        if size == self.at || file.seek(SeekFrom::Start(self.at)).and_then(|_| file.read_to_end(&mut text)).is_err() {
            return Vec::new();
        }
        // A line without its end is still being written.
        let whole = text.iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1);
        self.at += whole as u64;
        String::from_utf8_lossy(&text[..whole]).lines().filter_map(Event::read).collect()
    }

    /// The events read already, of those the file still has.
    pub fn past(&self) -> Vec<Event> {
        let text = std::fs::read(&self.path).unwrap_or_default();
        let read = &text[..text.len().min(self.at as usize)];
        String::from_utf8_lossy(read).lines().filter_map(Event::read).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_arrive_whole_and_once_even_when_the_file_starts_over() {
        let path = std::env::temp_dir().join(format!("fastpencil-live-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut tail = Tail::new(path.clone());
        let event = |who: &str| Event { when: 7, state: State::Designing, file: "/w/a b.fig".into(), who: who.into(), area: Some("1:2".into()), layers: vec!["1:3".into(), "1:4/1:5".into()] };
        std::thread::scope(|scope| {
            for agent in 0..8 {
                let (path, event) = (&path, &event);
                scope.spawn(move || (0..20).for_each(|_| event(&format!("Agent\t{agent}")).add(path).unwrap()));
            }
        });
        let read = tail.news();
        assert_eq!(read.len(), 160);
        assert!(read.iter().all(|one| *one == event(&one.who) && one.who.starts_with("Agent ")));
        assert!(tail.news().is_empty());
        assert_eq!(tail.past(), read);
        std::fs::write(&path, vec![b'x'; MOST as usize + 1]).unwrap();
        assert!(tail.news().is_empty());
        event("Next").add(&path).unwrap();
        assert_eq!(tail.news(), [event("Next")]);
        std::fs::remove_file(path).unwrap();
    }
}
