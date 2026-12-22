//! Saving what was edited, beside other programs and other files.

use super::*;

fn copy_of(name: &str) -> std::path::PathBuf {
    let to = std::env::temp_dir().join(format!("fastpencil-core-{}-{name}.fig", std::process::id()));
    std::fs::copy(fixture("slots"), &to).unwrap();
    to
}

#[test]
fn saves_follow_links_and_notice_other_writers() {
    let path = copy_of("link");
    let link = path.with_extension("link.fig");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let mut file = FigFile::open(&link).unwrap();
    run(&mut file, "set 14:23 name=Through").unwrap();
    assert!(!file.changed_on_disk());
    file.save(&link).unwrap();
    assert!(!file.changed_on_disk());
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(named(&pages(&FigFile::open(&path).unwrap()), "Through").len(), 1);
    std::fs::copy(fixture("circle-text"), &path).unwrap();
    assert!(file.changed_on_disk());
    std::fs::remove_file(link).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_kept_file_outlives_a_write_over_it() {
    let path = copy_of("kept");
    let mut file = FigFile::open_kept(&path).unwrap();
    std::fs::write(&path, b"short").unwrap();
    assert!(file.changed_on_disk());
    let to = path.with_extension("saved.fig");
    file.save(&to).unwrap();
    assert_eq!(shape(&FigFile::open(&to).unwrap()), shape(&file));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(to).unwrap();
}

#[test]
fn a_save_refuses_read_only_files_and_other_programs_changes() {
    let path = copy_of("refuse");
    let mut file = FigFile::open_kept(&path).unwrap();
    run(&mut file, "set 14:23 name=Mine").unwrap();
    std::fs::write(&path, b"theirs").unwrap();
    assert!(file.save(&path).unwrap_err().to_string().contains("another program"));
    assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
    let locked = copy_of("locked");
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&locked, permissions).unwrap();
    assert!(file.save(&locked).unwrap_err().to_string().contains("read-only"));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(locked).unwrap();
}

#[test]
fn several_files_are_saved_or_none_is() {
    let dir = std::env::temp_dir().join(format!("fastpencil-all-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let paths = ["a.fig", "b.fig"].map(|name| dir.join(name));
    paths.iter().for_each(|path| FigFile::create(path).unwrap());
    let bytes = || paths.iter().map(|path| std::fs::read(path).unwrap()).collect::<Vec<_>>();
    let before = bytes();
    let open = || paths.iter().map(|path| (path.as_path(), FigFile::open_to_edit(path).unwrap())).collect::<Vec<_>>();
    let change = |files: &mut Vec<(&Path, FigFile)>| files.iter_mut().for_each(|(_, file)| drop(run(file, "token t #ff0000").unwrap()));
    // The second was changed by another program after it was read.
    let mut files = open();
    change(&mut files);
    std::fs::write(&paths[1], &before[1]).unwrap();
    std::fs::File::options().append(true).open(&paths[1]).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    assert!(FigFile::save_all(&mut files).is_err());
    assert_eq!(bytes(), before);
    let mut files = open();
    change(&mut files);
    FigFile::save_all(&mut files).unwrap();
    assert!(bytes().iter().zip(&before).all(|(now, before)| now != before));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}
