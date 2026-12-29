//! Talking to a FastPencil server, with the system's own curl: it brings no library along, and has
//! the proxies and certificates of this Mac. The key goes to it through a pipe, never in a command
//! line that others here could read.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fastpencil_core::online::{self, Server};
use serde_json::Value;

/// How many things go up or down at once.
const AT_ONCE: &str = "8";

pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    /// What was asked for, or in words why not.
    pub fn done(self) -> Result<Self, String> {
        if (200..300).contains(&self.status) { Ok(self) } else { Err(self.why()) }
    }

    pub fn why(&self) -> String {
        let told = self.json()["error"].as_str().map(str::to_owned);
        match self.status {
            401 => "the server does not know this key, or wants one: ask whoever runs it, then fastpencil login <address>".into(),
            403 => told.unwrap_or_else(|| "this key may not do that: ask whoever runs the server for one that may".into()),
            413 => "one of its pictures or videos is larger than the server takes: use a smaller one".into(),
            507 => "the server has no room left: tell whoever runs it".into(),
            status => told.unwrap_or_else(|| format!("the server answered {status}: is that the address of a FastPencil server?")),
        }
    }
}

/// A folder of ours that goes when it is done with.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Result<Self, String> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("fastpencil-online-{}-{count}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|error| format!("{}: {}", path.display(), fastpencil_core::said(&error)))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The address of a server as it is kept: whole, and with no slash at the end. A key does not go
/// over a line anybody can read, but to this Mac itself.
pub fn address(text: &str) -> Result<String, String> {
    let text = text.trim();
    let whole = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
    let (scheme, rest) = whole.split_once("://").unwrap_or_default();
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default().to_lowercase();
    let clean = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    let here = ["localhost", "127.0.0.1", "[::1]"].iter().any(|own| host == *own || host.strip_prefix(own).is_some_and(|port| port.starts_with(':')));
    match scheme {
        _ if !clean => Err(format!("\"{text}\" is not the address of a server, as https://design.example.com")),
        "https" => Ok(format!("https://{host}")),
        "http" if here => Ok(format!("http://{host}")),
        "http" => Err(format!("over http anyone on the way could read your key: use https://{host}")),
        _ => Err(format!("\"{text}\" is not an address of the web")),
    }
}

/// A line of curl's own settings.
fn setting(name: &str, value: &str) -> String {
    let safe = value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t");
    format!("{name} = \"{safe}\"\n")
}

fn curl() -> Command {
    let mut command = Command::new("/usr/bin/curl");
    // With no settings of the person's, and nowhere else than where it was sent: it has the key.
    command.args(["-q", "--config", "-", "--silent", "--globoff", "--proto", "=https,http", "--connect-timeout", "8"]);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn failed(code: Option<i32>, server: &Server) -> String {
    let host = server.url.split("://").last().unwrap_or_default();
    match code {
        Some(6) => format!("{host} is not found: no network, or a VPN it needs is off"),
        Some(7) => format!("{host} does not answer: it may be down, or need a VPN"),
        Some(28) => format!("{host} took too long to answer: send it again"),
        Some(35 | 51 | 58 | 60) => format!("the certificate of {host} is not to be trusted, so the key was not sent"),
        _ => format!("the line to {host} broke: send it again"),
    }
}

fn run(server: &Server, settings: &str, parallel: bool) -> Result<Vec<u8>, String> {
    let mut command = curl();
    if parallel {
        command.args(["--parallel", "--parallel-max", AT_ONCE]);
    }
    let mut child = command.spawn().map_err(|error| format!("curl: {}", fastpencil_core::said(&error)))?;
    // One that ended already says why below.
    let _ = child.stdin.take().map(|mut pipe| pipe.write_all(settings.as_bytes()));
    let done = child.wait_with_output().map_err(|error| fastpencil_core::said(&error))?;
    if done.status.success() { Ok(done.stdout) } else { Err(failed(done.status.code(), server)) }
}

/// Who asks: by the key, if the server gave one, and by the name of whoever works here.
fn known(server: &Server) -> String {
    let key = (!server.key.is_empty()).then(|| setting("header", &format!("Authorization: Bearer {}", server.key)));
    let name = online::name().map(|name| {
        let safe = |byte: u8| if byte.is_ascii_alphanumeric() { char::from(byte).to_string() } else { format!("%{byte:02X}") };
        setting("header", &format!("X-Fastpencil-Name: {}", name.bytes().map(safe).collect::<String>()))
    });
    key.into_iter().chain(name).collect()
}

/// Asks one thing.
pub fn ask(server: &Server, method: &str, path: &str, body: Option<&Value>) -> Result<Answer, String> {
    ask_after(server, &[], method, path, body)
}

/// Sends files up, then asks one thing, all over one connection: where the server is far, each
/// new one costs more than what goes through it. What did not arrive is for the answer to tell.
pub fn ask_after(server: &Server, files: &[(String, PathBuf)], method: &str, path: &str, body: Option<&Value>) -> Result<Answer, String> {
    let sent = |(path, file): &(String, PathBuf)| {
        let file = file.display().to_string();
        known(server) + &setting("url", &format!("{}{path}", server.url)) + &setting("upload-file", &file) + &setting("output", "/dev/null") + "speed-limit = 100\nspeed-time = 30\nnext\n"
    };
    let mut settings = files.iter().map(sent).collect::<String>() + &known(server) + &setting("url", &format!("{}{path}", server.url)) + &setting("request", method) + &setting("write-out", "\n%{http_code}") + &setting("max-time", "60");
    let scratch = Scratch::new()?;
    if let Some(body) = body {
        // From a file: a manifest of many pictures is longer than a line of settings may be.
        let file = scratch.0.join("body");
        std::fs::write(&file, body.to_string()).map_err(|error| fastpencil_core::said(&error))?;
        settings += &(setting("header", "Content-Type: application/json") + &setting("data-binary", &format!("@{}", file.display())));
    }
    let mut out = run(server, &settings, false)?;
    let end = out.iter().rposition(|&byte| byte == b'\n').unwrap_or(0);
    let status = std::str::from_utf8(&out[(end + 1).min(out.len())..]).ok().and_then(|code| code.trim().parse().ok()).unwrap_or(0);
    out.truncate(end);
    Ok(Answer { status, body: out })
}

/// Moves many files at once, each a path at the server and a file here, up or down.
pub fn carry(server: &Server, files: &[(String, PathBuf)], up: bool) -> Result<(), String> {
    match carry_each(server, files, up)?.into_iter().find(|code| !(200..300).contains(code)) {
        Some(status) => Err(Answer { status, body: Vec::new() }.why()),
        None => Ok(()),
    }
}

/// The same, with what the server answered for each.
pub fn carry_each(server: &Server, files: &[(String, PathBuf)], up: bool) -> Result<Vec<u16>, String> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let each: Vec<String> = files
        .iter()
        .enumerate()
        .map(|(at, (path, file))| {
            let place = file.display().to_string();
            let ways = if up { setting("upload-file", &place) + &setting("output", "/dev/null") } else { setting("output", &place) };
            // As it is kept: a pack is not opened on the way.
            known(server) + &setting("url", &format!("{}{path}", server.url)) + &ways + &setting("write-out", &format!("{at} %{{http_code}}\n")) + "speed-limit = 100\nspeed-time = 30\n"
        })
        .collect();
    let told = run(server, &each.join("next\n"), true)?;
    // They end in any order.
    let mut codes = vec![0; files.len()];
    for (at, code) in String::from_utf8_lossy(&told).lines().filter_map(|line| line.trim().split_once(' ')) {
        if let (Some(place), Ok(code)) = (at.parse().ok().and_then(|at: usize| codes.get_mut(at)), code.parse()) {
            *place = code;
        }
    }
    if codes.contains(&0) { Err(failed(None, server)) } else { Ok(codes) }
}

/// Listens to a design until the line ends or whoever started this has, giving each event's name and what it says, for as long
/// as `heard` wants more.
pub fn listen(server: &Server, path: &str, mut heard: impl FnMut(&str, Value) -> bool) -> Result<(), String> {
    let settings = known(server) + &setting("url", &format!("{}{path}", server.url)) + "no-buffer\nfail\nkeepalive-time = 20\n";
    let mut child = curl().spawn().map_err(|error| format!("curl: {}", fastpencil_core::said(&error)))?;
    let _ = child.stdin.take().map(|mut pipe| pipe.write_all(settings.as_bytes()));
    let mut out = child.stdout.take().ok_or("curl has no output")?;
    let (mut kept, mut some) = (Vec::new(), [0u8; 8192]);
    // The server says something every few seconds, so an orphan learns of it soon.
    'line: while let Ok(count @ 1..) = out.read(&mut some) {
        if std::os::unix::process::parent_id() == 1 {
            break;
        }
        kept.extend_from_slice(&some[..count]);
        while let Some(end) = kept.windows(2).position(|pair| pair == b"\n\n") {
            let event: Vec<u8> = kept.drain(..end + 2).collect();
            let event = String::from_utf8_lossy(&event);
            let field = |name: &str| event.lines().find_map(|line| line.strip_prefix(name)).map(str::trim_start);
            if let (Some(name), Some(data)) = (field("event:"), field("data:"))
                && !heard(name, serde_json::from_str(data).unwrap_or(Value::Null))
            {
                break 'line;
            }
        }
        // Nothing the server says is this long.
        if kept.len() > 1 << 20 {
            break;
        }
    }
    let _ = child.kill();
    let ended = child.wait().map_err(|error| fastpencil_core::said(&error))?;
    if ended.code() == Some(22) { Err("the server does not let this key watch it".into()) } else { Ok(()) }
}

/// Reads a key where it does not show: typed with no echo, or given through a pipe.
pub fn key(ask: &str) -> Result<String, String> {
    use std::io::IsTerminal as _;
    let typed = std::io::stdin().is_terminal();
    let echo = |on: bool| Command::new("/bin/stty").arg(if on { "echo" } else { "-echo" }).stdin(Stdio::inherit()).status();
    if typed {
        eprint!("{ask}");
        let _ = echo(false);
    }
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line);
    if typed {
        let _ = echo(true);
        eprintln!();
    }
    read.map_err(|error| fastpencil_core::said(&error))?;
    let key = line.trim();
    if key.is_empty() || key.contains(char::is_whitespace) || key.chars().any(char::is_control) { Err("no key was given: paste it when asked, or pipe it in".into()) } else { Ok(key.to_owned()) }
}

/// A file read whole.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("{}: {}", path.display(), fastpencil_core::said(&error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_only_goes_where_nobody_reads_it() {
        assert_eq!(address("Design.Example.com/d/abc").unwrap(), "https://design.example.com");
        assert_eq!(address("http://localhost:8080/").unwrap(), "http://localhost:8080");
        for wrong in ["http://design.example.com", "http://localhost.example.com", "ftp://x.y", "", "https://", "https://a b", "https://me@x.y", "http://127.0.0.1.example.com"] {
            assert!(address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_setting_stays_one_setting() {
        assert_eq!(setting("url", "a\"\nheader = \"x\\"), "url = \"a\\\"\\nheader = \\\"x\\\\\"\n");
    }
}
