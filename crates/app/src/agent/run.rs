//! One turn of an agent: its program, started in the folder of the design, told what to do and
//! read line by line on a thread of its own.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use super::{Host, Said, folders};

/// What is kept of what a program says went wrong.
const TAIL: usize = 4096;
/// How long the last words of one that failed are waited for: what it started may keep them open.
const LAST: Duration = Duration::from_millis(300);

/// How long the end of an answer is, which matters more: this Mac may have much to do.
const LAST_LINES: Duration = Duration::from_secs(2);

/// Ends a program and all it started when its pipe closes: this app closes it to stop an agent, and
/// the system does if the app dies, since what asks nobody must not go on with nobody watching.
/// Agents give their commands groups of their own, so those are looked for before any is told.
/// Each has two seconds to end by itself.
const GUARD: &str = r#"
read -r _
all="$1 $(ps -Ao pid=,ppid=,pgid= | awk -v top="$1" '
  { up[$1] = $2; group[$1] = $3 }
  END { for (p in up) { q = p; while (q > 1 && q != top) q = up[q]; if (q == top && group[p] > 1 && group[p] != top) print group[p] } }
' | sort -u)"
tell() { for g in $all; do kill "-$1" -- "-$g" 2>/dev/null; done; }
tell TERM
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  left=
  for g in $all; do kill -0 -- "-$g" 2>/dev/null && left=1; done
  [ -z "$left" ] && exit
  sleep 0.1
done
tell KILL
"#;

fn guard(group: u32) -> std::io::Result<Child> {
    Command::new("/bin/sh").args(["-c", GUARD, "guard", &group.to_string()]).env("PATH", "/usr/bin:/bin").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn()
}

pub struct Run {
    said: Receiver<Said>,
    /// Closed, it ends the program: see [`GUARD`].
    leash: Mutex<Option<ChildStdin>>,
    /// It ended, so its number may be another program's by now.
    over: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
}

/// What a turn is about.
pub struct Turn<'a> {
    pub host: Host,
    pub program: PathBuf,
    pub session: Option<&'a str>,
    pub folder: &'a Path,
    /// What it goes by on the canvas.
    pub name: &'a str,
    pub words: String,
}

impl Run {
    /// Starts a turn. `wake` is called on another thread whenever there is something to hear.
    pub fn start(turn: Turn, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        let program = turn.program;
        let mut command = Command::new(&program);
        // The FastPencil beside this app comes first, so both are of one version.
        let beside = std::env::current_exe().ok().and_then(|own| Some(own.parent()?.to_path_buf())).filter(|folder| folder.join("fastpencil").exists());
        let own = program.parent().map(Path::to_path_buf);
        let path = std::env::join_paths(beside.into_iter().chain(own).chain(folders())).map_err(|error| error.to_string())?;
        command.args(turn.host.arguments(turn.session)).current_dir(turn.folder).env("PATH", path).env("FASTPENCIL_AS", turn.name);
        // An app started by an agent is not one of its commands.
        for inherited in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT", "CODEX_THREAD_ID", "CODEX_SANDBOX", "CODEX_CI"] {
            command.env_remove(inherited);
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
        let mut child = command.spawn().map_err(|error| format!("{} did not start: {}", turn.host.name(), fastpencil_core::said(&error)))?;
        // None works without its guard.
        let mut guard = guard(child.id()).map_err(|error| {
            let _ = child.kill();
            let _ = child.wait();
            fastpencil_core::said(&error)
        })?;
        let leash = Mutex::new(guard.stdin.take());
        let (give, said) = channel();
        let (over, stopped) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (input, output, trouble) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let words = turn.words;
        std::thread::spawn(move || {
            // One that ends without reading it says why by itself.
            let _ = input.map(|mut input| input.write_all(words.as_bytes()));
        });
        let last = Arc::new(Mutex::new(Vec::new()));
        let ((hears, all), kept) = (channel::<()>(), Arc::clone(&last));
        std::thread::spawn(move || {
            let _open = hears;
            let (mut from, mut piece) = (trouble, [0; 1024]);
            while let Some(read) = from.as_mut().and_then(|from| from.read(&mut piece).ok()).filter(|read| *read > 0) {
                let Ok(mut kept) = kept.lock() else { return };
                kept.extend_from_slice(&piece[..read]);
                let over = kept.len().saturating_sub(TAIL);
                kept.drain(..over);
            }
        });
        let mut reader = turn.host.reader();
        let end = Arc::new(Mutex::new(None));
        let (reads, all_read) = channel::<()>();
        let (tells, wakes, ends, past) = (give.clone(), Arc::clone(&wake), Arc::clone(&end), Arc::clone(&over));
        std::thread::spawn(move || {
            let _open = reads;
            for line in output.into_iter().flat_map(|output| BufReader::new(output).split(b'\n')).map_while(Result::ok) {
                let Ok(line) = serde_json::from_slice(&line) else { continue };
                for said in reader.read(&line) {
                    // It is over when the program is, which may still say why it failed.
                    if let Said::Ends(how) = said {
                        let _ = ends.lock().map(|mut end| *end = Some(how));
                    } else if !past.load(Ordering::SeqCst) {
                        let _ = tells.send(said);
                        wakes();
                    }
                }
            }
        });
        let (ended, asked) = (Arc::clone(&over), Arc::clone(&stopped));
        let host = turn.host;
        std::thread::spawn(move || {
            let status = child.wait();
            // What it leaves running, as a server, may hold its pipes: it is not waited for.
            let _ = all_read.recv_timeout(LAST_LINES);
            ended.store(true, Ordering::SeqCst);
            if !asked.load(Ordering::SeqCst) {
                let _ = guard.kill();
            }
            // Of one that was stopped, it is over when all it started is.
            let _ = guard.wait();
            let end = end.lock().ok().and_then(|mut end| end.take());
            let how = match end {
                Some(Ok(())) => Ok(()),
                Some(Err(why)) if !why.trim().is_empty() => Err(why),
                None if status.as_ref().is_ok_and(std::process::ExitStatus::success) => Ok(()),
                _ => {
                    let _ = all.recv_timeout(LAST);
                    Err(last.lock().map(|last| String::from_utf8_lossy(&last).trim().to_owned()).unwrap_or_default())
                }
            };
            let _ = give.send(Said::Ends(how.map_err(|why| explained(host, &why))));
            wake();
        });
        Ok(Self { said, leash, over, stopped })
    }

    pub fn hear(&self) -> Vec<Said> {
        self.said.try_iter().collect()
    }

    /// Whether somebody told it to stop.
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Tells it to stop and, if it does not, makes it.
    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) || self.over.load(Ordering::SeqCst) {
            return;
        }
        drop(self.leash.lock().map(|mut leash| leash.take()));
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Said when the conversation to go on with is not there any more.
pub const LOST: &str = "That conversation is not there any more. Send it again to begin a new one";

/// What went wrong, and what to do about it.
fn explained(host: Host, why: &str) -> String {
    let (lower, last) = (why.to_lowercase(), why.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default().trim());
    if lower.contains("no conversation found") || lower.contains("no rollout found") || lower.contains("session not found") {
        return LOST.into();
    }
    if ["please run /login", "invalid api key", "not logged in", "401 unauthorized", "codex login"].iter().any(|sign| lower.contains(sign)) {
        let sign_in = if host == Host::Claude { "claude" } else { "codex login" };
        return format!("{} is not signed in. Run {sign_in} once in a terminal, then send this again", host.name());
    }
    match last {
        "" => format!("{} ended without a word. Send it again, or run {} in a terminal to see why", host.name(), host.program()),
        last => last.chars().take(400).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trouble_says_what_to_do() {
        assert_eq!(explained(Host::Claude, "No conversation found with session ID: 1"), LOST);
        assert!(explained(Host::Claude, "Invalid API key · Please run /login").contains("not signed in"));
        assert!(explained(Host::Codex, "a\nstream error: 401 Unauthorized\n").contains("codex login"));
        assert_eq!(explained(Host::Codex, "one\ntwo\n\n"), "two");
        assert!(explained(Host::Codex, " \n").contains("ended without a word"));
    }

    #[test]
    fn an_agent_does_not_outlive_the_app() {
        // In a group of its own, with a child, as an agent that runs a command.
        let mut agent = Command::new("/bin/sh").args(["-c", "set -m; sleep 60 & echo $! >&2; wait"]).stderr(Stdio::piped()).process_group(0).spawn().unwrap();
        let mut guard = guard(agent.id()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(agent.try_wait().unwrap().is_none(), "nothing happens while the app lives");
        drop(guard.stdin.take()); // what the system does with a pipe of an app that died
        assert!(!agent.wait().unwrap().success());
        guard.wait().unwrap();
        // With `set -m` its command has a group of its own, as those of Claude Code have.
        let mut command = String::new();
        BufReader::new(agent.stderr.take().unwrap()).read_line(&mut command).unwrap();
        assert!(!Command::new("/bin/kill").args(["-0", command.trim()]).stderr(Stdio::null()).status().unwrap().success());
    }
}
