//! Who works on this Mac, asked once, and the workspaces online, brought here to work on them with
//! no network.

use std::collections::HashSet;
use std::io::{BufRead as _, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fastpencil_core::online::{self, Link, Server};
use fastpencil_core::workspace;

use crate::args::Args;
use crate::cloud;
use crate::online::{Wanted, bring, date, designs, fetch, field, hall, server, start, taken as in_the_way, turn};

/// The workspace here of designs that are in none online.
pub const LOOSE: &str = "Designs";

/// The server this FastPencil was made for, if it was for one. The environment comes before.
fn home_server() -> Result<Option<String>, String> {
    let own = std::env::var("FASTPENCIL_SERVER").unwrap_or_else(|_| include_str!("server.txt").trim().to_owned());
    if own.is_empty() { Ok(None) } else { cloud::address(&own).map(Some) }
}

/// `setup`: asks the person's name once. It goes with all they send from then on, and nobody has to
/// give it again.
pub fn setup(args: &Args, out: &mut String) -> Result<(), String> {
    let mut given: Vec<&str> = args.rest.iter().map(|word| word.trim()).collect();
    let renamed = given.first() == Some(&"rename");
    if renamed {
        given.remove(0);
    }
    let address = given.pop_if(|last| last.contains("://") || last.starts_with("localhost:")).map(cloud::address).transpose()?;
    // With no quotes a name is some words.
    let name = Some(given.join(" ")).filter(|name| !name.is_empty());
    if renamed && name.is_none() {
        return Err("which name? fastpencil setup rename \"<name>\"".into());
    }
    let known = online::name();
    if let Some(url) = address.or(if online::servers().is_empty() { home_server()? } else { None }) {
        let key = online::servers().into_iter().find(|server| server.url == url).map(|server| server.key).unwrap_or_default();
        online::sign(&url, Some(&key))?;
    }
    let has_server = !online::servers().is_empty();
    if let (Some(known), false) = (&known, renamed) {
        out.push_str(&format!("setup already done. Name: {known}\n"));
        if name.is_some_and(|name| name != *known) {
            out.push_str("  it stays: to change it, fastpencil setup rename \"<name>\"\n");
        }
        // What others sent comes meanwhile, and nobody waits for it.
        if has_server {
            let _ = std::env::current_exe().map(|own| {
                let mut command = Command::new(own);
                std::os::unix::process::CommandExt::process_group(&mut command, 0);
                command.arg("sync").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
            });
        }
        return Ok(());
    }
    let name = match name {
        None if !has_server => {
            out.push_str("nothing to set up: all works on this Mac alone. To share designs, with a server of your own:\n  fastpencil setup \"<name>\" <its address>\n");
            return Ok(());
        }
        Some(name) => name,
        None if std::io::stdin().is_terminal() => {
            eprint!("Your name, as others see it on what you design: ");
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line).map_err(|error| fastpencil_core::said(&error))?;
            line.trim().to_owned()
        }
        None => return Err("no name yet. Ask the person which name others should see on their designs, then run: fastpencil setup \"<name>\"".into()),
    };
    online::set_name(&name)?;
    out.push_str(&format!("setup done. Name: {name}\n"));
    if known.is_none() && has_server {
        // The name is kept whatever becomes of this.
        if let Err(error) = sync(args, out) {
            out.push_str(&format!("  the workspaces online did not come yet: {error}\n"));
        }
    }
    Ok(())
}

/// A name off the server as one of a file here: no way out of its folder.
pub fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || "/\\:".contains(c) { '-' } else { c }).collect();
    let name = name.trim_start_matches('.').trim();
    if name.is_empty() { "design".into() } else { name.into() }
}

/// The folder here of a workspace online, made when it is not there.
fn folder_of(name: &str) -> Result<PathBuf, String> {
    let name = if name.is_empty() { LOOSE } else { name };
    if let Some(known) = workspace::list()?.into_iter().find(|known| known.name == name) {
        std::fs::create_dir_all(&known.dir).map_err(|error| format!("{}: {}", known.dir.display(), fastpencil_core::said(&error)))?;
        return Ok(known.dir);
    }
    let home = std::env::var_os("HOME").ok_or("set HOME")?;
    let dir = Path::new(&home).join("FastPencil").join(clean(name));
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {}", dir.display(), fastpencil_core::said(&error)))?;
    Ok(workspace::add(name, &dir.to_string_lossy())?.dir)
}

/// Brings a design that is behind and was not changed here, unless a push or a pull did meanwhile.
fn renew(server: &Server, was: &Link, got: Result<crate::online::Fetched, String>) -> Result<bool, String> {
    let _turn = turn(&was.path)?;
    let Some(mut link) = online::link(&was.path).filter(|link| link.version == was.version && link.id == was.id) else { return Ok(false) };
    bring(server, &was.path, &mut link, Some(got?), &|_| None)
}

/// `sync`: every workspace online is here too, as it is there. A design that was changed here is
/// left for `push`, which brings both together.
pub fn sync(_args: &Args, out: &mut String) -> Result<(), String> {
    let server = server(None)?;
    let own = hall(&online::folder().ok_or("set HOME or XDG_CONFIG_HOME")?, "sync")?;
    if own.try_lock().is_err() {
        out.push_str("the workspaces are coming already\n");
        return Ok(());
    }
    let links = online::links();
    let (mut behind, mut new, mut left): (Vec<Link>, Vec<(String, PathBuf)>, Vec<String>) = Default::default();
    let (mut taken, mut failed) = (HashSet::new(), Vec::new());
    let all = designs(&server)?;
    for one in &all {
        let (id, version) = (field(one, "id"), one["version"].as_u64().unwrap_or_default());
        let here = links.iter().find(|link| link.url == server.url && link.id == id && link.path.exists());
        match here {
            Some(link) if version <= link.version => {}
            Some(link) if link.base().is_some_and(|base| date(&base) == date(&link.path)) => behind.push(link.clone()),
            Some(link) => left.push(format!("{} was changed here and there: fastpencil -f '{}' push brings both together", crate::load::name(&link.path), link.path.display())),
            None => {
                let to = match folder_of(&field(one, "folder")) {
                    Ok(folder) => folder.join(format!("{}.fig", clean(&field(one, "name")))),
                    Err(error) => {
                        failed.push(error);
                        continue;
                    }
                };
                // A disk that ignores case gives two names one file.
                if to.exists() || !taken.insert(to.to_string_lossy().to_lowercase()) {
                    left.push(in_the_way(&to));
                } else {
                    new.push((id, to));
                }
            }
        }
    }
    let wanted: Vec<Wanted> = behind.iter().map(|link| Wanted { id: link.id.clone(), near: Some(link.path.clone()), since: Some(link.version) }).chain(new.iter().map(|(id, _)| Wanted { id: id.clone(), near: None, since: None })).collect();
    let mut got = fetch(&server, &wanted)?.into_iter();
    let mut came = 0;
    for (link, got) in behind.iter().zip(got.by_ref()) {
        match renew(&server, link, got) {
            Ok(changed) => came += usize::from(changed),
            Err(error) => failed.push(format!("{}: {error}", crate::load::name(&link.path))),
        }
    }
    for ((id, to), got) in new.iter().zip(got) {
        match got.and_then(|got| start(&server, id, to, got)) {
            Ok(_) => came += 1,
            Err(error) if to.exists() => left.push(error),
            Err(error) => failed.push(format!("{}: {error}", to.display())),
        }
    }
    let folders: HashSet<String> = all.iter().map(|one| field(one, "folder")).collect();
    out.push_str(&match (all.len(), came) {
        (0, _) => "nothing is online yet: fastpencil -w <workspace> push sends one\n".to_owned(),
        (all, came) => format!("{all} design{} in {} workspace{}, {}\n", if all == 1 { "" } else { "s" }, folders.len(), if folders.len() == 1 { "" } else { "s" }, if came == 0 { "nothing new".to_owned() } else { format!("{came} brought here") }),
    });
    left.iter().for_each(|line| out.push_str(&format!("  {line}\n")));
    if failed.is_empty() { Ok(()) } else { Err(failed.join("\n  ")) }
}
