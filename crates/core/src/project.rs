//! What a design project knows about itself, beside its designs: `AGENTS.md`, which the agents that
//! work there read and improve, and the skill that says how. Both belong to the person.

use std::io::Write as _;
use std::path::{Path, PathBuf};

pub const NOTES: &str = "AGENTS.md";
const LEARN: &str = ".agents/skills/learn/SKILL.md";

/// Writes them in a folder that has no notes yet. A folder that has some is left as it is, since
/// they are of somebody else. What was made.
pub fn begin(dir: &Path, name: &str) -> Result<Vec<PathBuf>, String> {
    let notes = dir.join(NOTES);
    // Also a link that leads nowhere is somebody's.
    if notes.symlink_metadata().is_ok() {
        return Ok(Vec::new());
    }
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut made = Vec::new();
    // The skill comes first: notes that are there lead to it.
    for (to, text) in [(dir.join(LEARN), include_str!("project/learn.md").to_owned()), (notes, include_str!("project/AGENTS.md").replace("{name}", name.trim()))] {
        let folder = to.parent().unwrap_or(dir);
        let written = std::fs::create_dir_all(folder).and_then(|()| match std::fs::File::create_new(&to) {
            Ok(mut file) => file.write_all(text.as_bytes()).map(|()| made.push(to.clone())),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        });
        written.map_err(|error| format!("{}: {}", to.display(), crate::said(&error)))?;
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begins_once_and_leaves_what_is_there() {
        let dir = std::env::temp_dir().join(format!("fastpencil-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(begin(&dir, "Shop\n").unwrap().len(), 2);
        let notes = std::fs::read_to_string(dir.join(NOTES)).unwrap();
        assert!(notes.starts_with("# Shop\n") && notes.contains(LEARN) && dir.join(LEARN).exists());
        std::fs::write(dir.join(NOTES), "mine").unwrap();
        std::fs::remove_dir_all(dir.join(".agents")).unwrap();
        assert!(begin(&dir, "Shop").unwrap().is_empty() && !dir.join(".agents").exists());
        assert_eq!(std::fs::read_to_string(dir.join(NOTES)).unwrap(), "mine");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
