use fastpencil_core::live::State;
use kurbo::Vec2;
use open_pencil_fig::index::guid_string;

use super::*;
use crate::agent::Host;
use crate::intake::{Item, Source};

/// A copy of a fixture with a board that holds a card, a component with a button in it.
fn design(name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/circle-text.fig");
    let to = std::env::temp_dir().join(format!("fastpencil-app-{}-{name}.fig", std::process::id()));
    std::fs::copy(from, &to).unwrap();
    change(
        &to,
        "new frame Button in PAGE x=2000 y=800 w=80 h=40 fill=#6432FF; component $1;
         new frame Card in PAGE x=2400 y=800 w=300 h=200 fill=#EEEEEE; use Button in $2 x=20 y=20; component $2;
         new frame Board in PAGE x=2000 y=0 w=600 h=400 fill=#FFFFFF; use Card in $4 x=100 y=100 name=Mine",
    );
    to.canonicalize().unwrap()
}

/// Edits the file the way an agent does: through the core, from outside.
fn change(path: &Path, script: &str) {
    let mut file = fastpencil_core::FigFile::open(path).unwrap();
    let index = &file.doc.index;
    let page = guid_string(index.records[index.pages[0]].guid);
    fastpencil_core::edit::run(&mut file, &script.replace("PAGE", &page)).unwrap();
    file.save(path).unwrap();
}

fn open(path: &Path) -> Viewer {
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.open(path);
    assert!(viewer.doc().is_some(), "{:?}", viewer.toast);
    viewer.set_camera(Camera { x: 300.0 - 2000.0, y: 100.0, zoom: 1.0 });
    viewer
}

fn click(viewer: &mut Viewer, (x, y): (f64, f64), clicks: isize) {
    viewer.mouse_moved(x, y);
    for count in 1..=clicks {
        viewer.mouse_down(x, y, count, Mods::default());
        viewer.mouse_up();
    }
}

fn picked(viewer: &Viewer) -> &str {
    let doc = viewer.doc().unwrap();
    doc.selection.last().map_or("", |&node| &doc.page.nodes[node as usize].name)
}

const BUTTON: (f64, f64) = (430.0, 230.0);
const CARD: (f64, f64) = (600.0, 380.0);
const BOARD: (f64, f64) = (320.0, 120.0);

#[test]
fn a_click_picks_the_component_and_a_second_one_goes_in() {
    let path = design("click");
    let mut viewer = open(&path);
    click(&mut viewer, BUTTON, 1);
    assert_eq!(picked(&viewer), "Mine");
    click(&mut viewer, BUTTON, 2);
    assert_eq!(picked(&viewer), "Button");
    click(&mut viewer, CARD, 1);
    assert_eq!(picked(&viewer), "Mine");
    click(&mut viewer, BOARD, 1);
    assert_eq!(picked(&viewer), "Board");
    click(&mut viewer, (100.0, 850.0), 1);
    assert_eq!(picked(&viewer), "");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_drag_with_the_space_bar_looks_around_and_changes_nothing() {
    let path = design("drag");
    let before = std::fs::read(&path).unwrap();
    let mut viewer = open(&path);
    viewer.space = true;
    viewer.mouse_down(CARD.0, CARD.1, 1, Mods::default());
    viewer.mouse_dragged(CARD.0 + 50.0, CARD.1 - 20.0);
    viewer.mouse_up();
    assert_eq!((viewer.camera().x, viewer.camera().y), (-1650.0, 80.0));
    assert_eq!(picked(&viewer), "");
    assert!(std::fs::read(&path).unwrap() == before);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn what_is_picked_copies_as_a_picture_and_as_words() {
    let path = design("copy");
    let mut viewer = open(&path);
    let command = Mods { command: true, ..Mods::default() };
    viewer.key(Key::Char('c'), command);
    assert_eq!(viewer.clip, None);
    click(&mut viewer, CARD, 1);
    viewer.key(Key::Char('c'), command);
    let Some(Clip::Png(png)) = viewer.clip.take() else { panic!("no picture") };
    let pixels = crate::images::decode(&png, 4096).unwrap();
    assert_eq!((pixels.width, pixels.height), (600, 400));
    // Blue, green, red: the button's fill, then the card's.
    let at = |x: usize, y: usize| &pixels.bytes[(y * pixels.width + x) * 4..][..3];
    assert_eq!((at(60, 60), at(500, 300)), (&[255, 50, 100][..], &[238, 238, 238][..]));
    viewer.key(Key::Char('c'), Mods { shift: true, ..command });
    let Some(Clip::Text(text)) = viewer.clip.take() else { panic!("no words") };
    let id = viewer.doc().map(|doc| doc.page.nodes[doc.selection[0] as usize].id()).unwrap();
    assert_eq!(text, format!("\"Mine\" {id} in {}", path.display()));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_agents_edit_shows_and_keeps_the_view_and_the_pick() {
    let path = design("follow");
    let mut viewer = open(&path);
    click(&mut viewer, CARD, 1);
    let camera = viewer.camera();
    change(&path, "new rect Above in PAGE x=0 y=0; set Mine x=200; set Mine name=Moved");
    viewer.follow();
    assert_eq!(picked(&viewer), "Moved");
    assert_eq!((viewer.camera().x, viewer.camera().zoom), (camera.x, camera.zoom));
    // A file that stops being one leaves what was there on screen.
    std::fs::write(&path, b"nonsense").unwrap();
    viewer.follow();
    assert_eq!(picked(&viewer), "Moved");
    assert!(viewer.toast.is_some());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_search_goes_to_a_component_and_tabs_close() {
    let path = design("search");
    let mut viewer = open(&path);
    viewer.act(Action::Find(Scope::Components));
    viewer.typed("b😀tt");
    // Letters are counted as the text view counts them.
    viewer.typing_at(3);
    assert_eq!(viewer.palette.as_ref().unwrap().caret(|text| text.chars().count() as f32), 2.0);
    viewer.typed("butt");
    viewer.key(Key::Enter, Mods::default());
    assert_eq!(picked(&viewer), "Button");
    assert!(viewer.palette.is_none());
    viewer.key(Key::Char('w'), Mods { command: true, ..Mods::default() });
    assert!(viewer.docs.is_empty() && viewer.active.is_none());
    std::fs::remove_file(path).unwrap();
}

fn ids(viewer: &Viewer) -> Vec<&str> {
    let doc = viewer.doc().unwrap();
    doc.selection.iter().map(|&node| doc.page.nodes[node as usize].name.as_str()).collect()
}

fn drag(viewer: &mut Viewer, from: (f64, f64), to: (f64, f64), mods: Mods) {
    viewer.mouse_moved(from.0, from.1);
    viewer.mouse_down(from.0, from.1, 1, mods);
    viewer.mouse_dragged((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    viewer.mouse_dragged(to.0, to.1);
    viewer.mouse_up();
}

#[test]
fn a_box_or_shift_picks_several_which_copy_and_export_together() {
    let path = design("several");
    let folder = path.with_extension("out");
    std::fs::create_dir_all(&folder).unwrap();
    let mut viewer = open(&path);
    let shift = Mods { shift: true, ..Mods::default() };
    // Over the canvas a box is about boards, and it is drawn while it lasts.
    drag(&mut viewer, (250.0, 60.0), (1100.0, 1000.0), Mods::default());
    assert_eq!(ids(&viewer), ["Button", "Card", "Board"]);
    // Within one, about what is in it, once that board is no longer picked: it would move.
    click(&mut viewer, (100.0, 850.0), 1);
    drag(&mut viewer, BOARD, (420.0, 260.0), Mods::default());
    assert_eq!(ids(&viewer), ["Mine"]);
    viewer.mouse_moved(320.0, 920.0);
    viewer.mouse_down(320.0, 920.0, 1, shift);
    viewer.mouse_up();
    assert_eq!(ids(&viewer), ["Mine", "Button"]);
    // Twice, and no longer.
    viewer.mouse_down(320.0, 920.0, 1, shift);
    viewer.mouse_up();
    assert_eq!(ids(&viewer), ["Mine"]);
    let command = Mods { command: true, ..Mods::default() };
    viewer.key(Key::Char('a'), command);
    let all = ids(&viewer).len();
    assert!(all >= 3 && ids(&viewer).contains(&"Board"));
    viewer.key(Key::Char('c'), Mods { shift: true, ..command });
    let Some(Clip::Text(text)) = viewer.clip.take() else { panic!("no words") };
    assert_eq!(text.lines().count(), all);
    viewer.key(Key::Char('c'), Mods { option: true, ..command });
    let Some(Clip::Text(code)) = viewer.clip.take() else { panic!("no code: {:?}", viewer.toast) };
    assert!(code.contains("// ==> ") && code.contains("Board"), "{code}");
    viewer.key(Key::Char('e'), command);
    assert!(std::mem::take(&mut viewer.ask_folder));
    // Twice into one folder: nothing there is written over.
    viewer.export(&folder);
    viewer.export(&folder);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), all * 2);
    let board = crate::images::decode(&std::fs::read(folder.join("Board.png")).unwrap(), 4096).unwrap();
    assert_eq!((board.width, board.height), (1200, 800));
    viewer.key(Key::Escape, Mods::default());
    viewer.act(Action::Export);
    assert!(!viewer.ask_folder);
    std::fs::remove_dir_all(folder).unwrap();
    std::fs::remove_file(path).unwrap();
}

/// What an agent tells, and the file it tells it in.
fn tell(live: &Path, state: State, file: &Path, area: Option<&str>, layers: &[&str]) {
    Event::new(state, file.to_owned(), "Claude".into(), area.map(str::to_owned), layers.iter().map(|&id| id.to_owned()).collect()).add(live).unwrap();
}

/// The id of a layer in the file as it is on disk, on any page.
fn id(path: &Path, name: &str) -> String {
    let file = fastpencil_core::FigFile::open(path).unwrap();
    let outline = select::Outline::new(&file);
    let record = file.doc.index.records.iter().enumerate().find(|(at, _)| outline.layer((*at).into()).facts.name == name).unwrap().1;
    guid_string(record.guid)
}

#[test]
fn the_window_goes_where_agents_work_and_says_how_each_does() {
    let path = design("crew");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.tail = Some(Tail::new(live.clone()));
    // On the start screen, an agent's first word opens its design.
    tell(&live, State::Designing, &path, None, &[]);
    viewer.follow();
    assert_eq!(viewer.docs.len(), 1);
    // A team on a page that is not the one shown.
    change(&path, "new page Heros; new frame A in Heros w=400 h=300; new frame B in Heros x=500 w=400 h=300");
    let (a, b) = (id(&path, "A"), id(&path, "B"));
    tell(&live, State::Designing, &path, None, &[&a, &b]);
    tell(&live, State::Waiting, &path, Some(&a), &[]);
    tell(&live, State::Waiting, &path, Some(&b), &[]);
    viewer.follow();
    assert_eq!(viewer.doc().unwrap().page.name, "Heros");
    let states = |viewer: &Viewer| viewer.crew.iter().filter(|agent| agent.area.is_some()).map(|agent| (agent.title.clone(), agent.state)).collect::<Vec<_>>();
    assert_eq!(states(&viewer), [("A".to_owned(), State::Waiting), ("B".to_owned(), State::Waiting)]);
    assert!(viewer.crew[1].name != viewer.crew[2].name);
    // One comes and works, the other never does.
    tell(&live, State::Starting, &path, Some(&a), &[]);
    change(&path, "new text Title in A text=Hello");
    tell(&live, State::Designing, &path, Some(&a), &[&id(&path, "Title")]);
    viewer.follow();
    assert!(viewer.doc().unwrap().motion.is_some() && viewer.pace() > 100.0);
    assert_eq!(states(&viewer), [("A".to_owned(), State::Designing), ("B".to_owned(), State::Waiting)]);
    tell(&live, State::Done, &path, Some(&a), &[]);
    viewer.follow();
    assert_eq!(states(&viewer)[0].1, State::Done);
    // A window opened later knows all of it, and is at the page of the work.
    let mut later = Viewer::new(Gpu::new().unwrap());
    later.tail = Some(Tail::new(live.clone()));
    later.follow();
    later.act(Action::CloseTab(0));
    later.open(&path);
    assert_eq!((states(&later), later.doc().unwrap().page.name.as_str()), (states(&viewer), "Heros"));
    // The page goes away under the person: there is something to look at still.
    change(&path, "rm Heros");
    later.follow();
    assert!(later.doc().unwrap().whole().is_some());
    viewer.follow();
    // Someone who moved the view is left where they are.
    viewer.wheel(10.0, 0.0, false);
    assert!(!viewer.along);
    let camera = viewer.camera();
    tell(&live, State::Designing, &path, None, &[&id(&path, "Board")]);
    viewer.follow();
    assert_eq!(viewer.camera(), camera);
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_lead_that_gives_out_areas_takes_the_view_there() {
    let path = design("lead");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.tail = Some(Tail::new(live.clone()));
    viewer.open(&path);
    change(&path, "new page Heros; new frame A in Heros x=5000 w=400 h=300");
    // At work on the first page a moment ago.
    tell(&live, State::Designing, &path, None, &[&id(&path, "Board")]);
    viewer.follow();
    let first = viewer.doc().unwrap().page.guid;
    tell(&live, State::Waiting, &path, Some(&id(&path, "A")), &[]);
    viewer.follow();
    assert_eq!(viewer.doc().unwrap().page.name, "Heros");
    // One heard of while another page shows is in its area once the person goes there.
    let at = viewer.doc().unwrap().at;
    viewer.act(Action::Page(0));
    assert_eq!(viewer.doc().unwrap().page.guid, first);
    tell(&live, State::Starting, &path, Some(&id(&path, "A")), &[]);
    viewer.along = false;
    viewer.follow();
    viewer.act(Action::Page(at));
    let agent = viewer.crew.iter().find(|agent| agent.area.is_some()).unwrap();
    assert!((5000.0..5400.0).contains(&agent.at().x), "{:?}", agent.at());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn work_on_another_page_is_told_until_it_is_seen() {
    let path = design("elsewhere");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = open(&path);
    viewer.tail = Some(Tail::new(live.clone()));
    let first = viewer.doc().unwrap().at;
    change(&path, "new page Lab; new frame Hero in Lab w=400 h=300; new page Kit; new frame Shelf in Kit w=400 h=300; new frame Chip in Shelf w=80 h=40; component Chip; new text Label in Chip text=Hi");
    viewer.follow();
    // The person moved the view, so it does not go along.
    viewer.wheel(10.0, 0.0, false);
    let says = |viewer: &Viewer| crate::away::away(viewer, viewer.doc().unwrap()).map(|away| (away.says, away.about, away.busy, away.parts));
    let told = |says: &str, about: &str, busy: bool, parts: bool| Some((says.to_owned(), about.to_owned(), busy, parts));
    viewer.animate();
    assert_eq!(says(&viewer), None);
    tell(&live, State::Designing, &path, None, &[&id(&path, "Hero")]);
    viewer.follow();
    assert!(viewer.animate() && viewer.doc().unwrap().at == first);
    assert_eq!(says(&viewer), told("Working in Lab", "Hero", true, false));
    // A layer in a component, on a page of its own.
    tell(&live, State::Designing, &path, None, &[&id(&path, "Label")]);
    viewer.follow();
    assert_eq!(says(&viewer), told("Working in Kit", "Chip", true, true));
    // Done, and nobody saw it: that stays, and nothing moves.
    tell(&live, State::Done, &path, None, &[]);
    viewer.follow();
    viewer.crew[0].touched.clear();
    viewer.animate();
    assert_eq!(says(&viewer), told("Done in Kit", "Chip", false, true));
    assert_eq!(viewer.away.map(|(_, busy)| busy), Some(false));
    let mut painter = crate::paint::Painter::default();
    paint(&mut viewer, &mut painter, &crate::paint::Loader::new(|| {}));
    let there = viewer.hits.iter().find(|(_, action)| matches!(action, Action::Work(_))).expect("a way there").0;
    click(&mut viewer, (f64::from(there[0]) + 5.0, f64::from(there[1]) + 5.0), 1);
    assert_eq!((viewer.doc().unwrap().page.name.as_str(), viewer.along), ("Kit", true));
    // Seen, it is not told again.
    viewer.animate();
    viewer.act(Action::Page(first));
    viewer.animate();
    assert_eq!((says(&viewer), viewer.away), (None, None));
    // Whoever says an area is done may be heard of for the first time.
    tell(&live, State::Done, &path, Some(&id(&path, "Hero")), &[]);
    viewer.follow();
    viewer.along = false;
    viewer.act(Action::Page(first));
    assert_eq!(says(&viewer), told("Done in Lab", "Hero", false, false));
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn names_the_disk_takes_for_the_same_each_get_a_picture() {
    let path = design("same");
    change(&path, "new page Same; new frame Card in Same w=20 h=20; new frame card in Same x=40 w=20 h=20; new frame CARD in Same x=80 w=20 h=20");
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(800.0, 600.0, 1.0);
    viewer.open(&path);
    let same = viewer.doc().unwrap().pages.iter().find(|(_, name)| name == "Same").unwrap().0;
    viewer.act(Action::Page(same));
    viewer.act(Action::SelectAll);
    let folder = path.with_extension("out");
    std::fs::create_dir_all(&folder).unwrap();
    viewer.export(&folder);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
    std::fs::remove_dir_all(folder).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn nobody_is_shown_at_work_on_what_is_gone() {
    let path = design("gone");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.tail = Some(Tail::new(live.clone()));
    viewer.open(&path);
    change(&path, "new page Heros; new frame A in Heros w=400 h=300; new frame B in Heros x=500 w=400 h=300");
    let (a, b) = (id(&path, "A"), id(&path, "B"));
    tell(&live, State::Designing, &path, None, &[&a, &b]);
    tell(&live, State::Starting, &path, Some(&a), &[]);
    tell(&live, State::Starting, &path, Some(&b), &[]);
    viewer.follow();
    assert_eq!(viewer.crew.len(), 3);
    // One area goes: so does its agent.
    change(&path, "rm A");
    viewer.follow();
    assert!(viewer.crew.iter().all(|agent| agent.area.as_deref() != Some(a.as_str())) && viewer.crew.len() == 2);
    // The file goes, its last version stays, and it comes back.
    let kept = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    viewer.follow();
    assert!(viewer.crew.is_empty() && viewer.doc().unwrap().gone && viewer.doc().unwrap().whole().is_some());
    std::fs::write(&path, kept).unwrap();
    viewer.follow();
    assert!(!viewer.doc().unwrap().gone);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_box_that_adds_to_the_pick_outlives_an_edit() {
    let path = design("box");
    let mut viewer = open(&path);
    change(&path, "new page Many; new frame First in Many w=100 h=100; new frame Second in Many x=200 w=100 h=100; new frame Third in Many x=400 w=100 h=100");
    viewer.follow();
    let many = viewer.doc().unwrap().pages.iter().find(|(_, name)| name == "Many").unwrap().0;
    viewer.act(Action::Page(many));
    viewer.act(Action::SelectAll);
    viewer.mouse_down(5.0, 300.0, 1, Mods { shift: true, ..Mods::default() });
    viewer.mouse_dragged(20.0, 320.0);
    change(&path, "rm First; rm Second");
    viewer.follow();
    viewer.mouse_dragged(30.0, 330.0);
    let doc = viewer.doc().unwrap();
    assert_eq!(doc.selection.iter().map(|&node| doc.page.nodes[node as usize].name.as_str()).collect::<Vec<_>>(), ["Third"]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn what_is_told_while_a_version_is_read_is_heard() {
    let path = design("late");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let (ring, rang) = std::sync::mpsc::channel();
    let mut viewer = open(&path);
    viewer.tail = Some(Tail::new(live.clone()));
    viewer.reader = Some(Reader::new(move || ring.send(()).unwrap()));
    let board = id(&path, "Board");
    change(&path, "new rect Last in Board w=8 h=8");
    tell(&live, State::Designing, &path, Some(&board), &[]);
    viewer.follow();
    std::thread::sleep(Duration::from_millis(5));
    // After the reading began, and nothing comes after it.
    tell(&live, State::Done, &path, Some(&board), &[]);
    viewer.follow();
    rang.recv_timeout(Duration::from_secs(5)).unwrap();
    viewer.follow();
    assert!(viewer.told.is_empty() && viewer.crew[0].state == State::Done);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn two_agents_on_one_board_are_drawn_wherever_it_is() {
    let path = design("two");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = open(&path);
    viewer.tail = Some(Tail::new(live.clone()));
    let board = id(&path, "Board");
    for who in ["Ana", "Beto", "Caro"] {
        Event::new(State::Designing, path.clone(), who.into(), None, vec![board.clone()]).add(&live).unwrap();
    }
    viewer.follow();
    assert_eq!(viewer.crew.len(), 3);
    let mut painter = crate::paint::Painter::default();
    let target = crate::gpu::texture(&viewer.gpu.device, 400, 300, false, objc2_metal::MTLTextureUsage::RenderTarget, objc2_metal::MTLStorageMode::Private).unwrap();
    let loader = crate::paint::Loader::new(|| {});
    // A place that rounds the wrong way once kept the window busy for ever.
    for _ in 0..400 {
        viewer.wheel(0.37, 0.0, false);
        let commands = objc2_metal::MTLCommandQueue::commandBuffer(&*viewer.gpu.queue).unwrap();
        painter.paint(&mut viewer, &loader, &commands, &target);
        objc2_metal::MTLCommandBuffer::commit(&*commands);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_empty_page_shows_the_way_to_what_there_is() {
    let path = design("empty");
    change(&path, "new page Void");
    let mut viewer = open(&path);
    viewer.show_page(viewer.doc().unwrap().pages.iter().find(|(_, name)| name == "Void").unwrap().0);
    let mut painter = crate::paint::Painter::default();
    let target = crate::gpu::texture(&viewer.gpu.device, 2880, 1800, false, objc2_metal::MTLTextureUsage::RenderTarget, objc2_metal::MTLStorageMode::Private).unwrap();
    let commands = objc2_metal::MTLCommandQueue::commandBuffer(&*viewer.gpu.queue).unwrap();
    painter.paint(&mut viewer, &crate::paint::Loader::new(|| {}), &commands, &target);
    let there = viewer.hits.iter().find(|(_, action)| matches!(action, Action::Page(_))).expect("a button").0;
    click(&mut viewer, (f64::from(there[0]) + 5.0, f64::from(there[1]) + 5.0), 1);
    assert!(viewer.doc().unwrap().whole().is_some());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn edits_read_on_another_thread_all_arrive_with_who_made_them() {
    let path = design("thread");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let (ring, rang) = std::sync::mpsc::channel();
    let mut viewer = open(&path);
    viewer.tail = Some(Tail::new(live.clone()));
    viewer.reader = Some(Reader::new(move || ring.send(()).unwrap()));
    for number in 0..6 {
        change(&path, &format!("new rect Spot{number} in Board x={number}0 y=0 w=8 h=8"));
        tell(&live, State::Designing, &path, None, &[&id(&path, &format!("Spot{number}"))]);
        viewer.follow();
    }
    while rang.recv_timeout(Duration::from_millis(600)).is_ok() {
        viewer.follow();
    }
    let doc = viewer.doc().unwrap();
    assert!((0..6).all(|number| doc.page.nodes.iter().any(|node| node.name == format!("Spot{number}"))));
    assert!(viewer.told.is_empty() && !doc.file.changed_on_disk());
    // The last word is about the last layer, which was there by then.
    let last = select::parse_id(&id(&path, "Spot5")).unwrap();
    assert_eq!(viewer.crew[0].touched.last().map(|(layer, _)| *layer), Some(last));
    // Nonsense is said once and not read over and over.
    std::fs::write(&path, b"nonsense").unwrap();
    viewer.follow();
    rang.recv_timeout(Duration::from_secs(5)).unwrap();
    viewer.follow();
    assert!(viewer.toast.is_some() && rang.recv_timeout(Duration::from_millis(200)).is_err());
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

/// Draws the window as it is, with what the loader brings.
fn paint(viewer: &mut Viewer, painter: &mut crate::paint::Painter, loader: &crate::paint::Loader) {
    let target = crate::gpu::texture(&viewer.gpu.device, 2880, 1800, false, objc2_metal::MTLTextureUsage::RenderTarget, objc2_metal::MTLStorageMode::Private).unwrap();
    let commands = objc2_metal::MTLCommandQueue::commandBuffer(&*viewer.gpu.queue).unwrap();
    painter.paint(viewer, loader, &commands, &target);
}

/// A start screen with one workspace, which is the folder of these designs.
fn shelf(viewer: &mut Viewer, dir: &Path, files: &[&PathBuf]) {
    let design = |path: &&PathBuf| home::Design { path: (*path).clone(), name: "x".into(), modified: crate::doc::modified(path) };
    viewer.projects = vec![Project { name: "w".into(), dir: dir.to_owned(), files: files.iter().map(design).collect() }];
    viewer.looked = true;
    viewer.refresh();
}

#[test]
fn a_card_shows_its_design_and_draws_it_again_when_it_changes() {
    let path = design("card");
    let (ring, rang) = std::sync::mpsc::channel();
    let loader = crate::paint::Loader::new(move || _ = ring.send(()));
    let mut painter = crate::paint::Painter::default();
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    let mut seen = Vec::new();
    for _ in 0..2 {
        shelf(&mut viewer, path.parent().unwrap(), &[&path]);
        paint(&mut viewer, &mut painter, &loader);
        // Asked for once, however often it is laid out meanwhile.
        viewer.refresh();
        paint(&mut viewer, &mut painter, &loader);
        rang.recv_timeout(Duration::from_secs(20)).unwrap();
        loader.take(&mut viewer);
        paint(&mut viewer, &mut painter, &loader);
        assert!(rang.recv_timeout(Duration::from_millis(100)).is_err());
        let thumb = &viewer.album.thumbs[&path];
        assert!(thumb.texture.is_some() && thumb.boards.iter().all(|(_, rect)| rect.x0 >= -1e-6 && rect.x1 <= 1.0 + 1e-6 && rect.y0 >= -1e-6 && rect.y1 <= 1.0 + 1e-6));
        seen.push(thumb.boards.len());
        change(&path, "new frame Late in PAGE x=0 y=0 w=300 h=300 fill=#FF0000");
    }
    assert_eq!(seen[1], seen[0] + 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_start_screen_says_who_works_on_what_is_not_open() {
    let path = design("away");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let loader = crate::paint::Loader::new(|| {});
    let mut painter = crate::paint::Painter::default();
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.tail = Some(Tail::new(live.clone()));
    viewer.open(&path);
    // Closed by the person: an agent's work does not open it again, and still shows.
    viewer.act(Action::CloseTab(0));
    shelf(&mut viewer, path.parent().unwrap(), &[&path]);
    paint(&mut viewer, &mut painter, &loader);
    let name = path.file_stem().unwrap().to_str().unwrap();
    let now = crate::start::now(&viewer);
    assert!(now.title[1].starts_with("changed ") && now.about.as_ref() == Some(&path), "{:?}", now.title);
    // With nobody at work its picture greets, comes to rest, and then nothing is drawn.
    let begins = Instant::now();
    while viewer.animate() {
        assert!(begins.elapsed() < Duration::from_secs(4), "the picture never rests");
        std::thread::sleep(Duration::from_millis(16));
    }
    assert!(begins.elapsed() > Duration::from_secs(2) && painter.hero.is_there());
    viewer.stale = false;
    assert!(!viewer.animate() && !viewer.stale);
    let board = id(&path, "Board");
    tell(&live, State::Designing, &path, Some(&board), &[]);
    // Nobody works on a file that is not there.
    tell(&live, State::Designing, Path::new("/nowhere/x.fig"), None, &[]);
    viewer.follow();
    assert!(viewer.docs.is_empty() && viewer.crew.len() == 1 && viewer.crew[0].busy());
    shelf(&mut viewer, path.parent().unwrap(), &[&path]);
    paint(&mut viewer, &mut painter, &loader);
    let now = crate::start::now(&viewer);
    assert_eq!((now.title[0].as_str(), now.about.as_ref()), (format!("{} is", viewer.crew[0].name).as_str(), Some(&path)));
    assert_eq!(now.title[1], format!("drawing {name}"));
    // Lights alone, at half the frames.
    viewer.hand = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    assert!(viewer.animate() && viewer.pace() < 61.0);
    viewer.calm = true;
    assert!(!viewer.animate());
    // To where it works, in one click.
    viewer.act(Action::Agent(0));
    assert!(viewer.doc().is_some() && viewer.crew.len() == 1 && viewer.crew[0].board == select::parse_id(&board));
    // Off the start screen its picture is let go of.
    paint(&mut viewer, &mut painter, &loader);
    assert!(!painter.hero.is_there());
    // ↵ opens what the start screen is about.
    viewer.act(Action::Home);
    assert!(viewer.doc().is_none() && viewer.key(Key::Enter, Mods::default()) && viewer.doc().unwrap().path == path);
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_click_makes_an_empty_canvas_where_it_says() {
    let dir = std::env::temp_dir().join(format!("fastpencil-ghost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let loader = crate::paint::Loader::new(|| {});
    let mut painter = crate::paint::Painter::default();
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    shelf(&mut viewer, &dir, &[]);
    paint(&mut viewer, &mut painter, &loader);
    let ghost = viewer.hits.iter().find(|(_, action)| *action == Action::Canvas(Some(dir.clone()))).expect("a place for a new one").0;
    click(&mut viewer, (f64::from(ghost[0]) + 40.0, f64::from(ghost[1]) + 40.0), 1);
    let first = viewer.doc().unwrap().path.clone();
    assert!(first.parent() == Some(&dir) && viewer.doc().unwrap().whole().is_none());
    // The next one goes beside it.
    viewer.key(Key::Char('n'), Mods { command: true, ..Mods::default() });
    let second = viewer.doc().unwrap().path.clone();
    assert!(second.parent() == Some(&dir) && second != first && viewer.docs.len() == 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_large_edit_is_drawn_layer_by_layer_and_another_one_does_not_spill_it() {
    let path = design("build");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = open(&path);
    viewer.along = true;
    viewer.tail = Some(Tail::new(live.clone()));
    let layers = |from: usize| (from..from + 30).map(|at| format!("new rect Spot{at} in Board x={} y=300 w=8 h=8 fill=#FF0000", at * 9)).collect::<Vec<_>>().join("; ");
    let ids = |from: usize| (from..from + 30).map(|at| id(&path, &format!("Spot{at}"))).collect::<Vec<_>>();
    let add = |viewer: &mut Viewer, from: usize| {
        change(&path, &layers(from));
        tell(&live, State::Designing, &path, None, &ids(from).iter().map(String::as_str).collect::<Vec<_>>());
        viewer.follow();
    };
    // How much of the page shows, as the window would draw it now.
    let shown = |viewer: &mut Viewer| {
        let spots: Vec<u32> = (0..60).filter_map(|at| viewer.doc().unwrap().page.nodes.iter().position(|node| node.name == format!("Spot{at}"))).map(|at| at as u32).collect();
        let doc = viewer.doc().unwrap();
        spots.iter().filter(|&&node| !doc.waits(node)).count()
    };
    add(&mut viewer, 0);
    let agent = &viewer.crew[0];
    assert!(agent.building() && agent.status().text == "Drawing 0 of 30" && viewer.pace() > 100.0);
    assert_eq!(shown(&mut viewer), 0);
    std::thread::sleep(Duration::from_millis(600));
    let before = shown(&mut viewer);
    assert!(before > 0 && before < 30, "{before}");
    // The rest of the first goes on in its order, and the second one comes after it.
    add(&mut viewer, 30);
    let after = shown(&mut viewer);
    assert!((before..before + 6).contains(&after), "{before} then {after}");
    assert_eq!(viewer.crew.len(), 1);
    // Said to be done, it still draws.
    tell(&live, State::Done, &path, None, &[]);
    viewer.follow();
    assert!(viewer.crew[0].building() && !viewer.crew[0].done());
    // With less motion all of it is there.
    viewer.calm = true;
    add(&mut viewer, 60);
    assert!(viewer.doc().unwrap().motion.is_none());
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_empty_page_waits_for_its_agent_and_goes_with_it() {
    let path = std::env::temp_dir().join(format!("fastpencil-arrive-{}.fig", std::process::id()));
    let _ = std::fs::remove_file(&path);
    fastpencil_core::FigFile::create(&path).unwrap();
    let path = path.canonicalize().unwrap();
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.tail = Some(Tail::new(live.clone()));
    viewer.open(&path);
    assert!(viewer.arriving().is_none() && !viewer.animate());
    // There was nothing to look at, so a hand on the trackpad did not take the view.
    viewer.wheel(10.0, 10.0, false);
    tell(&live, State::Designing, &path, None, &[]);
    viewer.follow();
    assert!(viewer.arriving().is_some() && viewer.animate());
    let mut painter = crate::paint::Painter::default();
    let loader = crate::paint::Loader::new(|| {});
    paint(&mut viewer, &mut painter, &loader);
    change(&path, "new page Screens; new frame One in Screens w=400 h=300 fill=#FFFFFF");
    tell(&live, State::Designing, &path, None, &[&id(&path, "One")]);
    viewer.follow();
    paint(&mut viewer, &mut painter, &loader);
    assert!(viewer.along && viewer.arriving().is_none() && viewer.doc().unwrap().page.name == "Screens" && viewer.doc().unwrap().whole().is_some());
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_card_of_what_is_picked_is_over_the_agents() {
    let path = design("over");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = open(&path);
    viewer.calm = true;
    viewer.tail = Some(Tail::new(live.clone()));
    let mut painter = crate::paint::Painter::default();
    let loader = crate::paint::Loader::new(|| {});
    let board = viewer.doc().unwrap().page.nodes.iter().position(|node| node.name == "Board").unwrap() as u32;
    // The board ends in the middle of the card, so the marks on it would cross the card; and the
    // card is far from the strip under it, which an agent at work makes wider.
    viewer.docs[0].selection = vec![board];
    let at = viewer.docs[0].at;
    viewer.docs[0].cameras[at] = Some(Camera { x: 600.0, y: 560.0, zoom: 0.2 });
    let mut card = |viewer: &mut Viewer| {
        let target = crate::gpu::texture(&viewer.gpu.device, 2880, 1800, false, objc2_metal::MTLTextureUsage::RenderTarget, objc2_metal::MTLStorageMode::Shared).unwrap();
        let commands = objc2_metal::MTLCommandQueue::commandBuffer(&*viewer.gpu.queue).unwrap();
        painter.paint(viewer, &loader, &commands, &target);
        objc2_metal::MTLCommandBuffer::commit(&*commands);
        objc2_metal::MTLCommandBuffer::waitUntilCompleted(&*commands);
        let pixels = crate::gpu::read(&target, 2880, 1800);
        let (rect, _) = viewer.mark_hits.iter().find(|(_, action)| *action == Action::Nothing).unwrap();
        let [x0, y0, x1, y1] = rect.map(|side| side as usize * 2);
        // Past the round corners.
        let rows: Vec<u8> = (y0 + 4..y1 - 4).flat_map(|y| pixels[(y * 2880 + x0 + 26) * 4..(y * 2880 + x1 - 26) * 4].to_vec()).collect();
        (*rect, rows)
    };
    let (rect, alone) = card(&mut viewer);
    let edge = corners_of(&viewer, board);
    assert!(edge[0] > rect[0] + 20.0 && edge[2] < rect[2] - 20.0, "{edge:?} {rect:?}");
    tell(&live, State::Designing, &path, None, &[&id(&path, "Board")]);
    viewer.follow();
    assert_eq!(viewer.crew.len(), 1);
    viewer.docs[0].selection = vec![board];
    viewer.docs[0].cameras[at] = Some(Camera { x: 600.0, y: 560.0, zoom: 0.2 });
    let (_, together) = card(&mut viewer);
    let changed = alone.chunks(4).zip(together.chunks(4)).filter(|(a, b)| a != b).count();
    assert_eq!(changed, 0, "pixels of the card with an agent's light in them");
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

fn corners_of(viewer: &Viewer, node: u32) -> [f32; 4] {
    let rect = viewer.to_screen(bounds(&viewer.doc().unwrap().page, node));
    [rect.x0 as f32, rect.y0 as f32, rect.x1 as f32, rect.y1 as f32]
}

#[test]
fn what_an_agent_throws_away_leaves_no_tab_and_no_error() {
    let (own, passing) = (design("own"), design("passing"));
    let live = own.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = open(&own);
    viewer.tail = Some(Tail::new(live.clone()));
    tell(&live, State::Designing, &passing, None, &[]);
    viewer.follow();
    assert_eq!((viewer.docs.len(), viewer.active), (2, Some(0)));
    // Gone behind the one in view, it goes with its agent and without a word.
    std::fs::remove_file(&passing).unwrap();
    viewer.follow();
    assert_eq!((viewer.docs.len(), viewer.crew.len(), viewer.active), (1, 0, Some(0)));
    assert!(viewer.toast.is_none());
    // Told of after it is gone, it does not come back.
    tell(&live, State::Designing, &passing, None, &[]);
    viewer.follow();
    assert_eq!((viewer.docs.len(), viewer.crew.len()), (1, 0));

    // The one in view stays until the person looks elsewhere.
    let passing = design("passing");
    tell(&live, State::Designing, &passing, None, &[]);
    viewer.follow();
    viewer.act(Action::Tab(1));
    std::fs::remove_file(&passing).unwrap();
    viewer.follow();
    assert!(viewer.docs.len() == 2 && viewer.doc().unwrap().gone);
    viewer.act(Action::Tab(0));
    assert_eq!((viewer.docs.len(), viewer.active), (1, Some(0)));

    // One the person opened stays, with its last version.
    let passing = design("passing");
    viewer.open(&passing);
    viewer.act(Action::Tab(0));
    std::fs::remove_file(&passing).unwrap();
    viewer.follow();
    assert!(viewer.docs.len() == 2 && viewer.docs[1].gone);
    viewer.open(&passing.with_file_name("never.fig"));
    assert!(viewer.toast.as_ref().unwrap().0.contains("never.fig is not on the disk"));
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(own).unwrap();
}

#[test]
fn work_in_a_folder_for_what_is_thrown_away_is_shown_only_when_opened() {
    let path = design("scratch");
    let live = path.with_extension("live");
    let _ = std::fs::remove_file(&live);
    let mut viewer = Viewer::new(Gpu::new().unwrap());
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.tail = Some(Tail::new(live.clone()));
    viewer.scratch = vec![path.parent().unwrap().to_owned()];
    tell(&live, State::Designing, &path, None, &[]);
    viewer.follow();
    assert!(viewer.docs.is_empty() && viewer.crew.is_empty());
    viewer.open(&path);
    assert!(viewer.docs.len() == 1 && viewer.crew.len() == 1);
    tell(&live, State::Designing, &path, None, &[&id(&path, "Board")]);
    viewer.follow();
    assert!(viewer.crew[0].busy());
    std::fs::remove_file(live).unwrap();
    std::fs::remove_file(path).unwrap();
}

/// A picture made here, as large as asked.
fn picture(name: &str, width: usize, height: usize) -> PathBuf {
    let to = std::env::temp_dir().join(format!("fastpencil-app-{}-{name}.png", std::process::id()));
    let bytes = [40u8, 90, 200, 255].repeat(width * height);
    std::fs::write(&to, crate::images::png(&mut crate::images::Pixels { width, height, bytes }).unwrap()).unwrap();
    to
}

fn file(path: &Path) -> Vec<Item> {
    vec![vec![Source::File(path.to_owned())]]
}

/// Goes on as the window does until something is so.
fn until(viewer: &mut Viewer, what: &str, so: impl Fn(&Viewer) -> bool) {
    let start = Instant::now();
    while !so(viewer) {
        assert!(start.elapsed() < Duration::from_secs(10), "never {what}: {:?}", viewer.toast);
        viewer.follow();
        viewer.animate();
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_dropped_picture_goes_where_it_was_shown_and_back_out() {
    let path = design("drop");
    let photo = picture("drop", 90, 60);
    let mut viewer = open(&path);
    // Over the board, in it; over the copy of the card, beside it: a copy takes no layers.
    assert!(viewer.held(file(&photo), 330.0, 420.0, Mods::default()));
    let aimed = |viewer: &Viewer| (viewer.carries[0].place.name.clone(), viewer.carries[0].place.fills);
    assert_eq!(aimed(&viewer), ("Board".into(), false));
    assert!(viewer.held(Vec::new(), BUTTON.0, BUTTON.1, Mods::default()));
    assert_eq!(aimed(&viewer), ("Board".into(), false));
    assert!(viewer.held(Vec::new(), 100.0, 700.0, Mods::default()));
    assert_eq!(viewer.carries[0].place.room, None);
    viewer.dropped(file(&photo), 400.0, 440.0, Mods::default());
    let shown = viewer.carries[0].place.clone();
    until(&mut viewer, "landed", |viewer| viewer.carries.is_empty() && !viewer.doc().unwrap().selection.is_empty());
    let doc = viewer.doc().unwrap();
    let node = &doc.page.nodes[doc.selection[0] as usize];
    assert_eq!((node.w, node.h, doc.page.nodes[node.parent as usize].name.as_str()), (90.0, 60.0, "Board"));
    assert_eq!((node.local.translation().x, node.local.translation().y), (shown.at.0 - 45.0, shown.at.1 - 30.0));
    let layers = doc.page.nodes.len();
    viewer.act(Action::Undo);
    until(&mut viewer, "undone", |viewer| viewer.doc().unwrap().page.nodes.len() == layers - 1);
    viewer.act(Action::Undo);
    assert!(viewer.toast.as_ref().unwrap().0.starts_with("Nothing"));
}

/// Where a layer is in what it is in, as the file on the disk has it.
fn lies(path: &Path, name: &str) -> (f64, f64) {
    let file = fastpencil_core::FigFile::open(path).unwrap();
    let page = fastpencil_core::page::build(&file, &fastpencil_core::page::variables(&file), 0).unwrap();
    let at = page.nodes.iter().find(|node| node.name == name && !node.inside).unwrap().local.translation();
    (at.x, at.y)
}

#[test]
fn what_is_picked_moves_together_and_back() {
    let path = design("move");
    let mut viewer = open(&path);
    drag(&mut viewer, (250.0, 850.0), (1100.0, 1120.0), Mods::default());
    assert_eq!(ids(&viewer), ["Button", "Card"]);
    let boxes = |viewer: &Viewer| viewer.doc().unwrap().selected().unwrap();
    let before = boxes(&viewer);
    // It is where the hand is while the button is down, and the file has not heard of it.
    viewer.mouse_down(320.0, 920.0, 1, Mods::default());
    viewer.mouse_dragged(340.0, 930.0);
    viewer.mouse_dragged(360.4, 890.2);
    viewer.animate();
    assert_eq!(boxes(&viewer), before + Vec2::new(40.0, -30.0));
    assert!(viewer.marquee().is_none() && lies(&path, "Button") == (2000.0, 800.0));
    let moved = viewer.doc().unwrap().life.poses.iter().filter(|pose| pose.place([0.0, 0.0]) == [40.0, -30.0]).count();
    assert!(moved >= 2, "{moved}");
    // What an agent does meanwhile waits, and is not lost.
    change(&path, "set Board fill=#00FF00");
    viewer.follow();
    assert_eq!(boxes(&viewer), before + Vec2::new(40.0, -30.0));
    viewer.mouse_up();
    until(&mut viewer, "written", |viewer| viewer.sent.is_empty() && !viewer.done.is_empty());
    viewer.follow();
    assert_eq!((lies(&path, "Button"), lies(&path, "Card")), ((2040.0, 770.0), (2440.0, 770.0)));
    assert_eq!((boxes(&viewer), ids(&viewer)), (before + Vec2::new(40.0, -30.0), vec!["Button", "Card"]));
    let green = |viewer: &Viewer| viewer.doc().unwrap().page.nodes.iter().any(|node| node.name == "Board" && matches!(node.fills[..], [fastpencil_core::page::Paint::Solid([0.0, 1.0, 0.0, _])]));
    assert!(green(&viewer));
    viewer.act(Action::Undo);
    until(&mut viewer, "moved back", |viewer| boxes(viewer) == before);
    assert!(green(&viewer) && lies(&path, "Card") == (2400.0, 800.0));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_name_is_a_handle_and_escape_puts_back() {
    let path = design("handle");
    let mut viewer = open(&path);
    let before = std::fs::read(&path).unwrap();
    click(&mut viewer, BOARD, 1);
    let board = viewer.doc().unwrap().selection[0];
    let place = |viewer: &Viewer| bounds(&viewer.doc().unwrap().page, board).origin();
    viewer.mark_hits = vec![([300.0, 80.0, 340.0, 95.0], Action::Layer(board))];
    viewer.mouse_down(310.0, 90.0, 1, Mods::default());
    viewer.mouse_dragged(410.0, 190.0);
    assert_eq!(place(&viewer), Point::new(2100.0, 100.0));
    viewer.key(Key::Escape, Mods::default());
    viewer.mouse_dragged(450.0, 190.0);
    viewer.mouse_up();
    assert!(place(&viewer) == Point::new(2000.0, 0.0) && viewer.sent.is_empty() && picked(&viewer) == "Board");
    // A click on it goes on being a click.
    viewer.mouse_down(310.0, 90.0, 1, Mods::default());
    viewer.mouse_up();
    assert!(picked(&viewer) == "Board" && std::fs::read(&path).unwrap() == before);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn what_cannot_move_says_why_and_the_rest_does() {
    let path = design("stay");
    change(&path, "new frame Row in PAGE x=2000 y=1200 w=300 h=100 layout=row fill=#FFFFFF; new rect Cell in Row w=80 h=80 fill=#000000");
    let mut viewer = open(&path);
    let node = |viewer: &Viewer, name: &str| viewer.doc().unwrap().page.nodes.iter().position(|node| node.name == name && !node.inside).unwrap() as u32;
    let (cell, button) = (node(&viewer, "Cell"), node(&viewer, "Button"));
    viewer.select(Some(cell));
    viewer.set_camera(Camera { x: 300.0 - 2000.0, y: -900.0, zoom: 1.0 });
    drag(&mut viewer, (320.0, 320.0), (420.0, 320.0), Mods::default());
    assert!(viewer.wrong && viewer.toast.as_ref().unwrap().0.contains("auto layout of Row") && viewer.sent.is_empty());
    // It is the row that says where it is, and the button that goes.
    viewer.doc_mut().unwrap().selection = vec![cell, button];
    viewer.set_camera(Camera { x: 300.0 - 2000.0, y: 100.0, zoom: 2.0 });
    viewer.set_camera(Camera { x: 300.0 - 4000.0, y: 100.0 - 1600.0, zoom: 2.0 });
    drag(&mut viewer, (320.0, 120.0), (420.0, 120.0), Mods::default());
    until(&mut viewer, "written", |viewer| viewer.sent.is_empty());
    assert!(!viewer.wrong && lies(&path, "Button") == (2050.0, 800.0), "{:?}", viewer.toast);
    // A layer that is gone by then cannot be moved: the page goes back to what the file says.
    viewer.select(Some(button));
    viewer.mouse_down(430.0, 120.0, 1, Mods::default());
    viewer.mouse_dragged(530.0, 120.0);
    change(&path, "rm \"Board/Mine\"; rm Card; rm Button");
    viewer.mouse_up();
    until(&mut viewer, "refused", |viewer| viewer.wrong);
    assert!(viewer.toast.as_ref().unwrap().0.contains("gone") && viewer.doc().unwrap().page.nodes.iter().all(|node| node.name != "Button"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_shape_is_filled_and_gets_back_what_it_had() {
    let path = design("fill");
    let photo = picture("fill", 30, 30);
    let mut viewer = open(&path);
    change(&path, "new rect Hole in PAGE x=2000 y=500 w=100 h=100 fill=#FF0000");
    until(&mut viewer, "read", |viewer| viewer.doc().unwrap().page.nodes.iter().any(|node| node.name == "Hole"));
    let fill = |viewer: &Viewer| viewer.doc().unwrap().page.nodes.iter().find(|node| node.name == "Hole").unwrap().fills.clone();
    let red = fill(&viewer);
    viewer.set_camera(Camera { x: 300.0 - 2000.0, y: 100.0, zoom: 1.0 });
    let hole = (350.0, 650.0);
    // Held over it with ⌥, it goes on top.
    assert!(viewer.held(file(&photo), hole.0, hole.1, Mods { option: true, ..Mods::default() }));
    assert!(!viewer.carries[0].place.fills);
    viewer.dropped(file(&photo), hole.0, hole.1, Mods::default());
    until(&mut viewer, "filled", |viewer| fill(viewer) != red && viewer.carries.is_empty());
    assert!(matches!(fill(&viewer)[..], [fastpencil_core::page::Paint::Image { .. }]));
    viewer.act(Action::Undo);
    until(&mut viewer, "put back", |viewer| fill(viewer) == red);
    // Somebody else's change since is not undone with it.
    viewer.dropped(file(&photo), hole.0, hole.1, Mods::default());
    until(&mut viewer, "filled again", |viewer| fill(viewer) != red && viewer.carries.is_empty());
    let id = viewer.doc().unwrap().page.address(viewer.doc().unwrap().selection[0]);
    change(&path, &format!("set {id} radius=9"));
    viewer.act(Action::Undo);
    until(&mut viewer, "refused", |viewer| viewer.wrong);
    assert!(viewer.toast.as_ref().unwrap().0.contains("changed since"));
}

#[test]
fn what_cannot_be_put_there_says_so_and_leaves_the_file_alone() {
    let path = design("wrong");
    let before = std::fs::read(&path).unwrap();
    let mut viewer = open(&path);
    let text = std::env::temp_dir().join(format!("fastpencil-app-{}-notes.png", std::process::id()));
    std::fs::write(&text, "not a picture").unwrap();
    viewer.paste(file(&text));
    until(&mut viewer, "refused", |viewer| viewer.wrong);
    let said = viewer.toast.clone().unwrap().0;
    assert!(said.contains("notes.png: it is no picture"), "{said}");
    until(&mut viewer, "gone", |viewer| viewer.carries.is_empty());
    viewer.paste(Vec::new());
    assert!(viewer.wrong && viewer.toast.as_ref().unwrap().0.starts_with("Nothing to paste"));
    assert!(!viewer.held(vec![Vec::new(); 21], 400.0, 440.0, Mods::default()));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // On the start screen there is no canvas yet, but a design opens.
    viewer.act(Action::Home);
    viewer.dropped(file(&text), 400.0, 440.0, Mods::default());
    assert!(viewer.toast.as_ref().unwrap().0.starts_with("Open a design first"));
    viewer.dropped(file(&path), 400.0, 440.0, Mods::default());
    assert!(viewer.doc().is_some());
}

#[test]
fn highlighted_layers_are_listed_for_agents_and_follow_the_list() {
    let path = design("marks");
    let list = std::env::temp_dir().join(format!("fastpencil-app-{}-marks", std::process::id())).join("highlighted");
    let mut viewer = open(&path);
    viewer.list = Some(list.clone());
    viewer.follow();
    viewer.act(Action::Highlight);
    assert!(viewer.lights.is_empty() && viewer.toast.as_ref().unwrap().0.starts_with("Click"));
    // One in a copy too, by its whole address.
    click(&mut viewer, BUTTON, 2);
    click(&mut viewer, BUTTON, 2);
    assert_eq!(picked(&viewer), "Button");
    assert!(viewer.key(Key::Char('h'), Mods::default()));
    click(&mut viewer, BOARD, 1);
    viewer.act(Action::Highlight);
    let marks = fastpencil_core::highlight::read(&list);
    assert!(marks.len() == 2 && marks[0].id.contains('/') && marks[0].file == path, "{marks:?}");
    assert_eq!(viewer.lights.iter().map(|light| light.number).collect::<Vec<_>>(), [1, 2]);
    assert!(viewer.glows() && viewer.picked_glows());
    // The same again takes it off; and an agent may clear the list.
    viewer.act(Action::Highlight);
    assert_eq!(viewer.lights.len(), 1);
    std::thread::sleep(Duration::from_millis(5));
    fastpencil_core::highlight::change(&list, &path, Vec::clear).unwrap();
    viewer.follow();
    assert!(viewer.lights.is_empty() && !viewer.glows());
}

/// A design whose board has a card that answers the pointer, one that goes round, and a shader.
fn living(name: &str) -> (PathBuf, Viewer) {
    let path = design(name);
    change(&path, "new frame Stage in PAGE x=2000 y=2000 w=600 h=400 fill=#FFFFFF; new rect Lift in $1 x=100 y=100 w=100 h=100 fill=#000000 hover=\"x=50 80ms linear\" press=\"y=30 40ms\" enter=\"opacity=0 60ms\"");
    let mut viewer = open(&path);
    viewer.set_camera(Camera { x: 300.0 - 2000.0, y: 100.0 - 2000.0, zoom: 1.0 });
    (path, viewer)
}

const LIFT: (f64, f64) = (450.0, 250.0);

fn at_rest(viewer: &Viewer) -> bool {
    viewer.doc().unwrap().life.poses.iter().all(fastpencil_core::rig::Pose::is_flat)
}

/// Lets the page live for a while, as the window does.
fn pass(viewer: &mut Viewer, ms: u64) -> bool {
    let start = Instant::now();
    let mut moves = viewer.animate();
    while start.elapsed() < Duration::from_millis(ms) {
        std::thread::sleep(Duration::from_millis(3));
        moves = viewer.animate();
    }
    moves
}

#[test]
fn a_layer_answers_the_pointer_and_then_all_rests() {
    let (path, mut viewer) = living("living");
    assert!(at_rest(&viewer) && !pass(&mut viewer, 5));
    viewer.mouse_moved(LIFT.0, LIFT.1);
    assert!(viewer.stale && viewer.animate());
    let moves = pass(&mut viewer, 160);
    let to = |viewer: &Viewer| viewer.doc().unwrap().life.poses[1].place([0.0, 0.0]).map(f32::round);
    assert_eq!((to(&viewer), moves), ([50.0, 0.0], false));
    viewer.mouse_down(LIFT.0, LIFT.1, 1, Mods::default());
    pass(&mut viewer, 100);
    assert_eq!(to(&viewer), [50.0, 30.0]);
    viewer.mouse_up();
    // Over a panel nothing on the page is under the pointer.
    viewer.mouse_moved(700.0, 10.0);
    assert!(!pass(&mut viewer, 160) && at_rest(&viewer));
    // Calm, it is there at once.
    viewer.calm = true;
    viewer.mouse_moved(LIFT.0, LIFT.1);
    assert!(!viewer.animate());
    assert_eq!(to(&viewer), [50.0, 0.0]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_board_plays_alone_and_gives_the_view_back() {
    let (path, mut viewer) = living("playing");
    let before = viewer.camera();
    viewer.mouse_moved(320.0, 120.0);
    assert!(viewer.key(Key::Char('p'), Mods::default()));
    let opacity = |viewer: &Viewer| viewer.doc().unwrap().life.poses[1].opacity();
    viewer.animate();
    assert!(opacity(&viewer) < 1.0 && viewer.stage().is_some());
    pass(&mut viewer, 260);
    assert_eq!(opacity(&viewer), 1.0);
    // It fills the window, and a click there picks nothing.
    assert!(viewer.camera().zoom > 1.5);
    click(&mut viewer, (720.0, 450.0), 1);
    assert!(viewer.doc().unwrap().selection.is_empty() && viewer.playing.is_some());
    assert!(viewer.key(Key::Escape, Mods::default()));
    pass(&mut viewer, 260);
    assert!(viewer.playing.is_none() && viewer.camera() == before);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_board_that_plays_is_left_by_whatever_shows_something_else() {
    let (path, other) = (living("left").0, design("left-other"));
    type Leave = fn(&mut Viewer, &Path);
    let ways: [(&str, Leave); 4] = [
        ("close", |viewer, _| _ = viewer.key(Key::Char('w'), Mods { command: true, ..Mods::default() })),
        ("home", |viewer, _| viewer.act(Action::Home)),
        ("open", |viewer, other| viewer.open(other)),
        ("removed", |viewer, _| {
            let path = viewer.doc().unwrap().path.clone();
            change(&path, "rm Board");
            until(viewer, "left", |viewer| viewer.playing.is_none());
        }),
    ];
    for (name, leave) in ways {
        let mut viewer = open(&path);
        let before = viewer.camera();
        viewer.mouse_moved(320.0, 120.0);
        viewer.key(Key::Char('p'), Mods::default());
        assert!(viewer.playing.is_some(), "{name}");
        leave(&mut viewer, &other);
        assert!(viewer.playing.is_none(), "{name}");
        if let Some(at) = viewer.docs.iter().position(|doc| doc.path == path) {
            viewer.show_tab(at);
            assert_eq!(viewer.camera(), before, "{name}");
        }
    }
    [path, other].iter().for_each(|path| std::fs::remove_file(path).unwrap());
}

#[test]
fn a_view_is_given_back_only_to_the_page_it_was_of() {
    let (path, other) = (design("view-page"), design("view-other"));
    change(&path, "new page Far; new frame Alone in Far x=50000 y=50000 w=300 h=200 fill=#FF0000");
    let mut viewer = open(&path);
    let far = viewer.doc().unwrap().cameras.len() - 1;
    viewer.show_page(far);
    viewer.set_camera(Camera { x: -49_000.0, y: -49_000.0, zoom: 1.0 });
    viewer.act(Action::Play);
    assert!(viewer.playing.is_some());
    change(&path, "rm Far");
    until(&mut viewer, "left", |viewer| viewer.playing.is_none());
    assert_eq!(viewer.camera(), Camera { x: 300.0 - 2000.0, y: 100.0, zoom: 1.0 });
    // The way back from a board is not walked over the design next to it.
    viewer.open(&other);
    let mine = viewer.camera();
    viewer.show_tab(0);
    viewer.act(Action::Play);
    viewer.act(Action::Rest);
    assert!(viewer.glide.is_some());
    viewer.key(Key::Char('w'), Mods { command: true, ..Mods::default() });
    pass(&mut viewer, 260);
    assert_eq!((viewer.docs.len(), viewer.camera()), (1, mine));
    [path, other].iter().for_each(|path| std::fs::remove_file(path).unwrap());
}

#[test]
fn what_is_held_over_a_board_that_plays_shows_the_page_it_goes_on() {
    let path = design("held-play");
    let picture = picture("held-play", 40, 30);
    let mut viewer = open(&path);
    viewer.act(Action::Play);
    viewer.held(file(&picture), 1200.0, 700.0, Mods::default());
    assert!(viewer.playing.is_none() && !viewer.carries.is_empty());
    viewer.dropped(Vec::new(), 1200.0, 700.0, Mods::default());
    assert!(viewer.toast.as_ref().is_some_and(|toast| format!("{toast:?}").contains("Nothing to place")));
    [path, picture].iter().for_each(|path| std::fs::remove_file(path).unwrap());
}

#[test]
fn a_search_is_closed_by_its_keys_and_keeps_the_page_still() {
    let path = design("search-keys");
    let mut viewer = open(&path);
    let command = Mods { command: true, ..Mods::default() };
    for key in ['f', 'k', 'w'] {
        viewer.key(Key::Char('k'), command);
        let before = viewer.camera();
        viewer.pinch(1.5);
        assert!(viewer.palette.is_some() && viewer.camera() == before);
        assert!(viewer.key(Key::Char(key), command));
        assert!(viewer.palette.is_none() && viewer.docs.len() == 1, "{key}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn what_the_pointer_and_the_keyboard_leave_is_let_go() {
    let (path, mut viewer) = living("gone");
    viewer.mouse_moved(LIFT.0, LIFT.1);
    pass(&mut viewer, 160);
    viewer.mouse_left();
    pass(&mut viewer, 160);
    assert!(at_rest(&viewer) && viewer.hover.is_none());
    viewer.space = true;
    viewer.keys_left();
    assert!(!viewer.space);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_edit_keeps_what_moves_moving_and_plays_what_it_brings() {
    let (path, mut viewer) = living("arrives");
    viewer.mouse_moved(LIFT.0, LIFT.1);
    pass(&mut viewer, 160);
    change(&path, "new rect New in Stage x=300 y=300 w=50 h=50 fill=#FF0000 enter=\"y=40 80ms linear\"");
    viewer.follow();
    viewer.animate();
    let poses = |viewer: &Viewer| viewer.doc().unwrap().life.poses.clone();
    let now = poses(&viewer);
    assert_eq!(now.len(), 3);
    assert_eq!(now[1].place([0.0, 0.0])[0].round(), 50.0);
    assert!(!now[2].is_flat());
    pass(&mut viewer, 1200);
    assert!(poses(&viewer)[2].is_flat());
    std::fs::remove_file(path).unwrap();
}

/// Hands that press anything in any order, at any size, while an agent edits the same files. It
/// opens and changes what it finds, so it runs only in a home folder made to be thrown away:
/// `HOME=$(mktemp -d) cargo test -p fastpencil-app hands_that -- --ignored`, with `SEEDS=from-to`.
#[test]
#[ignore = "needs a home folder of its own"]
fn hands_that_press_anything_break_nothing() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap()).canonicalize().unwrap();
    let thrown = [std::env::temp_dir(), "/tmp".into()].iter().any(|dir| home.starts_with(dir.canonicalize().unwrap()));
    assert!(thrown && std::env::var_os("XDG_CONFIG_HOME").is_none() && std::env::var_os("FASTPENCIL_HOME").is_none(), "{} is somebody's", home.display());
    let seeds = std::env::var("SEEDS").unwrap_or_else(|_| "0-4".into());
    let (from, to) = seeds.split_once('-').unwrap();
    for seed in from.parse::<u64>().unwrap()..to.parse::<u64>().unwrap() {
        monkey(seed);
    }
}

fn monkey(seed: u64) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut roll = move |most: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 16) as usize % most
    };
    let path = design(&format!("monkey-{seed}"));
    change(&path, "new page Other; new frame Far in Other x=-900 y=40 w=300 h=300 fill=#FF0000 hover=\"y=-4 200ms\" loop=\"rotate=360 2s linear\"");
    let mut viewer = open(&path);
    let agent = stand_in(&format!("monkey-{seed}"), SAYS);
    viewer.talk.stand_in = Some(agent.clone());
    let (mut painter, loader) = (crate::paint::Painter::default(), crate::paint::Loader::new(|| {}));
    let picture = picture(&format!("monkey-{seed}"), 40, 30);
    let mut said: Vec<String> = Vec::new();
    for turn in 0..400 {
        let (w, h) = (viewer.size.0 as usize, viewer.size.1 as usize);
        let spot = (roll(w) as f64, roll(h) as f64);
        let mods = Mods { command: roll(3) == 0, shift: roll(4) == 0, option: roll(6) == 0 };
        let step = match roll(16) {
            0..=3 => {
                let all: Vec<Box4> = viewer.hits.iter().chain(&viewer.mark_hits).map(|(rect, _)| *rect).collect();
                let [x0, y0, x1, y1] = if all.is_empty() { [0.0; 4] } else { all[roll(all.len())] };
                let at = (f64::from(x0 + x1) / 2.0, f64::from(y0 + y1) / 2.0);
                let what = hit(&viewer.hits, at).map(|hit| format!("{:?}", viewer.hits[hit].1));
                click(&mut viewer, at, 1);
                format!("press {what:?}")
            }
            4 | 5 => {
                let clicks = 1 + roll(3) as isize;
                click(&mut viewer, spot, clicks);
                format!("click {spot:?} {clicks}")
            }
            6..=8 => {
                let keys = ['a', 'c', 'e', 'k', 'n', 'o', 'p', 'v', 'w', 'z', '0', '=', '-', '1', '2', '9', 'h', 'l', '.', '\t', '/', '!', '@', 'é'];
                let key = match roll(keys.len() + 6) {
                    0 | 1 => Key::Escape,
                    2 => Key::Enter,
                    3 => Key::Up,
                    4 => Key::Down,
                    5 => Key::Char('p'),
                    at => Key::Char(keys[at - 6]),
                };
                viewer.key(key, mods);
                format!("key {key:?} {mods:?}")
            }
            9 => {
                let words = ["", "but", "zzz", "Other", "a/b", "你好", " ", "page"][roll(8)];
                viewer.typed(words);
                viewer.written(words, words.encode_utf16().count());
                viewer.write_key([Key::Enter, Key::Up, Key::Escape][roll(3)], mods);
                format!("type {words}")
            }
            10 => {
                viewer.space = roll(4) == 0;
                drag(&mut viewer, spot, (roll(w) as f64, roll(h) as f64), mods);
                viewer.space = false;
                format!("drag {spot:?}")
            }
            11 => {
                let by = (roll(900) as f64 - 450.0, roll(900) as f64 - 450.0);
                viewer.wheel(by.0, by.1, mods.command);
                viewer.pinch([0.2, 0.9, 1.1, 5.0][roll(4)]);
                format!("wheel {by:?}")
            }
            12 => {
                let (w, h) = [(760.0, 480.0), (900.0, 1300.0), (1440.0, 900.0), (3000.0, 480.0)][roll(4)];
                viewer.resized(w, h, [1.0, 2.0][roll(2)]);
                format!("size {w} {h}")
            }
            13 => {
                viewer.mouse_moved(spot.0, spot.1);
                viewer.mouse_down(spot.0, spot.1, 1, mods);
                viewer.mouse_dragged(spot.0 + 60.0, spot.1 + 9.0);
                "a button that stays down".into()
            }
            14 => {
                let script = ["new rect Extra in PAGE x=10 y=10 w=30 h=30", "set Board x=1900", "dup Card x=2900", "new text Say in PAGE text=Hola", "rm Board; new frame Board in PAGE x=2000 y=0 w=200 h=200", "vary Board Other title=Boards fill=#00FF00", "pick Board"][roll(7)];
                let _turn = fastpencil_core::file::lock(&path).unwrap();
                let mut design = fastpencil_core::FigFile::open(&path).unwrap();
                let page = guid_string(design.doc.index.records[design.doc.index.pages[0]].guid);
                match fastpencil_core::edit::run(&mut design, &script.replace("PAGE", &page)) {
                    Ok(_) => design.save(&path).unwrap(),
                    // Hands that drop and copy leave names that more than one layer has.
                    Err(error) => assert!(error.to_string().contains(" names ") || error.to_string().contains("no layer") || error.to_string().contains("variant"), "{error}"),
                }
                viewer.follow();
                format!("edit {script}")
            }
            _ => {
                viewer.dropped(file(&picture), spot.0, spot.1, mods);
                for _ in 0..20 {
                    viewer.follow();
                    std::thread::sleep(Duration::from_millis(1));
                }
                "drop".into()
            }
        };
        said.push(step);
        viewer.animate();
        objc2::rc::autoreleasepool(|_| {
            let target = crate::gpu::texture(&viewer.gpu.device, 760, 480, false, objc2_metal::MTLTextureUsage::RenderTarget, objc2_metal::MTLStorageMode::Private).unwrap();
            let commands = objc2_metal::MTLCommandQueue::commandBuffer(&*viewer.gpu.queue).unwrap();
            painter.paint(&mut viewer, &loader, &commands, &target);
            objc2_metal::MTLCommandBuffer::commit(&*commands);
        });
        loader.take(&mut viewer);
        let told = || format!("seed {seed} turn {turn}: {:#?}", &said[said.len().saturating_sub(8)..]);
        let camera = viewer.camera();
        assert!(camera.x.is_finite() && camera.y.is_finite() && (0.01..=256.0).contains(&camera.zoom), "{camera:?} {}", told());
        assert!(viewer.active.is_none_or(|at| at < viewer.docs.len()), "{}", told());
        assert!(viewer.playing.is_none() || viewer.stage().is_some(), "plays what is not shown: {}", told());
        assert!(viewer.doc().is_none_or(|doc| doc.selection.iter().all(|&node| (node as usize) < doc.page.nodes.len())), "{}", told());
        let out = viewer.hits.iter().find(|([x0, y0, x1, y1], action)| !matches!(action, Action::Open(_) | Action::Canvas(Some(_))) && (*x0 < -1.0 || *y0 < -1.0 || *x1 > viewer.size.0 as f32 + 1.0 || *y1 > viewer.size.1 as f32 + 1.0));
        assert!(viewer.active.is_none() || out.is_none(), "{out:?} is out of {:?}: {}", viewer.size, told());
    }
    for left in [path, picture, agent] {
        let _ = std::fs::remove_file(left);
    }
}

/// Follows what goes on until something holds, for ten seconds at most.
fn wait_for(viewer: &mut Viewer, done: impl Fn(&Viewer) -> bool) {
    let start = Instant::now();
    while !done(viewer) {
        assert!(start.elapsed() < Duration::from_secs(10), "it never came; {:?}", viewer.toast);
        viewer.follow();
        viewer.animate();
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// What the file says of its variants, as `Tone=Loud`.
fn told(path: &Path) -> Vec<String> {
    let file = fastpencil_core::FigFile::open(path).unwrap();
    let page = fastpencil_core::page::build(&file, &fastpencil_core::page::variables(&file), 0).unwrap();
    fastpencil_core::variants::groups(&page).iter().map(|group| format!("{}={}", group.title, group.now().option)).collect()
}

#[test]
fn a_variant_is_picked_by_hand_and_taken_back() {
    let path = design("variants");
    change(&path, "vary Board Wide title=Board w=700; vary Board Tall h=500; vary Board Small w=300");
    let mut viewer = open(&path);
    assert!(viewer.optional() && viewer.clear().x0 > 200.0);
    assert_eq!(viewer.options.groups[0].choices.len(), 4);
    let shows = |viewer: &Viewer| viewer.options.groups[0].now().option.clone();
    assert_eq!(shows(&viewer), "Small");
    viewer.act(Action::Variant(0, 0));
    assert_eq!(viewer.option_shown(0), 0, "it is told at once");
    wait_for(&mut viewer, |viewer| shows(viewer) == "Now");
    assert_eq!(told(&path), ["Board=Now"]);
    // Pressed faster than files are written, the last one stays.
    (0..6).for_each(|_| _ = viewer.key(Key::Down, Mods::default()));
    assert_eq!(viewer.option_shown(0), 2);
    wait_for(&mut viewer, |viewer| shows(viewer) == "Tall");
    assert_eq!(told(&path), ["Board=Tall"]);
    viewer.key(Key::Char('z'), Mods { command: true, ..Mods::default() });
    wait_for(&mut viewer, |viewer| shows(viewer) != "Tall");
    viewer.key(Key::Char('v'), Mods::default());
    assert!(!viewer.optional() && !viewer.key(Key::Down, Mods::default()));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_variant_that_is_gone_changes_nothing() {
    let (path, mut viewer) = {
        let path = design("variant-gone");
        change(&path, "vary Board Wide title=Board w=700");
        (path.clone(), open(&path))
    };
    let mut file = fastpencil_core::FigFile::open(&path).unwrap();
    let wide = viewer.options.groups[0].choices[0].guid;
    fastpencil_core::edit::run(&mut file, &format!("rm {}", guid_string(wide))).unwrap();
    file.save(&path).unwrap();
    viewer.act(Action::Variant(0, 0));
    wait_for(&mut viewer, |viewer| viewer.wrong);
    wait_for(&mut viewer, |viewer| viewer.options.groups.is_empty());
    assert!(!viewer.optional());
    std::fs::remove_file(path).unwrap();
}

/// A program that stands in for an agent: a shell script that has the message in `$words`.
fn stand_in(name: &str, does: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let to = std::env::temp_dir().join(format!("fastpencil-agent-{}-{name}", std::process::id()));
    std::fs::write(&to, format!("#!/bin/sh\nwords=$(cat)\necho '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\"}}'\n{does}\n")).unwrap();
    std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o700)).unwrap();
    to
}

const SAYS: &str = r#"echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Hello"}]}}'; echo '{"type":"result","subtype":"success"}'"#;

/// What was said, a letter for each kind.
fn said(viewer: &Viewer) -> String {
    use crate::agent::chat::What;
    let one = |what: &What| match what {
        What::You(_) => 'y',
        What::Agent(_) => 'a',
        What::Work(_) => 'w',
        What::Trouble(_) => 't',
    };
    viewer.chat().unwrap().entries.iter().map(|entry| one(&entry.what)).collect()
}

fn ask(viewer: &mut Viewer, words: &str) {
    viewer.written(words, words.len());
    assert!(viewer.write_key(Key::Enter, Mods::default()));
}

#[test]
fn an_agent_hears_what_is_on_screen_and_answers() {
    let path = design("talk");
    let heard = path.with_extension("heard");
    let agent = stand_in("talk", &format!("printf '%s|' \"$PWD\" \"$FASTPENCIL_AS\" \"$*\" \"$words\" >> '{}'\n{SAYS}", heard.display()));
    let mut viewer = open(&path);
    viewer.talk.stand_in = Some(agent.clone());
    let wide = viewer.view().width();
    viewer.act(Action::Talk(Say::Host(Host::Claude)));
    assert!(viewer.talks() && viewer.talk.typing && viewer.view().width() < wide);
    viewer.set_camera(Camera { x: 300.0 - 2000.0, y: 100.0, zoom: 1.0 });
    click(&mut viewer, CARD, 1);
    assert!(!viewer.talk.typing, "a click on the canvas takes the keys back");
    ask(&mut viewer, "  make it calm ");
    wait_for(&mut viewer, |viewer| !viewer.talk.works());
    assert_eq!(said(&viewer), "ya");
    ask(&mut viewer, "more");
    ask(&mut viewer, "and this");
    ask(&mut viewer, "and that");
    assert!(viewer.chat().unwrap().queued.as_deref() == Some("and this\nand that"));
    wait_for(&mut viewer, |viewer| !viewer.talk.works());
    assert_eq!(said(&viewer), "yayaya");
    let heard = std::fs::read_to_string(&heard).unwrap();
    let folder = path.parent().unwrap().canonicalize().unwrap();
    assert!(heard.starts_with(&format!("{}|Claude Code|-p", folder.display())), "{heard}");
    assert!(heard.contains("Picked by the person: \"Mine\"") && heard.contains("make it calm") && heard.matches("--resume s1").count() == 2);
    assert_eq!(heard.matches("beside the canvas").count(), 1, "what it knows is told once");
    // Nothing is made in a folder that is no workspace.
    assert!(!folder.join(".agents").exists());
    viewer.act(Action::Talk(Say::Host(Host::Claude)));
    assert!(!viewer.talks() && viewer.view().width() == wide);
    std::fs::remove_file(path.with_extension("heard")).unwrap();
    [path, agent].into_iter().for_each(|file| std::fs::remove_file(file).unwrap());
}

#[test]
fn an_agent_is_stopped_with_all_it_started() {
    let path = design("stop");
    let mark = path.with_extension("pid");
    let agent = stand_in("stop", &format!("trap '' TERM\nsleep 60 & echo $! > '{}'; wait; sleep 60", mark.display()));
    let mut viewer = open(&path);
    viewer.talk.stand_in = Some(agent.clone());
    viewer.act(Action::Talk(Say::Host(Host::Codex)));
    ask(&mut viewer, "go");
    wait_for(&mut viewer, |_| std::fs::read_to_string(&mark).is_ok_and(|pid| pid.ends_with('\n')));
    let pid = std::fs::read_to_string(&mark).unwrap().trim().to_owned();
    viewer.key(Key::Char('.'), Mods { command: true, ..Mods::default() });
    wait_for(&mut viewer, |viewer| !viewer.talk.works());
    assert_eq!(said(&viewer), "yt");
    let alive = std::process::Command::new("/bin/kill").args(["-0", &pid]).stderr(std::process::Stdio::null()).status().unwrap().success();
    assert!(!alive, "what it started goes on");
    [path, agent, mark].into_iter().for_each(|file| std::fs::remove_file(file).unwrap());
}

#[test]
fn an_agent_that_fails_says_why_and_can_be_asked_again() {
    let path = design("fails");
    let mut viewer = open(&path);
    viewer.talk.stand_in = Some(std::env::temp_dir().join("fastpencil-no-such-agent"));
    viewer.act(Action::Talk(Say::Host(Host::Claude)));
    ask(&mut viewer, "go");
    assert_eq!(said(&viewer), "yt");
    let agent = stand_in("fails", "sleep 20 & echo 'Invalid API key' >&2; exit 1");
    viewer.talk.stand_in = Some(agent.clone());
    viewer.act(Action::Talk(Say::Again));
    wait_for(&mut viewer, |viewer| !viewer.talk.works());
    assert_eq!(said(&viewer), "ytyt");
    // Another design has a desk of its own, and closing the last conversation puts the panel away.
    let other = design("fails-other");
    viewer.open(&other);
    assert!(viewer.chat().is_none() && viewer.talks());
    viewer.act(Action::Talk(Say::Host(Host::Codex)));
    viewer.act(Action::Talk(Say::Another));
    assert_eq!(viewer.desk().unwrap().chats.len(), 2);
    viewer.act(Action::Talk(Say::Close(0)));
    viewer.act(Action::Talk(Say::Close(0)));
    assert!(!viewer.talks() && viewer.chat().is_none());
    viewer.act(Action::Tab(0));
    assert_eq!(viewer.chat().unwrap().entries.len(), 4);
    [path, other, agent].into_iter().for_each(|file| std::fs::remove_file(file).unwrap());
}
