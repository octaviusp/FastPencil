//! Where layers are put, and how large they end up.

use super::*;

#[test]
fn a_script_builds_a_laid_out_card() {
    let file = sample();
    let pages = pages(&file);
    let button = named(&pages, "Button").into_iter().find(|node| node.kind == Kind::Component).unwrap();
    let label = named(&pages, "Label")[0];
    assert_eq!([label.x(), label.y()], [16.0, 8.0]);
    assert_eq!([button.w, button.h], [label.w + 32.0, label.h + 16.0]);
    let title = named(&pages, "Title")[0];
    assert_eq!([title.x(), title.y(), title.w], [20.0, 20.0, 280.0]);
    assert!(title.h > 40.0, "two lines, not {}", title.h);
    let uses: Vec<&Node> = named(&pages, "Button").into_iter().filter(|node| node.kind == Kind::Instance).collect();
    assert_eq!(at(uses[0]), [20.0, 20.0 + title.h + 12.0, button.w, button.h]);
    assert_eq!(at(uses[1]), [20.0, uses[0].y() + button.h + 12.0, 280.0, button.h]);
    let card = named(&pages, "Card")[0];
    assert_eq!([card.w, card.h], [320.0, uses[1].y() + button.h + 20.0]);
}

#[test]
fn copies_moves_and_deletes() {
    let mut file = sample();
    let before = pages(&file)[0].nodes.len();
    let made = run(&mut file, r#"dup "Card" name="Copy"; set $1 x=900; mv "Copy/Title" in "Card""#).unwrap();
    assert_eq!(made[0].verb, "dup");
    let after = pages(&file);
    let (card, copy) = (named(&after, "Card")[0], named(&after, "Copy")[0]);
    assert_eq!(after[0].nodes.len(), before + card.end as usize - after[0].nodes.iter().position(|node| node.name == "Card").unwrap() - 1);
    assert!(copy.h < card.h);
    assert_eq!(copy.x(), 900.0);
    let error = run(&mut file, r#"rm "Button""#).unwrap_err().to_string();
    assert!(error.contains("4 instances use this component"), "{error}");
    run(&mut file, r#"rm "Copy"; rm "Card"; rm "Button""#).unwrap();
    assert_eq!(pages(&file)[0].nodes.len(), pages(&open_fixture("circle-text"))[0].nodes.len());
}

#[test]
fn constraints_answer_a_resize() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame Box in {page} w=100 h=100; new rect Right in $1 x=80 w=10 h=10; new rect Wide in $1 x=10 w=80 h=10")).unwrap();
    let mut edit = Edit::new(&mut file);
    for (name, pin) in [("Right", "MAX"), ("Wide", "STRETCH")] {
        let guid = edit.file.doc.index.records.iter().map(|record| record.guid).find(|&guid| edit.now(guid).unwrap().name().is_some_and(|known| known == name)).unwrap();
        edit.set(&guid.into(), vec![("horizontalConstraint", Some(Val::Enum(pin)))]);
    }
    edit.commit().unwrap();
    run(&mut file, "set Box w=150").unwrap();
    let pages = pages(&file);
    assert_eq!(named(&pages, "Right")[0].x(), 130.0);
    assert_eq!(at(named(&pages, "Wide")[0]), [10.0, 0.0, 130.0, 10.0]);
}

#[test]
fn a_move_can_name_its_place() {
    let mut file = sample();
    run(&mut file, r#"mv "Title" in "Card" at=2"#).unwrap();
    let order = |file: &FigFile| {
        let page = &pages(file)[0];
        let card = page.nodes.iter().position(|node| node.name == "Card").unwrap() as u32;
        page.children(card).map(|child| page.nodes[child as usize].name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(order(&file), ["Button", "Button", "Title"]);
    run(&mut file, r#"mv "Title" in "Card" at=0"#).unwrap();
    assert_eq!(order(&file), ["Title", "Button", "Button"]);
    assert_eq!(named(&pages(&file), "Title")[0].y(), 20.0);
}

#[test]
fn a_move_in_a_group_moves_its_edge_by_as_much() {
    let mut file = open_fixture("circle-text");
    let before = at(named(&pages(&file), "Group 2")[0]);
    let icon = named(&pages(&file), "ArnoIcon")[0].x();
    run(&mut file, &format!("set ArnoIcon x={icon}")).unwrap();
    assert_eq!(at(named(&pages(&file), "Group 2")[0]), before);
}

#[test]
fn a_group_is_as_large_as_what_is_put_in_and_left_in_it() {
    let hugs = |file: &FigFile| {
        let built = pages(file);
        let page = built.iter().find(|page| page.nodes.iter().any(|node| node.id() == "8:1445")).unwrap();
        let group = page.nodes.iter().position(|node| node.id() == "8:1445").unwrap() as u32;
        let (held, node) = (settle::union(page, group).unwrap(), &page.nodes[group as usize]);
        [held.x0, held.y0, held.x1 - f64::from(node.w), held.y1 - f64::from(node.h)].map(|side| side.abs() < 0.6)
    };
    for script in [
        "new rect Line in 8:1445 y=120 w=80 h=2",
        "new rect Far in 8:1445 x=500 y=500 w=40 h=40",
        "set 8:1444 x=300",
        "rm 8:1443",
        "mv 8:1442 in 8:1445",
        "set 8:1445 w=200; set 8:1444 x=300",
    ] {
        let mut file = open_fixture("variable-override-precedence");
        assert_eq!(hugs(&file), [true; 4]);
        run(&mut file, script).unwrap();
        assert_eq!(hugs(&file), [true; 4], "{script}");
    }
}

#[test]
fn children_that_wrap_make_rows_as_tall_as_their_tallest() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    let made = run(&mut file, &format!("new frame Tags in {page} layout=row gap=10 padding=5 w=120 align=center; new rect A in $1 w=50 h=20; new rect B in $1 w=50 h=40; new rect C in $1 w=60 h=10")).unwrap();
    let mut edit = Edit::new(&mut file);
    edit.set(&select::parse_id(&made[0].id).unwrap().into(), vec![("stackWrap", Some(Val::Enum("WRAP"))), ("stackCounterSpacing", Some(Val::Num(7.0)))]);
    edit.commit().unwrap();
    run(&mut file, "set C h=12").unwrap();
    let pages = pages(&file);
    assert_eq!(["Tags", "A", "B", "C"].map(|name| at(named(&pages, name)[0])), [[0.0, 0.0, 120.0, 69.0], [5.0, 15.0, 50.0, 20.0], [65.0, 5.0, 50.0, 40.0], [5.0, 52.0, 60.0, 12.0]]);
}

#[test]
fn a_row_stands_its_texts_on_one_line() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame Row in {page} layout=row align=baseline gap=8; new text Big in Row text=Price fontSize=48; new text Small in Row text=/month fontSize=14; new frame Tag in Row layout=row padding=6; new text In in Tag text=New fontSize=12; new rect Dot in Row w=10 h=10")).unwrap();
    let built = pages(&file);
    let (row, tag, dot) = (named(&built, "Row")[0], named(&built, "Tag")[0], named(&built, "Dot")[0]);
    let stands = |name: &str| {
        let node = named(&built, name)[0];
        let line = crate::scene::lay_out(node.text.as_ref().unwrap(), node.w).lines[0].baseline;
        node.y() + line as f32
    };
    let line = stands("Big");
    assert!((stands("Small") - line).abs() < 0.01 && (tag.y() + stands("In") - line).abs() < 0.01);
    assert!((dot.y() + dot.h - line).abs() < 0.01);
    assert_eq!(named(&built, "Big")[0].y(), 0.0);
    // Not where align=end has it, and the row holds all of them.
    let small = named(&built, "Small")[0];
    assert!(small.y() + small.h < row.h - 1.0);
    assert!([small, tag, dot].iter().all(|node| node.y() >= 0.0 && node.y() + node.h <= row.h + 0.01));
    assert!(run(&mut file, "set Row layout=column align=baseline").unwrap_err().to_string().contains("layout=row"));
}

#[test]
fn a_text_that_does_not_show_whole_is_told() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    let mut told = |script: &str| run_in(&mut file, &script.replace("PAGE", &page), None).unwrap().troubles;
    let cut = told("new frame Box in PAGE x=9000 w=60 h=40; new text Long in Box text=\"A long title\" fontSize=20");
    assert!(cut.len() == 1 && cut[0].contains("\"Long\"") && cut[0].contains("cut by \"Box\""), "{cut:?}");
    let broken = told("new text Word in PAGE x=9500 text=\"An internationalization\" fontSize=20 w=80");
    assert!(broken.len() == 1 && broken[0].contains("\"internationalization\""), "{broken:?}");
    // Nothing to say of what fits, was made to fit in the same script, or only changed its looks.
    for script in ["set Long text=Ok", "set Long text=\"A long title\"; set Box w=400", "set Box w=60; set Long fill=#f00", "set Word w=400", "set Long text=\"A long title\"; set Box clip=false", "new text Zh in PAGE x=9900 text=\"設計工具設計工具設計工具\" w=60", "set Long visible=false text=\"Longer than the box\"; set Box clip=true"] {
        assert_eq!(told(script), Vec::<String>::new(), "{script}");
    }
}

#[test]
fn a_new_screen_clips_and_a_frame_in_one_does_not() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame Screen in {page} w=100 h=60; new frame Row in Screen layout=row; new frame Card in Row w=50 h=40; new text Long in Card text=\"Far longer than its card\"; component Card; new frame Shut in Screen clip=true; new frame Open in {page} clip=false; new frame Base in {page}; component Base; use Base in Row; use Card in {page} name=Copy")).unwrap();
    let built = pages(&reopened(&mut file));
    let clips = |name: &str| named(&built, name).iter().map(|node| node.clips).collect::<Vec<_>>();
    assert_eq!([clips("Screen"), clips("Row"), clips("Card"), clips("Shut"), clips("Open"), clips("Copy")], [vec![true], vec![false], vec![false], vec![true], vec![false], vec![false]]);
    assert_eq!(clips("Base"), [true, true]);
    // Both ways are written: a field left out reads as clipping here and as not in OpenPencil.
    for record in ["Screen", "Row", "Card", "Shut", "Open", "Base"].map(|name| named(&built, name).into_iter().find(|node| node.kind != Kind::Instance).unwrap().guid) {
        assert!(Edit::new(&mut file).now(record).unwrap().frame_mask_disabled().is_some());
    }
    // What cuts a text is the screen, not the card it is in.
    let told = run_in(&mut file, "set Long text=\"Far longer than its card is wide\"", None).unwrap().troubles;
    assert!(told.len() == 1 && told[0].contains("cut by \"Screen\""), "{told:?}");
}

#[test]
fn a_side_without_padding_has_none() {
    // This one saves the padding over its text, and a height with none under it.
    let mut checked = 0;
    for (_, path) in fixtures() {
        let mut file = FigFile::open(&path).unwrap();
        let bare: Vec<u64> = file.doc.index.records.iter().map(|record| record.guid).collect();
        let edit = Edit::new(&mut file);
        let bare: Vec<u64> = bare.into_iter().filter(|&guid| edit.now(guid).is_ok_and(|record| record.stack_mode().is_some() && record.stack_vertical_padding().is_some_and(|top| top > 0.0) && record.stack_padding_bottom().is_none() && record.stack_padding().is_none())).collect();
        for node in pages(&file).iter().flat_map(|page| &page.nodes).filter(|node| !node.inside && bare.contains(&node.guid)) {
            assert_eq!(node.layout.as_ref().unwrap().padding[2], 0.0);
            checked += 1;
        }
    }
    assert!(checked > 0);
}
