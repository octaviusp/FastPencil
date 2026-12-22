use fastpencil_core::live::State;
use open_pencil_fig::index::guid_string;

use super::*;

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
    edit::run(&mut file, &script.replace("PAGE", &page)).unwrap();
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
    // Within one, about what is in it.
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
