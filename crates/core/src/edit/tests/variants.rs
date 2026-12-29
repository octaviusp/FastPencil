//! Versions of a layer, and which one is shown.

use super::*;
use crate::variants::groups;

/// A board in columns with a hero of two texts and a footer.
fn made(script: &str) -> FigFile {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    let base = "layout=column w=400 gap=10; new frame Hero in Board layout=column w=fill gap=4; new text Title in Hero text=Hello fontSize=20 w=fill; new frame Footer in Board w=fill h=40";
    run(&mut file, &format!("new frame Board in {page} {base}")).unwrap();
    if !script.is_empty() {
        run(&mut file, script).unwrap_or_else(|error| panic!("{script}: {error}"));
    }
    file
}

/// Each group as `title: option* option`, the one shown with a star.
fn told(file: &mut FigFile) -> Vec<String> {
    let file = reopened(file);
    let one = |group: &crate::variants::Group| {
        let options = group.choices.iter().enumerate().map(|(at, choice)| format!("{}{}", choice.option, if at == group.shown { "*" } else { "" }));
        format!("{}: {}", group.title, options.collect::<Vec<_>>().join(" "))
    };
    pages(&file).iter().flat_map(|page| groups(page).iter().map(one).collect::<Vec<_>>()).collect()
}

fn shown(file: &FigFile, name: &str) -> bool {
    named(&pages(file), name)[0].visible
}

#[test]
fn a_variant_takes_the_place_of_what_it_varies() {
    let mut file = made("vary Hero Longer title=\"First screen\" note=Recommended; set \"@1/Title\" text=\"Hello, a title that is long enough to take more than a line of this board\"");
    assert_eq!(told(&mut file), ["First screen: Now Longer*"]);
    let page = pages(&file).remove(0);
    let at = |name: &str| page.nodes.iter().find(|node| node.name == name).unwrap();
    let (new, footer) = (at("First screen: Longer"), at("Footer"));
    assert!(!at("Hero").visible && new.visible && new.y() == 0.0 && new.w == 400.0);
    assert_eq!(footer.y(), new.h + 10.0, "what is below follows the one shown");
    assert_eq!(new.variant.as_ref().unwrap().note, "Recommended");
    let tall = footer.y();
    run(&mut file, "pick Hero Now").unwrap();
    assert!(shown(&file, "Hero") && !shown(&file, "First screen: Longer"));
    assert!(named(&pages(&file), "Footer")[0].y() < tall);
    // By itself, by the name of another, and without its case.
    run(&mut file, "pick \"First screen: Longer\"").unwrap();
    assert_eq!(told(&mut file), ["First screen: Now Longer*"]);
    run(&mut file, "pick \"First screen: Longer\" now").unwrap();
    assert_eq!(told(&mut file), ["First screen: Now* Longer"]);
}

#[test]
fn versions_stay_in_the_order_they_were_made() {
    let mut file = made("vary Hero A; vary Hero B; vary \"Hero: A\" C radius=8; vary Hero title=Top now=Today");
    assert_eq!(told(&mut file), ["Top: Today A B C*"]);
    run(&mut file, "vary Hero note=Safe").unwrap();
    assert_eq!(named(&pages(&file), "Hero")[0].variant.as_ref().unwrap().note, "Safe");
}

#[test]
fn a_board_has_versions_where_it_lies() {
    let mut file = made("set Board x=30 y=50; vary Footer Tall h=90; vary Board Dark fill=#111111");
    let pages = pages(&file);
    let boards = named(&pages, "Board: Dark");
    assert_eq!((boards[0].x(), boards[0].y(), boards[0].visible), (30.0, 50.0, true));
    assert_eq!(told(&mut file).len(), 3, "the board, and the footer in each of its versions");
}

#[test]
fn what_goes_leaves_another_in_its_place() {
    let mut file = made("vary Hero A; vary Hero B");
    run(&mut file, "rm \"Hero: B\"").unwrap();
    assert_eq!(told(&mut file), ["Hero: Now* A"]);
    run(&mut file, "rm \"Hero: A\"").unwrap();
    assert!(told(&mut file).is_empty() && shown(&file, "Hero"), "one alone is no choice");
    run(&mut file, "vary Hero D").unwrap();
    assert_eq!(told(&mut file), ["Hero: Now D*"]);
}

#[test]
fn a_copy_is_no_version_and_a_copied_board_has_its_own() {
    let mut file = made("vary Hero A; dup \"Hero: A\" name=Free; dup Board name=Second");
    assert_eq!(told(&mut file), ["Hero: Now A*", "Hero: Now A*"]);
    run(&mut file, "pick Second/Hero Now").unwrap();
    assert_eq!(told(&mut file), ["Hero: Now A*", "Hero: Now* A"]);
}

#[test]
fn a_copy_of_a_component_varies_and_keeps_what_it_does() {
    let mut file = made("new frame Button in Board layout=row padding=8 fill=#222222 hover=\"y=-2 200ms\"; new text Label in Button text=Go fill=#FFFFFF; component Button; use Button in Footer name=Go; vary Footer/Go Loud \"Label\"=Now");
    assert_eq!(told(&mut file), ["Go: Now Loud*"]);
    let pages = pages(&file);
    let loud = named(&pages, "Go: Loud")[0];
    assert!(loud.said.iter().any(|(key, _)| *key == "hover"), "{:?}", loud.said);
}

#[test]
fn says_what_is_wrong() {
    for (script, says) in [
        ("vary Hero a", "already"),
        ("vary Footer B", "component"),
        ("vary Hero", "vary <node>"),
        ("vary Hero radius=8", "use set"),
        ("vary Hero/Title title=X", "no variants yet"),
        ("pick Hero C", "variant"),
        ("pick Hero/Title", "no variants"),
        ("vary Hero B; vary Hero title=\"Hero\"; pick Hero Z", "variant"),
        ("switch Hero A", "pick"),
        ("vary Hero \"\"", "needs a name"),
    ] {
        let mut file = made("vary Hero A; component Footer");
        let error = run(&mut file, script).unwrap_err().to_string();
        assert!(error.contains(says), "{script}: {error}");
    }
}

#[test]
fn an_agent_varies_only_what_is_in_its_area() {
    let mut file = made("");
    let board = guid_string(named(&pages(&file), "Board")[0].guid);
    assert!(run_in(&mut file, "vary Board A", Some(&board)).is_err());
    run_in(&mut file, "vary Hero A", Some(&board)).unwrap();
    assert_eq!(told(&mut file), ["Hero: Now A*"]);
}

#[test]
fn a_version_taken_elsewhere_is_a_layer_of_its_own() {
    let page = page_id(&open_fixture("circle-text"));
    let other = format!("vary Hero X; vary Hero Y; new frame Other in {page} w=100 h=100 x=900");
    // The one that shows: another is seen in its place.
    let mut file = made(&other);
    run(&mut file, "mv \"Hero: Y\" in Other").unwrap();
    assert_eq!(told(&mut file), ["Hero: Now* X"]);
    assert!(shown(&file, "Hero") && shown(&file, "Hero: Y"));
    // One that does not: it is seen where it goes.
    let mut file = made(&other);
    run(&mut file, "mv \"Hero: X\" in Other").unwrap();
    assert_eq!(told(&mut file), ["Hero: Now Y*"]);
    assert!(shown(&file, "Hero: X") && !shown(&file, "Hero"));
    // In its own place it is still a version.
    run(&mut file, "mv Hero in Board at=0").unwrap();
    assert_eq!(told(&mut file), ["Hero: Now Y*"]);
}

#[test]
fn a_name_with_a_tab_is_one_title() {
    let mut file = made("set Hero name=\"A\\tB\"");
    let name = named(&pages(&file), "Footer").len();
    assert_eq!(name, 1);
    let hero = pages(&file)[0].nodes.iter().find(|node| node.name.starts_with('A') && node.name.ends_with('B')).unwrap().id();
    run(&mut file, &format!("vary {hero} X; vary {hero} Y; pick {hero} X")).unwrap();
    assert!(told(&mut file)[0].ends_with(": Now X* Y"));
}
