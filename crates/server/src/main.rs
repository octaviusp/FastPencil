//! `fastpencil-server` serves; `backup <dir>` copies what it keeps; `health` asks a running one.
//! All that configures it comes from the environment.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use fastpencil_server::{Config, Server, backup};

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn data() -> PathBuf {
    var("FASTPENCIL_DATA").unwrap_or_else(|| "/data".into()).into()
}

fn listen() -> Result<SocketAddr, String> {
    let text = var("FASTPENCIL_LISTEN").unwrap_or_else(|| "[::]:8080".into());
    text.parse().map_err(|_| format!("FASTPENCIL_LISTEN is \"{text}\": write an address and a port, such as 0.0.0.0:8080"))
}

fn config() -> Result<Config, String> {
    let url = var("FASTPENCIL_URL").ok_or("set FASTPENCIL_URL to the address people open, such as https://design.example.com")?;
    let mut config = Config::new(data(), url);
    config.web = var("FASTPENCIL_WEB").unwrap_or_else(|| "/web".into()).into();
    config.listen = listen()?;
    config.admin_key = var("FASTPENCIL_ADMIN_KEY");
    config.open = var("FASTPENCIL_OPEN").is_some_and(|value| value == "1");
    config.proxy = var("FASTPENCIL_PROXY").is_some_and(|value| value == "1");
    if let Some(max) = var("FASTPENCIL_MAX_BLOB") {
        config.max_blob = max.parse().map_err(|_| format!("FASTPENCIL_MAX_BLOB is \"{max}\": write a number of bytes"))?;
    }
    Ok(config)
}

async fn serve(config: Config) -> Result<(), String> {
    use tokio::signal::unix::{SignalKind, signal};
    // Heard from before the port is open, so that whoever sees it open can stop it.
    let heard = |kind| signal(kind).map_err(|error| format!("cannot hear signals: {error}"));
    let (mut term, mut interrupt) = (heard(SignalKind::terminate())?, heard(SignalKind::interrupt())?);
    let server = tokio::select! {
        server = Server::start(config) => server?,
        // Told to stop while it waited for another to: nothing is open yet.
        _ = term.recv() => return Ok(()),
        _ = interrupt.recv() => return Ok(()),
    };
    let _ = writeln!(std::io::stderr(), "fastpencil-server: listening on {}", server.addr);
    tokio::select! {
        _ = term.recv() => {}
        _ = interrupt.recv() => {}
    }
    server.stop().await;
    Ok(())
}

/// For a container with no curl: asks /health on the port that is listened on.
fn health() -> Result<(), String> {
    let mut at = listen()?;
    if at.ip().is_unspecified() {
        at.set_ip(Ipv4Addr::LOCALHOST.into());
    }
    let patience = Duration::from_secs(5);
    let ask = || -> std::io::Result<String> {
        let mut stream = TcpStream::connect_timeout(&at, patience)?;
        stream.set_read_timeout(Some(patience))?;
        stream.set_write_timeout(Some(patience))?;
        stream.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
        let mut answer = String::new();
        stream.take(4096).read_to_string(&mut answer)?;
        Ok(answer)
    };
    let answer = ask().map_err(|error| format!("no answer on {at}: {error}"))?;
    if answer.starts_with("HTTP/1.1 200") { Ok(()) } else { Err(format!("not healthy: {}", answer.lines().next().unwrap_or_default())) }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {
            let config = config()?;
            let runtime = tokio::runtime::Builder::new_multi_thread().max_blocking_threads(32).enable_all().build();
            runtime.map_err(|error| format!("cannot start: {error}"))?.block_on(serve(config))
        }
        ["backup", dir] => backup(&data(), dir.as_ref()),
        ["health"] => health(),
        _ => Err("usage: fastpencil-server [backup <dir> | health]".into()),
    }
}

fn main() {
    if let Err(message) = run() {
        eprintln!("fastpencil-server: {message}");
        std::process::exit(1);
    }
}
