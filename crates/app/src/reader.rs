//! Reads files that changed on a thread of its own, so that an agent's edit never holds up a
//! frame: a large page takes tens of milliseconds, and a frame has eight. The folders of the start
//! screen are looked through on another.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use fastpencil_core::{Result, live};

use crate::doc::Read;
use crate::home::{self, Project};

/// Between one look through the workspaces and the next.
const PAUSE: Duration = Duration::from_millis(250);

pub struct Done {
    pub path: PathBuf,
    /// When the reading began, as events tell time: what was told by then is in it.
    pub since: u64,
    pub read: Result<Read>,
}

pub struct Reader {
    ask: Sender<(PathBuf, u64)>,
    done: Receiver<Done>,
    reading: HashSet<PathBuf>,
    look: Sender<()>,
    projects: Receiver<Vec<Project>>,
}

impl Reader {
    /// `wake` is called on the reader's thread each time there is something to take.
    pub fn new(wake: impl Fn() + Clone + Send + 'static) -> Self {
        let (ask, asked) = channel::<(PathBuf, u64)>();
        let (give, done) = channel();
        let (look, looks) = channel::<()>();
        let (find, projects) = channel();
        let found = wake.clone();
        std::thread::spawn(move || {
            while looks.recv().is_ok() {
                // Agents ask at every edit: once for all that asked, and not over and over.
                std::thread::sleep(PAUSE);
                looks.try_iter().for_each(drop);
                if find.send(home::projects()).is_err() {
                    return;
                }
                found();
            }
        });
        // One thread, which keeps the text it has laid out from one version to the next.
        std::thread::spawn(move || {
            for (path, page) in asked {
                let since = live::now();
                let read = Read::new(&path, Some(page));
                if give.send(Done { path, since, read }).is_err() {
                    return;
                }
                wake();
            }
        });
        Self { ask, done, reading: HashSet::new(), look, projects }
    }

    /// Looks through the workspaces again.
    pub fn look(&self) {
        let _ = self.look.send(());
    }

    /// The workspaces with their designs, once looked through.
    pub fn projects(&mut self) -> Option<Vec<Project>> {
        self.projects.try_iter().last()
    }

    pub fn ask(&mut self, path: &Path, page: u64) {
        if self.reading.insert(path.to_owned()) {
            let _ = self.ask.send((path.to_owned(), page));
        }
    }

    pub fn busy(&self, path: &Path) -> bool {
        self.reading.contains(path)
    }

    pub fn take(&mut self) -> Vec<Done> {
        let done: Vec<Done> = self.done.try_iter().collect();
        done.iter().for_each(|done| _ = self.reading.remove(&done.path));
        done
    }
}
