//! What gives a layer light and life: gradients, effects, shaders, and what it does.

use super::*;
use crate::acts::On;
use crate::page::{Blend, Effect, Paint};
use crate::rig::{self, Now, Pose, Take};
use crate::scene::{self, Glyphs, Scene, What};

/// A page with one board that holds a card, `Card`, and what the script adds.
fn made(script: &str) -> FigFile {
    let mut file = open_fixture("circle-text");
    let page = page_id(&file);
    run(&mut file, &format!("new frame Board in {page} w=800 h=600 fill=#FFFFFF; new frame Card in @1 x=100 y=100 w=200 h=100 fill=#4F46E5 radius=12; new text Title in @2 x=10 y=10 text=Hello fontSize=20 fill=#FFFFFF")).unwrap();
    run(&mut file, script).unwrap_or_else(|error| panic!("{script}: {error}"));
    file
}

fn scene(file: &FigFile) -> (Page, Scene) {
    let page = pages(file).remove(0);
    let scene = scene::build(file, &page, &mut Glyphs::default());
    (page, scene)
}

fn said(file: &FigFile, name: &str, key: &str) -> Option<String> {
    let pages = pages(file);
    named(&pages, name)[0].said.iter().find(|(known, _)| *known == key).map(|(_, text)| text.clone())
}

#[test]
fn takes_all_that_the_help_shows() {
    let values = [
        ("fill", "linear 135 #4F46E5 #EC4899"),
        ("fill", "radial 80% at 30% 20% #FFFFFF #FFFFFF00"),
        ("fill", "conic from 45 #7C3AED #06B6D4 #7C3AED"),
        ("fill", "linear in oklch #7C3AED #06B6D4"),
        ("fill", "conic #111 #333 #111 + radial #FFF #FFF0 screen"),
        ("stroke", "linear 135 #4F46E5 #EC4899"),
        ("hover", "y=-4 scale=1.03 fill=#4F46E5 shadow=0_12_32_#00000033 200ms spring"),
        ("press", "group scale=0.97 80ms"),
        ("enter", "opacity=0 y=24 blur=8 500ms out delay=100ms"),
        ("enter", "opacity=0 y=24 500ms out stagger=60ms"),
        ("loop", "rotate=360 8s linear"),
        ("loop", "y=-6 2s in-out alternate"),
        ("loop", "scale=1.1 > 60% scale=0.95 > scale=1 1.2s"),
        ("loop", "x=50% rotateX=10 rotateY=10 skew=4 times=3 1s bezier(.2,0,0,1)"),
        ("hover", "tilt=12 opacity=0.8 radius=30 stroke=#FFFFFF 300ms spring(0.4)"),
        ("hover", "scaleX=2 scaleY=0.5 blur=4 1s steps(6)"),
        ("shader", "aurora #0B0B12 #7C3AED speed=0.5"),
        ("blend", "plus-lighter"),
    ];
    for (key, value) in values {
        let mut file = made(&format!("set Card {key}=\"{value}\""));
        let page = |file: &FigFile| format!("{:?}", named(&pages(file), "Card")[0]);
        // It is the same from the disk, and gone with none.
        assert_eq!(page(&file), page(&reopened(&mut file)), "{key}={value}");
        let none = if key == "blend" { "normal" } else { "none" };
        run(&mut file, &format!("set Card {key}={none}")).unwrap();
        assert!(said(&file, "Card", key).is_none());
    }
}

#[test]
fn each_effect_leaves_the_others() {
    let mut file = made("set Card shadow=\"0 8 24 #00000033\"; set Card backdrop=12 blur=4; set Card shadow=\"0 1 2 #00000033, inset 0 1 0 #FFFFFF44\"; set Card blur=0");
    let effects = |file: &FigFile| named(&pages(file), "Card")[0].effects.clone();
    let shadows = |effects: &[Effect]| effects.iter().filter(|effect| matches!(effect, Effect::Shadow { .. })).count();
    assert_eq!(shadows(&effects(&file)), 2);
    assert_eq!(effects(&file).iter().filter(|effect| matches!(effect, Effect::Blur { backdrop: true, radius } if *radius == 24.0)).count(), 1);
    assert_eq!(effects(&file).len(), 3);
    run(&mut file, "set Card shadow=none").unwrap();
    assert_eq!(effects(&file).len(), 1);
}

#[test]
fn copies_do_what_their_component_does_until_told_otherwise() {
    let mut file = sample();
    run(&mut file, "set Button hover=\"scale=1.1 100ms\" shader=\"border-beam width=3\"").unwrap();
    let copies = |file: &FigFile| named(&pages(file), "Button").iter().map(|node| node.said.iter().find(|(key, _)| *key == "hover").map(|(_, text)| text.clone())).collect::<Vec<_>>();
    assert_eq!(copies(&file), vec![Some("scale=1.1 100ms".to_owned()); 3]);
    let copy = pages(&file).iter().flat_map(|page| &page.nodes).find(|node| node.name == "Button" && node.kind == page::Kind::Instance).unwrap().id();
    run(&mut file, &format!("set {copy} hover=\"y=-2\"")).unwrap();
    assert_eq!(copies(&file).iter().filter(|text| text.as_deref() == Some("y=-2")).count(), 1);
    run(&mut file, &format!("set {copy} hover=none; set Button hover=\"scale=1.2\"")).unwrap();
    let mut left = copies(&file);
    left.sort();
    assert_eq!(left, [None, Some("scale=1.2".into()), Some("scale=1.2".into())]);
}

#[test]
fn a_token_in_what_a_layer_does_follows_its_mode() {
    let file = made("token Glow #FF0000 Dark=#00FF00; set Card hover=\"fill=$Glow\" shader=\"mesh $Glow #000000\"; dup Board x=900 mode=Dark name=Night");
    let found = pages(&file);
    let colors: Vec<_> = named(&found, "Card").iter().map(|node| node.acts.as_ref().unwrap().on(On::Hover).unwrap().steps.last().unwrap().1.color().unwrap()).collect();
    assert_eq!(colors, [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]]);
    let first = |node: &Node| node.fills.iter().find_map(|paint| if let Paint::Shader(shader) = paint { Some(shader.colors[0]) } else { None }).unwrap();
    assert_eq!(named(&found, "Card").iter().map(|node| first(node)).collect::<Vec<_>>(), colors);
    assert_eq!(said(&file, "Card", "hover").as_deref(), Some("fill=$Glow"));
}

#[test]
fn a_page_with_none_of_it_is_one_draw() {
    let (_, scene) = scene(&made("set Card opacity=1"));
    assert!(scene.cuts.is_empty() && scene.joints.is_empty() && scene.programs.is_empty());
    assert!(scene.prims.iter().all(|prim| prim.pose == 0 && prim.role == 0 && prim.kind < 256));
}

#[test]
fn a_layer_is_drawn_apart_only_where_it_must() {
    let cuts = |script: &str| scene(&made(script)).1.cuts;
    let layers = |script: &str| cuts(script).iter().filter(|cut| matches!(cut.what, What::Layer(_))).count();
    for (script, apart) in [
        ("set Card hover=\"scale=1.1 opacity=0.5\"", 0),
        ("set Card shader=aurora", 0),
        ("set Card backdrop=20", 0),
        ("new ellipse Glow in Board w=90 h=90 fill=#FF0000 blur=40", 0),
        ("set Card blur=6", 1),
        ("set Card blend=multiply", 1),
        ("set Card shader=ripple", 1),
        ("set Card enter=\"blur=10\"", 1),
    ] {
        assert_eq!(layers(script), apart, "{script}");
    }
    // Two layers with one program share it.
    let (_, scene) = scene(&made("set Card shader=aurora; new rect Other in Board w=10 h=10 shader=\"aurora #000 #FFF\""));
    assert_eq!((scene.programs.len(), scene.cuts.len()), (1, 2));
}

#[test]
fn a_color_that_comes_with_the_pointer_has_something_to_color() {
    let count = |script: &str| scene(&made(script)).1.prims.len();
    let bare = count("set Card fill=none");
    assert_eq!(count("set Card fill=none hover=\"fill=#FF0000 stroke=#000000\""), bare + 2);
    assert_eq!(count("set Card fill=none hover=\"y=2\""), bare);
}

#[test]
fn what_is_in_a_button_goes_with_it() {
    let file = made("set Card hover=\"y=-4 100ms linear\"; set Title hover=\"group x=10 100ms linear\"; new rect Far in Board x=500 w=50 h=50 fill=#000000 hover=\"x=1\"");
    let (page, scene) = scene(&file);
    let place = |name: &str| page.nodes.iter().position(|node| node.name == name).unwrap() as u32;
    let poses = |take: Take| rig::poses(&scene.joints, |joint| take.now(&page, joint));
    let moved = |poses: &[Pose], name: &str| {
        let at = scene.joints.iter().position(|joint| joint.node == place(name)).unwrap() + 1;
        let [x, y] = poses[at].place([0.0, 0.0]);
        (x.round() as i32, y.round() as i32)
    };
    let half = poses(Take { at: Some(0.05), hover: Some(place("Card")), press: None });
    assert_eq!((moved(&half, "Card"), moved(&half, "Title"), moved(&half, "Far")), ((0, -2), (5, -2), (0, 0)));
    assert_eq!(rig::poses(&scene.joints, |_| Now::REST).len(), 4);
}

#[test]
fn a_picture_has_the_pointer_over_what_it_names() {
    let file = made("set Board hover=\"y=1\"; new rect Left in Board x=0 y=0 w=100 h=100; new rect Right in Board x=300 y=0 w=100 h=100");
    let (page, scene) = scene(&file);
    let place = |name: &str| page.nodes.iter().position(|node| node.name == name).unwrap() as u32;
    let board = scene.joints.iter().find(|joint| joint.node == place("Board")).unwrap();
    let mouse = |name: &str| Take { hover: Some(place(name)), ..Take::default() }.now(&page, board).mouse;
    assert!(((mouse("Right")[0] - mouse("Left")[0]) * board.size[0] - 300.0).abs() < 0.01);
    assert!((mouse("Board")[0] - 0.72).abs() < 1e-6 && (mouse("Board")[1] - 0.3).abs() < 1e-6);
}

#[test]
fn children_come_in_one_after_another() {
    let file = made("new rect Second in Card w=10 h=10 fill=#000000; set Card enter=\"opacity=0 100ms linear stagger=50ms\"");
    let (page, scene) = scene(&file);
    let delays: Vec<(&str, f32)> = scene.joints.iter().map(|joint| (page.nodes[joint.node as usize].name.as_str(), joint.acts[0].delay)).collect();
    assert_eq!(delays, [("Title", 0.0), ("Second", 0.05)]);
    assert!((Take::default().length(&page, &scene.joints, &[]) - 0.15).abs() < 1e-6);
}

#[test]
fn a_film_is_as_long_as_what_enters_and_else_as_a_loop() {
    let length = |script: &str| {
        let (page, scene) = scene(&made(script));
        Take::default().length(&page, &scene.joints, &[])
    };
    assert!((length("set Title loop=\"rotate=360 6s linear\"") - 6.0).abs() < 1e-6);
    assert!((length("set Title loop=\"rotate=360 6s linear\"; set Card enter=\"opacity=0 300ms\"") - 0.3).abs() < 1e-6);
}

#[test]
fn a_component_is_used_by_its_page_and_name_too() {
    let file = made("component Card; use \"Page 1/Card\" in \"Page 1\" x=400");
    assert_eq!(named(&pages(&file), "Card").len(), 2);
}

#[test]
fn blends_are_kept_by_their_names() {
    for name in Blend::names() {
        let file = made(&format!("set Card blend={name}"));
        assert_eq!(named(&pages(&file), "Card")[0].blend.css(), name);
    }
}

#[test]
fn what_is_wrong_says_what_to_write() {
    let mut file = made("set Card opacity=1");
    for (script, says) in [
        ("hover=\"y=-4 fast\"", "fast"),
        ("hover=\"wobble=3\"", "wobble"),
        ("hover=200ms", "200ms"),
        ("enter=\"opacity=0 500\"", "500"),
        ("loop=\"stagger=5\"", "stagger"),
        ("shader=aurorra", "did you mean \"aurora\""),
        ("shader=\"aurora sped=2\"", "speed"),
        ("shader=\"vec4 color(vec2 uv) { return vec4(1.0); }\"", "paint"),
        ("shader=\"nothing.glsl\"", "nothing.glsl"),
        ("blend=multiplied", "multiply"),
        ("fill=\"linear #FF0000\"", "two colors"),
        ("transition=\"all 200ms\"", "hover"),
    ] {
        let error = run(&mut file, &format!("set Card {script}")).err().unwrap_or_else(|| panic!("{script} was taken")).to_string();
        assert!(error.contains(says), "{script}: {error}");
    }
}

#[test]
fn a_shape_that_lets_see_through_starts_with_no_gray() {
    let fills = |looks: &str| {
        let file = made(&format!("new rect Pane in \"Page 1\" x=400 {looks}"));
        named(&pages(&file), "Pane")[0].fills.iter().filter(|fill| !matches!(fill, Paint::Shader(_))).count()
    };
    for looks in ["shader=glass", "shader=border-beam", "backdrop=12", "shader=\"vec4 paint(vec2 uv) { return behind(uv, 1.0); }\""] {
        assert_eq!(fills(looks), 0, "{looks}");
    }
    for looks in ["", "shader=wobble", "shader=none", "shader=glass fill=#FF0000"] {
        assert_eq!(fills(looks), 1, "{looks}");
    }
}
