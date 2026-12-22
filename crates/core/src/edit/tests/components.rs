//! Components, their copies, and what follows what.

use super::*;

#[test]
fn editing_a_component_reaches_its_instances() {
    let mut file = sample();
    let card = named(&pages(&file), "Card")[0].h;
    run(&mut file, r##"set "Label" text="Save all the changes" ; set "Button" padding="16,24" fill=#000"##).unwrap();
    let pages = pages(&file);
    let buttons = named(&pages, "Button");
    let component = buttons.iter().find(|node| node.kind == Kind::Component).unwrap();
    let uses: Vec<_> = buttons.iter().filter(|node| node.kind == Kind::Instance).collect();
    assert_eq!([uses[0].w, uses[0].h], [component.w, component.h]);
    assert_eq!([uses[1].w, uses[1].h], [280.0, component.h]);
    assert!(uses.iter().all(|node| node.color() == Some([0.0, 0.0, 0.0, 1.0])));
    assert!(named(&pages, "Label").iter().all(|label| label.text.as_ref().unwrap().chars == "Save all the changes"));
    assert_eq!(named(&pages, "Card")[0].h, card + 32.0);
}

#[test]
fn a_layer_in_an_instance_is_overridden_there_only() {
    let mut file = sample();
    let instance = named(&pages(&file), "Button").into_iter().find(|node| node.kind == Kind::Instance).unwrap().id();
    run(&mut file, &format!(r##"set {instance} name="Primary"; set "Primary/Label" text="Delete everything" fill=#f00"##)).unwrap();
    let pages = pages(&file);
    let texts: Vec<_> = named(&pages, "Label").iter().map(|label| label.text.as_ref().unwrap().chars.clone()).collect();
    assert_eq!(texts.iter().filter(|text| *text == "Save").count(), 2);
    assert_eq!(texts.iter().filter(|text| *text == "Delete everything").count(), 1);
    let primary = named(&pages, "Primary")[0];
    let label = named(&pages, "Label").into_iter().find(|label| label.color() == Some([1.0, 0.0, 0.0, 1.0])).unwrap();
    assert_eq!(primary.w, label.w + 32.0);
}

#[test]
fn a_component_made_in_a_script_is_used_in_it() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    let script = format!("new frame Chip in {page} w=40 h=20; component $1; new frame Row in {page} layout=row gap=4; use Chip in $2; use $1 in $2");
    run(&mut file, &script).unwrap();
    let pages = pages(&file);
    assert_eq!(named(&pages, "Chip").len(), 3);
    assert_eq!([named(&pages, "Row")[0].w, named(&pages, "Row")[0].h], [84.0, 20.0]);
}

#[test]
fn a_component_shown_through_a_swap_is_not_removed() {
    for id in ["1:1623", "1:1759"] {
        let error = run(&mut open_fixture("gold-preview"), &format!("rm {id}")).unwrap_err();
        assert!(error.to_string().contains("swap"), "{error}");
    }
    let mut file = sample();
    run(&mut file, "rm Card; rm Button").unwrap();
}

#[test]
fn a_component_never_holds_itself_or_another() {
    for script in ["use Item in Item", "use List in Item; use Item in List", "mv 13:9 in 13:5", "component 14:17", "mv 14:23 in 14:25"] {
        assert!(run(&mut open_fixture("slots"), script).is_err(), "{script}");
    }
    run(&mut open_fixture("slots"), "use Item in List").unwrap();
}

#[test]
fn new_type_in_a_component_reaches_every_instance() {
    let mut file = open_fixture("slots");
    run(&mut file, "set 13:4 fontSize=30").unwrap();
    let built = pages(&file);
    let labels: Vec<&Node> = built.iter().flat_map(|page| &page.nodes).filter(|node| node.name == "Label").collect();
    assert!(labels.len() >= 4);
    for label in &labels {
        assert_eq!(label.h, labels[0].h);
        assert!(label.text.as_ref().unwrap().saved.is_empty() && label.h > 30.0);
    }
}

#[test]
fn an_instance_starts_at_the_size_its_component_was_just_given() {
    let mut file = open_fixture("slots");
    run(&mut file, "set 14:15 w=500; use \"Card empty slot\" in \"Page 1\" name=U1").unwrap();
    assert_eq!(named(&pages(&file), "U1")[0].w, 500.0);
}

#[test]
fn an_edit_tells_how_many_copies_follow() {
    let mut file = sample();
    let page = page_id(&file);
    run(&mut file, &format!("component Card; use Card in {page} x=900; use Card in {page} x=1300")).unwrap();
    let made = run(&mut file, "set Button radius=2; set Button/Label text=Go; set Title text=Hi").unwrap();
    // Two in the card, and those two again in each of its two copies.
    assert_eq!(made.iter().map(|made| made.copies).collect::<Vec<_>>(), [6, 6, 2]);
}

#[test]
fn a_copy_takes_its_texts_as_it_is_placed() {
    let mut file = sample();
    run(&mut file, "use Button in Card \"Label\"=\"Buy it now\" w=fill; component Card").unwrap();
    let page = page_id(&file);
    run(&mut file, &format!("use Card in {page} x=900 \"Title\"=Lamp; use Button in {page} y=900 \"Label\"=Go; set $2 \"Label\"=Gone")).unwrap();
    let pages = pages(&file);
    let texts: Vec<&str> = pages.iter().flat_map(|page| &page.nodes).filter_map(|node| node.text.as_ref()).map(|text| text.chars.as_str()).collect();
    for (text, times) in [("Buy it now", 2), ("Lamp", 1), ("Gone", 1), ("Go", 0)] {
        assert_eq!(texts.iter().filter(|shown| **shown == text).count(), times, "{text} in {texts:?}");
    }
    assert!(run(&mut file, "use Button in Card \"Nope\"=x").unwrap_err().to_string().contains("no property or text layer in the component is \"Nope\"; there is Label"));
}

/// The sizes of the layers of one name, copies first to last.
fn sizes(file: &FigFile, name: &str) -> Vec<[f32; 2]> {
    named(&pages(file), name).iter().map(|node| [node.w, node.h]).collect()
}

#[test]
fn a_copy_takes_its_components_size_unless_it_has_its_own() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame P in {page} w=100 h=40; component P; new rect R in P x=10 y=10 w=20 h=10; use P in {page} x=200; use P in {page} x=400 w=150; new frame Row in {page} y=200 w=300 h=100 layout=column; use P in Row w=fill")).unwrap();
    run(&mut file, "set P w=200 h=50; set P/R w=60").unwrap();
    let mut again = reopened(&mut file);
    assert_eq!(sizes(&again, "P"), [[200.0, 50.0], [200.0, 50.0], [150.0, 50.0], [300.0, 50.0]]);
    assert_eq!(sizes(&again, "R"), [[60.0, 10.0]; 4]);
    // One given a size in the same script keeps it, and the rest follow back.
    run(&mut again, "set P w=90 h=20; set 1:3 w=77").ok();
    let after = sizes(&again, "P");
    assert_eq!((after[0], after[2], after[3]), ([90.0, 20.0], [150.0, 20.0], [300.0, 20.0]));
}

#[test]
fn a_copys_new_size_reaches_what_holds_it() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame Icon in {page} w=20 h=20; component Icon; new frame Bar in {page} x=100 layout=row gap=10 padding=5; use Icon in Bar; use Icon in Bar; component Bar; use Bar in {page} x=300; use Bar in {page} x=500")).unwrap();
    assert_eq!(sizes(&file, "Bar"), [[60.0, 30.0]; 3]);
    // Of a file that saved places for what is in a copy, as this one does once they were laid out.
    for (side, wide) in [(40.0, 100.0), (12.0, 44.0), (30.0, 80.0)] {
        run(&mut file, &format!("set Icon w={side} h={side}")).unwrap();
        file = reopened(&mut file);
        assert_eq!(sizes(&file, "Icon"), [[side, side]; 7]);
        assert_eq!(sizes(&file, "Bar"), [[wide, side + 10.0]; 3]);
        let built = pages(&file);
        let second = named(&built, "Icon").iter().map(|node| node.x()).filter(|x| *x == side + 15.0).count();
        assert_eq!(second, 3);
    }
}

#[test]
fn every_copy_as_large_as_its_component_follows_it_in_every_file() {
    let mut followed = 0;
    for (name, path) in fixtures() {
        let file = FigFile::open(&path).unwrap();
        let index = &file.doc.index;
        let mut used: Vec<u64> = index.records.iter().filter(|record| index.find(record.component).is_some()).map(|record| record.component).collect();
        used.sort_unstable();
        used.dedup();
        for &component in used.iter().step_by(used.len() / 3 + 1) {
            let mut file = FigFile::open(&path).unwrap();
            let built = pages(&file);
            let main = by_id(&built, &guid_string(component));
            // Along x, where neither hugs nor fills: what the file says is the size.
            if main.sizing[0] != Sizing::Fixed {
                continue;
            }
            let was = main.w;
            let before: Vec<Node> = built.iter().flat_map(|page| &page.nodes).filter(|node| !node.inside && node.component == component).cloned().collect();
            run(&mut file, &format!("set {} w={}", guid_string(component), was + 24.0)).unwrap();
            let built = pages(&reopened(&mut file));
            for old in &before {
                let new = by_id(&built, &old.id());
                if old.sizing[0] != Sizing::Fixed {
                    continue;
                }
                let wanted = if (old.w - was).abs() < 0.01 { was + 24.0 } else { old.w };
                assert!((new.w - wanted).abs() < 0.02, "{} in {name}: {} is {}, not {wanted}", old.id(), was, new.w);
                followed += usize::from(wanted != old.w);
            }
        }
    }
    assert!(followed >= 5, "only {followed}");
}

#[test]
fn a_copy_overrides_what_a_token_sets_in_its_component() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("token space 10; token round 6; token big 20; new frame P in {page} layout=row padding=$space gap=$space radius=$round; new text T in $1 text=Hi fontSize=$big; new frame In in $1 layout=row padding=$space radius=$round; new rect R in In w=10 h=10; component P; use P in {page} x=300 name=Own; use P in {page} x=600 name=Inner; use P in {page} x=900 name=Same")).unwrap();
    run(&mut file, "set Own padding=2 radius=1; set Inner/In padding=\"3 4\" radius=0; set Inner/T fontSize=12").unwrap();
    let read = |file: &FigFile, holder: &str, name: &str| {
        let built = pages(file);
        let (page, at) = select::find(&built, &if name.is_empty() { holder.to_owned() } else { format!("{holder}/{name}") }).unwrap();
        built[page].nodes[at as usize].clone()
    };
    let check = |file: &FigFile, space: f32, round: f32| {
        let pad = |node: &Node| node.layout.as_ref().unwrap().padding;
        let (own, inner, same) = (read(file, "Own", ""), read(file, "Inner", "In"), read(file, "Same", "In"));
        assert_eq!((pad(&own), own.radii[0], own.layout.as_ref().unwrap().gap), ([2.0; 4], 1.0, space));
        assert_eq!((pad(&inner), inner.radii[0], inner.w), ([3.0, 4.0, 3.0, 4.0], 0.0, 18.0));
        assert_eq!((pad(&same), same.radii[0], same.w), ([space; 4], round, 10.0 + 2.0 * space));
        assert!(inner.var("paddingLeft").is_none() && same.var("paddingLeft").is_some());
        assert_eq!(read(file, "Inner", "T").text.unwrap().style.size, 12.0);
        assert_eq!(read(file, "Same", "T").text.unwrap().style.size, 20.0);
    };
    check(&reopened(&mut file), 10.0, 6.0);
    run(&mut file, "token space 16; token round 9").unwrap();
    check(&reopened(&mut file), 16.0, 9.0);
    // A copy can follow another token, and go back to a plain value.
    run(&mut file, "set Inner/In padding=$big").unwrap();
    assert_eq!(read(&reopened(&mut file), "Inner", "In").w, 50.0);
    run(&mut file, "token big 30").unwrap();
    assert_eq!(read(&reopened(&mut file), "Inner", "In").w, 70.0);
    run(&mut file, "set Inner/In padding=\"3 4\"; token big 20").unwrap();
    check(&reopened(&mut file), 16.0, 9.0);
}
