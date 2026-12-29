//! Designs online: they are made here, fast and with no network, and go up when asked, or each
//! edit as it is made. What others did meanwhile is brought together layer by layer.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use fastpencil_core::edit::{Conflict, Side, later_wins, merge};
use fastpencil_core::file::{Lock, lock};
use fastpencil_core::json::Json;
use fastpencil_core::live::{Event, State};
use fastpencil_core::media::{head, sha256};
use fastpencil_core::online::{self, Link, Server, change};
use fastpencil_core::{FigFile, pack, workspace};
use serde_json::{Value, json};

use crate::args::Args;
use crate::clash::{self, Decided};
use crate::cloud::{self, Answer, Scratch, ask, ask_after, carry};
use crate::load;

/// How often to bring together what others push while this goes up.
const TRIES: usize = 24;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub fn server(url: Option<&str>) -> Result<Server, String> {
    let known = online::servers();
    match url {
        Some(url) => known.into_iter().find(|server| server.url == url).ok_or_else(|| format!("there is no key for {url} here: fastpencil login {url}")),
        None => known.into_iter().next().ok_or_else(|| "no server yet, and none is needed to design. To share: fastpencil login <its address>, with a key from whoever runs it, or fastpencil setup \"<name>\" <its address> if it asks for none".into()),
    }
}

/// `login <address>`.
pub fn login(args: &Args, out: &mut String) -> Result<(), String> {
    let url = cloud::address(args.rest.first().ok_or("which server? fastpencil login https://design.example.com")?)?;
    let server = Server { key: cloud::key(&format!("Key for {url}: "))?, url };
    let me = ask(&server, "GET", "/api/me", None)?.done()?.json();
    let (Some(name), Some(role)) = (me["name"].as_str(), me["role"].as_str()) else { return Err(format!("{} is no FastPencil server", server.url)) };
    online::sign(&server.url, Some(&server.key))?;
    out.push_str(&format!("{}  as {name}, who may {role}\n  fastpencil push   sends a design there\n", server.url));
    Ok(())
}

/// `logout [address]`.
pub fn logout(args: &Args, out: &mut String) -> Result<(), String> {
    let server = server(args.rest.first().map(|url| cloud::address(url)).transpose()?.as_deref())?;
    online::sign(&server.url, None)?;
    out.push_str(&format!("forgot the key for {}; designs stay, here and there\n", server.url));
    Ok(())
}

/// Lets one command at a time send a design: the others then find it sent.
pub fn turn(path: &Path) -> Result<std::fs::File, String> {
    let held = hall(path, "turn")?;
    held.lock().map_err(|error| fastpencil_core::said(&error))?;
    Ok(held)
}

/// Set for a push that an edit began and nobody waits for.
const BEHIND: &str = "FASTPENCIL_BEHIND";

/// A file to take turns on, for one design.
pub fn hall(path: &Path, what: &str) -> Result<std::fs::File, String> {
    let folder = online::folder().ok_or("set HOME or XDG_CONFIG_HOME")?.join("turns");
    let whole = path.canonicalize().map_err(|error| format!("{}: {}", path.display(), fastpencil_core::said(&error)))?;
    let name = format!("{}.{what}", &sha256(whole.as_os_str().as_encoded_bytes())[..16]);
    let held = std::fs::create_dir_all(&folder).and_then(|()| std::fs::File::create(folder.join(name)));
    held.map_err(|error| format!("{}: {}", folder.display(), fastpencil_core::said(&error)))
}

/// A design as it goes up: the blobs by their hash, and what says how they make it.
struct Bundle {
    manifest: Value,
    /// Pictures of kinds no browser is sure to show.
    skipped: usize,
    blobs: Vec<(String, Vec<u8>)>,
}

fn bundle(file: &FigFile) -> Result<Bundle, String> {
    if !cfg!(target_os = "macos") {
        return Err("designs are sent from a Mac, which has the fonts to draw them with".into());
    }
    let mut blobs = Vec::new();
    let mut keep = |bytes: Vec<u8>| {
        let (hash, size) = (sha256(&bytes), bytes.len());
        blobs.push((hash.clone(), bytes));
        (hash, size)
    };
    let (hash, size) = keep(file.bare());
    let fig = json!({"hash": hash, "size": size});
    let (mut media, mut skipped) = (Vec::new(), 0);
    for (name, bytes) in file.media() {
        // What another program put there and is no picture stays in the design here.
        let Ok((kind, _)) = head(&bytes) else {
            skipped += 1;
            continue;
        };
        let (hash, size) = keep(bytes.into_owned());
        media.push(json!({"name": name, "hash": hash, "size": size, "type": kind.mime()}));
    }
    let mut pages = Vec::new();
    for (id, name, packed) in pack::pages(file).map_err(text)? {
        let (hash, size) = keep(packed.bytes);
        let name: String = name.chars().filter(|c| !c.is_control()).take(200).collect();
        pages.push(json!({"id": id, "name": name, "pack": hash, "size": size, "layers": packed.layers}));
    }
    Ok(Bundle { manifest: json!({"fig": fig, "media": media, "pages": pages}), skipped, blobs })
}

/// How much goes up without asking first what the server has: more is worth the question.
const UNASKED: (usize, usize) = (8, 4 << 20);

/// Sends what a version is made of and then the version, `body`. Of the blobs in `had` the server
/// is known to have, the others are sent unasked, in one go; if it lacks one all the same it says
/// so, and is asked for each. Gives its answer and the bytes that went up.
fn publish(server: &Server, blobs: &[(String, Vec<u8>)], had: &str, path: &str, body: &Value) -> Result<(Answer, usize), String> {
    let mut fresh: Vec<&(String, Vec<u8>)> = blobs.iter().filter(|(hash, _)| !had.contains(hash.as_str())).collect();
    fresh.sort_by_key(|(hash, _)| hash);
    fresh.dedup_by_key(|(hash, _)| hash);
    let size = fresh.iter().map(|(_, bytes)| bytes.len()).sum();
    if fresh.len() <= UNASKED.0 && size <= UNASKED.1 {
        let scratch = Scratch::new()?;
        let mut files = Vec::new();
        for (hash, bytes) in fresh {
            let to = scratch.0.join(hash);
            std::fs::write(&to, bytes).map_err(|error| fastpencil_core::said(&error))?;
            files.push((format!("/api/blobs/{hash}"), to));
        }
        let answer = ask_after(server, &files, "POST", path, Some(body))?;
        if answer.status != 400 {
            return Ok((answer, size));
        }
    }
    let size = send(server, blobs)?;
    Ok((ask(server, "POST", path, Some(body))?, size))
}

/// Notes what the server has of a design, for the next push. Without it that one only asks.
fn note(path: &Path, blobs: &[(String, Vec<u8>)]) {
    let hashes: Vec<&str> = blobs.iter().map(|(hash, _)| hash.as_str()).collect();
    let _ = online::link(path).and_then(|link| link.base()).map(|base| std::fs::write(base.with_extension("sent"), hashes.join("\n")));
}

/// Sends the blobs the server lacks.
fn send(server: &Server, blobs: &[(String, Vec<u8>)]) -> Result<usize, String> {
    let hashes: Vec<&str> = blobs.iter().map(|(hash, _)| hash.as_str()).collect();
    let told = ask(server, "POST", "/api/missing", Some(&json!({"hashes": hashes})))?.done()?.json();
    let missing: Vec<&str> = told["missing"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let scratch = Scratch::new()?;
    let (mut files, mut size) = (Vec::new(), 0);
    for (hash, bytes) in blobs.iter().filter(|(hash, _)| missing.contains(&hash.as_str())) {
        let to = scratch.0.join(hash);
        std::fs::write(&to, bytes).map_err(|error| fastpencil_core::said(&error))?;
        size += bytes.len();
        files.push((format!("/api/blobs/{hash}"), to));
    }
    files.dedup_by(|a, b| a.0 == b.0);
    carry(server, &files, true)?;
    Ok(size)
}

/// A design to read off the server. Pictures that `near` has are not fetched again.
pub struct Wanted {
    pub id: String,
    pub near: Option<PathBuf>,
    /// The version the one here was made from, to see that the server has it still.
    pub since: Option<u64>,
}

/// A version of a design as it came off the server, and whole.
pub struct Fetched {
    version: u64,
    who: String,
    name: String,
    folder: String,
    /// The hash the server has for the design of version [`Wanted::since`].
    was: Option<String>,
    bare: Vec<u8>,
    file: FigFile,
}

/// Takes a blob only if it is what it says.
fn checked(file: &Path, hash: &str) -> Result<Vec<u8>, String> {
    let bytes = cloud::read(file)?;
    if sha256(&bytes) == hash { Ok(bytes) } else { Err("what came from the server is not what it said: send it again".into()) }
}

/// The hash of something in a manifest.
fn hash_of(of: &Value) -> Result<String, String> {
    let is_hash = |hash: &&str| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    of["hash"].as_str().filter(is_hash).map(str::to_owned).ok_or_else(|| "the server's answer makes no sense: is it up to date?".into())
}

/// What a design online is made of: what the server says of it, the one here, its hash, and the
/// pictures to bring, each a name and a hash.
type Plan = (Value, Option<FigFile>, String, Vec<(String, String)>);

/// Reads designs off the server, all at once: what each is made of, and then that.
pub fn fetch(server: &Server, wanted: &[Wanted]) -> Result<Vec<Result<Fetched, String>>, String> {
    let scratch = Scratch::new()?;
    let place = |name: String| scratch.0.join(name);
    let mut asked = Vec::new();
    for (at, one) in wanted.iter().enumerate() {
        asked.push((format!("/api/designs/{}", one.id), place(format!("{at}.now"))));
        asked.extend(one.since.map(|since| (format!("/api/designs/{}?version={since}", one.id), place(format!("{at}.was")))));
    }
    let codes = cloud::carry_each(server, &asked, false)?;
    let told = |name: String| -> Result<Value, String> {
        let file = place(name);
        let at = asked.iter().position(|(_, known)| *known == file).ok_or("not asked")?;
        cloud::Answer { status: codes[at], body: std::fs::read(&file).unwrap_or_default() }.done().map(|answer| answer.json())
    };
    // What each needs, and then all of it in one go.
    let mut blobs: Vec<(String, PathBuf)> = Vec::new();
    let plans: Vec<Result<Plan, String>> = wanted.iter().enumerate().map(|(at, one)| {
        let now = told(format!("{at}.now"))?;
        let near = one.near.as_deref().map(FigFile::open_kept).transpose().map_err(text)?;
        let fig = hash_of(&now["manifest"]["fig"])?;
        let mut media: Vec<(String, String)> = Vec::new();
        for one in now["manifest"]["media"].as_array().into_iter().flatten() {
            let name = one["name"].as_str().unwrap_or_default().to_owned();
            if !near.as_ref().is_some_and(|near| near.media().any(|(known, _)| known == name)) {
                media.push((name, hash_of(one)?));
            }
        }
        for hash in std::iter::once(&fig).chain(media.iter().map(|(_, hash)| hash)) {
            let to = place(format!("{at}.{hash}"));
            if blobs.iter().rev().take_while(|(path, _)| path.contains(&one.id)).all(|(_, known)| *known != to) {
                blobs.push((format!("/api/designs/{}/blobs/{hash}", one.id), to));
            }
        }
        Ok((now, near, fig, media))
    }).collect();
    let codes = cloud::carry_each(server, &blobs, false)?;
    // One that cannot be had is in the way of its own design and no other.
    let came = |to: &Path| match blobs.iter().position(|(_, known)| known == to).map(|at| codes[at]) {
        Some(status) => cloud::Answer { status, body: Vec::new() }.done().map(drop),
        None => Err("nothing came".to_owned()),
    };
    let whole = |(at, plan): (usize, Result<Plan, String>)| {
        let (now, near, fig, media) = plan?;
        let from = place(format!("{at}.{fig}"));
        came(&from)?;
        let bare = checked(&from, &fig)?;
        let mut file = FigFile::open_to_edit(&from).map_err(text)?;
        for (name, hash) in media {
            let from = place(format!("{at}.{hash}"));
            came(&from)?;
            file.keep(&name, &checked(&from, &hash)?);
        }
        let known: Vec<&str> = now["manifest"]["media"].as_array().into_iter().flatten().filter_map(|one| one["name"].as_str()).collect();
        for (name, bytes) in near.iter().flat_map(FigFile::media).filter(|(name, _)| known.contains(name)) {
            file.keep(name, &bytes);
        }
        let was = wanted[at].since.and_then(|_| told(format!("{at}.was")).ok()).and_then(|was| hash_of(&was["manifest"]["fig"]).ok());
        Ok(Fetched { version: now["version"].as_u64().unwrap_or_default(), who: field(&now, "by"), name: field(&now, "name"), folder: field(&now, "folder"), was, bare, file })
    };
    Ok(plans.into_iter().enumerate().map(whole).collect())
}

fn fetch_one(server: &Server, wanted: Wanted) -> Result<Fetched, String> {
    fetch(server, &[wanted])?.pop().unwrap_or_else(|| Err("nothing came".into()))
}

pub fn field(of: &Value, key: &str) -> String {
    of[key].as_str().unwrap_or_default().to_owned()
}

fn hold(path: &Path) -> Result<Lock, String> {
    lock(path).map_err(text)
}

fn base_of(link: &Link) -> Result<PathBuf, String> {
    link.base().ok_or_else(|| "set HOME or XDG_CONFIG_HOME".into())
}

pub fn date(path: &Path) -> SystemTime {
    std::fs::metadata(path).and_then(|data| data.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Keeps the design as it is online. It has the date of the one here that is the same, by which the
/// viewer knows of changes since without reading either.
fn put(to: &Path, bytes: &[u8], same: SystemTime) -> Result<(), String> {
    let part = to.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, bytes).and_then(|()| std::fs::File::options().write(true).open(&part)?.set_modified(same)).and_then(|()| std::fs::rename(&part, to)).map_err(|error| format!("{}: {}", to.display(), fastpencil_core::said(&error)))
}

/// The outermost new or changed layers between two versions, for a viewer to show.
fn differs(before: &FigFile, after: &FigFile) -> Vec<String> {
    let bytes = |file: &FigFile, guid: u64| fastpencil_core::edit::record(file, guid);
    let index = &after.doc.index;
    let layers = index.records.iter().filter(|record| record.ty != index.ids.canvas && record.ty != index.ids.document);
    let changed = layers.filter(|record| bytes(before, record.guid).as_deref() != Some(&after.doc.message[record.span.range()]));
    changed.map(|record| open_pencil_fig::index::guid_string(record.guid)).take(400).collect()
}

fn no_base(path: &Path, link: &Link) -> String {
    format!("what {} was made from is gone from ~/.config/fastpencil/online: pull it into a new file with fastpencil pull {} <new.fig>", load::name(path), link.address())
}

fn went_back(path: &Path, version: u64, link: &Link) -> String {
    let name = load::name(path);
    format!("the server went back and does not have version {} of {name} as this file does, as when a backup was restored: it is at {version}. Nothing was changed: cp it to a new name and push that, or pull the one there into a new file", link.version)
}

/// Learns what became of a push whose answer never came: if that version is on the server, it is
/// what the design here goes on from.
fn settle(server: &Server, path: &Path, link: &mut Link) -> Result<(), String> {
    let base = base_of(link)?;
    let pending = base.with_extension("pending");
    let Ok(sent) = std::fs::read(&pending) else { return Ok(()) };
    let version = link.version + 1;
    let answer = ask(server, "GET", &format!("/api/designs/{}?version={version}", link.id), None)?;
    if (200..300).contains(&answer.status) && answer.json()["manifest"]["fig"]["hash"].as_str() == Some(&sha256(&sent)) {
        put(&base, &sent, date(&pending))?;
        change(path, |known| known.map(|known| Link { version, ..known }))?;
        link.version = version;
    }
    let _ = std::fs::remove_file(pending);
    Ok(())
}

/// Brings what is on the server into the design here, or `got` if it came already, and says
/// whether there was anything. A conflict that `decide` leaves open changes nothing.
pub fn bring(server: &Server, path: &Path, link: &mut Link, got: Option<Fetched>, decide: &dyn Fn(&Conflict) -> Option<Side>) -> Result<bool, String> {
    let from = link.version;
    settle(server, path, link)?;
    let got = match got {
        // What came is about the version this was at when it was asked for.
        Some(got) if from == link.version => got,
        _ => fetch_one(server, Wanted { id: link.id.clone(), near: Some(path.to_owned()), since: Some(link.version) })?,
    };
    let Fetched { version, who, was, bare, mut file, .. } = got;
    let base_path = base_of(link)?;
    // What this goes on from must be there still. Else what the server lost would look deleted by
    // someone, and be deleted here too.
    let hash = sha256(&cloud::read(&base_path).map_err(|_| no_base(path, link))?);
    let same = version == link.version && sha256(&bare) == hash
        || version > link.version && was.as_ref() == Some(&hash);
    if !same {
        return Err(went_back(path, version, link));
    }
    if version == link.version {
        change(path, |known| known.map(|known| Link { trouble: String::new(), ..known }))?;
        return Ok(false);
    }
    let base = FigFile::open_kept(&base_path).map_err(|_| no_base(path, link))?;
    let layers = differs(&base, &file);
    {
        // Read again under the lock: agents went on while it came down.
        let _held = hold(path)?;
        let mine = FigFile::open_to_edit(path).map_err(text)?;
        file.session = Some(link.session);
        let ahead = mine.doc.message != base.doc.message;
        if ahead {
            let open = merge(&base, &mine, &mut file, decide).map_err(text)?;
            if !open.is_empty() {
                return Err(clash::told(path, link, &who, &open, [&base, &mine, &file]));
            }
        }
        // Pictures that never went up are only here.
        for (name, bytes) in mine.media() {
            file.keep(name, &bytes);
        }
        if mine.changed_on_disk() {
            return Err(format!("another program saved {} just now: send it again", load::name(path)));
        }
        file.save(path).map_err(text)?;
        put(&base_path, &bare, if ahead { SystemTime::UNIX_EPOCH } else { date(path) })?;
        change(path, |known| known.map(|known| Link { version, trouble: String::new(), ..known }))?;
    }
    clash::settled(link);
    link.version = version;
    Event::new(State::Designing, path.canonicalize().unwrap_or_else(|_| path.to_owned()), who, None, layers).tell();
    Ok(true)
}

/// What became of a push.
struct Sent {
    link: Link,
    /// Bytes that went up; none when it was there as it is.
    size: Option<usize>,
    brought: bool,
    skipped: usize,
}

/// What is sent has the name of who sends it.
fn named() -> Result<(), String> {
    let keyed = |server: &Server| !server.key.is_empty();
    if online::name().is_some() || online::servers().iter().all(keyed) { Ok(()) } else { Err("no name yet: fastpencil setup".into()) }
}

/// The name of a design online and the workspace it is of.
fn titled(path: &Path) -> (String, String) {
    let whole = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let name = whole.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let folder = workspace::list().unwrap_or_default().into_iter().find(|w| Some(w.dir.as_path()) == whole.parent()).map(|w| w.name).filter(|name| name != crate::sync::LOOSE).unwrap_or_default();
    (name, folder)
}

fn push(args: &Args, path: &Path) -> Result<Sent, String> {
    // Of those that run by themselves after an edit one is enough to wait: it reads the design
    // after its turn comes, so it takes what the others would have.
    let waits = std::env::var_os(BEHIND).map(|_| hall(path, "waits")).transpose()?;
    if waits.as_ref().is_some_and(|waits| waits.try_lock().is_err()) {
        return Err(String::new());
    }
    let _turn = turn(path)?;
    drop(waits);
    let who = args.goes_by();
    let Some(mut link) = online::link(path) else { return first(path, &who) };
    let server = server(Some(&link.url))?;
    named()?;
    let decided = Decided::new(args, &link);
    // Who works live sees the other as they go: nobody is asked, and the later one wins.
    let live = link.live;
    let decide = |conflict: &Conflict| decided.side(conflict).or_else(|| if live { later_wins(conflict) } else { None });
    let mut brought = false;
    for _ in 0..TRIES {
        settle(&server, path, &mut link)?;
        let (mine, dated) = {
            let _held = hold(path)?;
            // What is made from here on is in the next version, and numbered apart from this one.
            change(path, |known| known.map(|known| Link { session: online::new_session(), ..known }))?;
            (FigFile::open_kept(path).map_err(text)?, date(path))
        };
        let base = FigFile::open_kept(&base_of(&link)?).map_err(text)?;
        if mine.doc.message == base.doc.message {
            brought |= bring(&server, path, &mut link, None, &decide)?;
            return Ok(Sent { link, size: None, brought, skipped: 0 });
        }
        let made = bundle(&mine)?;
        let body = json!({"base": link.version, "fig": sha256(&cloud::read(&base_of(&link)?)?), "manifest": made.manifest, "who": who, "layers": differs(&base, &mine)});
        let pending = base_of(&link)?.with_extension("pending");
        put(&pending, &made.blobs[0].1, dated)?;
        let had = std::fs::read_to_string(base_of(&link)?.with_extension("sent")).unwrap_or_default();
        let (answer, size) = publish(&server, &made.blobs, &had, &format!("/api/designs/{}/versions", link.id), &body)?;
        // It says what became of it, so there is nothing to find out later.
        let _ = (answer.status < 500).then(|| std::fs::remove_file(&pending));
        if answer.status == 409 {
            brought |= bring(&server, path, &mut link, None, &decide)?;
            continue;
        }
        let version = answer.done()?.json()["version"].as_u64().unwrap_or(link.version);
        put(&base_of(&link)?, &made.blobs[0].1, dated)?;
        change(path, |known| known.map(|known| Link { version, trouble: String::new(), ..known }))?;
        link.version = version;
        note(path, &made.blobs);
        return Ok(Sent { link, size: Some(size), brought, skipped: made.skipped });
    }
    Err(format!("others change {} faster than this can go up: send it again in a moment", load::name(path)))
}

/// Sends a design that was never online.
fn first(path: &Path, who: &str) -> Result<Sent, String> {
    let server = server(None)?;
    named()?;
    let (mine, dated) = {
        let _held = hold(path)?;
        (FigFile::open_kept(path).map_err(text)?, date(path))
    };
    let made = bundle(&mine)?;
    let (name, folder) = titled(path);
    let body = json!({"name": name, "folder": folder, "manifest": made.manifest, "who": who});
    let (answer, size) = publish(&server, &made.blobs, "", "/api/designs", &body)?;
    if answer.status == 409 {
        let id = answer.json()["id"].as_str().unwrap_or_default().to_owned();
        // The same bytes: it went up before, and the answer was lost.
        let there = ask(&server, "GET", &format!("/api/designs/{id}?version=1"), None)?;
        if there.json()["manifest"]["fig"]["hash"].as_str() == made.manifest["fig"]["hash"].as_str() && there.status == 200 {
            let link = Link { path: path.to_owned(), url: server.url, id, version: 1, session: online::new_session(), live: false, trouble: String::new() };
            keep(path, &link, &made.blobs[0].1, dated)?;
            return Ok(Sent { link, size: Some(size), brought: false, skipped: made.skipped });
        }
        return Err(format!("{} has another \"{name}\" already: give this file another name, or work on that one with fastpencil pull {}/d/{id}", server.url, server.url));
    }
    let told = answer.done()?.json();
    let id = told["id"].as_str().filter(|id| id.bytes().all(|byte| byte.is_ascii_alphanumeric())).ok_or("the server's answer makes no sense: is it up to date?")?;
    let link = Link { path: path.to_owned(), url: server.url, id: id.to_owned(), version: told["version"].as_u64().unwrap_or(1), session: online::new_session(), live: false, trouble: String::new() };
    keep(path, &link, &made.blobs[0].1, dated)?;
    note(path, &made.blobs);
    Ok(Sent { link, size: Some(size), brought: false, skipped: made.skipped })
}

/// Ties a design here to one online.
fn keep(path: &Path, link: &Link, base: &[u8], same: SystemTime) -> Result<(), String> {
    // The base first: a link with none could go nowhere.
    let whole = path.canonicalize().map_err(|error| fastpencil_core::said(&error))?;
    put(&base_of(&Link { path: whole, ..link.clone() })?, base, same)?;
    change(path, |_| Some(link.clone()))
}

fn weight(bytes: usize) -> String {
    #[expect(clippy::cast_precision_loss, reason = "it is shown with one decimal")]
    let kilobytes = bytes as f64 / 1024.0;
    if kilobytes < 1024.0 { format!("{kilobytes:.0} KB") } else { format!("{:.1} MB", kilobytes / 1024.0) }
}

/// Does it for each, and fails with all that failed.
fn each<T>(paths: &[PathBuf], mut work: impl FnMut(&Path) -> Result<T, String>) -> Result<Vec<T>, String> {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for path in paths {
        match work(path) {
            Ok(one) => done.push(one),
            Err(error) => failed.push(if paths.len() > 1 && !error.contains(&*load::name(path)) { format!("{}: {error}", load::name(path)) } else { error }),
        }
    }
    if failed.is_empty() { Ok(done) } else { Err(failed.join("\n  ")) }
}

fn told(args: &Args, sent: &[Sent], out: &mut String) {
    if args.json {
        let one = |sent: &Sent| Json::Object(vec![("address", Json::text(sent.link.address())), ("version", Json::count(sent.link.version as usize)), ("sent", Json::count(sent.size.unwrap_or(0))), ("merged", Json::Bool(sent.brought)), ("live", Json::Bool(sent.link.live))]);
        Json::list(sent, one).write(out);
        out.push('\n');
        return;
    }
    for sent in sent {
        let size = sent.size.map_or_else(|| "nothing new to send".into(), |size| format!("{} sent", weight(size)));
        let brought = if sent.brought { ", with what others changed" } else { "" };
        out.push_str(&format!("{}\n  version {}, {size}{brought}\n", sent.link.address(), sent.link.version));
        if sent.skipped > 0 {
            out.push_str(&format!("  {} of its pictures stay here: online there are PNG, JPEG, GIF, WebP, MP4 and MOV\n", sent.skipped));
        }
    }
}

/// The designs a push is about: those named, or with none every one that changed here since it was
/// last online, and what the current folder makes obvious.
fn to_push(args: &Args) -> Result<Vec<PathBuf>, String> {
    let here = workspace::files(&args.files, &args.workspaces);
    if !args.files.is_empty() || !args.workspaces.is_empty() {
        return here;
    }
    let links = online::links();
    let same = |link: &Link| link.trouble.is_empty() && link.base().is_some_and(|base| date(&base) == date(&link.path));
    let mut paths: Vec<PathBuf> = links.iter().filter(|link| link.path.exists() && !same(link)).map(|link| link.path.clone()).collect();
    match here {
        Err(error) if links.is_empty() => return Err(error),
        here => paths.extend(here.unwrap_or_default().into_iter().filter_map(|path| path.canonicalize().ok()).filter(|path| links.iter().all(|link| link.path != *path))),
    }
    paths.dedup();
    Ok(paths)
}

/// Designs beside those that are online, in the same workspaces, that never were.
fn never_sent() -> Vec<PathBuf> {
    let links = online::links();
    let shared = workspace::list().unwrap_or_default().into_iter().filter(|w| links.iter().any(|link| link.path.starts_with(&w.dir)));
    shared.flat_map(|w| workspace::figs(&w.dir)).filter(|path| path.canonicalize().is_ok_and(|path| links.iter().all(|link| link.path != path))).collect()
}

/// Does work on many designs at once, a few at a time, and gives what became of each in order.
fn at_once<T: Send>(paths: &[PathBuf], work: impl Fn(&Path) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: Vec<std::sync::Mutex<Option<T>>> = paths.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..paths.len().min(6) {
            scope.spawn(|| {
                while let Some(at) = Some(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).filter(|&at| at < paths.len()) {
                    let one = work(&paths[at]);
                    done[at].lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(one);
                }
            });
        }
    });
    done.into_iter().filter_map(|one| one.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)).collect()
}

/// `push`: all that was changed here, in one go. A design with a conflict stays behind and the
/// others go.
pub fn push_all(args: &Args, out: &mut String) -> Result<(), String> {
    let paths = &to_push(args)?;
    if paths.is_empty() {
        out.push_str("nothing changed here since the last push\n");
    }
    let mut results = at_once(paths, |path| {
        let sent = push(args, path);
        if let Err(error) = &sent
            && !error.is_empty()
            && online::link(path).is_some()
        {
            let first = error.lines().next().unwrap_or_default().to_owned();
            let _ = change(path, |known| known.map(|known| Link { trouble: first, ..known }));
        }
        sent
    })
    .into_iter();
    let mut pushed = Vec::new();
    let done = each(paths, |_| results.next().unwrap_or_else(|| Err("it was not sent: try again".into())).map(|sent| pushed.push(sent)));
    if !pushed.is_empty() {
        told(args, &pushed, out);
    }
    if args.files.is_empty() && args.workspaces.is_empty() && !args.json {
        let never = never_sent();
        never.iter().take(5).for_each(|path| out.push_str(&format!("  {} was never online: fastpencil -f '{}' push\n", load::name(path), path.display())));
        if never.len() > 5 {
            out.push_str(&format!("  … and {} more\n", never.len() - 5));
        }
    }
    done.map(|_| ())
}

/// Sends live designs once an edit is saved, without the agent waiting for it. Says what kept the
/// last one from going up.
pub fn after_edit(args: &Args, paths: &[PathBuf]) -> Vec<String> {
    let live = paths.iter().filter_map(|path| Some((path, online::link(path).filter(|link| link.live)?)));
    live.filter_map(|(path, link)| {
        let sent = std::env::current_exe().and_then(|own| {
            let mut command = Command::new(own);
            command.arg("push").arg("-f").arg(path.canonicalize()?).args(["--as", &args.goes_by()]).env(BEHIND, "1");
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        });
        let trouble = sent.err().map_or(link.trouble.clone(), |error| fastpencil_core::said(&error));
        (!trouble.is_empty()).then(|| format!("{} is saved here, but the last edit did not go online: {trouble}", load::name(path)))
    })
    .collect()
}

/// `live [off]`: from here on each edit goes up as it is made.
pub fn live(args: &Args, paths: &[PathBuf], out: &mut String) -> Result<(), String> {
    let on = match args.rest.first().map(String::as_str) {
        None | Some("on") => true,
        Some("off") => false,
        Some(other) => return Err(format!("live takes on or off, not \"{other}\"")),
    };
    if !on {
        each(paths, |path| change(path, |known| known.map(|known| Link { live: false, ..known })))?;
        out.push_str("off: edits stay here until fastpencil push\n");
        return Ok(());
    }
    let mut sent = each(paths, |path| push(args, path))?;
    for (sent, path) in sent.iter_mut().zip(paths) {
        change(path, |known| known.map(|known| Link { live: true, ..known }))?;
        sent.link.live = true;
    }
    told(args, &sent, out);
    if !args.json {
        out.push_str("  live: each edit goes up as it is made\n");
    }
    Ok(())
}

/// `follow`, which the viewer runs while it shows a live design: what others push comes down.
pub fn follow(paths: &[PathBuf]) -> Result<(), String> {
    let [path] = paths else { return Err("follow takes one design".into()) };
    let mut wait = 1;
    loop {
        // Asked each time: it may be off by now, or gone.
        let Some(link) = online::link(path).filter(|link| link.live) else { return Ok(()) };
        let server = server(Some(&link.url))?;
        let ended = cloud::listen(&server, &format!("/api/designs/{}/live", link.id), |name, said| {
            wait = 1;
            let newer = |link: &Link| name == "version" && said["version"].as_u64().is_some_and(|version| version > link.version);
            if online::link(path).is_some_and(|link| newer(&link))
                && let Ok(_turn) = turn(path)
                && let Some(mut link) = online::link(path).filter(newer)
            {
                // With the line begun again it is told of the latest again.
                return bring(&server, path, &mut link, None, &later_wins).is_ok();
            }
            true
        });
        // It ends with whoever started it.
        if std::os::unix::process::parent_id() == 1 {
            return ended;
        }
        std::thread::sleep(std::time::Duration::from_secs(wait));
        wait = (wait * 2).min(30);
    }
}

/// The design an address or a name is about.
fn asked_for(asked: &str) -> Result<(Server, String), String> {
    if let Some((before, id)) = asked.split_once("/d/") {
        let server = server(Some(&cloud::address(before)?))?;
        let id: String = id.chars().take_while(char::is_ascii_alphanumeric).collect();
        return Ok((server, id));
    }
    if asked.contains("/s/") {
        return Err("that link is to look only: ask for the address of the design, with /d/ in it, or open it in a browser".into());
    }
    let server = server(None)?;
    let all = designs(&server)?;
    let (folder, name) = asked.rsplit_once('/').map_or((None, asked), |(folder, name)| (Some(folder), name));
    let is = |one: &&Value| (one["name"].as_str() == Some(name) && folder.is_none_or(|folder| one["folder"].as_str() == Some(folder))) || one["id"].as_str() == Some(asked);
    let found: Vec<&Value> = all.iter().filter(is).collect();
    match found[..] {
        [one] => Ok((server, one["id"].as_str().unwrap_or_default().to_owned())),
        [] => Err(match fastpencil_core::select::closest(name, all.iter().filter_map(|one| one["name"].as_str())).first() {
            Some(near) => format!("there is no design \"{asked}\" online; did you mean \"{near}\"? fastpencil online lists them"),
            None => format!("there is no design \"{asked}\" online: fastpencil online lists them"),
        }),
        _ => Err(format!("\"{asked}\" is in several folders: name one, as {}", found.iter().map(|one| format!("\"{}/{name}\"", one["folder"].as_str().unwrap_or_default())).collect::<Vec<_>>().join(" or "))),
    }
}

/// Writes a design under a name nothing has, or not at all. Its date, read before it has its name:
/// an edit right after is newer.
fn place(file: &mut FigFile, to: &Path) -> Result<SystemTime, String> {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let part = to.with_file_name(format!(".{name}.{}.new", std::process::id()));
    let saved = file.save(&part).map_err(text).map(|()| date(&part));
    let placed = saved.and_then(|dated| {
        std::fs::hard_link(&part, to).map(|()| dated).map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => taken(to),
            _ => format!("{}: {}", to.display(), fastpencil_core::said(&error)),
        })
    });
    let _ = std::fs::remove_file(&part);
    placed
}

/// A design that is online, new here. A file somebody made under that name meanwhile stays.
pub fn start(server: &Server, id: &str, to: &Path, mut got: Fetched) -> Result<(), String> {
    let dated = place(&mut got.file, to)?;
    let link = Link { path: to.to_owned(), url: server.url.clone(), id: id.to_owned(), version: got.version, session: online::new_session(), live: false, trouble: String::new() };
    keep(to, &link, &got.bare, dated)
}

/// Said of a name online that another file has here.
pub fn taken(to: &Path) -> String {
    format!("{} is another design here: rename it, then fastpencil sync brings the one online", to.display())
}

pub fn designs(server: &Server) -> Result<Vec<Value>, String> {
    let told = ask(server, "GET", "/api/designs", None)?.done()?.json();
    Ok(told["designs"].as_array().cloned().unwrap_or_default())
}

/// `pull`: with a name or an address, a design online into a file; alone, what others changed into
/// the designs here.
pub fn pull(args: &Args, out: &mut String) -> Result<(), String> {
    let Some(asked) = args.rest.first() else {
        let paths = workspace::files(&args.files, &args.workspaces)?;
        let lines = each(&paths, |path| {
            let _turn = turn(path)?;
            let mut link = online::link(path).ok_or_else(|| format!("{} is not online: fastpencil push sends it, and fastpencil pull <name> brings another", load::name(path)))?;
            let server = server(Some(&link.url))?;
            let (decided, live) = (Decided::new(args, &link), link.live);
            let came = bring(&server, path, &mut link, None, &|conflict| decided.side(conflict).or_else(|| if live { later_wins(conflict) } else { None }))?;
            Ok(format!("{}  version {}{}\n", path.display(), link.version, if came { ", with what others changed" } else { ", nothing new" }))
        })?;
        lines.iter().for_each(|line| out.push_str(line));
        return Ok(());
    };
    let (server, id) = asked_for(asked)?;
    let got = fetch_one(&server, Wanted { id: id.clone(), near: None, since: None })?;
    let own = format!("{}.fig", crate::sync::clean(&got.name));
    let to = match (&args.rest.get(1), &args.workspaces[..]) {
        (Some(to), _) => PathBuf::from(to),
        (None, []) => PathBuf::from(own),
        (None, [workspace, ..]) => workspace::named(workspace)?.dir.join(own),
    };
    if to.extension().is_none_or(|end| end != "fig") {
        return Err(format!("a design is a .fig: fastpencil pull {asked} {}", to.with_extension("fig").display()));
    }
    if to.exists() {
        let hint = if online::link(&to).is_some_and(|link| link.id == id) { "it is this very design: fastpencil pull -f brings what is new into it".to_owned() } else { format!("name another: fastpencil pull \"{asked}\" <new.fig>") };
        return Err(format!("{} is there already; {hint}", to.display()));
    }
    let (version, folder) = (got.version, got.folder.clone());
    start(&server, &id, &to, got)?;
    let whole = to.canonicalize().unwrap_or(to);
    args.tell(State::Designing, &whole, None, Vec::new());
    out.push_str(&format!("{}  version {}{}\n  fastpencil push sends what you change, and fastpencil live each edit as you make it\n", whole.display(), version, if folder.is_empty() { String::new() } else { format!(" of {folder}") }));
    Ok(())
}

/// `share [off]`: a link that whoever has it can look by.
pub fn share(args: &Args, paths: &[PathBuf], out: &mut String) -> Result<(), String> {
    let [path] = paths else { return Err(format!("share is about one design and there are {}: name it with -f", paths.len())) };
    let link = online::link(path).ok_or_else(|| format!("{} is not online yet: fastpencil push", load::name(path)))?;
    let server = server(Some(&link.url))?;
    let shares = format!("/api/designs/{}/shares", link.id);
    match args.rest.first().map(String::as_str) {
        None => {
            let told = ask(&server, "POST", &shares, None)?.done()?.json();
            out.push_str(&format!("{}\n  anyone with it can look, and not change; fastpencil share off ends every link\n", told["url"].as_str().unwrap_or_default()));
        }
        Some("off") => {
            let told = ask(&server, "GET", &shares, None)?.done()?.json();
            let all: Vec<&str> = told["shares"].as_array().into_iter().flatten().filter_map(|one| one["id"].as_str()).collect();
            for id in &all {
                ask(&server, "DELETE", &format!("{shares}/{id}"), None)?.done()?;
            }
            out.push_str(&format!("{} links ended\n", all.len()));
        }
        Some(other) => return Err(format!("share takes nothing or off, not \"{other}\"")),
    }
    Ok(())
}

/// `online`: the designs there, and how those here stand.
pub fn list(args: &Args, ui: crate::ui::Ui, out: &mut String) -> Result<(), String> {
    let server = server(None)?;
    let here = online::links();
    let all = designs(&server)?;
    let link = |one: &Value| here.iter().find(|link| link.url == server.url && Some(link.id.as_str()) == one["id"].as_str());
    if args.json {
        let each = |one: &Value| {
            let file = link(one).map_or(Json::Null, |link| Json::text(link.path.display().to_string()));
            Json::Object(vec![("id", Json::text(field(one, "id"))), ("name", Json::text(field(one, "name"))), ("folder", Json::text(field(one, "folder"))), ("version", Json::Number(one["version"].as_f64().unwrap_or(0.0))), ("by", Json::text(field(one, "by"))), ("address", Json::text(format!("{}/d/{}", server.url, field(one, "id")))), ("file", file)])
        };
        Json::list(&all, each).write(out);
        out.push('\n');
        return Ok(());
    }
    if all.is_empty() {
        out.push_str(&format!("{} has no designs yet: fastpencil push sends one\n", server.url));
        return Ok(());
    }
    let state = |one: &Value| {
        let Some(link) = link(one) else { return "not here".to_owned() };
        let latest = one["version"].as_u64().unwrap_or(0);
        let same = FigFile::open(&link.path).ok().zip(link.base().and_then(|base| FigFile::open(&base).ok())).is_some_and(|(mine, base)| mine.doc.message == base.doc.message);
        let said = match (link.version < latest, same) {
            _ if !link.trouble.is_empty() => format!("not sent: {}", link.trouble),
            (true, true) => "behind: pull".into(),
            (true, false) => "changed here and there: push".into(),
            (false, false) => "changed here: push".into(),
            (false, true) => "same".into(),
        };
        format!("{said}{}  {}", if link.live { ", live" } else { "" }, link.path.display())
    };
    let rows: Vec<Vec<String>> = all.iter().map(|one| {
        let (name, folder) = (field(one, "name"), field(one, "folder"));
        vec![if folder.is_empty() { name } else { format!("{folder}/{name}") }, format!("{}/d/{}", server.url, field(one, "id")), format!("v{}", one["version"].as_u64().unwrap_or(0)), field(one, "by"), state(one)]
    }).collect();
    crate::ui::table(out, "", &rows, ui);
    Ok(())
}

/// `keys`, for whoever runs the server: who may come in.
pub fn keys(args: &Args, ui: crate::ui::Ui, out: &mut String) -> Result<(), String> {
    let server = server(None)?;
    match args.rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {
            let told = ask(&server, "GET", "/api/keys", None)?.done()?.json();
            let rows: Vec<Vec<String>> = told["keys"].as_array().into_iter().flatten().map(|one| vec![field(one, "id"), field(one, "name"), field(one, "role")]).collect();
            if rows.is_empty() {
                out.push_str("no keys yet: fastpencil keys new <name>\n");
            }
            crate::ui::table(out, "", &rows, ui);
            Ok(())
        }
        ["new", name] | ["new", name, _] => {
            let role = args.rest.get(2).map_or("edit", String::as_str);
            if !matches!(role, "view" | "edit" | "admin") {
                return Err(format!("a key may view, edit or admin, not \"{role}\""));
            }
            let told = ask(&server, "POST", "/api/keys", Some(&json!({"name": name, "role": role})))?.done()?.json();
            out.push_str(&format!("{}\n  shown only now. {name} runs: fastpencil login {}\n", told["key"].as_str().unwrap_or_default(), server.url));
            Ok(())
        }
        ["rm", id] if id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)) => {
            ask(&server, "DELETE", &format!("/api/keys/{id}"), None)?.done()?;
            out.push_str("it opens nothing any more\n");
            Ok(())
        }
        _ => Err("usage: fastpencil keys [new <name> [view | edit | admin] | rm <id>]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An agent may make a design while one of that name comes down.
    #[test]
    fn a_design_that_came_never_takes_the_place_of_another() {
        let folder = std::env::temp_dir().join(format!("fastpencil-place-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("from.fig"), folder.join("to.fig"));
        FigFile::create(&from).unwrap();
        let mut file = FigFile::open_to_edit(&from).unwrap();
        std::fs::write(&to, "hours of work").unwrap();
        assert!(place(&mut file, &to).unwrap_err().contains("another design here"));
        assert_eq!(std::fs::read(&to).unwrap(), b"hours of work");
        std::fs::remove_file(&to).unwrap();
        assert_eq!(place(&mut file, &to).unwrap(), date(&to));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2, "nothing is left beside them");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
