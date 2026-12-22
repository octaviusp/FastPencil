//! Pages made, renamed, moved and removed.

use super::*;

#[test]
fn a_page_made_in_a_script_takes_layers_in_it() {
    let mut file = open_fixture("circle-text");
    let made = run(&mut file, "new page \"Screens\"; new frame \"Home\" in $1 w=300 h=200; new frame \"More\" in Screens x=400; set Screens name=Flows").unwrap();
    assert_eq!(made.len(), 4);
    let pages = pages(&file);
    let page = pages.iter().find(|page| page.name == "Flows").unwrap();
    assert_eq!(page.nodes.iter().map(|node| node.name.as_str()).collect::<Vec<_>>(), ["Home", "More"]);
    assert_eq!(page.background, pages[0].background);
    for (script, says) in [("new page flows", "already"), ("set Flows fill=#fff", "only its name"), ("new page A in B", "write it as: new page")] {
        assert!(run(&mut file, script).unwrap_err().to_string().contains(says), "{script}");
    }
}

#[test]
fn the_first_page_asked_for_takes_over_the_empty_one() {
    let path = std::env::temp_dir().join(format!("fastpencil-first-{}.fig", std::process::id()));
    FigFile::create(&path).unwrap();
    let names = |file: &FigFile| pages(file).iter().map(|page| page.name.clone()).collect::<Vec<_>>();
    let mut file = FigFile::open(&path).unwrap();
    let first = page_id(&file);
    let made = run(&mut file, "new page Kit; new frame A in @1; new page Screens; new frame B in @3").unwrap();
    assert_eq!((names(&file), &made[0].id, made[0].verb), (vec!["Kit".to_owned(), "Screens".into()], &first, "new"));
    // With a layer in it, even one from the same script, it is somebody's.
    let mut file = FigFile::open(&path).unwrap();
    run(&mut file, "new frame A in \"Page 1\"; new page Kit").unwrap();
    assert_eq!(names(&file), ["Page 1", "Kit"]);
    let mut file = FigFile::open(&path).unwrap();
    run(&mut file, "set \"Page 1\" name=Mine; new page Kit").unwrap();
    assert_eq!(names(&file), ["Mine", "Kit"]);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_script_that_still_says_page_1_is_told_what_became_of_it() {
    let path = std::env::temp_dir().join(format!("fastpencil-became-{}.fig", std::process::id()));
    FigFile::create(&path).unwrap();
    for op in ["new rect A in \"Page 1\"", "new rect A in \"page 1\"", "set \"Page 1\" name=Cover", "mv \"Page 1\" at=1", "mv \"Page 1\" in Kit", "mv Box in \"Page 1\"", "set \"Page 1/Box\" w=9", "rm \"Page 1\"", "dup \"Page 1\""] {
        let error = run(&mut FigFile::open(&path).unwrap(), &format!("new page Kit; new frame Box in Kit; new page More; {op}")).unwrap_err().to_string();
        assert!(error.starts_with("op 4: \"Page 1\" was empty, so it became \"Kit\""), "{op}: {error}");
    }
    // The name is free again: for a page, or for a layer, which it then means.
    let mut file = FigFile::open(&path).unwrap();
    run(&mut file, "new page Kit; new page \"Page 1\"; new rect A in \"Page 1\"; rm Kit").unwrap();
    assert_eq!(order(&file), ["Page 1"]);
    let mut file = FigFile::open(&path).unwrap();
    run(&mut file, "new page Kit; new frame \"Page 1\" in Kit; new rect A in \"Page 1\"; set \"Page 1/A\" w=7").unwrap();
    assert_eq!(named(&pages(&file), "A")[0].w, 7.0);
    // Other mistakes are told as before.
    let error = run(&mut FigFile::open(&path).unwrap(), "new page Kit; rm Kitt").unwrap_err().to_string();
    assert!(error.contains("no layer \"Kitt\""), "{error}");
    std::fs::remove_file(&path).unwrap();
}

/// The pages people see, in their order.
fn order(file: &FigFile) -> Vec<String> {
    Outline::new(file).pages().map(|(.., name)| name.to_owned()).collect()
}

#[test]
fn pages_are_renamed_moved_and_removed_by_name() {
    let mut file = sample();
    let first = order(&file)[0].clone();
    run(&mut file, "new page B; new page C; new frame Box in C; new page D").unwrap();
    for (script, wanted) in [
        ("mv D at=0", ["D", &first, "B", "C"]),
        ("mv D at=2", [&first, "B", "D", "C"]),
        ("mv B at=99", [&first, "D", "C", "B"]),
        ("mv b at=1", [&first, "B", "D", "C"]),
        ("mv C at=3", [&first, "B", "D", "C"]),
    ] {
        run(&mut file, script).unwrap();
        file = reopened(&mut file);
        assert_eq!(order(&file), wanted, "{script}");
    }
    let made = run(&mut file, "set B name=Flows; rm Flows; rm C; new page E; rm @1").unwrap();
    assert_eq!(made.iter().map(|made| (made.verb, made.name.as_str())).collect::<Vec<_>>(), [("set", "Flows"), ("rm", "Flows"), ("rm", "C"), ("new", "E"), ("rm", "E")]);
    file = reopened(&mut file);
    assert_eq!(order(&file), [&first, "D"]);
    assert!(named(&pages(&file), "Box").is_empty());
}

#[test]
fn a_page_that_something_needs_is_not_removed() {
    let mut file = sample();
    let first = order(&file)[0].clone();
    let card = named(&pages(&file), "Card")[0].id();
    let only = run(&mut file, &format!("rm \"{first}\"")).unwrap_err().to_string();
    assert!(only.contains("only page"), "{only}");
    run(&mut file, "new page Screens; use Button in Screens; use Button in Screens x=300; new page Cover; new frame Cover in Cover").unwrap();
    let before = shape(&file);
    let used = run(&mut file, &format!("rm \"{first}\"")).unwrap_err().to_string();
    assert!(used.contains("copies on other pages (2)") && used.contains("\"Button\""), "{used}");
    for (script, says) in [("mv Screens in Cover", "is a page"), ("mv Screens at=x", "from 0"), ("mv Card at=0", "say where"), ("mv Screens x=1", "from 0")] {
        let error = run(&mut file, script).unwrap_err().to_string();
        assert!(error.contains(says), "{script}: {error}");
    }
    for script in ["rm Screens", "mv Screens at=0", "set Screens name=Mine"] {
        let error = run_in(&mut file, script, Some(&card)).unwrap_err().to_string();
        assert!(error.contains("whole file"), "{script}: {error}");
    }
    assert_eq!(shape(&file), before);
    // A layer called as its page is the smaller loss, and comes first.
    run(&mut file, "rm Cover").unwrap();
    assert_eq!(order(&file), [&first, "Screens", "Cover"]);
    run(&mut file, "rm Cover").unwrap();
    assert_eq!(order(&file), [&first, "Screens"]);
}

#[test]
fn moving_or_removing_a_page_changes_no_other_in_any_file() {
    let (mut moved, mut removed) = (0, 0);
    for name in ["circle-text", "slots", "variable-override-precedence", "gold-preview"] {
        let open = || open_fixture(name);
        let look = |file: &FigFile| -> HashMap<u64, String> { pages(file).iter().map(|page| (page.guid, format!("{:?}", page.nodes))).collect() };
        let ids = |file: &FigFile| Outline::new(file).pages().map(|(_, record, _)| guid_string(file.doc.index.records[record].guid)).collect::<Vec<_>>();
        let mut file = open();
        run(&mut file, "new page \"One more\"; new frame Box in @1").unwrap();
        let before = look(&file);
        for id in ids(&file) {
            let mut other = reopened(&mut file);
            run(&mut other, &format!("mv {id} at=0")).unwrap();
            assert_eq!(ids(&other)[0], id);
            assert_eq!(look(&other), before, "{id} moved in {name}");
            moved += 1;
            match run(&mut other, &format!("rm {id}")) {
                Ok(_) => {
                    let mut left = before.clone();
                    left.remove(&select::parse_id(&id).unwrap());
                    assert_eq!(look(&reopened(&mut other)), left, "{id} removed from {name}");
                    removed += 1;
                }
                Err(error) => assert!(error.to_string().contains("on other pages") || error.to_string().contains("through a swap"), "{id} in {name}: {error}"),
            }
        }
    }
    assert!(moved >= 8 && removed >= 5, "{moved} moved, {removed} removed");
}
