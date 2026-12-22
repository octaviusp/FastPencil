//! What only changes how a layer looks, and type.

use super::*;

#[test]
fn a_change_of_looks_moves_nothing_in_any_file() {
    for name in ["circle-text", "slots", "variable-override-precedence", "gold-preview"] {
        let mut file = open_fixture(name);
        let before = shape(&file);
        let ids: Vec<String> = pages(&file).iter().flat_map(|page| &page.nodes).filter(|node| !node.inside).map(Node::id).collect();
        for id in ids.iter().step_by(ids.len() / 25 + 1) {
            run(&mut file, &format!("set {id} opacity=0.5 name=Changed")).unwrap();
        }
        let after = shape(&file);
        assert_eq!(before.len(), after.len());
        for (before, after) in before.iter().zip(&after) {
            assert_eq!((before.0, before.2), (after.0, after.2), "{} in {name}", before.1);
        }
    }
}

#[test]
fn a_plain_value_takes_the_place_of_a_variable() {
    let mut file = open_fixture("slots");
    run(&mut file, "set 13:4 text=\"Buy now\"").unwrap();
    assert_eq!(by_id(&pages(&file), "13:4").text.as_ref().unwrap().chars, "Buy now");
}

#[test]
fn a_vectors_line_takes_its_new_width() {
    let mut file = open_fixture("gold-preview");
    run(&mut file, "set 1:1094 strokeWidth=8").unwrap();
    let built = pages(&file);
    let vector = by_id(&built, "1:1094");
    let geometry = vector.geometry.as_ref().unwrap();
    assert!(geometry.stroked.is_empty() && geometry.line.as_ref().is_some_and(|line| !line.elements().is_empty()));
    assert_eq!(vector.stroke.as_ref().unwrap().weights, [8.0; 4]);
}

#[test]
fn text_takes_its_line_height_and_letter_spacing() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new text Lead in {page} text=\"a\\nb\" fontSize=20 lineHeight=1.5 letterSpacing=-2%; new text Fixed in {page} fontSize=20 lineHeight=40px")).unwrap();
    let built = pages(&file);
    let lead = named(&built, "Lead")[0];
    let style = &lead.text.as_ref().unwrap().style;
    assert_eq!((style.line_height, lead.h), (Some(30.0), 60.0));
    assert!((style.tracking + 0.4).abs() < 0.001, "{}", style.tracking);
    assert_eq!(named(&built, "Fixed")[0].h, 40.0);
    assert!(run(&mut file, "set Lead lineHeight=24").is_err());
}

/// The `t` a gradient has at a point of its layer, from 0 at its first color to 1 at its last.
fn along(node: &Node, x: f64, y: f64) -> f64 {
    let page::Paint::Gradient { matrix, .. } = &node.fills[0] else { panic!("{:?} is no gradient", node.fills) };
    let matrix = matrix.map(f64::from);
    (kurbo::Affine::new(matrix) * kurbo::Point::new(x / f64::from(node.w), y / f64::from(node.h))).x
}

fn css(file: &FigFile, name: &str, language: crate::code::Language) -> String {
    let outline = Outline::new(file);
    let records = select::records(&outline, name);
    let made = crate::code::generate(file, &crate::components::list(file).unwrap(), &records[..1], language).unwrap();
    made.files.iter().map(|file| String::from_utf8_lossy(&file.contents).into_owned()).collect()
}

#[test]
fn a_gradient_runs_as_css_draws_it() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new rect G in {page} w=300 h=100 fill=#000")).unwrap();
    // Where CSS puts the first and the last color: on the corners the angle points between.
    for (angle, from, to) in [(90, [0.0, 50.0], [300.0, 50.0]), (180, [150.0, 0.0], [150.0, 100.0]), (270, [300.0, 0.0], [0.0, 0.0]), (0, [0.0, 100.0], [0.0, 0.0]), (135, [0.0, 0.0], [300.0, 100.0]), (45, [0.0, 100.0], [300.0, 0.0]), (-45, [300.0, 100.0], [0.0, 0.0]), (160, [0.0, 0.0], [300.0, 100.0])] {
        run(&mut file, &format!("set G fill=\"linear {angle} #4F46E5 #EC489980\"")).unwrap();
        let built = pages(&reopened(&mut file));
        let node = named(&built, "G")[0];
        assert!(along(node, from[0], from[1]).abs() < 1e-4 && (along(node, to[0], to[1]) - 1.0).abs() < 1e-4, "{angle}");
        for language in [crate::code::Language::React, crate::code::Language::Html] {
            let code = css(&file, "G", language).to_lowercase().replace([' ', '_'], "");
            assert!(code.contains(&format!("linear-gradient({}deg,#4f46e5", (angle + 360) % 360)), "{angle}: {code}");
        }
    }
}

#[test]
fn a_gradient_keeps_its_angle_on_the_size_its_layer_ends_up_with() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame Row in {page} w=640 h=90 layout=row; new frame G in $1 fill=\"linear 135 #000 #fff\" w=fill h=fill; new rect Gone in {page} fill=\"linear 30 #000 #fff\"; rm $3; dup G; set $1 w=900; set $2 name=First")).unwrap();
    let built = pages(&file);
    let node = named(&built, "First")[0];
    assert_eq!([node.w, node.h], [450.0, 90.0]);
    assert!(along(node, 0.0, 0.0).abs() < 1e-4 && (along(node, 450.0, 90.0) - 1.0).abs() < 1e-4);
    run(&mut file, "set First fill=\"linear 30 #000 #fff\" ; set First fill=#f00").unwrap();
    assert_eq!(named(&pages(&file), "First")[0].color(), Some([1.0, 0.0, 0.0, 1.0]));
}

#[test]
fn a_radial_gradient_goes_from_the_center_to_the_sides() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new ellipse G in {page} w=300 h=100 fill=\"radial #fff #4F46E5 40% #4F46E500\"")).unwrap();
    let built = pages(&file);
    let page::Paint::Gradient { matrix, stops, .. } = &named(&built, "G")[0].fills[0] else { panic!() };
    assert_eq!(*matrix, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    assert_eq!(stops.iter().map(|stop| (stop.0, stop.1[3])).collect::<Vec<_>>(), [(0.0, 1.0), (0.4, 1.0), (1.0, 0.0)]);
    assert!(css(&file, "G", crate::code::Language::Html).contains("radial-gradient("));
}

#[test]
fn shadows_are_saved_in_order_and_taken_away() {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame S in {page} w=80 h=40 fill=#fff shadow=\"0 8 24 #00000033, inset -1 2 3 4 #ff0000\"; dup $1 name=Copy")).unwrap();
    let built = pages(&reopened(&mut file));
    let page::Effect::Shadow { .. } = &named(&built, "S")[0].effects[0] else { panic!() };
    assert_eq!(named(&built, "S")[0].effects, named(&built, "Copy")[0].effects);
    assert_eq!(named(&built, "S")[0].effects.len(), 2);
    for language in [crate::code::Language::React, crate::code::Language::Html] {
        let code = css(&file, "S", language).replace('_', " ");
        assert!(code.contains("0 8px 24px") && code.contains("inset -1px 2px 3px 4px"), "{code}");
    }
    run(&mut file, "set S shadow=none").unwrap();
    assert!(named(&pages(&file), "S")[0].effects.is_empty());
}

#[test]
fn gradients_and_shadows_reach_copies_and_are_overridden_in_them() {
    let mut file = sample();
    run(&mut file, "set Button fill=\"linear 90 #000 #fff\" shadow=\"0 1 2 #000\"").unwrap();
    let built = pages(&file);
    let buttons = named(&built, "Button");
    assert_eq!(buttons.len(), 3);
    assert!(buttons.iter().all(|node| matches!(node.fills[..], [page::Paint::Gradient { .. }]) && node.effects.len() == 1));
    // In a copy of a copy, where only an override can say it.
    let page = page_id(&file);
    run(&mut file, &format!("component Card; use Card in {page} x=900 name=Other")).unwrap();
    let inner = |file: &FigFile| {
        let built = pages(file);
        let page = &built[0];
        let at = page.nodes.iter().position(|node| node.name == "Button" && node.inside).unwrap() as u32;
        (page.address(at), page.nodes[at as usize].clone())
    };
    let (id, before) = inner(&file);
    run(&mut file, &format!("set {id} fill=\"linear 45 #f00 #00f\" shadow=\"0 9 9 #0f0, 0 1 1 #000\"")).unwrap();
    let (_, after) = inner(&file);
    assert_eq!((after.effects.len(), at(&after)), (2, at(&before)));
    assert!((along(&after, after.w.into(), 0.0) - 1.0).abs() < 1e-4);
    run(&mut file, &format!("set {id} shadow=none")).unwrap();
    assert!(inner(&file).1.effects.is_empty());
    assert!(buttons.iter().all(|node| node.effects.len() == 1));
}

#[test]
fn a_gradient_lets_go_of_the_token_a_fill_followed() {
    let mut file = sample();
    run(&mut file, "token accent #ff0000 Dark=#00ff00; set Button fill=$accent; set Button fill=\"linear 90 #000 #fff\"; token accent #0000ff").unwrap();
    let built = pages(&reopened(&mut file));
    for node in named(&built, "Button") {
        assert!(node.var("fill").is_none() && matches!(node.fills[..], [page::Paint::Gradient { .. }]), "{:?}", node.fills);
    }
}

#[test]
fn a_wrong_gradient_or_shadow_says_how_to_write_it() {
    let mut file = sample();
    for (keys, told) in [
        ("fill=\"linear 90 #000\"", "two colors"),
        ("fill=\"linear 90 #000 red\"", "red is not a color"),
        ("fill=\"radial 20 #000 #fff\"", "20 is not a color"),
        ("fill=\"linear #000 80% #fff 20%\"", "only go up"),
        ("fill=\"linear #000 #fff 120%\"", "0% to 100%"),
        ("fill=\"linear 90 $a #fff\"", "write its colors out"),
        ("stroke=\"linear 90 #000 #fff\"", "one color"),
        ("shadow=big", "0 8 24 #00000033"),
        ("shadow=\"0 8 #000\"", "x y blur color"),
        ("shadow=\"0 8 -2 #000\"", "x y blur color"),
        ("shadow=\"0 8 2 #000,\"", "x y blur color"),
    ] {
        let error = run(&mut file, &format!("set Button {keys}")).unwrap_err().to_string();
        assert!(error.contains(told), "{keys}: {error}");
    }
    assert!(run(&mut file, "set Title shadow=\"0 1 2 #000\"").unwrap_err().to_string().contains("this is a text"));
}

#[test]
fn values_out_of_range_are_refused() {
    let mut file = sample();
    for script in ["set Button opacity=7", "set Button opacity=-1", "set Label fontSize=0", "set Label fontWeight=5000", "set Label fontWeight=0", "set Button radius=-1", "set Button padding=-4", "set Button stroke=#000 strokeWidth=-1", "set Button w=-5"] {
        let error = run(&mut file, script).unwrap_err().to_string();
        let value = script.rsplit(' ').next().unwrap();
        assert!(error.contains(value), "{script}: {error}");
    }
    run(&mut file, "set Button opacity=0; set Button opacity=1; set Label fontSize=1 fontWeight=900").unwrap();
}

#[test]
fn a_gradient_and_a_shadow_move_nothing_in_any_file() {
    let mut applied = 0;
    for (name, path) in fixtures() {
        let mut file = FigFile::open(&path).unwrap();
        let (before, built) = (shape(&file), pages(&file));
        let boxes = |node: &Node| matches!(node.kind, Kind::Frame | Kind::Component | Kind::Instance | Kind::Rect | Kind::Ellipse);
        let layers: Vec<String> = built.iter().flat_map(|page| (0..page.nodes.len() as u32).filter(|&at| boxes(&page.nodes[at as usize])).map(|at| page.address(at))).collect();
        let picked: Vec<&String> = layers.iter().step_by(layers.len() / 150 + 1).collect();
        if picked.is_empty() {
            continue;
        }
        let script: Vec<String> = picked.iter().map(|id| format!("set {id} fill=\"linear 30 #123456 #abcdef80\" shadow=\"0 8 24 #00000033\"")).collect();
        run(&mut file, &script.join(";")).unwrap_or_else(|error| panic!("{name}: {error}"));
        let again = reopened(&mut file);
        assert_eq!(before, shape(&again), "{name}");
        let built = pages(&again);
        for id in &picked {
            let (page, at) = select::find(&built, id).unwrap();
            let node = &built[page].nodes[at as usize];
            assert!(matches!(node.fills[..], [page::Paint::Gradient { .. }]) && node.effects.len() == 1, "{id} in {name}");
        }
        applied += picked.len();
    }
    assert!(applied >= 100, "only {applied}");
}

#[test]
fn a_copy_shows_what_it_is_given_over_what_figma_saved_for_it() {
    // Figma keeps the fill of this copy as an override of its component's outermost layer.
    let mut file = open_fixture("gold-preview");
    run(&mut file, "set 1:884 fill=\"radial #000 #fff\" shadow=\"0 1 2 #000\" radius=3 stroke=#0f0").unwrap();
    let built = pages(&reopened(&mut file));
    let node = by_id(&built, "1:884");
    assert!(matches!(node.fills[..], [page::Paint::Gradient { .. }]) && node.var("fill").is_none());
    assert_eq!((node.effects.len(), node.radii), (1, [3.0; 4]));
    assert_eq!(page::solid(&node.stroke.as_ref().unwrap().paints), Some([0.0, 1.0, 0.0, 1.0]));
}
