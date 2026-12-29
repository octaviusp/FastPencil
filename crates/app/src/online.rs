//! Designs online, for whoever has one open: the button that sends it, and what others push to a
//! live one as it comes. The CLI beside this program does all of it; nothing here is waited for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use fastpencil_core::online::{self, Link};

/// The least time between two followers of one design.
const AGAIN: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Errand {
    Push,
    /// Sends it because it is live, so nobody asked and only trouble is told.
    Quiet,
    Share,
}

/// What came of an errand: the address to give, or what to do about it.
pub struct Back {
    pub path: PathBuf,
    pub errand: Errand,
    pub said: Result<String, String>,
}

/// How a design stands against the one online.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Here,
    Sending,
    /// It has changes that are not there.
    Ahead,
    Same,
    Live,
    Trouble,
}

impl Standing {
    pub fn label(self) -> &'static str {
        match self {
            Self::Here => "Push online",
            Self::Sending => "Sending",
            Self::Ahead => "Push",
            Self::Same => "Online",
            Self::Live => "Live",
            Self::Trouble => "Not sent",
        }
    }
}

pub struct Online {
    links: Vec<Link>,
    /// Whether there is a server to send to.
    pub served: bool,
    /// On its way, and whether it changed again since.
    sending: HashMap<PathBuf, bool>,
    give: Sender<Back>,
    back: Receiver<Back>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Those that bring what others push to the live designs that are open.
    followers: Vec<(Link, Child, Instant)>,
}

/// The CLI comes beside the app, in its bundle and where cargo puts both.
fn cli() -> Result<Command, String> {
    let beside = std::env::current_exe().ok().map(|own| own.with_file_name("fastpencil")).filter(|cli| cli.exists());
    let mut command = Command::new(beside.ok_or("the fastpencil command is not beside this app: install FastPencil again")?);
    command.stdin(Stdio::null());
    Ok(command)
}

impl Online {
    /// `wake` is called on another thread when an errand is done.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (give, back) = channel();
        Self { links: online::links(), served: !online::servers().is_empty(), sending: HashMap::new(), give, back, wake: Arc::new(wake), followers: Vec::new() }
    }

    /// Brings what others sent since, for whoever has set this Mac up. Nobody waits for it.
    pub fn sync() {
        if online::name().is_some() {
            std::thread::spawn(|| cli().and_then(|mut cli| cli.arg("sync").stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|error| error.to_string())));
        }
    }

    pub fn link(&self, path: &Path) -> Option<&Link> {
        self.links.iter().find(|link| link.path == path)
    }

    pub fn standing(&self, path: &Path) -> Standing {
        let date = |path: &Path| std::fs::metadata(path).and_then(|data| data.modified()).ok();
        match self.link(path) {
            _ if self.sending.contains_key(path) => Standing::Sending,
            None => Standing::Here,
            Some(link) if !link.trouble.is_empty() => Standing::Trouble,
            Some(link) if link.live => Standing::Live,
            // What was sent has the date the design had then.
            Some(link) if link.base().and_then(|base| date(&base)) < date(path) => Standing::Ahead,
            Some(_) => Standing::Same,
        }
    }

    pub fn send(&mut self, path: &Path, errand: Errand) {
        if errand != Errand::Share {
            if let Some(again) = self.sending.get_mut(path) {
                *again = true;
                return;
            }
            self.sending.insert(path.to_owned(), false);
        }
        let (path, give, wake) = (path.to_owned(), self.give.clone(), Arc::clone(&self.wake));
        std::thread::spawn(move || {
            let verb = if errand == Errand::Share { "share" } else { "push" };
            let run = || {
                let done = cli()?.arg(verb).arg("-f").arg(&path).args(["--as", "You"]).output().map_err(|error| fastpencil_core::said(&error))?;
                let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().trim_start_matches("fastpencil: ").to_owned();
                if done.status.success() { Ok(text(&done.stdout).split_whitespace().next().unwrap_or_default().to_owned()) } else { Err(text(&done.stderr)) }
            };
            let said = run();
            let _ = give.send(Back { path, errand, said });
            wake();
        });
    }

    /// Reads again how things stand, and follows the live ones of `open`. Gives what came back.
    pub fn look<'a>(&mut self, open: impl Iterator<Item = &'a PathBuf>) -> (bool, Vec<Back>) {
        let links = online::links();
        let served = !online::servers().is_empty();
        let changed = links != self.links || served != self.served;
        self.served = served;
        self.links = links;
        let wanted: Vec<&Link> = open.filter_map(|path| self.links.iter().find(|link| link.live && link.path == *path)).collect();
        let same = |a: &Link, b: &Link| a.path == b.path && a.url == b.url && a.id == b.id;
        self.followers.retain_mut(|(link, child, since)| {
            // One that ended, as when its key did, is begun again after a while.
            let ended = since.elapsed() > AGAIN && !matches!(child.try_wait(), Ok(None));
            let keep = !ended && wanted.iter().any(|wanted| same(wanted, link));
            if !keep {
                let _ = child.kill().and_then(|()| child.wait());
            }
            keep
        });
        for link in wanted {
            if !self.followers.iter().any(|(known, ..)| same(known, link))
                && let Ok(child) = cli().and_then(|mut cli| cli.arg("follow").arg("-f").arg(&link.path).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|error| error.to_string()))
            {
                self.followers.push((link.clone(), child, Instant::now()));
            }
        }
        let back: Vec<Back> = self.back.try_iter().collect();
        for back in back.iter().filter(|back| back.errand != Errand::Share) {
            if self.sending.remove(&back.path) == Some(true) {
                self.send(&back.path, Errand::Quiet);
            }
        }
        (changed || !back.is_empty(), back)
    }
}

impl Drop for Online {
    fn drop(&mut self) {
        for (_, child, _) in &mut self.followers {
            let _ = child.kill().and_then(|()| child.wait());
        }
    }
}
