//! Numbers, not checks: run with
//! `cargo test --release -p fastpencil-server --test measure -- --ignored --nocapture --test-threads 1`.

mod common;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{ADMIN, Client, Folder};
use serde_json::json;

struct Running(Child, SocketAddr);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The real binary, its log going nowhere.
fn serve(folder: &Folder) -> Running {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fastpencil-server"));
    command.env_clear().env("FASTPENCIL_DATA", folder.0.join("data")).env("FASTPENCIL_WEB", folder.0.join("web"));
    command.env("FASTPENCIL_URL", common::ORIGIN).env("FASTPENCIL_LISTEN", "127.0.0.1:0").env("FASTPENCIL_ADMIN_KEY", ADMIN);
    let mut child = command.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap()).read_line(&mut line).unwrap();
    let addr = line.trim().rsplit(' ').next().unwrap().parse().unwrap();
    Running(child, addr)
}

fn rss(running: &Running) -> u64 {
    let output = Command::new("ps").args(["-o", "rss=", "-p", &running.0.id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().parse().unwrap()
}

/// One request on a connection that stays open, and how long its answer took.
struct Kept(BufReader<TcpStream>);

impl Kept {
    fn new(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).unwrap();
        stream.set_nodelay(true).unwrap();
        Self(BufReader::new(stream))
    }

    fn ask(&mut self, method: &str, path: &str, body: &str) -> (u16, Duration) {
        let request = format!("{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {ADMIN}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        let started = Instant::now();
        self.0.get_mut().write_all(request.as_bytes()).unwrap();
        let (mut line, mut length) = (String::new(), 0);
        self.0.read_line(&mut line).unwrap();
        let status = line.split(' ').nth(1).unwrap().parse().unwrap();
        while line != "\r\n" {
            line.clear();
            self.0.read_line(&mut line).unwrap();
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        self.0.read_exact(&mut vec![0; length]).unwrap();
        (status, started.elapsed())
    }
}

fn told(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |part: usize| times[(times.len() - 1) * part / 100].as_secs_f64() * 1000.0;
    println!("{name}: n={} p50={:.2} ms p99={:.2} ms max={:.2} ms", times.len(), at(50), at(99), at(100));
}

fn upload(admin: &Client, bytes: &[u8]) -> serde_json::Value {
    let name = common::hash(bytes);
    let reply = admin.send("PUT", &format!("/api/blobs/{name}"), bytes);
    assert!(reply.status < 300);
    json!({"hash": name, "size": bytes.len()})
}

/// A design like a real one: a fig, 20 pictures and 5 pages.
fn design(admin: &Client, name: &str) -> (String, serde_json::Value) {
    let fig = upload(admin, format!("fig {name}").as_bytes());
    let media: Vec<_> = (0..20)
        .map(|n| {
            let blob = upload(admin, format!("png {name} {n}").as_bytes());
            json!({"name": format!("images/{n}"), "hash": blob["hash"], "size": blob["size"], "type": "image/png"})
        })
        .collect();
    let pages: Vec<_> = (0..5)
        .map(|n| {
            let blob = upload(admin, format!("pack {name} {n}").as_bytes());
            json!({"id": format!("0:{n}"), "name": "Page", "pack": blob["hash"], "size": blob["size"], "layers": 100})
        })
        .collect();
    let manifest = json!({"fig": fig, "media": media, "pages": pages});
    let made = admin.post("/api/designs", &json!({"name": name, "folder": "", "manifest": manifest})).expect(201).json();
    (made["id"].as_str().unwrap().into(), manifest)
}

/// `each` clients at once, each making `count` requests one after another on its own connection.
fn load(addr: SocketAddr, each: usize, count: usize, work: impl Fn(usize, usize, &mut Kept) -> Duration + Sync) -> (Vec<Duration>, Duration) {
    let work = &work;
    let started = Instant::now();
    let times = std::thread::scope(|scope| {
        let clients: Vec<_> = (0..each).map(|client| scope.spawn(move || {
            let mut kept = Kept::new(addr);
            (0..count).map(|n| work(client, n, &mut kept)).collect::<Vec<_>>()
        })).collect();
        clients.into_iter().flat_map(|one| one.join().unwrap()).collect::<Vec<_>>()
    });
    (times, started.elapsed())
}

#[test]
#[ignore = "a measurement"]
fn memory_and_latency() {
    let folder = Folder::new();
    let running = serve(&folder);
    let addr = running.1;
    std::thread::sleep(Duration::from_secs(1));
    println!("idle RSS, just started: {} KB", rss(&running));
    let admin = Client { addr, headers: vec![("Authorization".into(), format!("Bearer {ADMIN}"))] };
    let designs: Vec<_> = (0..32).map(|n| design(&admin, &format!("d{n}"))).collect();

    for each in [1, 32] {
        let (times, took) = load(addr, each, 4000 / each, |client, _, kept| {
            let (status, time) = kept.ask("GET", &format!("/api/designs/{}", designs[client].0), "");
            assert_eq!(status, 200);
            time
        });
        let count = times.len();
        told(&format!("GET design, concurrency {each}"), times);
        println!("  {:.0} requests/s", count as f64 / took.as_secs_f64());
    }
    let mut base = [1usize; 32];
    for each in [1, 32] {
        let start = base;
        let count = 2000 / each;
        let (times, took) = load(addr, each, count, |client, n, kept| {
            let (id, manifest) = &designs[client];
            let mut manifest = manifest.clone();
            manifest["pages"][0]["layers"] = json!(1000 * each + n);
            let body = json!({"base": start[client] + n, "manifest": manifest}).to_string();
            let (status, time) = kept.ask("POST", &format!("/api/designs/{id}/versions"), &body);
            assert_eq!(status, 201);
            time
        });
        base.iter_mut().take(each).for_each(|base| *base += count);
        let all = times.len();
        told(&format!("POST version, concurrency {each}"), times);
        println!("  {:.0} requests/s", all as f64 / took.as_secs_f64());
    }
    std::thread::sleep(Duration::from_secs(2));
    println!("RSS after the load: {} KB", rss(&running));
}

#[test]
#[ignore = "a measurement"]
fn fan_out_to_200() {
    let folder = Folder::new();
    let running = serve(&folder);
    let addr = running.1;
    let admin = Client { addr, headers: vec![("Authorization".into(), format!("Bearer {ADMIN}"))] };
    let (id, manifest) = design(&admin, "fan");
    let (heard, arrivals) = mpsc::channel();
    for _ in 0..200 {
        let (admin, heard, path) = (admin.clone(), heard.clone(), format!("/api/designs/{id}/live"));
        std::thread::spawn(move || {
            let mut live = admin.live(&path).unwrap();
            live.socket.set_read_timeout(None).unwrap();
            while let Some((event, data)) = live.any() {
                if event == "version" {
                    let _ = heard.send((data["version"].as_i64().unwrap(), Instant::now()));
                }
            }
        });
    }
    let wait = || arrivals.recv_timeout(common::PATIENCE).unwrap();
    (0..200).for_each(|_| assert_eq!(wait().0, 1));
    std::thread::sleep(Duration::from_millis(500));
    println!("RSS with 200 watching: {} KB", rss(&running));
    let mut kept = Kept::new(addr);
    let mut times = Vec::new();
    for base in 1..=200 {
        let mut next = manifest.clone();
        next["pages"][0]["layers"] = json!(base);
        let body = json!({"base": base, "manifest": next, "layers": ["1:2"]}).to_string();
        let started = Instant::now();
        assert_eq!(kept.ask("POST", &format!("/api/designs/{id}/versions"), &body).0, 201);
        let last = (0..200).map(|_| wait()).inspect(|(version, _)| assert_eq!(*version, base + 1)).map(|(_, at)| at).max().unwrap();
        times.push(last - started);
        std::thread::sleep(Duration::from_millis(5));
    }
    told("POST version to the last of 200 listeners", times);
    println!("RSS after 200 versions to 200 listeners: {} KB", rss(&running));
}
