//! What the person highlighted in the viewer for an agent to work on: a list on this Mac, by file
//! and layer, that the window writes and the CLI reads. The design itself knows nothing of it.

use std::path::{Path, PathBuf};

use crate::file::lock_folder;

/// The most layers of one file. More than that is no focus.
pub const MOST: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub file: PathBuf,
    /// A layer as the CLI takes it, also inside a copy: `1:10/1:2`.
    pub id: String,
}

/// Where the list is.
pub fn path() -> Option<PathBuf> {
    Some(crate::live::folder()?.join("highlighted"))
}

/// All that is highlighted, in the order it was.
pub fn read(list: &Path) -> Vec<Mark> {
    let text = std::fs::read_to_string(list).unwrap_or_default();
    text.lines().filter_map(|line| line.split_once('\t')).map(|(id, file)| Mark { file: file.into(), id: id.to_owned() }).collect()
}

/// Changes what is highlighted in a file; what it comes to. Others that change theirs meanwhile
/// wait their turn.
pub fn change(list: &Path, file: &Path, work: impl FnOnce(&mut Vec<String>)) -> Result<Vec<String>, String> {
    let told = |error: std::io::Error| format!("{}: {}", list.display(), crate::said(&error));
    let folder = list.parent().unwrap_or(list);
    std::fs::create_dir_all(folder).map_err(told)?;
    let _turn = lock_folder(folder).map_err(|error| error.to_string())?;
    let (mine, mut all): (Vec<Mark>, Vec<Mark>) = read(list).into_iter().partition(|mark| mark.file == file);
    let mut ids: Vec<String> = mine.into_iter().map(|mark| mark.id).collect();
    work(&mut ids);
    ids.truncate(MOST);
    // Of a design that is gone nobody needs them.
    all.retain(|mark| mark.file.exists());
    all.extend(ids.iter().map(|id| Mark { file: file.to_owned(), id: id.clone() }));
    let text: String = all.iter().map(|mark| format!("{}\t{}\n", mark.id, mark.file.display())).collect();
    let part = list.with_extension("part");
    std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, list)).map_err(told)?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_has_its_own_and_none_is_lost() {
        let folder = std::env::temp_dir().join(format!("fastpencil-marks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (list, a, b) = (folder.join("highlighted"), folder.join("a b.fig"), folder.join("b.fig"));
        [&a, &b].iter().for_each(|file| std::fs::write(file, "").unwrap());
        assert_eq!(read(&list), []);
        std::thread::scope(|scope| {
            for (file, base) in [(&a, 0), (&b, 50)] {
                let list = &list;
                scope.spawn(move || (base..base + 30).for_each(|id| _ = change(list, file, |ids| ids.push(format!("1:{id}"))).unwrap()));
            }
        });
        let of = |file: &Path| read(&list).into_iter().filter(|mark| mark.file == file).map(|mark| mark.id).collect::<Vec<_>>();
        assert!(of(&a) == (0..30).map(|id| format!("1:{id}")).collect::<Vec<_>>() && of(&b).len() == 30);
        assert_eq!(change(&list, &a, |ids| ids.extend((0..200).map(|id| format!("2:{id}")))).unwrap().len(), MOST);
        std::fs::remove_file(&b).unwrap();
        change(&list, &a, Vec::clear).unwrap();
        assert_eq!(read(&list), []);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
