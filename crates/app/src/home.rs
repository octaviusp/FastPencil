//! The start screen's projects: the CLI's workspaces and the design files in each.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fastpencil_core::workspace;

pub struct Project {
    pub name: String,
    pub dir: PathBuf,
    pub files: Vec<Design>,
}

pub struct Design {
    pub path: PathBuf,
    pub name: String,
    pub modified: Option<SystemTime>,
}

/// The file that lists the workspaces, to be told when it changes.
pub fn list() -> Option<PathBuf> {
    Some(fastpencil_core::live::folder()?.join("workspaces"))
}

/// The workspaces with their designs, the last one worked on first.
pub fn projects() -> Vec<Project> {
    let design = |path: PathBuf| Design { modified: crate::doc::modified(&path), name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), path };
    let mut all: Vec<Project> = workspace::list()
        .unwrap_or_default()
        .into_iter()
        .map(|known| {
            let mut files: Vec<Design> = workspace::figs(&known.dir).into_iter().map(design).collect();
            files.sort_by_key(|file| std::cmp::Reverse(file.modified));
            Project { name: known.name, dir: known.dir, files }
        })
        .collect();
    all.sort_by_key(|project| std::cmp::Reverse(project.files.first().and_then(|file| file.modified)));
    all
}

/// Keeps a folder as a workspace, under its own name.
pub fn add(dir: &Path) -> Result<String, String> {
    workspace::add_folder(dir).map(|made| made.name)
}

/// Makes a workspace in the folder where the window keeps those it makes, and gives its design.
pub fn create(name: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("FASTPENCIL_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join("FastPencil")));
    let dir = home.ok_or("there is no home folder")?.join(name);
    // What is in it already is somebody's: it is added, not begun.
    if dir.exists() && !workspace::list().unwrap_or_default().iter().any(|known| known.name == name) {
        return Err(format!("There is a folder {name} in {} already: ⌘O adds it", dir.parent().unwrap_or(&dir).display()));
    }
    let (_, files) = workspace::create(name, dir.to_str(), None)?;
    files.into_iter().next().ok_or_else(|| "the workspace has no design".into())
}

/// How long ago, as a person would say it.
pub fn ago(time: Option<SystemTime>) -> String {
    let Some(seconds) = time.and_then(|time| time.elapsed().ok()).map(|elapsed| elapsed.as_secs()) else { return String::new() };
    match seconds {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86_399 => format!("{} h ago", seconds / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", seconds / 86_400),
    }
}
