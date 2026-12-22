use std::path::Path;

use super::*;
use crate::{FigFile, page};

fn fixture() -> (FigFile, Vec<Page>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/slots.fig");
    let file = FigFile::open(&path).unwrap();
    let variables = page::variables(&file);
    let pages = (0..file.doc.index.pages.len()).map(|at| page::build(&file, &variables, at).unwrap()).collect();
    (file, pages)
}

fn found(pages: &[Page], query: &str) -> String {
    let (page, node) = find(pages, query).unwrap();
    pages[page].nodes[node as usize].id()
}

#[test]
fn finds_by_id_name_and_path() {
    let (_, pages) = fixture();
    assert_eq!(found(&pages, "14:25"), "14:25");
    assert_eq!(found(&pages, "List"), "14:25");
    assert_eq!(found(&pages, "Slots fixture/List"), "14:25");
    assert_eq!(found(&pages, "panel"), "14:34");
}

#[test]
fn prefers_a_layer_of_its_own_over_a_copy_inside_an_instance() {
    let (_, pages) = fixture();
    let (page, node) = find(&pages, "14:23").unwrap();
    assert!(!pages[page].nodes[node as usize].inside);
}

#[test]
fn suggests_the_closest_name() {
    let (_, pages) = fixture();
    let error = find(&pages, "Lits").unwrap_err().to_string();
    assert!(error.contains("did you mean") && error.contains("List"), "{error}");
}

#[test]
fn reads_the_same_records_without_building_a_page() {
    let (file, _) = fixture();
    let outline = Outline::new(&file);
    let hits = records(&outline, "List");
    assert!(hits.iter().any(|&hit| outline.layer(hit).id() == "14:25"), "every layer of the name is a candidate");
    assert!(ends_path("Page/Button/Primary", "Button/Primary"));
    assert!(!ends_path("Page/IconButton", "Button"));
    assert_eq!(parse_id("14:25"), Some(14 << 32 | 25));
    assert_eq!(parse_id("a:1"), None);
}
