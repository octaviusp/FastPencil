//! Named folders of `.fig` files, and which files a command is about.

use std::path::{Path, PathBuf};

const DEPTH: usize = 6;

pub struct Workspace {
    pub name: String,
    pub dir: PathBuf,
}

fn config() -> Result<PathBuf, String> {
    Ok(crate::live::folder().ok_or("set HOME or XDG_CONFIG_HOME")?.join("workspaces"))
}

pub fn list() -> Result<Vec<Workspace>, String> {
    let path = config()?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let read = |line: &str| line.split_once('\t').map(|(name, dir)| Workspace { name: name.to_owned(), dir: dir.into() });
    Ok(text.lines().filter_map(read).collect())
}

/// Changes the list, one process at a time: agents starting together each name a folder.
fn change<T>(work: impl FnOnce(&mut Vec<Workspace>) -> Result<T, String>) -> Result<T, String> {
    let path = config()?;
    let folder = path.parent().unwrap_or(&path);
    std::fs::create_dir_all(folder).map_err(|error| format!("{}: {}", folder.display(), crate::said(&error)))?;
    let _turn = crate::file::lock_folder(folder).map_err(|error| error.to_string())?;
    let mut all = list()?;
    let done = work(&mut all)?;
    save(&all)?;
    Ok(done)
}

fn save(workspaces: &[Workspace]) -> Result<(), String> {
    let path = config()?;
    let text: String = workspaces.iter().map(|w| format!("{}\t{}\n", w.name, w.dir.display())).collect();
    let part = path.with_extension("part");
    let written = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &path));
    written.map_err(|error| format!("{}: {}", path.display(), crate::said(&error)))
}

/// A folder under a name a workspace can have.
fn folder(name: &str, dir: &str) -> Result<Workspace, String> {
    if name.is_empty() || name.contains(['\t', '\n']) {
        return Err("a workspace name is one line without tabs".into());
    }
    let dir = std::fs::canonicalize(dir).map_err(|error| format!("{dir}: {}", crate::said(&error)))?;
    if !dir.is_dir() || dir.to_string_lossy().contains(['\t', '\n']) {
        return Err(format!("{} is not a folder a workspace can name", dir.display()));
    }
    Ok(Workspace { name: name.to_owned(), dir })
}

fn put(all: &mut Vec<Workspace>, made: &Workspace) {
    all.retain(|w| w.name != made.name);
    all.push(Workspace { name: made.name.clone(), dir: made.dir.clone() });
    all.sort_by(|a, b| a.name.cmp(&b.name));
}

/// Names a folder, replacing any folder that had the name.
pub fn add(name: &str, dir: &str) -> Result<Workspace, String> {
    let made = folder(name, dir)?;
    change(|all| {
        put(all, &made);
        Ok(())
    })?;
    Ok(made)
}

/// The workspace a folder is, or a new one under the folder's own name: `kit`, or `kit-2` where
/// another folder is `kit`.
pub fn add_folder(dir: &Path) -> Result<Workspace, String> {
    let dir = dir.canonicalize().map_err(|error| format!("{}: {}", dir.display(), crate::said(&error)))?;
    let own = dir.file_name().ok_or_else(|| format!("{} has no name to give a workspace", dir.display()))?.to_string_lossy();
    change(|all| {
        let same = |w: &&Workspace| w.dir == dir || w.dir.canonicalize().is_ok_and(|known| known == dir);
        if let Some(known) = all.iter().find(same) {
            return Ok(Workspace { name: known.name.clone(), dir: known.dir.clone() });
        }
        let made = folder(&free_name(&own, all), &dir.to_string_lossy())?;
        put(all, &made);
        Ok(made)
    })
}

fn free_name(own: &str, all: &[Workspace]) -> String {
    let mut names = std::iter::once(own.to_owned()).chain((2..).map(|number| format!("{own}-{number}")));
    names.find(|name| all.iter().all(|w| w.name != *name)).unwrap_or_default()
}

/// Makes a workspace ready to design in: the folder, its name, and a first design in it, empty
/// or a copy, unless it holds one. A name already in use stays with its folder.
pub fn create(name: &str, dir: Option<&str>, from: Option<&Path>) -> Result<(Workspace, Vec<PathBuf>), String> {
    if name.contains('/') || name.starts_with('.') {
        return Err("a workspace name is not a path: fastpencil ws new <name> [dir]".into());
    }
    let from = from.map(|from| source(from, &[])).transpose()?;
    let dir = dir.unwrap_or(name);
    // Looked up and taken in one turn, so of two that ask for a name one is told.
    let made = change(|all| {
        if let Some(taken) = all.iter().find(|w| w.name == name) {
            return Err(format!("workspace \"{name}\" is {} already", taken.dir.display()));
        }
        std::fs::create_dir_all(dir).map_err(|error| format!("{dir}: {}", crate::said(&error)))?;
        let made = folder(name, dir)?;
        // A disk that ignores case gives two names one folder.
        if let Some(taken) = all.iter().find(|w| w.dir == made.dir) {
            return Err(format!("{} is workspace \"{}\" already", made.dir.display(), taken.name));
        }
        put(all, &made);
        Ok(made)
    })?;
    let mut files = figs(&made.dir);
    if files.is_empty() {
        let first = made.dir.join(format!("{name}.fig"));
        start(&first, from.as_deref(), &[])?;
        files.push(first);
        crate::project::begin(&made.dir, name)?;
    }
    Ok((made, files))
}

/// The one design to start from: a path, or a file's name within `workspaces`.
fn source(from: &Path, workspaces: &[String]) -> Result<PathBuf, String> {
    let found = if from.is_file() { from.to_owned() } else { files(&[from.to_owned()], workspaces)?.remove(0) };
    crate::FigFile::open(&found).map_err(|error| error.to_string())?;
    Ok(found)
}

/// Writes a design that was not there: empty, or a copy of the one `from` names.
pub fn start(path: &Path, from: Option<&Path>, workspaces: &[String]) -> Result<(), String> {
    let Some(from) = from else { return crate::FigFile::create(path).map_err(|error| error.to_string()) };
    let from = source(from, workspaces)?;
    let _turn = crate::file::lock(&from).map_err(|error| error.to_string())?;
    // Whole before it has its name, which a file already there keeps.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let part = path.with_file_name(format!(".{name}.{}.part", std::process::id()));
    let copied = std::fs::copy(&from, &part).and_then(|_| std::fs::hard_link(&part, path));
    let _ = std::fs::remove_file(&part);
    copied.map_err(|error| format!("{}: {}", path.display(), crate::said(&error)))
}

/// A workspace by its name.
pub fn named(name: &str) -> Result<Workspace, String> {
    let mut all = list()?;
    match all.iter().position(|w| w.name == name) {
        Some(at) => Ok(all.swap_remove(at)),
        None => Err(unknown(name, &all)),
    }
}

fn unknown(name: &str, all: &[Workspace]) -> String {
    let near = crate::select::closest(name, all.iter().map(|w| w.name.as_str()));
    let hint = match (near.is_empty(), all.is_empty()) {
        (_, true) => "; add one with `fastpencil ws add <name> <dir>`".into(),
        (false, _) => format!("; did you mean \"{}\"?", near.join("\", \"")),
        (true, _) => "; `fastpencil ws` lists them".into(),
    };
    format!("no workspace \"{name}\"{hint}")
}

pub fn remove(name: &str) -> Result<(), String> {
    change(|all| {
        let before = all.len();
        all.retain(|w| w.name != name);
        if all.len() == before { Err(unknown(name, all)) } else { Ok(()) }
    })
}

fn is_fig(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("fig"))
}

fn collect(dir: &Path, depth: usize, into: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "node_modules" || name == "target" {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && depth < DEPTH {
            collect(&entry.path(), depth + 1, into);
        } else if !kind.is_dir() && is_fig(&entry.path()) {
            into.push(entry.path());
        }
    }
}

/// The design files under a folder, but for those in hidden, `node_modules` and `target` folders.
pub fn figs(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    collect(dir, 1, &mut found);
    found.sort();
    found
}

fn missing(path: &Path) -> String {
    if path.is_dir() {
        return format!("{} is a folder: name a .fig file in it, or name the folder with `fastpencil ws add <name> {}`", path.display(), path.display());
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| is_fig(Path::new(n))).collect();
    let wanted = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let near = crate::select::closest(&wanted, names.iter().map(String::as_str));
    let hint = if near.is_empty() { format!("; make it with fastpencil new {}", path.display()) } else { format!("; did you mean \"{}\"?", near.join("\", \"")) };
    format!("no file {}{hint}", path.display())
}

/// The one of a workspace's files that a short name means: `checkout`, `checkout.fig` or
/// `flows/checkout`.
fn pick(files: &[PathBuf], wanted: &Path) -> Result<PathBuf, String> {
    let bare = |path: &Path| path.with_extension("");
    let whole = if is_fig(wanted) { bare(wanted) } else { wanted.to_owned() };
    let found: Vec<&PathBuf> = files.iter().filter(|file| bare(file).ends_with(&whole)).collect();
    match found[..] {
        [one] => Ok(one.clone()),
        [] => {
            let names: Vec<String> = files.iter().map(|file| bare(file).file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
            Err(crate::select::unknown("file", &wanted.to_string_lossy(), names.iter().map(String::as_str)).to_string())
        }
        _ => Err(format!("\"{}\" is several files; write more of the path:\n  {}", wanted.display(), found.iter().map(|file| file.display().to_string()).collect::<Vec<_>>().join("\n  "))),
    }
}

/// The files a command is about: those named, all of the workspaces', those named in the
/// workspaces, or what the current folder makes obvious.
pub fn files(named_files: &[PathBuf], workspaces: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for name in workspaces {
        let dir = named(name)?.dir;
        let files = figs(&dir);
        if files.is_empty() {
            return Err(format!("no .fig files under {}: fastpencil -w {name} new <file>", dir.display()));
        }
        found.extend(files);
    }
    if !named_files.is_empty() {
        let one = |file: &PathBuf| match (workspaces.is_empty(), file.is_file()) {
            (false, _) => pick(&found, file),
            (true, true) => Ok(file.clone()),
            (true, false) => Err(missing(file)),
        };
        found = named_files.iter().map(one).collect::<Result<_, _>>()?;
    }
    if !found.is_empty() {
        // Folders can overlap and files be named twice; each is worked on once.
        let mut seen = std::collections::HashSet::new();
        found.retain(|file| seen.insert(file.canonicalize().unwrap_or_else(|_| file.clone())));
        return Ok(found);
    }
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut local: Vec<PathBuf> = std::fs::read_dir(&here).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_fig(p) && p.is_file()).collect();
    local.sort();
    if local.len() == 1 {
        return Ok(local);
    }
    let containing = list()?.into_iter().filter(|w| here.starts_with(&w.dir)).max_by_key(|w| w.dir.as_os_str().len());
    if let Some(files) = containing.map(|w| figs(&w.dir)).filter(|files| !files.is_empty()) {
        return Ok(files);
    }
    Err(match local.first() {
        Some(first) => format!("{} .fig files here; pick one with -f {}", local.len(), first.file_name().unwrap_or_default().to_string_lossy()),
        None => "no design file here: use -f <file.fig> or -w <workspace> (make one with `fastpencil ws add <name> <dir>`)".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_takes_a_name_nobody_has() {
        let known = |name: &str| Workspace { name: name.to_owned(), dir: PathBuf::from("/w").join(name) };
        assert_eq!(free_name("kit", &[known("shop")]), "kit");
        assert_eq!(free_name("kit", &[known("kit"), known("kit-2"), known("kit-4")]), "kit-3");
    }

    #[test]
    fn designs_in_build_folders_are_not_listed() {
        let dir = std::env::temp_dir().join(format!("fastpencil-figs-{}", std::process::id()));
        for place in ["", "flows", "target", "node_modules", ".git"] {
            std::fs::create_dir_all(dir.join(place)).unwrap();
            std::fs::write(dir.join(place).join("a.fig"), "").unwrap();
        }
        assert_eq!(figs(&dir), [dir.join("a.fig"), dir.join("flows/a.fig")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_short_name_picks_one_file() {
        let files: Vec<PathBuf> = ["/w/kit.fig", "/w/flows/checkout.fig", "/w/old/checkout.fig", "/w/v1.2.fig"].map(PathBuf::from).to_vec();
        assert_eq!(pick(&files, Path::new("kit")).unwrap(), files[0]);
        assert_eq!(pick(&files, Path::new("flows/checkout.fig")).unwrap(), files[1]);
        assert_eq!(pick(&files, Path::new("v1.2")).unwrap(), files[3]);
        assert!(pick(&files, Path::new("checkout")).unwrap_err().contains("several"));
        assert!(pick(&files, Path::new("kitt")).unwrap_err().contains("did you mean \"kit\""));
    }
}
