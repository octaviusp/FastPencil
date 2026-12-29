//! Which designs on this Mac are also on a server, and the servers there are keys for. The CLI
//! writes this and the viewer reads it; a design is whole without it.

use std::path::{Path, PathBuf};

use crate::file::{Lock, lock_folder};

/// A server and the key to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// Its address, with no slash at the end.
    pub url: String,
    /// Empty for one that takes whoever reaches it.
    pub key: String,
}

/// A design here that is also on a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub path: PathBuf,
    pub url: String,
    pub id: String,
    /// The version this one was made from. The design as it was then is in [`Link::base`].
    pub version: u64,
    /// The first number of the ids of layers made here. Another each time the design goes up, so
    /// that the number of a layer that was there and was deleted is never given to a new one.
    pub session: u32,
    /// Every edit goes up as it is made, and those of others come down.
    pub live: bool,
    /// Why the last edit did not go up.
    pub trouble: String,
}

impl Link {
    /// Where a browser shows it.
    pub fn address(&self) -> String {
        format!("{}/d/{}", self.url, self.id)
    }

    pub fn base(&self) -> Option<PathBuf> {
        let name = crate::media::sha256(self.path.as_os_str().as_encoded_bytes());
        Some(folder()?.join("base").join(format!("{}.fig", &name[..24])))
    }

    fn line(&self) -> String {
        let clean = |text: &str| text.replace(['\t', '\n', '\r'], " ");
        format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", self.path.display(), self.url, self.id, self.version, self.session, u8::from(self.live), clean(&self.trouble))
    }

    fn read(line: &str) -> Option<Self> {
        let parts: Vec<&str> = line.split('\t').collect();
        let [path, url, id, version, session, live, trouble] = parts[..] else { return None };
        Some(Self { path: path.into(), url: url.into(), id: id.into(), version: version.parse().ok()?, session: session.parse().ok()?, live: live == "1", trouble: trouble.into() })
    }
}

/// Where all of it is kept, for this person alone.
pub fn folder() -> Option<PathBuf> {
    Some(crate::live::folder()?.join("online"))
}

fn read(name: &str) -> String {
    folder().and_then(|folder| std::fs::read_to_string(folder.join(name)).ok()).unwrap_or_default()
}

fn hold() -> Result<(PathBuf, Lock), String> {
    let folder = folder().ok_or("set HOME or XDG_CONFIG_HOME")?;
    let made = std::fs::create_dir_all(folder.join("base"));
    #[cfg(unix)]
    let made = made.and_then(|()| std::fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(0o700)));
    made.map_err(|error| format!("{}: {}", folder.display(), crate::said(&error)))?;
    let turn = lock_folder(&folder).map_err(|error| error.to_string())?;
    Ok((folder, turn))
}

/// Writes a file whole, which nobody else on this Mac may read.
fn write(folder: &Path, name: &str, text: &str) -> Result<(), String> {
    let part = folder.join(format!(".{name}.part"));
    let _ = std::fs::remove_file(&part);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&part).and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes())).and_then(|()| std::fs::rename(&part, folder.join(name)));
    written.map_err(|error| format!("{}: {}", folder.join(name).display(), crate::said(&error)))
}

/// The servers there are keys for, the one last signed in to first.
pub fn servers() -> Vec<Server> {
    read("servers").lines().filter_map(|line| line.split_once('\t')).map(|(url, key)| Server { url: url.into(), key: key.into() }).collect()
}

/// Keeps the key to a server, or with none forgets it.
pub fn sign(url: &str, key: Option<&str>) -> Result<(), String> {
    let (folder, _turn) = hold()?;
    let mut all = servers();
    all.retain(|server| server.url != url);
    if let Some(key) = key {
        all.insert(0, Server { url: url.into(), key: key.into() });
    }
    write(&folder, "servers", &all.iter().map(|server| format!("{}\t{}\n", server.url, server.key)).collect::<String>())
}

/// The name of whoever works on this Mac, as others see it on what they send.
pub fn name() -> Option<String> {
    Some(read("name").trim().to_owned()).filter(|name| !name.is_empty())
}

pub fn set_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err("a name is one line of 60 characters at most: fastpencil setup \"<name>\"".into());
    }
    let (folder, _turn) = hold()?;
    write(&folder, "name", name)
}

pub fn links() -> Vec<Link> {
    read("links").lines().filter_map(Link::read).collect()
}

/// The link of a design, by any path to it.
pub fn link(path: &Path) -> Option<Link> {
    let all = read("links");
    if all.is_empty() {
        return None;
    }
    let path = path.canonicalize().ok()?;
    all.lines().filter_map(Link::read).find(|link| link.path == path)
}

/// Changes the link of a design, as it is by then, or makes one with `change` of none.
pub fn change(path: &Path, change: impl FnOnce(Option<Link>) -> Option<Link>) -> Result<(), String> {
    let path = path.canonicalize().map_err(|error| format!("{}: {}", path.display(), crate::said(&error)))?;
    if path.to_string_lossy().contains(['\t', '\n']) {
        return Err("a design that goes online cannot have a tab or a new line in its path: rename it".into());
    }
    let (folder, _turn) = hold()?;
    let mut all = links();
    let known = all.iter().position(|link| link.path == path).map(|at| all.swap_remove(at));
    // Those of designs that are gone go too.
    all.retain(|link| link.path.parent().is_none_or(|folder| !folder.exists()) || link.path.exists());
    all.extend(change(known).map(|link| Link { path, ..link }));
    all.sort_by(|a, b| a.path.cmp(&b.path));
    write(&folder, "links", &all.iter().map(Link::line).collect::<String>())
}

/// Numbers for the layers made here that nobody else is likely to have: one in sixteen million for two.
pub fn new_session() -> u32 {
    use std::hash::{BuildHasher as _, Hasher as _};
    // Each of these is seeded by the system.
    let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
    1_000 + (random % 16_000_000) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_reads_as_it_was_written() {
        let link = Link { path: "/a b/c.fig".into(), url: "https://x.y".into(), id: "abc".into(), version: 7, session: 1234, live: true, trouble: "no\tnetwork".into() };
        let back = Link::read(link.line().trim_end_matches('\n')).unwrap();
        assert_eq!(back, Link { trouble: "no network".into(), ..link });
        assert_eq!(back.address(), "https://x.y/d/abc");
        assert_eq!(Link::read("half a line\t"), None);
    }
}
