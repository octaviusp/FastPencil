//! Tokens and modes, and the layers that follow them.

use open_pencil_scene_graph::variables::VariableType;

use super::*;

fn hex_of(text: &str) -> [f32; 4] {
    ops::hex(text).unwrap()
}

#[test]
fn a_token_changes_all_that_follows_it() {
    let mut file = sample();
    let script = "token color/accent #4F46E5 Dark=#818CF8; token space/md 12; token space/card $space/md
        set Button fill=$color/accent; set Card gap=$space/card; set Button/Label fontSize=$space/md";
    run(&mut file, script).unwrap();
    let before = pages(&file);
    let fill = |pages: &[Page]| named(pages, "Button").iter().map(|node| page::solid(&node.fills).unwrap()).collect::<Vec<_>>();
    assert!(fill(&before).iter().all(|color| *color == hex_of("#4F46E5")));
    run(&mut file, "token color/accent #0F766E; token space/md 30").unwrap();
    let after = pages(&file);
    assert_eq!(fill(&after), [hex_of("#0F766E"); 3]);
    // The gap follows through the other token, and the copies grow with their label.
    let buttons = |pages: &[Page]| named(pages, "Button").iter().filter(|node| node.kind == Kind::Instance).map(|node| at(node)).collect::<Vec<_>>();
    let (old, new) = (buttons(&before), buttons(&after));
    assert!(new[0][3] > old[0][3] + 15.0, "{old:?} {new:?}");
    assert_eq!(new[1][1] - new[0][1] - new[0][3], 30.0);
    // What was saved is what a fresh layout gives.
    let mut again = reopened(&mut file);
    run(&mut again, "set Card opacity=1 h=hug").unwrap();
    assert_eq!(buttons(&pages(&again)), new);
    // A frame in the other mode shows its value there.
    run(&mut file, "set Card mode=dark").unwrap();
    assert_eq!(fill(&pages(&file)).iter().filter(|color| **color == hex_of("#818CF8")).count(), 2);
    // What is made or put there takes it too, and loses it on the way out.
    let mut dark = reopened(&mut file);
    let page = page_id(&dark);
    run(&mut dark, &format!("new rect Inside in Card fill=$color/accent stroke=$color/accent; new rect Out in {page} fill=$color/accent; mv Out in Card")).unwrap();
    let seen = |file: &FigFile, name: &str| page::solid(&named(&pages(file), name)[0].fills).unwrap();
    assert_eq!([seen(&dark, "Inside"), seen(&dark, "Out")], [hex_of("#818CF8"); 2]);
    run(&mut dark, &format!("mv Out in {page}")).unwrap();
    assert_eq!(seen(&dark, "Out"), hex_of("#0F766E"));
    run(&mut file, "set Card mode=none").unwrap();
    assert!(fill(&pages(&file)).iter().all(|color| *color == hex_of("#0F766E")));
}

#[test]
fn tokens_that_make_no_sense_are_refused() {
    let mut file = sample();
    run(&mut file, "token a 1; token b $a").unwrap();
    for (script, says) in [
        ("token a $b", "follow itself"),
        ("token a #fff", "stays a color or a number"),
        ("token c nope", "a token is"),
        ("token c Dark=#000", ""),
        ("token a 1 Light=2", "two values"),
        ("set Card mode=Night", "no mode"),
        ("token c $zzz", "no token"),
    ] {
        let mut file = reopened(&mut file);
        let told = run(&mut file, script);
        assert!(told.as_ref().is_err_and(|error| error.to_string().contains(says)), "{script}: {told:?}");
    }
    let card = named(&pages(&file), "Card")[0].id();
    for script in ["token d 1", "new page P"] {
        assert!(run_in(&mut file, script, Some(&card)).unwrap_err().to_string().contains("whole file"));
    }
}

/// Runs a check for each script, some at a time, and counts those that applied.
fn at_once(scripts: &[String], check: impl Fn(&str) -> bool + Sync) -> usize {
    let (next, tried) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
    let order = std::sync::atomic::Ordering::Relaxed;
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some(script) = scripts.get(next.fetch_add(1, order)) {
                    tried.fetch_add(usize::from(check(script)), order);
                }
            });
        }
    });
    tried.into_inner()
}

/// The colors saved in layers' own records that are not those of their variables.
fn stale(file: &FigFile) -> Vec<String> {
    let variables = page::variables(file);
    let mut found = ops::out_of_date(file, &variables).unwrap();
    found.sort();
    found
}

#[test]
fn tokens_and_modes_leave_no_saved_value_behind_in_any_file() {
    let mut tried = 0;
    for (name, path) in fixtures() {
        let file = FigFile::open(&path).unwrap();
        let known = stale(&file);
        let variables = page::variables(&file);
        let mut scripts = Vec::new();
        for variable in variables.variables().filter(|variable| variable.ty == VariableType::Color && !variable.deleted) {
            if variables.variables().filter(|other| other.name == variable.name).count() == 1 {
                scripts.push(format!("token \"{}\" #ff00ff80", variable.name));
            }
        }
        scripts.sort();
        scripts.truncate(12);
        let index = &file.doc.index;
        let tops: Vec<String> = index.pages.iter().flat_map(|&page| index.children(page)).filter(|&&top| index.records[top].ty != index.ids.instance).map(|&top| guid_string(index.records[top].guid)).take(3).collect();
        let modes: std::collections::BTreeSet<&str> = variables.collections().flat_map(|collection| &collection.modes).map(|mode| mode.name.as_str()).collect();
        scripts.extend(modes.iter().flat_map(|mode| tops.iter().map(move |top| format!("set {top} mode=\"{mode}\""))));
        tried += at_once(&scripts, |script| {
            let mut file = FigFile::open(&path).unwrap();
            if let Err(error) = run(&mut file, script) {
                // What belongs to a library is refused; nothing else may be.
                assert!(error.to_string().contains("library"), "{name}: {script}: {error}");
                return false;
            }
            let left: Vec<String> = stale(&file).into_iter().filter(|one| !known.contains(one)).collect();
            assert!(left.is_empty(), "{name}: {script}: {left:?}");
            true
        });
    }
    assert!(tried > 20, "{tried}");
}

#[test]
fn a_binding_or_the_mode_it_is_in_moves_nothing_in_any_file() {
    let boxes = |file: &FigFile| -> Vec<(String, [i64; 4])> {
        let round = |n: f32| (n * 100.0).round() as i64;
        pages(file).iter().flat_map(|page| (0..page.nodes.len() as u32).map(|at| (page.address(at), &page.nodes[at as usize])).map(|(id, node)| (id, [round(node.x()), round(node.y()), round(node.w), round(node.h)])).collect::<Vec<_>>()).collect()
    };
    let mut tried = 0;
    for (name, path) in fixtures() {
        let file = FigFile::open(&path).unwrap();
        let before = boxes(&file);
        let variables = page::variables(&file);
        let Some(color) = variables.variables().filter(|variable| variable.ty == VariableType::Color && !variable.deleted).map(|variable| variable.name.clone()).min() else { continue };
        let mode = variables.collections().map(|collection| collection.modes[0].name.clone()).min().unwrap();
        let index = &file.doc.index;
        let tops: Vec<String> = index.pages.iter().flat_map(|&page| index.children(page)).filter(|&&top| index.records[top].ty == index.ids.symbol || index.records[top].ty != index.ids.instance).map(|&top| guid_string(index.records[top].guid)).take(4).collect();
        let scripts: Vec<String> = tops.iter().flat_map(|top| [format!("set {top} fill=\"${color}\""), format!("set {top} mode=\"{mode}\"")]).collect();
        tried += at_once(&scripts, |script| {
            let mut file = FigFile::open(&path).unwrap();
            if let Err(error) = run(&mut file, script) {
                assert!(error.to_string().contains("library"), "{name}: {script}: {error}");
                return false;
            }
            let after = boxes(&file);
            let moved: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).take(4).collect();
            assert!(moved.is_empty(), "{name}: {script}: {moved:?}");
            true
        });
    }
    assert!(tried > 5, "{tried}");
}

#[test]
fn a_token_keeps_its_alpha_where_other_readers_look_for_it() {
    let mut file = sample();
    let made = run(&mut file, "token glass #ff000080 Dark=#0000ff40; new rect Pane in Card fill=$glass; new frame Night in Card layout=row mode=Dark; new rect Pane2 in Night fill=$glass").unwrap();
    for (at, alpha) in [(1, 0.5), (3, 0.25)] {
        let record = Edit::new(&mut file).now(select::parse_id(&made[at].id).unwrap()).unwrap();
        let paint = &record.fill_paints().unwrap()[0];
        assert_eq!(paint.color.as_ref().unwrap().a, 1.0);
        assert!((paint.opacity.unwrap() - alpha).abs() < 0.01, "{:?}", paint.opacity);
    }
}
