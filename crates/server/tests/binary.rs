//! The program itself: its environment, its subcommands, its log and how it stops.

mod common;

use std::io::{BufRead as _, BufReader, Read as _};
use std::net::SocketAddr;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::{ADMIN, Client, Folder};
use serde_json::{Value, json};

fn program(folder: &Folder, args: &[&str], vars: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fastpencil-server"));
    command.args(args).env_clear().env("FASTPENCIL_DATA", folder.0.join("data")).env("FASTPENCIL_WEB", folder.0.join("web"));
    command.envs(vars.iter().copied()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn run(folder: &Folder, args: &[&str], vars: &[(&str, &str)]) -> Output {
    program(folder, args, vars).output().unwrap()
}

/// A server that is running, and where. Killed if a test fails before it stops it.
struct Running(Option<Child>, SocketAddr);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn serve(folder: &Folder) -> Running {
    serve_on(folder, "127.0.0.1:0")
}

fn serve_on(folder: &Folder, listen: &str) -> Running {
    let vars = [("FASTPENCIL_URL", common::ORIGIN), ("FASTPENCIL_LISTEN", listen), ("FASTPENCIL_ADMIN_KEY", ADMIN)];
    let mut child = program(folder, &[], &vars).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap()).read_line(&mut line).unwrap();
    let addr = line.trim().rsplit(' ').next().unwrap().parse().unwrap_or_else(|_| panic!("{line}"));
    Running(Some(child), addr)
}

#[test]
fn it_is_configured_by_the_environment_and_says_what_is_wrong() {
    let folder = Folder::new();
    let said = |args: &[&str], vars: &[(&str, &str)]| {
        let output = run(&folder, args, vars);
        assert_eq!(output.status.code(), Some(1), "{args:?} {vars:?} {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let url = ("FASTPENCIL_URL", common::ORIGIN);
    assert!(said(&[], &[]).contains("set FASTPENCIL_URL"));
    assert!(said(&[], &[url, ("FASTPENCIL_LISTEN", "127.0.0.1:0")]).contains("no admin key"));
    assert!(said(&[], &[url, ("FASTPENCIL_ADMIN_KEY", "short")]).contains("too short"));
    assert!(said(&[], &[url, ("FASTPENCIL_LISTEN", "nowhere")]).contains("FASTPENCIL_LISTEN"));
    assert!(said(&[], &[url, ("FASTPENCIL_MAX_BLOB", "1GB")]).contains("FASTPENCIL_MAX_BLOB"));
    assert!(said(&["serve-me"], &[]).contains("usage:"));
    let empty = Folder::new();
    let refused = run(&empty, &["backup", empty.0.join("copy").to_str().unwrap()], &[]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("no database"));
    assert!(said(&["health"], &[("FASTPENCIL_LISTEN", "127.0.0.1:1")]).contains("no answer"));
}

#[test]
fn every_address_is_ipv4_and_ipv6() {
    let folder = Folder::new();
    let running = serve_on(&folder, "[::]:0");
    let port = running.1.port();
    for at in [SocketAddr::from(([127, 0, 0, 1], port)), SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port))] {
        assert!(run(&folder, &["health"], &[("FASTPENCIL_LISTEN", &at.to_string())]).status.success(), "{at}");
    }
    assert!(run(&folder, &["health"], &[("FASTPENCIL_LISTEN", &format!("[::]:{port}"))]).status.success());
}

/// As a platform puts a new version in place: the new one starts beside the old one, which is stopped
/// once the new one is healthy. What is asked of the new one meanwhile is answered, only later.
#[test]
fn a_new_server_takes_over_from_the_old_one() {
    let folder = Folder::new();
    let mut old = serve(&folder);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let listen = format!("127.0.0.1:{port}");
    let vars = [("FASTPENCIL_URL", common::ORIGIN), ("FASTPENCIL_LISTEN", listen.as_str()), ("FASTPENCIL_ADMIN_KEY", ADMIN)];
    let new = Running(Some(program(&folder, &[], &vars).spawn().unwrap()), listen.parse().unwrap());
    let healthy = || run(&folder, &["health"], &[("FASTPENCIL_LISTEN", &listen)]).status.success();
    let begun = Instant::now();
    while !healthy() {
        assert!(begun.elapsed() < Duration::from_secs(5), "never healthy");
    }
    let admin = |addr| Client { addr, headers: vec![("Authorization".into(), format!("Bearer {ADMIN}"))] };
    let name = common::hash(b"bytes");
    admin(old.1).send("PUT", &format!("/api/blobs/{name}"), b"bytes").expect(201);
    let addr = new.1;
    let asked = std::thread::spawn(move || admin(addr).post("/api/missing", &json!({"hashes": [common::hash(b"bytes")]})).expect(200).json());
    std::thread::sleep(Duration::from_millis(200));
    assert!(!asked.is_finished(), "it answered with the folder in the hands of another");
    let mut child = old.0.take().unwrap();
    assert!(Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap().success());
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert_eq!(asked.join().unwrap()["missing"], json!([]), "what the old one kept is there");
}

#[test]
fn it_serves_answers_health_backs_up_logs_and_stops_on_sigterm() {
    let folder = Folder::new();
    let mut running = serve(&folder);
    let addr = running.1;
    let listen = addr.to_string();
    assert!(run(&folder, &["health"], &[("FASTPENCIL_LISTEN", &listen)]).status.success());
    // As a container sets it: every address, asked on this one.
    let everywhere = format!("0.0.0.0:{}", addr.port());
    assert!(run(&folder, &["health"], &[("FASTPENCIL_LISTEN", &everywhere)]).status.success());

    let admin = Client { addr, headers: vec![("Authorization".into(), format!("Bearer {ADMIN}"))] };
    let name = common::hash(b"bytes");
    admin.send("PUT", &format!("/api/blobs/{name}"), b"bytes").expect(201);
    let manifest = json!({"fig": {"hash": name, "size": 5}, "media": [], "pages": []});
    let made = admin.post("/api/designs", &json!({"name": "d", "folder": "", "manifest": manifest})).expect(201).json();

    let to = folder.0.join("copy");
    let output = run(&folder, &["backup", to.to_str().unwrap()], &[]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(to.join("fastpencil.db").is_file() && to.join("blobs").join(&name[..2]).join(&name).is_file());

    let mut live = admin.live(&format!("/api/designs/{}/live", made["id"].as_str().unwrap())).unwrap();
    live.next("here");
    let mut child = running.0.take().unwrap();
    let started = Instant::now();
    assert!(Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap().success());
    live.ends();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            panic!("still running 5 s after SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.code(), Some(0));

    let mut log = String::new();
    child.stdout.take().unwrap().read_to_string(&mut log).unwrap();
    let lines: Vec<Value> = log.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert!(lines.iter().any(|line| line["route"] == "/api/designs" && line["status"] == 201 && line["key"] == "admin" && line["method"] == "POST"));
    assert!(!log.contains(ADMIN) && !log.contains("/health"));
}
