//! The edit language on real files. Each module tests one subject; here is what they share.

mod components;
mod files;
mod layout;
mod life;
mod looks;
mod pages;
mod script;
mod tokens;
mod variants;

use std::path::{Path, PathBuf};

use open_pencil_fig::index::guid_string;

use super::*;
use crate::page::Node;
use crate::select::{self, Outline};

/// Where a fixture is, by its name.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fixtures/{name}.fig"))
}

fn open_fixture(name: &str) -> FigFile {
    FigFile::open(&fixture(name)).unwrap()
}

/// Every fixture there is, by name.
fn fixtures() -> Vec<(String, PathBuf)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.extension().is_some_and(|end| end == "fig")).collect();
    all.sort();
    all.into_iter().map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), path)).collect()
}

/// The file as another process would read it.
fn reopened(file: &mut FigFile) -> FigFile {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let number = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("fastpencil-reopened-{}-{number}.fig", std::process::id()));
    file.save(&path).unwrap();
    let again = FigFile::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    again
}

/// A file with a button component of a label in padding, and a card that holds two of them.
fn sample() -> FigFile {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    let script = format!(
        r##"new frame "Button" in {page} layout=row padding="8,16" gap=8 fill=#6432FF radius=8 align=center
        new text "Label" in $1 text="Save" fontSize=14 fontWeight=600 fill=#fff
        component $1
        new frame "Card" in {page} x=400 y=20 w=320 layout=column gap=12 padding=20 fill=#ffffff
        new text "Title" in $3 text="A title long enough that it has to wrap onto a second line" w=fill fontSize=20
        use "Button" in $3
        use "Button" in $3 w=fill"##
    );
    run(&mut file, &script).unwrap();
    file
}

fn pages(file: &FigFile) -> Vec<Page> {
    let variables = page::variables(file);
    (0..file.doc.index.pages.len()).map(|at| page::build(file, &variables, at).unwrap()).collect()
}

fn page_id(file: &FigFile) -> String {
    let index = &file.doc.index;
    guid_string(index.records[index.pages[0]].guid)
}

fn named<'a>(pages: &'a [Page], name: &str) -> Vec<&'a Node> {
    pages.iter().flat_map(|page| &page.nodes).filter(|node| node.name == name).collect()
}

fn by_id<'a>(pages: &'a [Page], id: &str) -> &'a Node {
    pages.iter().flat_map(|page| &page.nodes).find(|node| !node.inside && node.id() == id).unwrap()
}

fn at(node: &Node) -> [f32; 4] {
    [node.x(), node.y(), node.w, node.h]
}

/// Every place and size in a file, by layer.
fn shape(file: &FigFile) -> Vec<(u64, String, [i32; 4])> {
    let round = |node: &Node| at(node).map(|side| (side * 10.0).round() as i32);
    pages(file).iter().flat_map(|page| &page.nodes).map(|node| (node.guid, node.name.clone(), round(node))).collect()
}

#[test]
fn sort_keys_stay_between_their_neighbours() {
    let mut keys = vec![between("", None)];
    for _ in 0..300 {
        keys.push(between(keys.last().unwrap(), None));
    }
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
    for _ in 0..60 {
        let middle = between(&keys[0], Some(&keys[1]));
        assert!(keys[0] < middle && middle < keys[1], "{:?} {middle:?} {:?}", keys[0], keys[1]);
        keys[1] = middle;
    }
    let first = between("", Some(&keys[0]));
    assert!(first < keys[0]);
}
