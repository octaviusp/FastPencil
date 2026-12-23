//! What a script says: names, ids, paths and areas, and the errors that explain it.

use super::*;

#[test]
fn what_cannot_be_done_says_why() {
    for (script, part) in [
        ("set \"Card\" fil=#fff", "fill"),
        ("set \"Card\" gap=wide", "not a number"),
        ("set \"Title\" x=4", "auto layout"),
        ("new frame Box in \"Title\"", "holds no layers"),
        ("mv \"Card\" in \"Card\"", "inside itself"),
        ("use \"Buton\" in \"Card\"", "Button"),
        ("set $9 x=1", "not made yet"),
        ("set \"Card\" w=1e30", "is too large: 1000000 is the most"),
        ("set \"Title\" fontSize=1e9", "is too large"),
        ("set \"Card\" x=-1000001", "is too large"),
        ("set \"Card\" fill=$nope", "nope"),
    ] {
        let error = run(&mut sample(), script).unwrap_err().to_string();
        assert!(error.starts_with("op 1: ") && error.contains(part), "{script}: {error}");
    }
}

#[test]
fn a_page_where_a_layer_goes_is_told_as_one() {
    let mut file = open_fixture("circle-text");
    let name = crate::select::outline::Outline::new(&file).pages().next().unwrap().2.to_owned();
    for script in [format!("dup \"{name}\""), format!("component \"{name}\"")] {
        let error = run(&mut file, &script).unwrap_err().to_string();
        assert!(error.contains("is a page: name a layer in it"), "{script}: {error}");
    }
}

#[test]
fn a_name_that_layers_share_lists_them_though_a_page_has_it_too() {
    let mut file = open_fixture("circle-text");
    let name = crate::select::outline::Outline::new(&file).pages().next().unwrap().2.to_owned();
    run(&mut file, &format!("new frame \"{name}\" in \"{name}\"; new frame \"{name}\" in 0:1")).unwrap();
    let error = run(&mut file, &format!("dup \"{name}\"")).unwrap_err().to_string();
    assert!(error.contains("names 2 layers"), "{error}");
}

#[test]
fn what_already_lies_too_far_can_be_moved_and_a_pill_is_round() {
    let mut file = sample();
    let page = page_id(&file);
    let made = run(&mut file, &format!("new frame Far in {page} x=1000000 y=0 w=100 h=100 radius=9999999; dup $1 name=Dot")).unwrap();
    let dot = crate::select::parse_id(&made[1].id).unwrap();
    let across = |file: &mut FigFile| crate::edit::position(file, dot).unwrap().0;
    assert!(across(&mut file) > 1_000_000.0);
    run(&mut file, "set Dot x=2000010").unwrap();
    assert_eq!(across(&mut file), 2_000_010.0);
    assert!(run(&mut file, "set Far x=2000010").is_err());
    run(&mut file, "token big 5000000").unwrap();
    assert!(run(&mut file, "set Far w=$big").unwrap_err().to_string().contains("is too large"));
}

#[test]
fn only_layers_can_be_edited() {
    let mut file = open_fixture("circle-text");
    for script in ["rm 0:0", "set 0:0 name=X", "dup 0:0", "rm 0:1"] {
        assert!(run(&mut file, script).is_err(), "{script}");
    }
    let page = page_id(&file);
    let lost = run(&mut file, &format!("new frame Z in {page}; rm $1; new rect Lost in $1")).unwrap_err();
    assert!(lost.to_string().starts_with("op 3: there is no layer"), "{lost}");
}

#[test]
fn later_ops_see_what_earlier_ones_did() {
    let mut file = sample();
    run(&mut file, r##"set Card fill=#ff0000; dup Card name=Copy"##).unwrap();
    let built = pages(&file);
    assert_eq!(named(&built, "Copy")[0].color(), Some([1.0, 0.0, 0.0, 1.0]));
    let page = page_id(&file);
    let script = format!("new frame Free in {page} w=100 h=100; new text T in $1 text=Hey; component $1; use Free in {page} name=Used");
    run(&mut file, &script).unwrap();
    run(&mut file, "set Used/T x=50; set Used/T y=60; set Used/T font=Arial; set Used/T fontWeight=700").unwrap();
    let built = pages(&file);
    let text = built[0].nodes.iter().find(|node| node.inside && node.name == "T").unwrap();
    assert_eq!([text.x(), text.y()], [50.0, 60.0]);
    let style = &text.text.as_ref().unwrap().style;
    assert_eq!((style.family.as_str(), style.weight), ("Arial", 700));
}

#[test]
fn what_a_script_made_goes_by_an_at_sign_or_a_dollar() {
    let built = |sign: &str| {
        let mut file = open_fixture("circle-text");
        let script = r##"new page "Kit"; new frame "Card" in @1 layout=column w=300; new text "Big title" in "@2" text=Hi; component @2
            use @2 in @1 x=400; set "@4/Big title" text=There; set @2/Big fill=#ff0000; dup @2 x=900; set @5 name=Last; set @1 name=Done"##;
        run(&mut file, &script.replace("@2/Big ", "\"@2/Big title\" ").replace('@', sign)).unwrap();
        pages(&file).iter().map(|page| (page.name.clone(), page.nodes.iter().map(|node| (node.name.clone(), at(node), node.text.as_ref().map(|text| text.chars.clone()))).collect::<Vec<_>>())).collect::<Vec<_>>()
    };
    assert_eq!(built("@"), built("$"));
    assert!(built("@").iter().any(|(name, nodes)| name == "Done" && nodes.iter().any(|(name, ..)| name == "Last")));
    let error = run(&mut sample(), "set @3 x=1").unwrap_err().to_string();
    assert!(error.contains("@3 is not made yet"), "{error}");
}

#[test]
fn a_name_that_starts_with_an_at_sign_still_names_its_layer() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame \"@1\" in {page} w=100 h=100; new rect Dot in \"@1\"; new rect \"@acme/logo\" in {page} w=20 h=20; new rect @2x in {page} w=10 h=10")).unwrap();
    // In quotes it is the layer with that name; bare, the first one made.
    run(&mut file, &format!("new rect Other in {page}; set \"@1\" w=150; set @1 w=30; set \"@1/Dot\" w=40; set \"@acme/logo\" w=50; set @acme/logo h=60; set @2x w=70")).unwrap();
    let pages = pages(&file);
    let wide = |name: &str| named(&pages, name)[0].w;
    assert_eq!(["@1", "Other", "Dot", "@acme/logo", "@2x"].map(wide), [150.0, 30.0, 40.0, 50.0, 70.0]);
    assert_eq!(named(&pages, "@acme/logo")[0].h, 60.0);
    // An area is named from outside the script, where nothing is made yet.
    run_in(&mut file, "set Dot w=45", Some("@1")).unwrap();
}

#[test]
fn a_path_can_start_at_a_layer_just_made() {
    let mut file = sample();
    let page = page_id(&file);
    run(&mut file, &format!("new frame Holder in {page} y=900 layout=row; use Button in $1; use Button in $1; set $3/Label text=Second")).unwrap();
    let built = pages(&file);
    let holder = named(&built, "Holder")[0];
    let labels: Vec<&str> = built.iter().flat_map(|page| page.nodes.iter().enumerate().filter(|(at, node)| node.name == "Label" && page.ancestry(*at as u32).iter().any(|&above| page.nodes[above as usize].guid == holder.guid))).map(|(_, node)| node.text.as_ref().unwrap().chars.as_str()).collect();
    assert_eq!((labels.len(), labels[1]), (2, "Second"));
    assert_ne!(labels[0], "Second");
}

#[test]
fn a_layer_in_a_copy_has_an_address_of_its_own() {
    let mut file = sample();
    let page = page_id(&file);
    let made = run(&mut file, &format!("new frame Row in {page} x=900 layout=row; use Button in $1 \"Label\"=One; use Button in $1 \"Label\"=Two; component $1; use Row in {page} y=900; use Row in {page} y=990")).unwrap();
    let (first, second) = (made[4].id.clone(), made[5].id.clone());
    let address = |file: &FigFile, row: &str, text: &str| {
        let pages = pages(file);
        let at = select::find(&pages, row).unwrap();
        let page = &pages[at.0];
        (at.1..page.nodes[at.1 as usize].end).find(|&n| page.nodes[n as usize].text.as_ref().is_some_and(|t| t.chars == text)).map(|n| page.address(n))
    };
    let two = address(&file, &second, "Two").unwrap();
    assert_eq!(two.split('/').count(), 3, "{two}");
    let made = run(&mut file, &format!("set {two} text=Changed")).unwrap();
    assert_eq!((made[0].id.as_str(), made[0].name.as_str(), made[0].copies), (two.as_str(), "Label", 0));
    assert_eq!(address(&file, &second, "Changed"), Some(two));
    assert!(address(&file, &first, "Two").is_some() && address(&file, &first, "Changed").is_none());
    // Both buttons in a row answer to the name, and the error tells them apart.
    let error = run(&mut file, &format!("set {first}/Button/Label text=x")).unwrap_err().to_string();
    let lines: std::collections::BTreeSet<&str> = error.lines().skip(1).collect();
    assert!(lines.len() == 3 && error.ends_with(&format!("set {first}/Button/Label text=x")), "{error}");
}

#[test]
fn an_agent_with_an_area_cannot_reach_another() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    let script = format!(
        "new frame Mine in {page} w=400 h=400 layout=column; new text Title in $1 text=a
         new frame Theirs in {page} w=400 h=400 x=600 layout=column; new text Title in $3 text=b; new rect Dot in $3
         new frame Chip in {page} w=40 h=20 y=600; component $6"
    );
    let made = run(&mut file, &script).unwrap();
    let [mine, theirs, dot] = [0, 2, 4].map(|at| made[at].id.clone());
    // One name in two areas means the agent's own, and components come from anywhere.
    run_in(&mut file, "set Title text=changed; use Chip in Mine name=Placed; set Mine h=hug", Some(&mine)).unwrap();
    let built = pages(&file);
    let texts: Vec<&str> = named(&built, "Title").iter().map(|node| node.text.as_ref().unwrap().chars.as_str()).collect();
    assert_eq!(texts, ["changed", "b"]);
    assert_eq!(named(&built, "Placed").len(), 1);
    for script in [
        format!("set {dot} fill=#ff0000"),
        format!("set {theirs} w=10"),
        "rm Dot".into(),
        "set Chip fill=#ff0000".into(),
        "mv Title in Theirs".into(),
        format!("new rect Loose in {page}"),
        "new rect Loose in \"Page 1\"".into(),
        "set Mine x=700".into(),
        "rm Mine".into(),
        "dup Mine".into(),
    ] {
        assert!(run_in(&mut file, &script, Some(&mine)).is_err(), "{script}");
    }
}

#[test]
fn a_script_tells_the_families_it_names_once_each() {
    assert_eq!(fonts("set A font=\"SF Pro\" fontSize=12; set B font=Lora; set C font=lora text=\"font=No\"; use D in E \"font\"=Nor"), ["SF Pro", "Lora"]);
    assert!(fonts("set A text=\"no font here\"").is_empty());
}

#[test]
fn an_area_goes_by_its_id_however_it_was_named() {
    let mut file = sample();
    let id = named(&pages(&file), "Card")[0].id();
    for name in [&id, "Card", "card", "Page 1/Card"] {
        // Even when the script gives it another name.
        let edited = run_in(&mut file, "set Title text=Hi; set Card name=Basket", Some(name)).unwrap();
        assert_eq!(edited.area.as_ref(), Some(&id), "{name}");
        run(&mut file, "set Basket name=Card").unwrap();
    }
}

/// Names must mean the same whether or not the layers that answer to them are written yet, so each
/// script is run whole and then one op at a time, which writes after every one.
#[test]
fn a_name_means_the_same_before_the_file_is_written() {
    let scripts = [
        "new frame A in \"Page 1\" w=300 h=200; new rect B in A; new rect C in A; set B w=20; set C x=9",
        "new frame A in \"Page 1\"; new frame B in A; new text T in A/B text=Hi; set \"Page 1/A/B/T\" text=Yes; new frame b in A; new rect X in b; new rect Y in B",
        "new frame Card in \"Page 1\"; new frame Row in Card; set card/row w=40; set Row name=Line; new rect Dot in Line; new frame Row in Card; new rect Dot2 in Row",
        "new frame Kit in \"Page 1\"; new text Label in Kit text=Go; component Kit; new frame Home in \"Page 1\" x=400; use Kit in Home \"Label\"=Stop; new frame Kit2 in Home; mv Kit2 in Home at=0; new rect Z in Kit2",
    ];
    let shape = |file: &FigFile| pages(file).iter().flat_map(|page| (0..page.nodes.len() as u32).map(|n| (page.path(n), page.nodes[n as usize].bounds())).collect::<Vec<_>>()).collect::<Vec<_>>();
    for script in scripts {
        let (mut whole, mut steps) = (open_fixture("circle-text"), open_fixture("circle-text"));
        run(&mut whole, script).unwrap_or_else(|error| panic!("{script}: {error}"));
        script.split("; ").for_each(|op| drop(run(&mut steps, op).unwrap_or_else(|error| panic!("{op}: {error}"))));
        assert_eq!(shape(&whole), shape(&steps), "{script}");
    }
    // Two that answer to it are still told apart, whichever is written.
    for script in ["new rect A in \"Page 1\"; new rect A in \"Page 1\"; set A w=9", "new frame A in \"Page 1\"; new frame A in \"Page 1\"; new rect B in A"] {
        let error = run(&mut open_fixture("circle-text"), script).unwrap_err().to_string();
        assert!(error.contains("names 2 layers"), "{error}");
    }
}

/// An op that says a name does not lay the page out again.
#[test]
fn many_layers_by_the_name_of_their_parent_are_written_once() {
    let mut file = open_fixture("circle-text");
    let ops: Vec<String> = (0..300).map(|at| format!("new rect Cell in Grid x={at} w=8 h=8")).collect();
    super::super::ops::WRITES.set(0);
    run(&mut file, &format!("new frame Grid in \"Page 1\"; {}", ops.join("; "))).unwrap();
    assert_eq!(pages(&file)[0].nodes.iter().filter(|node| node.name == "Cell").count(), 300);
    assert_eq!(super::super::ops::WRITES.get(), 0);
}

#[test]
fn one_reply_tells_all_there_is_to_fix() {
    let refused = |script: &str| {
        let mut file = sample();
        run(&mut file, script).unwrap_err().to_string()
    };
    let told = refused("set Card gpa=4\nset Card fill=#FFFFFF\nnew frame Box in Card color=#FFFFFF\nnew text In in Box text=Hi\nset @1 gap=2\nset Title fontSize=big\nset Titel text=x");
    let first: Vec<&str> = told.lines().filter(|line| line.starts_with("op ")).collect();
    assert_eq!(first.len(), 4, "{told}");
    assert!(first[0].starts_with("op 1: no key \"gpa\"") && first[1].starts_with("op 3: no key \"color\": it is fill here"), "{told}");
    assert!(first[2].starts_with("op 6: fontSize=big is not a number") && first[3].starts_with("op 7: no layer \"Titel\"; did you mean \"Title\""), "{told}");
    // What needs the box that was not made is not at fault.
    assert!(told.contains("    set Card gpa=4\n") && told.ends_with("2 more ops need what these make, and were not tried"), "{told}");
    // Neither is a color that follows a token, or a copy of a component, that never came to be.
    let told = refused("token brand blue; new frame A in Card fill=$brand; component Cardd; set Title text=ok");
    assert!(told.starts_with("op 1: ") && told.contains("op 3: ") && !told.contains("op 2: "), "{told}");
    let told = refused(&"set Card gpa=1;".repeat(40));
    assert_eq!(told.matches("no key").count(), 8);
}

#[test]
fn an_op_that_would_do_nothing_is_refused() {
    let mut file = sample();
    for (script, says) in [
        ("set Card", "set Card to what?"),
        ("set Card gap=4 gap=8", "gap is given twice"),
        ("set Card gap: 8", "gap=8"),
        ("set Card gap = 8", "gap=8"),
        ("set Card w=100%", "w=fill"),
        ("set Card layout=horizontal", "it is row here"),
        ("add frame X in Card", "write new <frame"),
        ("undo", "there is no undo"),
    ] {
        let error = run(&mut file, script).unwrap_err().to_string();
        assert!(error.contains(says), "{script}: {error}");
    }
}

#[test]
fn a_star_is_each_highlighted_layer() {
    let mut file = sample();
    run(&mut file, "new frame A in Card w=40 h=40; new rect In in A w=9 h=9; new frame B in Card w=40 h=40; new text Label in B text=x").unwrap();
    let ids: Vec<String> = ["A", "B"].iter().map(|name| guid_string(named(&pages(&file), name)[0].guid)).collect();
    let marked = |file: &mut FigFile, script: &str, ids: &[String]| run_with(file, script, &Given { marked: ids, ..Given::default() });
    let radii = |file: &FigFile| ["A", "B"].map(|name| named(&pages(file), name)[0].radii[0]);
    assert_eq!(marked(&mut file, "set * radius=8", &ids).unwrap().made.len(), 2);
    assert_eq!(radii(&file), [8.0, 8.0]);
    marked(&mut file, "radius=4; set *2 radius=6; set *2/Label text=y; new rect Dot in * w=2 h=2", &ids).unwrap();
    assert_eq!((radii(&file), named(&pages(&file), "Dot").len()), ([4.0, 6.0], 2));
    for (script, ids, says) in [("set * radius=8", &[][..], "--highlight"), ("set *3 radius=1", &ids, "2 layers are highlighted"), ("set Card gap=1", &ids, "say *"), ("set * fontSize=3", &ids, "on "), ("radius=8", &[], "no op by itself")] {
        let error = marked(&mut file, script, ids).unwrap_err().to_string();
        assert!(error.contains(says), "{script}: {error}");
    }
    // One in another goes with it.
    let inner = guid_string(named(&pages(&file), "In")[0].guid);
    marked(&mut file, "rm *", &[ids[0].clone(), inner]).unwrap();
    assert!(named(&pages(&file), "A").is_empty() && named(&pages(&file), "In").is_empty());
}
