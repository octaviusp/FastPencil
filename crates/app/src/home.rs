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

/// What new canvases go by, so that making one asks for nothing.
const PAINTINGS: [&str; 24] = [
    "starry-night", "water-lilies", "great-wave", "the-kiss", "sunflowers", "the-dance", "almond-blossom", "the-swing",
    "night-watch", "blue-nude", "impression-sunrise", "the-dream", "red-balloon", "las-meninas", "the-scream", "harlequin",
    "poppy-field", "the-sleeping-gypsy", "nighthawks", "birth-of-venus", "the-milkmaid", "golden-fish", "cafe-terrace", "the-two-fridas",
];

/// The first painting nothing is called, then the first with a number.
fn painting(taken: impl Fn(&str) -> bool) -> String {
    let more = (2..).flat_map(|number| PAINTINGS.iter().map(move |name| format!("{name}-{number}")));
    PAINTINGS.iter().map(|name| (*name).to_owned()).chain(more).find(|name| !taken(name)).unwrap_or_default()
}

/// The folder where the window keeps the workspaces it makes.
fn shelf() -> Result<PathBuf, String> {
    let home = std::env::var_os("FASTPENCIL_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join("FastPencil")));
    home.ok_or_else(|| "there is no home folder".into())
}

/// An empty design with a name of its own: in the folder given or, without one, in the workspace
/// for those that belong to none.
pub fn canvas(dir: Option<&Path>) -> Result<PathBuf, String> {
    let Some(dir) = dir else {
        let loose = shelf()?.join("canvases");
        std::fs::create_dir_all(&loose).map_err(|error| format!("{}: {error}", loose.display()))?;
        workspace::add_folder(&loose)?;
        return canvas(Some(&loose));
    };
    let path = dir.join(format!("{}.fig", painting(|name| dir.join(format!("{name}.fig")).exists())));
    workspace::start(&path, None, &[])?;
    Ok(path)
}

/// A folder as a person writes it, from their own.
pub fn short(dir: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|home| dir.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => dir.display().to_string(),
    }
}

/// Makes a workspace in the folder where the window keeps those it makes, and gives its design.
pub fn create(name: &str) -> Result<PathBuf, String> {
    let dir = shelf()?.join(name);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canvas_takes_a_name_that_is_free_and_never_replaces_one() {
        let dir = std::env::temp_dir().join(format!("fastpencil-canvas-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let made: Vec<PathBuf> = (0..PAINTINGS.len() + 2).map(|_| canvas(Some(&dir)).unwrap()).collect();
        let names: std::collections::HashSet<&PathBuf> = made.iter().collect();
        assert_eq!(names.len(), made.len());
        assert!(made[0].ends_with("starry-night.fig") && made[PAINTINGS.len()].ends_with("starry-night-2.fig"));
        assert!(made.iter().all(|path| fastpencil_core::FigFile::open(path).is_ok()));
        assert!(canvas(Some(&dir.join("gone"))).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
