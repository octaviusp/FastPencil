//! A server on a free port of this Mac, over a folder of its own, and a small HTTP client for it.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fastpencil_server::{Config, Server};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

pub const ADMIN: &str = "the-admin-key-of-the-tests-0123456789";
pub const ORIGIN: &str = "http://design.test";
pub const PATIENCE: Duration = Duration::from_secs(20);

pub fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// An empty folder, removed when dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("fp-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub type Lines = Arc<Mutex<Vec<String>>>;

pub fn config(folder: &Folder, lines: &Lines) -> Config {
    let mut config = Config::new(folder.0.join("data"), ORIGIN.into());
    config.web = folder.0.join("web");
    config.listen = ([127, 0, 0, 1], 0).into();
    config.admin_key = Some(ADMIN.into());
    config.gap = Duration::from_millis(10);
    let lines = Arc::clone(lines);
    config.log = Arc::new(move |line| lines.lock().unwrap().push(line.to_owned()));
    config
}

pub struct Test {
    pub server: Option<Server>,
    pub addr: SocketAddr,
    pub config: Config,
    pub logs: Lines,
    pub folder: Folder,
}

impl Test {
    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    pub async fn with(set: impl FnOnce(&mut Config)) -> Self {
        let folder = Folder::new();
        let logs = Lines::default();
        let mut config = config(&folder, &logs);
        set(&mut config);
        let server = Server::start(config.clone()).await.unwrap();
        Self { addr: server.addr, server: Some(server), config, logs, folder }
    }

    pub async fn restart(&mut self) {
        self.stop().await;
        let server = Server::start(self.config.clone()).await.unwrap();
        self.addr = server.addr;
        self.server = Some(server);
    }

    pub async fn stop(&mut self) {
        if let Some(server) = self.server.take() {
            server.stop().await;
        }
    }

    pub async fn collect(&self) {
        self.server.as_ref().unwrap().collect().await;
    }

    pub fn advance(&self, seconds: u64) {
        self.config.clock.advance(Duration::from_secs(seconds));
    }

    /// As the admin of the environment.
    pub fn admin(&self) -> Client {
        self.bearer(ADMIN)
    }

    pub fn bearer(&self, key: &str) -> Client {
        Client { addr: self.addr, headers: vec![("Authorization".into(), format!("Bearer {key}"))] }
    }

    pub fn anyone(&self) -> Client {
        Client { addr: self.addr, headers: Vec::new() }
    }

    /// A browser: a cookie, and the origin it sends with what writes.
    pub fn browser(&self, cookie: &str) -> Client {
        Client { addr: self.addr, headers: vec![("Cookie".into(), cookie.into()), ("Origin".into(), ORIGIN.into())] }
    }

    /// A key of a role, and its id.
    pub fn key(&self, name: &str, role: &str) -> (String, String) {
        let made = self.admin().post("/api/keys", &json!({"name": name, "role": role})).expect(201).json();
        (made["key"].as_str().unwrap().into(), made["id"].as_str().unwrap().into())
    }

    /// The session cookie that logging in with `key` gives.
    pub fn login(&self, key: &str) -> String {
        let reply = self.anyone().post("/api/login", &json!({ "key": key })).expect(204);
        reply.header("set-cookie").unwrap().split(';').next().unwrap().to_owned()
    }

    /// A share of a design: its id, its token and the cookie it gives.
    pub fn share(&self, design: &str) -> (String, String, String) {
        let made = self.admin().post(&format!("/api/designs/{design}/shares"), &json!({})).expect(201).json();
        let url = made["url"].as_str().unwrap().strip_prefix(&format!("{ORIGIN}/s/")).unwrap().to_owned();
        let opened = self.anyone().get(&format!("/s/{url}")).expect(303);
        let cookie = opened.header("set-cookie").unwrap().split(';').next().unwrap().to_owned();
        (made["id"].as_str().unwrap().into(), url, cookie)
    }

    pub fn put(&self, bytes: &[u8]) -> String {
        let name = hash(bytes);
        let reply = self.admin().send("PUT", &format!("/api/blobs/{name}"), bytes);
        assert!(reply.status == 201 || reply.status == 200, "{}", reply.text());
        name
    }

    /// Uploads a design of its own and returns its manifest: a fig, a picture and a page.
    pub fn manifest(&self, tag: &str) -> Value {
        let parts = [format!("fig {tag}"), format!("png {tag}"), format!("pack {tag}")];
        let [fig, png, pack] = parts.each_ref().map(|part| (self.put(part.as_bytes()), part.len()));
        json!({
            "fig": {"hash": fig.0, "size": fig.1},
            "media": [{"name": "images/a", "hash": png.0, "size": png.1, "type": "image/png"}],
            "pages": [{"id": "0:1", "name": "Home", "pack": pack.0, "size": pack.1, "layers": 12}],
        })
    }

    /// A design of one version, and its id.
    pub fn design(&self, name: &str) -> String {
        let sent = json!({"name": name, "folder": "work", "manifest": self.manifest(name)});
        self.admin().post("/api/designs", &sent).expect(201).json()["id"].as_str().unwrap().into()
    }

    pub fn publish(&self, design: &str, base: i64, tag: &str) -> Reply {
        let sent = json!({"base": base, "manifest": self.manifest(tag)});
        self.admin().post(&format!("/api/designs/{design}/versions"), &sent)
    }

    pub fn live(&self, client: &Client, design: &str) -> Live {
        client.live(&format!("/api/designs/{design}/live")).unwrap()
    }
}

#[derive(Clone)]
pub struct Client {
    pub addr: SocketAddr,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|_| panic!("not JSON ({}): {}", self.status, self.text()))
    }

    #[track_caller]
    pub fn expect(self, status: u16) -> Self {
        assert_eq!(self.status, status, "{}", self.text());
        if status >= 400 {
            assert!(self.json()["error"].is_string(), "{}", self.text());
        }
        self
    }
}

fn head(reader: &mut impl io::BufRead) -> io::Result<(u16, Vec<(String, String)>)> {
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let status = line.split(' ').nth(1).and_then(|status| status.parse().ok()).ok_or_else(|| io::Error::other(format!("no status: {line:?}")))?;
    let mut headers = Vec::new();
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.trim_end().split_once(':') else { return Ok((status, headers)) };
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
}

/// The body of a chunked answer.
pub struct Chunked<R> {
    inner: R,
    left: usize,
    over: bool,
}

impl<R: io::BufRead> Read for Chunked<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.over {
            return Ok(0);
        }
        if self.left == 0 {
            let mut line = String::new();
            self.inner.read_line(&mut line)?;
            if line == "\r\n" {
                line.clear();
                self.inner.read_line(&mut line)?;
            }
            self.left = usize::from_str_radix(line.trim(), 16).map_err(|_| io::Error::from(io::ErrorKind::UnexpectedEof))?;
            if self.left == 0 {
                self.over = true;
                return Ok(0);
            }
        }
        let most = out.len().min(self.left);
        let read = self.inner.read(&mut out[..most])?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= read;
        Ok(read)
    }
}

impl Client {
    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn without(mut self, name: &str) -> Self {
        self.headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        self
    }

    pub fn open(&self, method: &str, path: &str, length: Option<usize>) -> TcpStream {
        let mut stream = TcpStream::connect(self.addr).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.set_write_timeout(Some(PATIENCE)).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        if self.headers.iter().all(|(name, _)| name != "Host") {
            head += "Host: test\r\n";
        }
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some(length) = length {
            head.push_str(&format!("Content-Length: {length}\r\n"));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        stream
    }

    pub fn send(&self, method: &str, path: &str, body: &[u8]) -> Reply {
        let writes = !matches!(method, "GET" | "HEAD");
        let mut stream = self.open(method, path, writes.then_some(body.len()));
        // A server that refuses may close before it has taken everything.
        let _ = stream.write_all(body);
        Self::reply(stream)
    }

    pub fn reply(stream: TcpStream) -> Reply {
        let mut reader = BufReader::new(stream);
        let (status, headers) = head(&mut reader).unwrap();
        let chunked = headers.iter().any(|(name, value)| name.eq_ignore_ascii_case("transfer-encoding") && value == "chunked");
        let mut body = Vec::new();
        if chunked {
            Chunked { inner: reader, left: 0, over: false }.read_to_end(&mut body).unwrap();
        } else {
            let _ = reader.read_to_end(&mut body);
        }
        Reply { status, headers, body }
    }

    pub fn get(&self, path: &str) -> Reply {
        self.send("GET", path, b"")
    }

    pub fn post(&self, path: &str, body: &Value) -> Reply {
        self.send("POST", path, body.to_string().as_bytes())
    }

    pub fn patch(&self, path: &str, body: &Value) -> Reply {
        self.send("PATCH", path, body.to_string().as_bytes())
    }

    pub fn delete(&self, path: &str) -> Reply {
        self.send("DELETE", path, b"")
    }

    /// Opens a live stream, or says what was answered instead.
    pub fn live(&self, path: &str) -> Result<Live, Reply> {
        let stream = self.open("GET", path, None);
        let socket = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        let (status, headers) = head(&mut reader).unwrap();
        if status != 200 {
            let mut body = Vec::new();
            let _ = reader.read_to_end(&mut body);
            return Err(Reply { status, headers, body });
        }
        Ok(Live { headers: Reply { status, headers, body: Vec::new() }, socket, events: BufReader::new(Chunked { inner: reader, left: 0, over: false }) })
    }
}

pub struct Live {
    pub headers: Reply,
    pub socket: TcpStream,
    events: BufReader<Chunked<BufReader<TcpStream>>>,
}

impl Live {
    /// The next event and its data, or nothing when the stream ends. A comment is `beat`.
    pub fn any(&mut self) -> Option<(String, Value)> {
        let (mut event, mut data) = (String::new(), Value::Null);
        loop {
            let mut line = String::new();
            match self.events.read_line(&mut line) {
                Ok(0) => return None,
                Ok(_) => {}
                Err(error) if matches!(error.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset) => return None,
                Err(error) => panic!("the stream stayed silent: {error}"),
            }
            let line = line.trim_end();
            if line.is_empty() {
                return Some((event, data));
            } else if line.starts_with(':') {
                event = "beat".into();
            } else if let Some(name) = line.strip_prefix("event: ") {
                event = name.into();
            } else if let Some(text) = line.strip_prefix("data: ") {
                data = serde_json::from_str(text).unwrap();
            } else if let Some(wait) = line.strip_prefix("retry: ") {
                (event, data) = ("retry".into(), wait.parse().unwrap());
            }
        }
    }

    /// The data of the next event of a kind.
    pub fn next(&mut self, kind: &str) -> Value {
        loop {
            let (event, data) = self.any().unwrap_or_else(|| panic!("the stream ended before a {kind}"));
            if event == kind {
                return data;
            }
        }
    }

    /// Reads to the end, which must come.
    pub fn ends(&mut self) {
        while self.any().is_some() {}
    }
}
