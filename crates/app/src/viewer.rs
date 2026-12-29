//! What the window shows and what a person can do there: look around, open files in tabs, click a
//! component and copy it, drop pictures on the canvas. Files change through the CLI's own edit
//! only, whoever asks for it; the viewer follows them. It knows
//! nothing of AppKit: the window passes events in and shows what comes out, and so do the tests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fastpencil_core::live::{self, Event, Tail};
use fastpencil_core::page::NONE;
use fastpencil_core::{edit::Target, select};
use kurbo::{Point, Rect};

use crate::crew::{self, Agent, Plan};
use crate::doc::{Doc, Read, bounds};
use crate::carry::Carry;
use fastpencil_core::life::Touch;
use crate::gpu::{Camera, Gpu};
use crate::hero::{self, Drift};
use crate::home::{self, Project};
use crate::intake::{self, Intake};
use crate::palette::{Palette, Scope};
use crate::online::{Errand, Online};
use crate::reader::{Done, Reader};
use crate::shot::{self, Sheet};
use crate::thumbs::{Album, Card};
use crate::ui::Box4;

mod hands;
mod options;
mod talk;
pub use hands::Light;
pub use options::Options;
pub use talk::{Say, Talk};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Takes the click so that nothing behind it does.
    Nothing,
    Home,
    Tab(usize),
    CloseTab(usize),
    /// Asks for files to open or a folder to keep as a workspace.
    Ask,
    Open(PathBuf),
    Page(usize),
    /// Goes to a page where agents work, and along with them.
    Work(usize),
    Layer(u32),
    /// Goes to a layer wherever it is in the file.
    Reveal(u64),
    Find(Scope),
    PaletteRow(usize),
    CopyImage,
    CopyReference,
    CopyCode,
    /// Copies the words that start an agent on this file.
    CopyPrompt,
    /// Makes a workspace by this name and opens its first design.
    Workspace(String),
    /// Makes an empty design and opens it: in this folder or, with none, beside the one shown.
    Canvas(Option<PathBuf>),
    ZoomIn,
    ZoomOut,
    ZoomFull,
    ZoomFit,
    ZoomSelection,
    /// Goes to where an agent works.
    Agent(usize),
    /// Goes along with the work, or stops to.
    Follow,
    SelectAll,
    /// Sends the design online, and copies its address.
    Push,
    /// Copies a link to look at the design with no key.
    Share,
    /// Asks for a folder and saves a picture of each layer picked.
    Export,
    /// Puts what the clipboard holds on the canvas.
    Paste,
    /// Takes back the last thing dropped or pasted.
    Undo,
    /// Shows a board alone and alive, from its beginning, or shows all again.
    Play,
    Rest,
    /// Highlights what is picked for an agent, or no longer.
    Highlight,
    /// Shows what is highlighted.
    Highlighted,
    ClearHighlights,
    /// Shows the list of variants, or puts it away.
    Variants,
    /// Shows a version of a group of them.
    Variant(usize, usize),
    Talk(Say),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Escape,
    Enter,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
}

/// What the window should put on the clipboard.
#[derive(Debug, PartialEq)]
pub enum Clip {
    Png(Vec<u8>),
    Text(String),
}

pub const COPIED: &str = "Copied: paste it to your agent and say what you want";
const UNREAD: &str = "Could not read the new version";

/// A button held down on the canvas: a click until it travels, then a box that picks what it
/// touches, a way to move what is picked if it began on that or, with the space bar, a pan.
struct Press {
    from: Point,
    last: Point,
    clicks: isize,
    moved: bool,
    pan: bool,
    /// It began on what is picked: it moves that.
    grabs: bool,
    /// The layer whose name it began on.
    name: Option<u32>,
    /// What was picked before, which ⇧ keeps, as it is found in any version.
    kept: Option<Vec<Target>>,
}

/// The board that plays alone, the page it is on, and the view to give back after.
#[derive(Clone, Copy)]
pub struct Playing {
    pub board: u64,
    pub page: u64,
    pub before: Camera,
}

pub struct Viewer {
    pub gpu: Gpu,
    pub docs: Vec<Doc>,
    pub active: Option<usize>,
    pub projects: Vec<Project>,
    /// Whether the workspaces were looked through, and whether that was asked for.
    pub looked: bool,
    asked: bool,
    /// The designs of the start screen that are in view, and their pictures.
    pub cards: Vec<Card>,
    pub album: Album,
    pub size: (f64, f64),
    pub scale: f64,
    pub hover: Option<u32>,
    pub palette: Option<Palette>,
    pub toast: Option<(String, Instant)>,
    /// Whether the toast tells of something that failed.
    pub wrong: bool,
    /// How far the start screen is scrolled.
    pub scroll: f64,
    pub mouse: (f64, f64),
    /// Asks the window for a new frame, and the panels to be laid out again.
    pub stale: bool,
    pub panels_stale: bool,
    /// What a click does, by where: on the panels, and on the marks over the page.
    pub hits: Vec<(Box4, Action)>,
    pub mark_hits: Vec<(Box4, Action)>,
    pub ask: bool,
    pub ask_folder: bool,
    pub ask_paste: bool,
    /// The space bar is down: a drag moves the canvas.
    pub space: bool,
    pub clip: Option<Clip>,
    /// What agents tell of their work, and those at it.
    pub tail: Option<Tail>,
    /// Told, and not yet shown.
    told: Vec<Event>,
    /// Reads what changed off the main thread; without one it is read in place.
    pub reader: Option<Reader>,
    /// How the designs stand online; without it nothing goes there.
    pub online: Option<Online>,
    /// The list of designs that are online, watched for changes.
    pub links: Option<PathBuf>,
    pub crew: Vec<Agent>,
    /// The person asked the system for less motion.
    pub calm: bool,
    /// The view goes along with the work until the person moves it.
    pub along: bool,
    ticked: Instant,
    /// When the person last moved something.
    hand: Instant,
    /// Whether what agents told before the window opened has been heard.
    heard: bool,
    /// Files whose tab the person closed: agents do not open those again.
    closed: Vec<PathBuf>,
    /// Files whose tab an agent's work opened, and not the person.
    guests: Vec<PathBuf>,
    /// Folders for what is thrown away. What agents do in them is shown only when it is opened.
    pub scratch: Vec<PathBuf>,
    /// Where dropped and pasted things are read and put in a design.
    pub intake: Intake,
    /// Those on their way, as many as were ever carried, and those there already that wait for
    /// the version that shows them.
    pub carries: Vec<Carry>,
    carried: u64,
    landed: Vec<(u64, intake::Done)>,
    /// What was done from this window, to take it back.
    done: Vec<intake::Done>,
    /// The files where layers were moved and that is not written yet.
    sent: Vec<PathBuf>,
    /// The list of what is highlighted, what it said last, and when it was written.
    pub list: Option<PathBuf>,
    marked: Vec<fastpencil_core::highlight::Mark>,
    listed: Option<Option<std::time::SystemTime>>,
    lit_since: HashMap<String, Instant>,
    pub lights: Vec<Light>,
    /// What all lights are timed by.
    pub began: Instant,
    press: Option<Press>,
    /// The board that plays, and the view before it did.
    pub playing: Option<Playing>,
    /// Something on the page goes on by itself.
    alive: bool,
    glide: Option<(Camera, Camera, Instant, Duration)>,
    /// The time of the start screen's picture.
    pub drift: Drift,
    /// The view went close to what is being drawn, and goes back when that is over.
    close_up: bool,
    /// Since when there is work on another page than the one shown, and whether it goes on.
    pub away: Option<(Instant, bool)>,
    pub options: Options,
    /// The agents beside the canvas.
    pub talk: Talk,
    stepped: Instant,
}

/// How long the way out of a board that plays stays told.
const TELLS: Duration = Duration::from_millis(2400);
const GLIDE: Duration = Duration::from_millis(220);
/// The view on its way to where the work is, which nobody asked for: slow enough to follow.
const FOLLOW: Duration = Duration::from_millis(900);
/// How long after the last layer the view goes back to all of the page.
const BACK: f32 = 2.5;
/// What an agent told longer ago than this is no news to show as it comes in.
const RECENT: Duration = Duration::from_secs(20);
const TOAST: Duration = Duration::from_millis(2600);
/// One that tells what failed takes longer to read.
const TROUBLE: Duration = Duration::from_millis(5000);
/// How long a toast takes to come in.
pub const COMES: f32 = 0.42;
/// Pixels per point in a copied image.
const COPY_SCALE: f64 = 2.0;
pub const BAR: f64 = 44.0;

fn hit(hits: &[(Box4, Action)], (x, y): (f64, f64)) -> Option<usize> {
    hits.iter().rposition(|(rect, _)| crate::ui::inside(*rect, x, y))
}

impl Viewer {
    pub fn new(gpu: Gpu) -> Self {
        Self {
            gpu,
            docs: Vec::new(),
            active: None,
            projects: Vec::new(),
            looked: false,
            asked: false,
            cards: Vec::new(),
            album: Album::default(),
            size: (1280.0, 800.0),
            scale: 2.0,
            hover: None,
            palette: None,
            toast: None,
            wrong: false,
            scroll: 0.0,
            mouse: (-1.0, -1.0),
            stale: true,
            panels_stale: true,
            hits: Vec::new(),
            mark_hits: Vec::new(),
            ask: false,
            ask_folder: false,
            ask_paste: false,
            space: false,
            clip: None,
            tail: None,
            told: Vec::new(),
            reader: None,
            online: None,
            links: None,
            crew: Vec::new(),
            calm: false,
            along: true,
            ticked: Instant::now(),
            hand: Instant::now(),
            heard: false,
            closed: Vec::new(),
            guests: Vec::new(),
            scratch: Vec::new(),
            intake: Intake::new(|| {}),
            carries: Vec::new(),
            carried: 0,
            landed: Vec::new(),
            done: Vec::new(),
            sent: Vec::new(),
            list: None,
            marked: Vec::new(),
            listed: None,
            lit_since: HashMap::new(),
            lights: Vec::new(),
            began: Instant::now(),
            press: None,
            playing: None,
            alive: false,
            glide: None,
            drift: Drift::default(),
            close_up: false,
            away: None,
            options: Options::default(),
            talk: Talk::default(),
            stepped: Instant::now(),
        }
    }

    pub fn doc(&self) -> Option<&Doc> {
        self.docs.get(self.active?)
    }

    pub fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.active?)
    }

    pub fn refresh(&mut self) {
        (self.stale, self.panels_stale) = (true, true);
    }

    pub fn say(&mut self, text: impl Into<String>) {
        (self.toast, self.wrong) = (Some((text.into(), Instant::now())), false);
        self.refresh();
    }

    /// Says what failed.
    pub fn fail(&mut self, text: impl Into<String>) {
        self.say(text);
        self.wrong = true;
    }

    /// How long the toast stays.
    fn stays(&self) -> Duration {
        if self.wrong { TROUBLE } else { TOAST }
    }

    /// The part of the window the page shows in.
    pub fn view(&self) -> Rect {
        // A board that plays has all of the window.
        let top = if self.playing.is_some() { 0.0 } else { BAR };
        let beside = if self.talks() { self.panel_width() } else { 0.0 };
        Rect::new(0.0, top, (self.size.0 - beside).max(1.0), self.size.1.max(BAR + 1.0))
    }

    pub fn camera(&self) -> Camera {
        let known = self.doc().and_then(|doc| doc.cameras.get(doc.at).copied().flatten());
        known.unwrap_or(Camera { x: 0.0, y: 0.0, zoom: 1.0 })
    }

    pub fn set_camera(&mut self, camera: Camera) {
        (self.stale, self.hand) = (true, Instant::now());
        if (camera.zoom - self.camera().zoom).abs() > 1e-9 {
            self.panels_stale = true;
        }
        if let Some(doc) = self.doc_mut() {
            let at = doc.at;
            doc.cameras[at] = Some(camera);
        }
    }

    pub fn to_page(&self, x: f64, y: f64) -> Point {
        let camera = self.camera();
        Point::new((x - camera.x) / camera.zoom, (y - camera.y) / camera.zoom)
    }

    pub fn to_screen(&self, rect: Rect) -> Rect {
        let camera = self.camera();
        let at = |x: f64, y: f64| Point::new(x * camera.zoom + camera.x, y * camera.zoom + camera.y);
        Rect::from_points(at(rect.x0, rect.y0), at(rect.x1, rect.y1))
    }

    /// The view without what the bar at the bottom and the list of variants cover.
    fn clear(&self) -> Rect {
        let view = self.view();
        let left = if self.optional() && view.width() > 640.0 { crate::variants::WIDE } else { 0.0 };
        Rect { x0: view.x0 + left, y1: (view.y1 - 44.0).max(view.y0 + 1.0), ..view }
    }

    fn fitted(&self, rect: Rect, most: f64) -> Camera {
        let view = self.clear();
        let margin = if self.playing.is_some() { 24.0 } else { 64.0 };
        let across = (view.width() - margin * 2.0).max(40.0) / rect.width().max(1.0);
        let down = (view.height() - margin * 2.0).max(40.0) / rect.height().max(1.0);
        let zoom = across.min(down).clamp(0.02, most);
        let center = view.center().to_vec2() - rect.center().to_vec2() * zoom;
        Camera { x: center.x, y: center.y, zoom }
    }

    /// The room for the page changed: whoever sees all of it goes on to.
    fn refit(&mut self) {
        if let Some(whole) = self.doc().filter(|doc| self.along && doc.cameras[doc.at].is_some()).and_then(Doc::whole) {
            self.glide_to(self.fitted(whole, 1.0));
        }
    }

    fn glide_to(&mut self, camera: Camera) {
        self.close_up = false;
        self.glide_in(camera, GLIDE);
    }

    fn glide_in(&mut self, camera: Camera, time: Duration) {
        if self.calm {
            self.glide = None;
            return self.set_camera(camera);
        }
        self.glide = Some((self.camera(), camera, Instant::now(), time));
        self.stale = true;
    }

    /// Moves what is in motion; whether something still is.
    pub fn animate(&mut self) -> bool {
        if let Some((from, to, start, time)) = self.glide {
            let t = (start.elapsed().as_secs_f64() / time.as_secs_f64()).min(1.0);
            let eased = if time == GLIDE { 1.0 - (1.0 - t).powi(4) } else { t * t * t * (t * (t * 6.0 - 15.0) + 10.0) };
            // Zoom is even in its logarithm; the point that stays put keeps the move straight.
            let zoom = (from.zoom.ln() + (to.zoom.ln() - from.zoom.ln()) * eased).exp();
            let share = if (to.zoom - from.zoom).abs() < 1e-9 { eased } else { (zoom - from.zoom) / (to.zoom - from.zoom) };
            self.set_camera(Camera { x: from.x + (to.x - from.x) * share, y: from.y + (to.y - from.y) * share, zoom });
            if t >= 1.0 {
                self.set_camera(to);
                self.glide = None;
            }
        }
        if self.toast.as_ref().is_some_and(|(_, since)| since.elapsed() > self.stays()) {
            self.toast = None;
            self.refresh();
        }
        self.notice();
        let fresh = |since: Instant| since.elapsed().as_secs_f32() < COMES;
        let coming_in = !self.calm && (self.toast.as_ref().is_some_and(|(_, since)| fresh(*since)) || self.away.is_some_and(|(since, _)| fresh(since)));
        self.panels_stale |= coming_in;
        let before = self.carries.len();
        self.carries.retain(|carry| !carry.over());
        let carried = coming_in || self.carries.len() != before || self.carries.iter().any(Carry::moving);
        self.carries.iter_mut().for_each(|carry| carry.step(self.calm));
        if self.crew.iter().any(|agent| agent.left(crew::handed(&self.crew, agent))) {
            let left: Vec<bool> = self.crew.iter().map(|agent| agent.left(crew::handed(&self.crew, agent))).collect();
            let mut left = left.into_iter();
            self.crew.retain(|_| !left.next().unwrap_or(false));
            self.refresh();
        }
        if !self.crew.is_empty() && self.ticked.elapsed() > Duration::from_secs(1) {
            self.ticked = Instant::now();
            self.refresh();
        }
        if self.close_up && self.along && !self.here().any(|agent| agent.building() || agent.rested() < BACK) {
            self.close_up = false;
            if let Some(whole) = self.doc().and_then(Doc::whole) {
                self.glide_in(self.fitted(whole, 1.0), FOLLOW);
            }
        }
        let step = std::mem::replace(&mut self.stepped, Instant::now()).elapsed().as_secs_f32().min(0.1);
        let talks = self.talk_moves(step);
        let alive = self.live();
        let drifts = self.drifts();
        let picks = !self.calm && self.option_age() < 0.4;
        let working = talks || picks || alive || drifts || self.told_how() || self.coming() || self.lit() || self.glows() || carried;
        self.stale |= working;
        self.glide.is_some() || working
    }

    /// Moves the picture of the start screen; whether it goes on.
    fn drifts(&mut self) -> bool {
        if self.active.is_some() || self.palette.is_some() || self.calm {
            return false;
        }
        let free = self.mouse.1 > BAR && hit(&self.hits, self.mouse).is_none() && self.scroll == 0.0;
        let works = self.lit();
        self.drift.step(works, free && hero::covers(self.size, self.mouse))
    }

    /// What the signals of the interface are timed by.
    pub fn time(&self) -> f32 {
        if self.active.is_none() { self.drift.time } else { self.began.elapsed().as_secs_f32() }
    }

    /// Where an agent's hand on this page has just worked, and its color.
    pub fn hand_at(&self) -> Option<(Point, fastpencil_core::page::Rgba)> {
        let doc = self.doc()?;
        let agent = self.here().filter(|agent| agent.busy()).max_by_key(|agent| agent.seen)?;
        let place = |guid: u64| doc.place(guid).map(|node| bounds(&doc.page, node).center());
        Some((agent.at_layer().or(agent.board).and_then(place)?, agent.color()))
    }

    /// Brings the page to this moment; whether some of it goes on.
    fn live(&mut self) -> bool {
        let view = self.view();
        let seen = Rect::from_points(self.to_page(view.x0, view.y0), self.to_page(view.x1, view.y1));
        let (x, y) = self.mouse;
        let free = view.contains((x, y)) && self.palette.is_none() && self.carries.is_empty() && self.marquee().is_none() && self.doc().is_some_and(|doc| doc.lift.is_none()) && hit(&self.hits, (x, y)).is_none() && hit(&self.mark_hits, (x, y)).is_none_or(|at| matches!(self.mark_hits[at].1, Action::Layer(_)));
        let pan = self.panning();
        let touch = Touch { at: (free && !pan).then(|| self.to_page(x, y)), pressed: self.press.as_ref().is_some_and(|press| !press.pan) };
        let calm = self.calm;
        self.alive = self.doc_mut().is_some_and(|doc| doc.live(touch, seen, calm));
        self.alive
    }

    /// The board that plays, on the page as it is now.
    pub fn stage(&self) -> Option<u32> {
        self.doc()?.place(self.playing.as_ref()?.board)
    }

    /// Whether the way out of a board that plays is told: for a while after the hand moved.
    pub fn told_how(&self) -> bool {
        self.playing.is_some() && self.hand.elapsed() < TELLS
    }

    /// How much of that shows by now.
    pub fn telling(&self) -> f32 {
        ((TELLS.as_secs_f32() - self.hand.elapsed().as_secs_f32()) / 0.4).clamp(0.0, 1.0)
    }

    /// Plays the board that is meant: that of what is picked or under the pointer, or else the
    /// one most in view. Once more, it plays from its beginning.
    fn play(&mut self) {
        let Some(doc) = self.doc() else { return };
        let boards = |node: u32| doc.page.ancestry(node)[0];
        let center = self.view().center();
        let near = || {
            let far = |&node: &u32| (self.to_screen(bounds(&doc.page, node)).center() - center).hypot2();
            doc.page.children(NONE).filter(|&node| doc.page.nodes[node as usize].visible).min_by(|a, b| far(a).total_cmp(&far(b)))
        };
        let Some(board) = self.stage().or(doc.selection.first().copied().map(boards)).or(self.hover.map(boards)).or_else(near) else { return self.say("There is nothing to play yet") };
        let (guid, rect) = (doc.page.nodes[board as usize].guid, bounds(&doc.page, board));
        let (page, before) = (doc.page.guid, self.playing.map_or(self.camera(), |playing| playing.before));
        self.playing = Some(Playing { board: guid, page, before });
        (self.along, self.hover, self.hand) = (false, None, Instant::now());
        if let Some(doc) = self.doc_mut() {
            doc.selection.clear();
            doc.life.replay(&doc.page, board);
        }
        self.glide_to(self.fitted(rect, 4.0));
    }

    /// Leaves a board that plays at once: what comes next is about something else, and alone it
    /// has no controls to come back with.
    fn quit(&mut self) {
        if let Some(Playing { page, before, .. }) = self.playing.take() {
            self.glide = None;
            // When its page was removed another one is shown, with a view of its own.
            if self.doc().is_some_and(|doc| doc.page.guid == page) {
                self.set_camera(before);
            }
            self.refresh();
        }
    }

    fn rest(&mut self) {
        if let Some(Playing { before, .. }) = self.playing.take() {
            self.glide_to(before);
        }
    }

    fn here(&self) -> impl Iterator<Item = &Agent> {
        let page = self.doc().map(|doc| (doc.path.as_path(), doc.page.guid));
        self.crew.iter().filter(move |agent| page == Some((agent.file.as_path(), agent.page)))
    }

    /// Those on other pages of the design shown who work, or did and nobody saw it.
    pub fn elsewhere(&self) -> impl Iterator<Item = &Agent> {
        let page = self.doc().map(|doc| (doc.path.as_path(), doc.page.guid));
        self.crew.iter().filter(move |agent| page.is_some_and(|(path, page)| agent.file == path && agent.page != 0 && agent.page != page) && (agent.busy() || agent.unseen))
    }

    /// Notes what the person sees by now, and when work on other pages comes, ends and goes.
    fn notice(&mut self) {
        if let Some((path, page)) = self.active.map(|at| (&self.docs[at].path, self.docs[at].page.guid)) {
            self.crew.iter_mut().filter(|agent| agent.file == *path && agent.page == page).for_each(|agent| agent.unseen = false);
        }
        let now = self.elsewhere().map(Agent::busy).reduce(|a, b| a || b);
        if now != self.away.map(|(_, busy)| busy) {
            self.away = now.map(|busy| (self.away.map_or_else(Instant::now, |(since, _)| since), busy));
            self.refresh();
        }
    }

    /// Whether an edit is on its way in, or an agent on its way somewhere.
    fn coming(&self) -> bool {
        self.doc().is_some_and(|doc| doc.motion.is_some()) || self.here().any(Agent::moving)
    }

    /// Whether lights run around the work of someone on this page, or on a card of the start screen.
    fn lit(&self) -> bool {
        let carded = |agent: &Agent| self.cards.iter().any(|card| card.wanted.path == agent.file);
        !self.calm
            && match self.doc() {
                Some(_) => self.here().chain(self.elsewhere()).any(Agent::busy) || self.arriving().is_some(),
                None => self.crew.iter().any(|agent| agent.busy() && carded(agent)),
            }
    }

    /// Who is about to draw on the empty page shown, as far as anyone can tell.
    pub fn arriving(&self) -> Option<(usize, &Agent)> {
        let doc = self.doc().filter(|doc| doc.whole().is_none())?;
        self.crew.iter().enumerate().filter(|(_, agent)| agent.file == doc.path && agent.busy()).max_by_key(|(_, agent)| agent.seen)
    }

    /// The person takes the view, where there is something to look at.
    fn let_go(&mut self) {
        self.along &= self.doc().is_some_and(|doc| doc.whole().is_none());
    }

    /// The frames a second worth drawing: all there are for what the person moves and for edits,
    /// half for the lights alone.
    pub fn pace(&self) -> f32 {
        let moving = self.doc().is_some_and(|doc| doc.life.busy) || self.glide.is_some() || self.press.is_some() || self.hand.elapsed() < Duration::from_millis(400) || self.coming() || !self.carries.is_empty();
        if moving || !(self.alive || self.lit() || self.glows() || self.active.is_none()) { 120.0 } else { 60.0 }
    }

    /// What to tell the changes of: the files in tabs and, on the start screen, all it shows.
    pub fn watched(&self) -> impl Iterator<Item = &PathBuf> {
        let home = self.active.is_none();
        let cards = self.cards.iter().filter(move |_| home).map(|card| &card.wanted.path);
        self.docs.iter().map(|doc| &doc.path).chain(cards).chain(&self.list).chain(&self.links).chain(self.projects.iter().filter(move |_| home).map(|project| &project.dir))
    }

    /// When the toast or an agent on screen should go, for a window that otherwise sleeps.
    pub fn wake(&self) -> Option<Duration> {
        let toast = self.toast.as_ref().map(|(_, since)| self.stays().saturating_sub(since.elapsed()));
        let agents = self.crew.iter().map(|agent| agent.wake(crew::handed(&self.crew, agent)));
        let slides = self.talk.turned.map(|turned| Duration::from_secs_f32(talk::SLIDES).saturating_sub(turned.elapsed()));
        let ticks = self.talk.works().then(|| Duration::from_secs(1).saturating_sub(self.talk.ticked.elapsed()));
        agents.chain(toast).chain(slides).chain(ticks).min().map(|left| left + Duration::from_millis(10))
    }

    pub fn resized(&mut self, width: f64, height: f64, scale: f64) {
        let same = self.size == (width, height);
        (self.size, self.scale) = ((width, height), scale);
        self.refresh();
        // Whoever has not moved the view goes on seeing all of the page.
        if let Some(whole) = self.doc().filter(|doc| !same && self.along && doc.cameras[doc.at].is_some()).and_then(Doc::whole) {
            self.glide = None;
            self.set_camera(self.fitted(whole, 1.0));
        }
    }

    /// Opens a file in a tab, or keeps a folder as a workspace.
    pub fn open(&mut self, path: &Path) {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if path.is_dir() {
            return match home::add(&path) {
                Ok(name) => {
                    self.act(Action::Home);
                    self.say(format!("Workspace {name} added"));
                }
                Err(error) => self.fail(format!("Could not add it: {error}")),
            };
        }
        // It is theirs from here on.
        self.guests.retain(|guest| *guest != path);
        if let Some(at) = self.docs.iter().position(|doc| doc.path == path) {
            return self.show_tab(at);
        }
        self.closed.retain(|closed| *closed != path);
        if !path.exists() {
            self.crew.retain(|agent| agent.file != path);
            self.refresh();
            return self.fail(format!("{} is not on the disk any more", path.file_name().unwrap_or_default().to_string_lossy()));
        }
        match Doc::open(&path, &self.gpu) {
            Ok(doc) => {
                self.docs.push(doc);
                self.recall(self.docs.len() - 1);
                self.show_tab(self.docs.len() - 1);
            }
            Err(error) => self.fail(format!("Could not open it: {error}")),
        }
    }

    /// Hears again what was told of a file before it was open.
    fn recall(&mut self, at: usize) {
        let mut past = self.tail.as_ref().map(Tail::past).unwrap_or_default();
        past.retain(|event| event.file == self.docs[at].path && event.age() < crew::STAY);
        past.iter().for_each(|event| self.walk(at, event, crew::plan(Vec::new(), &event.layers, self.calm || event.age() >= RECENT)));
    }

    fn show_tab(&mut self, at: usize) {
        self.quit();
        self.active = Some(at);
        self.sit();
        self.sort_options();
        self.along = true;
        self.glide = None;
        self.hover = None;
        self.turn_to_work(at);
        self.first_view();
        self.sweep();
        self.relight();
        self.refresh();
    }

    /// Closes the tabs that agents opened for files that are gone, but for the one in view, and
    /// lets go of the agents of files that are neither open nor there.
    fn sweep(&mut self) {
        let leaves = |viewer: &Self, at: usize| viewer.active != Some(at) && viewer.docs[at].gone && viewer.guests.contains(&viewer.docs[at].path);
        while let Some(at) = (0..self.docs.len()).find(|&at| leaves(self, at)) {
            self.close(at);
            self.closed.pop();
            self.refresh();
        }
        let (docs, before) = (&self.docs, self.crew.len());
        self.guests.retain(|guest| docs.iter().any(|doc| doc.path == *guest));
        self.crew.retain(|agent| docs.iter().any(|doc| doc.path == agent.file) || agent.file.exists());
        if self.crew.len() != before {
            self.refresh();
        }
    }

    fn first_view(&mut self) {
        let Some(doc) = self.doc() else { return };
        if doc.cameras[doc.at].is_none()
            && let Some(whole) = doc.whole()
        {
            let camera = self.fitted(whole, 1.0);
            self.set_camera(camera);
        }
    }

    pub fn select(&mut self, node: Option<u32>) {
        if let Some(doc) = self.doc_mut() {
            doc.selection = node.into_iter().collect();
            self.refresh();
        }
    }

    /// Picks one more, or no longer.
    fn toggle(&mut self, node: u32) {
        if let Some(doc) = self.doc_mut() {
            match doc.selection.iter().position(|&known| known == node) {
                Some(at) => _ = doc.selection.remove(at),
                None => doc.selection.push(node),
            }
            self.refresh();
        }
    }

    /// The box being drawn, on screen.
    pub fn marquee(&self) -> Option<Rect> {
        self.press.as_ref().filter(|press| press.moved && !press.pan && !press.grabs).map(|press| Rect::from_points(press.from, press.last))
    }

    pub fn act(&mut self, action: Action) {
        self.refresh();
        if !matches!(action, Action::PaletteRow(_) | Action::Nothing) {
            self.palette = None;
        }
        // Of a board that plays only it and the view of it are there to act on.
        if !matches!(action, Action::Nothing | Action::Play | Action::Rest | Action::ZoomIn | Action::ZoomOut | Action::ZoomFull) {
            self.quit();
        }
        match action {
            Action::Nothing => {}
            Action::Home => {
                self.active = None;
                self.drift.rest();
                self.look();
            }
            Action::Tab(at) => self.show_tab(at),
            Action::CloseTab(at) => self.close(at),
            Action::Ask => self.ask = true,
            Action::Open(path) => self.open(&path),
            Action::Page(page) => {
                self.show_page(page);
                self.first_view();
            }
            Action::Work(page) => {
                self.show_page(page);
                self.first_view();
                self.along = true;
                if let Some(to) = self.near().or_else(|| Some(self.fitted(self.doc()?.whole()?, 1.0))) {
                    self.glide_to(to);
                }
            }
            Action::Layer(node) => self.select(Some(node)),
            Action::Reveal(guid) => self.reveal(guid),
            Action::Find(scope) => {
                // The search hears the space bar let go, not the page.
                self.space = false;
                self.palette = Some(Palette::new(self, scope));
            }
            Action::PaletteRow(row) => {
                if let Some(palette) = &mut self.palette {
                    palette.at = row;
                }
                self.choose();
            }
            Action::CopyImage => self.copy_image(),
            Action::CopyReference => self.copy_reference(),
            Action::CopyCode => self.copy_code(),
            Action::CopyPrompt => {
                self.clip = self.doc().map(|doc| Clip::Text(prompt(&doc.path)));
                self.say(COPIED);
            }
            Action::Workspace(name) => match home::create(&name) {
                Ok(file) => {
                    self.open(&file);
                    self.look();
                    self.say(format!("Workspace {name} is ready for your agent"));
                }
                Err(error) => self.fail(error),
            },
            Action::Canvas(dir) => {
                let dir = dir.or_else(|| Some(self.doc()?.path.parent()?.to_path_buf()));
                match home::canvas(dir.as_deref()) {
                    Ok(file) => {
                        self.open(&file);
                        self.look();
                        let (name, dir) = (file.file_name().unwrap_or_default().to_string_lossy(), file.parent().map(home::short).unwrap_or_default());
                        self.say(format!("{name} is new in {dir}"));
                    }
                    Err(error) => self.fail(format!("Could not make a canvas: {error}")),
                }
            }
            Action::ZoomIn => self.zoom_step(1.5),
            Action::ZoomOut => self.zoom_step(1.0 / 1.5),
            Action::ZoomFull => self.zoom_step(1.0 / self.camera().zoom),
            Action::SelectAll => {
                if let Some(doc) = self.doc_mut() {
                    doc.selection = doc.page.children(NONE).filter(|&node| doc.page.nodes[node as usize].visible).collect();
                }
            }
            Action::Export if self.doc().is_some_and(|doc| !doc.selection.is_empty()) => self.ask_folder = true,
            Action::Push => self.errand(Errand::Push),
            Action::Share => self.errand(Errand::Share),
            Action::Paste => self.ask_paste = true,
            Action::Undo => self.undo(),
            Action::Play => self.play(),
            Action::Rest => self.rest(),
            Action::Highlight => self.highlight(),
            Action::Highlighted => self.meet_lights(),
            Action::ClearHighlights => self.darken(),
            Action::Variants => self.show_options(),
            Action::Variant(group, choice) => self.pick_option(group, choice),
            Action::Talk(say) => self.say_so(say),
            Action::Export => self.say("Click a screen first; ⇧ click or drag a box for several"),
            Action::Agent(at) => self.meet(at),
            Action::Follow => {
                self.along = !self.along;
                if let (true, Some(at)) = (self.along, self.active) {
                    self.turn_to_work(at);
                    if let Some(rect) = self.doc().and_then(Doc::whole) {
                        self.glide_to(self.fitted(rect, 1.0));
                    }
                }
            }
            Action::ZoomFit => {
                self.along = true;
                if let Some(rect) = self.doc().and_then(Doc::whole) {
                    self.glide_to(self.fitted(rect, 1.0));
                }
            }
            Action::ZoomSelection => {
                if let Some(rect) = self.doc().and_then(Doc::selected) {
                    self.glide_to(self.fitted(rect, 4.0));
                }
            }
        }
    }

    fn errand(&mut self, errand: Errand) {
        if let (Some(online), Some(at)) = (&mut self.online, self.active) {
            online.send(&self.docs[at].path, errand);
        }
    }

    /// Hears how the designs stand online, and what came of the errands there.
    fn stand(&mut self) {
        let Some(online) = &mut self.online else { return };
        let (changed, back) = online.look(self.docs.iter().map(|doc| &doc.path));
        if changed {
            self.refresh();
        }
        for back in back {
            match (back.said, back.errand) {
                (Err(error), _) => self.fail(error.lines().next().unwrap_or("It could not be sent: try again").to_owned()),
                (Ok(_), Errand::Quiet) => {}
                (Ok(address), errand) => {
                    self.clip = Some(Clip::Text(address));
                    self.say(if errand == Errand::Share { "Link copied: anyone who has it can look" } else { "Online. Its address is copied" });
                }
            }
        }
    }

    /// Sends what the person changed here in a design that is live.
    pub fn changed_here(&mut self, path: &Path) {
        if let Some(online) = self.online.as_mut().filter(|online| online.link(path).is_some_and(|link| link.live)) {
            online.send(path, Errand::Quiet);
        }
    }

    fn close(&mut self, at: usize) {
        self.closed.push(self.docs.remove(at).path);
        self.hover = None;
        if self.active == Some(at) {
            // It was on its way over the design that goes, not over the one shown next.
            self.glide = None;
        }
        self.active = match self.active {
            _ if self.docs.is_empty() => None,
            Some(active) if active > at || active == self.docs.len() => Some(active - 1),
            active => active,
        };
        self.sit();
        self.sort_options();
        self.first_view();
    }

    fn show_page(&mut self, page: usize) {
        let Some(at) = self.active else { return };
        self.quit();
        (self.glide, self.hover, self.press) = (None, None, None);
        self.mark_hits.clear();
        if let Err(error) = self.docs[at].show_page(page, &self.gpu) {
            self.fail(error.to_string());
        }
        self.sort_options();
        self.relight();
        self.place();
    }

    fn reveal(&mut self, guid: u64) {
        let Some(at) = self.active else { return };
        let Some(page) = self.docs[at].page_of(guid) else { return self.say("That layer is not on a page of this file") };
        if page != self.docs[at].at {
            self.show_page(page);
        }
        let doc = &self.docs[at];
        let Some(node) = doc.place(guid) else { return };
        let camera = self.fitted(bounds(&doc.page, node), 1.0);
        if doc.cameras[page].is_none() {
            self.set_camera(camera);
        } else {
            self.glide_to(camera);
        }
        self.select(Some(node));
    }

    /// Copies what is picked as one picture: several layers as they lie on the page.
    fn copy_image(&mut self) {
        let Some(doc) = self.doc() else { return };
        let what = match doc.selection[..] {
            [] => return self.say("Click a screen or a component first"),
            [node] => doc.page.nodes[node as usize].name.clone(),
            _ => format!("{} layers", doc.selection.len()),
        };
        let drawn = Sheet::new(&self.gpu, &doc.file, &doc.page, &doc.selection).and_then(|sheet| sheet.only(&doc.selection, COPY_SCALE));
        let png = drawn.and_then(|mut pixels| crate::images::png(&mut pixels).ok_or_else(|| "ImageIO refused it".into()));
        match png {
            Ok(png) => {
                self.clip = Some(Clip::Png(png));
                self.say(format!("Copied {what} as PNG"));
            }
            Err(error) => self.fail(format!("Could not copy it: {error}")),
        }
    }

    /// Copies what is picked as React components with Tailwind classes.
    fn copy_code(&mut self) {
        let Some(doc) = self.doc() else { return };
        if doc.selection.is_empty() {
            return self.say("Click a screen or a component first");
        }
        match doc.code() {
            Ok(code) => {
                self.say(format!("Copied {} lines of React with Tailwind", code.lines().count()));
                self.clip = Some(Clip::Text(code));
            }
            Err(error) => self.fail(format!("Could not turn it into code: {error}")),
        }
    }

    /// Copies what an agent needs to find each layer: its name, id and file.
    fn copy_reference(&mut self) {
        let Some(doc) = self.doc() else { return };
        let text = doc.selection.iter().map(|&node| doc.reference(node)).collect::<Vec<_>>().join("\n");
        match doc.selection.len() {
            0 => return self.say("Click a screen or a component first"),
            1 => self.say(format!("Copied {text}")),
            count => self.say(format!("Copied {count} references")),
        }
        self.clip = Some(Clip::Text(text));
    }

    /// Saves a picture of each layer picked in a folder. One already there is not replaced.
    pub fn export(&mut self, folder: &Path) {
        let Some(doc) = self.doc() else { return };
        let done = Sheet::new(&self.gpu, &doc.file, &doc.page, &doc.selection).and_then(|sheet| {
            let mut made = Vec::new();
            for &node in &doc.selection {
                let name = doc.page.nodes[node as usize].name.replace(['/', ':'], "-");
                let name = if name.trim_matches([' ', '.']).is_empty() { "Layer" } else { name.trim().trim_start_matches('.') };
                let name: String = name.chars().take(100).collect();
                let names = std::iter::once(format!("{name}.png")).chain((2..).map(|number| format!("{name} {number}.png")));
                // Made at once, so the disk itself says which names it takes for the same.
                let to = names.map(|name| folder.join(name)).find_map(|to| match std::fs::File::create_new(&to) {
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                    made => Some(made.map(|_| to)),
                });
                let to = to.ok_or("no name is free")?.map_err(|error| error.to_string())?;
                made.push((node, to));
            }
            // Drawing takes little; packing the pictures is what is worth sharing out. A few at a
            // time, as each takes megabytes until it is packed.
            let threads = std::thread::available_parallelism().map_or(4, usize::from);
            let done = made.chunks(threads).try_for_each(|few| {
                std::thread::scope(|scope| {
                    let mut work = Vec::new();
                    for (node, to) in few {
                        let mut pixels = sheet.only(&[*node], COPY_SCALE)?;
                        work.push(scope.spawn(move || shot::write(&mut pixels, to)));
                    }
                    work.into_iter().try_for_each(|work| work.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                })
            });
            if done.is_err() {
                // Only a name was taken for those.
                let empty = |to: &&PathBuf| std::fs::metadata(to).is_ok_and(|file| file.len() == 0);
                made.iter().map(|(_, to)| to).filter(empty).for_each(|to| _ = std::fs::remove_file(to));
            }
            done
        });
        let name = folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
        match (done, doc.selection.len()) {
            (Ok(()), 1) => self.say(format!("Exported 1 PNG to {name}")),
            (Ok(()), count) => self.say(format!("Exported {count} PNGs to {name}")),
            (Err(error), _) => self.fail(format!("Could not export: {error}")),
        }
    }

    /// Looks for the designs of the start screen again, away from the frame where there is a reader.
    fn look(&mut self) {
        self.asked = true;
        match &mut self.reader {
            Some(reader) => reader.look(),
            None => (self.projects, self.looked) = (home::projects(), true),
        }
        self.refresh();
    }

    /// Takes in what other programs wrote. What was picked and in view stays so.
    pub fn follow(&mut self) {
        self.receive();
        self.listen();
        self.stand();
        self.reread();
        let mut events = self.tail.as_mut().map(Tail::news).unwrap_or_default();
        // What was told before the window opened counts for who is where, while it is recent.
        events.retain(|event| event.age() < crew::STAY);
        // Nobody asked to see what is made to be thrown away.
        events.retain(|event| self.docs.iter().any(|doc| doc.path == event.file) || !self.scratch.iter().any(|folder| event.file.starts_with(folder)));
        // What a look found is no reason for another.
        if let Some(projects) = self.reader.as_mut().and_then(Reader::projects) {
            (self.projects, self.looked) = (projects, true);
            self.refresh();
        } else if self.active.is_none() || !self.asked {
            self.look();
        }
        events.iter().filter(|event| event.age() < RECENT).for_each(|event| self.welcome(&event.file));
        self.told.extend(events);
        let mut done = self.reader.as_mut().map(Reader::take).unwrap_or_default();
        for at in 0..self.docs.len() {
            let (path, page) = (self.docs[at].path.clone(), self.docs[at].page.guid);
            let mut fresh = done.iter().position(|done| done.path == path).map(|at| done.swap_remove(at));
            if self.docs[at].gone == path.exists() {
                self.docs[at].gone ^= true;
                self.refresh();
            }
            if self.docs[at].gone {
                // Nobody works on what is not there.
                self.crew.retain(|agent| agent.file != path);
                self.told.retain(|event| event.file != path);
                continue;
            }
            if self.waits(at) {
                continue;
            }
            if fresh.is_none() && self.docs[at].file.changed_on_disk() {
                match &mut self.reader {
                    Some(reader) => reader.ask(&path, page),
                    None => fresh = Some(Done { since: live::now(), read: Read::new(&path, Some(page)), path: path.clone() }),
                }
            }
            // What agents tell waits for the version it is about.
            if self.reader.as_ref().is_some_and(|reader| reader.busy(&path)) {
                continue;
            }
            if let Some(done) = &mut fresh
                && done.read.as_ref().is_ok_and(|read| read.is_last())
            {
                // There is no later version, so all that was told is about this one.
                done.since = u64::MAX;
            }
            let failed = fresh.as_ref().is_some_and(|fresh| fresh.read.is_err());
            self.take_in(at, fresh);
            if failed || self.reader.is_none() {
                continue;
            }
            if self.docs[at].file.changed_on_disk() {
                // It changed again while it was read.
                self.reader.as_mut().into_iter().for_each(|reader| reader.ask(&path, page));
            } else if self.told.iter().any(|event| event.file == path) {
                // Told while it was read, of the version that is here now.
                self.take_in(at, None);
            }
        }
        // Files that are not open are heard of again when they are. Until then their cards say who
        // works on them.
        let open = |file: &Path| self.docs.iter().any(|doc| doc.path == file);
        let (told, away): (Vec<Event>, Vec<Event>) = std::mem::take(&mut self.told).into_iter().partition(|event| open(&event.file));
        self.told = told;
        for event in away.iter().filter(|event| event.file.exists()) {
            crew::find(&mut self.crew, event, Point::ZERO).hear(event);
            self.refresh();
        }
        if !std::mem::replace(&mut self.heard, true)
            && let Some(at) = self.active
        {
            self.turn_to_work(at);
        }
        // A page that was empty until now has had no view.
        self.first_view();
        self.settle_down();
        self.sweep();
    }

    /// Shows a new version of a file, if there is one, and what was told about it.
    fn take_in(&mut self, at: usize, fresh: Option<Done>) {
        let since = fresh.as_ref().map(|fresh| fresh.since);
        let path = &self.docs[at].path;
        let mine = |event: &Event| event.file == *path && since.is_none_or(|since| event.when <= since);
        let (told, later): (Vec<Event>, Vec<Event>) = std::mem::take(&mut self.told).into_iter().partition(mine);
        self.told = later;
        let plans = self.plans(&told);
        let mut starts: HashMap<u64, f32> = HashMap::new();
        let mut reach = |(layer, start): (u64, f32)| _ = starts.entry(layer).and_modify(|known: &mut f32| *known = known.min(start)).or_insert(start);
        plans.iter().flatten().copied().for_each(&mut reach);
        let news = !starts.is_empty();
        // What others are still drawing goes on as it was.
        let mut coming = starts.clone();
        for (layer, start) in self.crew.iter().filter(|agent| agent.file == self.docs[at].path).flat_map(Agent::pending) {
            coming.entry(layer).or_insert(start);
        }
        let active = self.active == Some(at);
        if let Some(fresh) = fresh {
            if active {
                self.hover = None;
            }
            // What nobody sees need not move.
            let moves = (active && !self.calm && !(told.is_empty() && self.brings(&self.docs[at].path))).then_some(&coming);
            // They name the layers of the version before.
            self.mark_hits.clear();
            match fresh.read.and_then(|read| self.docs[at].accept(read, &self.gpu, moves)) {
                Ok(()) => {
                    // The trouble with the version before is over.
                    self.toast.take_if(|(text, _)| text.starts_with(UNREAD));
                    self.refresh();
                }
                Err(error) => self.fail(format!("{UNREAD}: {error}")),
            }
        }
        if active && self.along && news {
            self.turn_to(at, &told, &starts);
        }
        told.iter().zip(plans).for_each(|(event, plan)| self.walk(at, event, plan));
        self.settle(at);
        if active && self.playing.is_some() && self.stage().is_none() {
            // The board that played is gone.
            self.quit();
        }
        if active {
            self.sort_options();
            self.option_landed();
            self.relight();
        }
        if active && self.along && !told.is_empty() {
            // One may have come to an area on another page, with nothing drawn yet.
            let given = told.iter().any(|event| event.area.is_some());
            if !self.here().any(|agent| agent.busy() && (agent.area.is_some() || !given)) {
                self.turn_to_work(at);
            }
            self.go_along(at);
        }
        self.place();
    }

    /// When each agent gets to the layers of what it told, one after what is left of the other.
    fn plans(&self, told: &[Event]) -> Vec<Plan> {
        let mut made: Vec<Plan> = Vec::with_capacity(told.len());
        for (at, event) in told.iter().enumerate() {
            if event.layers.is_empty() || event.age() >= RECENT {
                made.push(Vec::new());
                continue;
            }
            let same = |other: &Event| other.file == event.file && other.area == event.area && (event.area.is_some() || other.who == event.who);
            let before = (0..at).rev().find(|&other| same(&told[other]) && !made[other].is_empty()).map(|other| made[other].clone());
            let left = before.unwrap_or_else(|| self.crew.iter().find(|agent| agent.is(event)).map(Agent::left_over).unwrap_or_default());
            made.push(crew::plan(left, &event.layers, self.calm));
        }
        made
    }

    /// Lets go of the agents whose page or area went away, and of the places that did.
    fn settle(&mut self, at: usize) {
        let (doc, before) = (&self.docs[at], self.crew.len());
        self.crew.retain(|agent| agent.file != doc.path || doc.holds(agent.page, agent.area.as_deref()));
        let mut changed = self.crew.len() != before;
        for agent in self.crew.iter_mut().filter(|agent| agent.file == doc.path) {
            if agent.board.is_some_and(|board| doc.page_of(board).is_none()) {
                changed = true;
                // It has none until its next edit.
                (agent.board, agent.placed) = (None, 0);
                agent.title.clear();
            }
        }
        if changed {
            self.refresh();
        }
    }

    /// Opens a design an agent has begun on: in front of the start screen, else in a tab behind.
    fn welcome(&mut self, path: &Path) {
        if self.docs.iter().any(|doc| doc.path == path) || self.closed.iter().any(|closed| closed == path) {
            return;
        }
        if !path.exists() {
            return;
        }
        if self.docs.len() >= 12 {
            // Said once: it can be opened like any other.
            self.closed.push(path.to_path_buf());
            return self.say(format!("An agent works on {} too: close a tab, then ⌘K finds it", path.file_name().unwrap_or_default().to_string_lossy()));
        }
        let Ok(doc) = Doc::open(path, &self.gpu) else { return };
        self.guests.push(path.to_path_buf());
        self.docs.push(doc);
        self.recall(self.docs.len() - 1);
        if self.active.is_none() && self.palette.is_none() {
            let at = self.docs.len() - 1;
            self.show_tab(at);
            let coming: HashMap<u64, f32> = self.crew.iter().filter(|agent| agent.file == path).flat_map(Agent::pending).collect();
            if !self.calm && !coming.is_empty() {
                self.docs[at].enter(&coming);
            }
        }
        self.refresh();
    }

    /// Turns to the page with the latest work on it, if there is any.
    fn turn_to_work(&mut self, at: usize) {
        let doc = &self.docs[at];
        let latest = self.crew.iter().filter(|agent| agent.file == doc.path && agent.page != 0).max_by_key(|agent| agent.seen);
        let page = latest.and_then(|agent| (0..doc.cameras.len()).find(|&page| doc.page_guid(page) == Some(agent.page)));
        if let Some(page) = page.filter(|&page| page != doc.at) {
            self.show_page(page);
            self.first_view();
        }
    }

    /// Turns to the page being worked on, unless somebody works on the one shown.
    fn turn_to(&mut self, at: usize, told: &[Event], starts: &HashMap<u64, f32>) {
        let doc = &self.docs[at];
        // Whoever gives out areas is done where it was.
        let given = told.iter().any(|event| event.area.is_some());
        let stays = |agent: &Agent| agent.age() < 6.0 && (agent.area.is_some() || !given) && !told.iter().any(|event| agent.is(event));
        let busy = |agent: &Agent| agent.file == doc.path && agent.page == doc.page.guid && stays(agent);
        let mut pages: HashMap<usize, usize> = HashMap::new();
        for page in starts.keys().filter_map(|&layer| doc.page_of(layer)) {
            *pages.entry(page).or_default() += 1;
        }
        let Some((&page, _)) = pages.iter().max_by_key(|&(&page, &count)| (count, std::cmp::Reverse(page))) else { return };
        if pages.contains_key(&doc.at) || self.crew.iter().any(busy) {
            return;
        }
        self.show_page(page);
        self.first_view();
        if !self.calm {
            self.docs[at].enter(starts);
        }
        self.refresh();
    }

    /// Sends an agent's cursor over the layers of its edit, by its plan.
    fn walk(&mut self, at: usize, event: &Event, plan: Plan) {
        let doc = &self.docs[at];
        let view = self.view().center();
        let start = if self.active == Some(at) { self.to_page(view.x, view.y) } else { Point::ZERO };
        let find = |guid: u64| doc.place(guid);
        let area = event.area.as_deref().and_then(select::parse_id);
        let area_node = area.and_then(find);
        // That one is done is worth telling too, whoever drew it.
        let tells = event.age() < RECENT && (!event.layers.is_empty() || event.state == live::State::Done);
        if event.layers.is_empty()
            && let Some(agent) = self.crew.iter_mut().find(|agent| agent.is(event) && agent.building())
        {
            // It has a word to say while its hand is still at it.
            agent.hear(event);
            agent.unseen |= tells;
            return self.refresh();
        }
        let touched = if plan.is_empty() { crew::plan(plan, &event.layers, true) } else { plan };
        // On a layer, near its end: where a hand that draws it would let go.
        let on = |node: u32| {
            let rect = bounds(&doc.page, node);
            Point::new(rect.x0 + rect.width() * 0.72, rect.y0 + rect.height() * 0.62)
        };
        let mut stops: Vec<(f32, Point)> = touched.iter().filter_map(|&(layer, start)| Some((start, on(find(layer)?)))).collect();
        if stops.is_empty() && event.layers.is_empty() {
            // It came to read: it waits at the head of its area.
            stops.extend(area_node.map(|node| (0.5, head(bounds(&doc.page, node)))));
        }
        // It may be on a page that is not on screen.
        let board = area.or_else(|| touched.iter().rev().find_map(|(layer, _)| doc.board_of(*layer)));
        let title = board.and_then(|board| doc.name(board));
        let part = touched.last().and_then(|(layer, _)| doc.component_of(*layer)).map(str::to_owned);
        // What is left of its last edit may be on another page than this one.
        let told = event.layers.iter().filter_map(|id| select::parse_id(select::holder(id)));
        let page = area.into_iter().chain(told).chain(touched.iter().map(|(layer, _)| *layer)).find_map(|layer| doc.page_of(layer)).and_then(|page| doc.page_guid(page));
        let here = doc.page.guid;
        if event.area.is_none() {
            // Someone who keeps to no area took over one that nobody works on.
            self.crew.retain(|agent| agent.area.is_none() || agent.works() || agent.board != board || agent.file != event.file);
        }
        let agent = crew::find(&mut self.crew, event, start);
        if board.is_some() {
            (agent.board, agent.title) = (board, title.unwrap_or_default());
        }
        agent.hear(event);
        agent.page = page.unwrap_or(if agent.page == 0 { here } else { agent.page });
        if !event.layers.is_empty() {
            agent.part = part;
        }
        agent.unseen |= tells;
        if event.age() < RECENT {
            agent.touched = touched;
        }
        if !stops.is_empty() {
            agent.placed = here;
        }
        agent.go(stops, self.calm);
        self.refresh();
    }

    /// Puts the cursors that came to this page while another was shown at the head of their boards.
    fn place(&mut self) {
        let Some(doc) = self.active.map(|at| &self.docs[at]) else { return };
        let here = doc.page.guid;
        for agent in self.crew.iter_mut().filter(|agent| agent.file == doc.path && agent.page == here && agent.placed != here) {
            if let Some(node) = agent.board.and_then(|board| doc.place(board)) {
                agent.go([(0.0, head(bounds(&doc.page, node)))], true);
                agent.touched.clear();
                agent.placed = here;
            }
        }
    }

    /// The view on the boards of a large edit, while one agent alone draws it.
    fn near(&self) -> Option<Camera> {
        let doc = self.doc()?;
        let mut busy = self.here().filter(|agent| agent.busy());
        let (Some(agent), None) = (busy.next(), busy.next()) else { return None };
        agent.touched.last().filter(|(_, last)| *last > 1.0 && agent.building())?;
        doc.cameras[doc.at]?;
        let boards: std::collections::BTreeSet<u64> = agent.touched.iter().filter_map(|(layer, _)| doc.board_of(*layer)).collect();
        let work = boards.into_iter().filter_map(|board| doc.place(board)).map(|node| bounds(&doc.page, node)).reduce(|a, b| a.union(b))?;
        Some(self.fitted(work, 1.0))
    }

    /// Keeps the work in view: close to what is being drawn when that takes a while and nobody
    /// else is at work, else the whole page once something of it falls outside.
    fn go_along(&mut self, at: usize) {
        if let Some(to) = self.near() {
            let goal = self.glide.map_or_else(|| self.camera(), |(_, to, ..)| to);
            if (goal.x - to.x).abs().max((goal.y - to.y).abs()) > 4.0 || (goal.zoom / to.zoom).ln().abs() > 0.01 {
                self.glide_in(to, FOLLOW);
            }
            self.close_up = true;
            return;
        }
        let doc = &self.docs[at];
        let (Some(whole), Some(_)) = (doc.whole(), doc.cameras[doc.at]) else { return };
        let mine = |agent: &&Agent| agent.file == doc.path && agent.page == doc.page.guid;
        let touched = self.crew.iter().filter(mine).flat_map(|agent| agent.touched.iter());
        let nodes = touched.filter_map(|(layer, _)| doc.place(*layer));
        let Some(work) = nodes.map(|node| bounds(&doc.page, node)).reduce(|a, b| a.union(b)) else { return };
        let (shown, view) = (self.to_screen(work), self.clear());
        let inside = shown.x0 >= view.x0 && shown.y0 >= view.y0 && shown.x1 <= view.x1 && shown.y1 <= view.y1;
        if !inside {
            self.close_up = false;
            self.glide_in(self.fitted(whole, 1.0), FOLLOW);
        }
    }

    /// Shows what an agent works on.
    fn meet(&mut self, at: usize) {
        let Some(agent) = self.crew.get(at) else { return };
        let (page, spot) = (agent.page, agent.at());
        let area = agent.board;
        let Some(tab) = self.docs.iter().position(|doc| doc.path == agent.file) else {
            let file = agent.file.clone();
            return self.open(&file);
        };
        if self.active != Some(tab) {
            self.show_tab(tab);
        }
        let index = &self.docs[tab].file.doc.index;
        if let Some(page) = index.pages.iter().position(|&record| index.records[record].guid == page).filter(|page| *page != self.docs[tab].at) {
            self.show_page(page);
            self.first_view();
        }
        let doc = &self.docs[tab];
        let node = area.and_then(|area| doc.place(area));
        let rect = node.map_or_else(|| Rect::from_center_size(spot, (900.0, 600.0)), |node| bounds(&doc.page, node));
        let camera = self.fitted(rect, 1.0);
        self.along = false;
        self.glide_to(camera);
    }

    fn zoom_step(&mut self, factor: f64) {
        self.let_go();
        let center = self.view().center();
        let camera = self.glide.map_or_else(|| self.camera(), |(_, to, ..)| to);
        self.glide_to(zoomed(camera, factor, center.x, center.y));
    }

    /// Where the search field's text goes.
    pub fn palette_input(&self) -> Box4 {
        let x = ((self.size.0 as f32 - 580.0) / 2.0).round();
        [x + 48.0, 103.0, x + 560.0, 125.0]
    }

    /// Does what the chosen row of the search says.
    fn choose(&mut self) {
        self.refresh();
        if let Some(action) = self.palette.take().and_then(Palette::chosen) {
            self.act(action);
        }
    }

    /// The search field's text changed.
    pub fn typed(&mut self, value: &str) {
        if let Some(palette) = &mut self.palette {
            palette.filter(value);
            self.refresh();
        }
    }

    /// The place in it where the next letter goes did.
    pub fn typing_at(&mut self, letter: usize) {
        if let Some(palette) = self.palette.as_mut().filter(|palette| palette.at_letter != letter) {
            palette.at_letter = letter;
            self.refresh();
        }
    }

    pub fn panning(&self) -> bool {
        self.space || self.press.as_ref().is_some_and(|press| press.pan)
    }

    /// Whether the pointer is over something a click acts on.
    pub fn pointing(&self) -> bool {
        self.hover.is_some() || hit(&self.hits, self.mouse).is_some() || hit(&self.mark_hits, self.mouse).is_some()
    }

    /// Two fingers on the trackpad, or a wheel.
    pub fn wheel(&mut self, dx: f64, dy: f64, zoom: bool) {
        if self.palette.is_some() {
            return;
        }
        if self.over_panel(self.mouse.0, self.mouse.1) {
            return self.talk_wheel(dy);
        }
        if self.active.is_none() {
            self.scroll = (self.scroll - dy).max(0.0);
            return self.refresh();
        }
        if zoom {
            return self.pinch((dy * 0.01).exp());
        }
        self.glide = None;
        self.let_go();
        let camera = self.camera();
        self.set_camera(Camera { x: camera.x + dx, y: camera.y + dy, ..camera });
    }

    pub fn pinch(&mut self, factor: f64) {
        if self.palette.is_some() || self.active.is_none() || self.over_panel(self.mouse.0, self.mouse.1) {
            return;
        }
        self.glide = None;
        self.let_go();
        let (x, y) = self.mouse;
        self.set_camera(zoomed(self.camera(), factor, x, y));
    }

    pub fn mouse_down(&mut self, x: f64, y: f64, clicks: isize, mods: Mods) {
        self.mouse = (x, y);
        self.glide = None;
        // What is written stays there; the keys come back to the canvas.
        self.talk.typing &= self.over_panel(x, y);
        let over = |hits: &[(Box4, Action)]| hit(hits, (x, y)).map(|at| hits[at].1.clone());
        // The search covers the page, so nothing on the page answers while it is open.
        let marks = if self.palette.is_none() { over(&self.mark_hits) } else { None };
        let panel = over(&self.hits);
        if let (true, None, Some(Action::Layer(node))) = (mods.shift, &panel, &marks) {
            return self.toggle(*node);
        }
        // The name of a layer that is picked is a handle of it.
        let name = match (&panel, &marks) {
            (None, Some(Action::Layer(node))) if !self.space && self.doc().is_some_and(|doc| doc.selection.contains(node)) => Some(*node),
            _ => None,
        };
        if let Some(action) = panel.or(marks.filter(|_| !self.space && name.is_none())) {
            return self.act(action);
        }
        if self.palette.take().is_some() {
            return self.refresh();
        }
        if self.active.is_some() {
            let from = Point::new(x, y);
            self.stale = true;
            let kept = self.doc().filter(|_| mods.shift).map(Doc::targets);
            let grabs = !self.space && !mods.shift && self.playing.is_none() && (name.is_some() || self.grabs(self.to_page(x, y)));
            self.press = Some(Press { from, last: from, clicks, moved: false, pan: self.space, grabs, name, kept });
        }
    }

    pub fn mouse_moved(&mut self, x: f64, y: f64) {
        self.hand = Instant::now();
        // The lights that rested run again.
        self.stale |= !self.lights.is_empty() || self.playing.is_some() || self.doc().is_some_and(|doc| !doc.life.is_empty());
        let before = std::mem::replace(&mut self.mouse, (x, y));
        let over = hit(&self.hits, (x, y));
        if over != hit(&self.hits, before) {
            self.refresh();
        }
        if hit(&self.mark_hits, (x, y)) != hit(&self.mark_hits, before) {
            self.stale = true;
        }
        let free = over.is_none() && self.palette.is_none() && self.view().contains((x, y));
        let label = hit(&self.mark_hits, (x, y)).map(|at| &self.mark_hits[at].1);
        let hover = match label {
            _ if !free || self.playing.is_some() => None,
            Some(Action::Layer(node)) => Some(*node),
            Some(_) => None,
            None => self.doc().and_then(|doc| doc.pick(self.to_page(x, y), false)),
        };
        if hover != self.hover {
            (self.hover, self.stale) = (hover, true);
        }
    }

    /// The pointer left the window: nothing in it is under it any more.
    pub fn mouse_left(&mut self) {
        if self.press.is_none() {
            self.mouse_moved(-1.0, -1.0);
        }
    }

    /// The keyboard went to another program, which hears of the space bar let go.
    pub fn keys_left(&mut self) {
        self.space = false;
    }

    pub fn mouse_dragged(&mut self, x: f64, y: f64) {
        self.mouse = (x, y);
        let camera = self.camera();
        let Some(press) = &mut self.press else { return };
        let to = Point::new(x, y);
        if self.playing.is_some() && !press.pan {
            self.stale = true;
            return;
        }
        let first = !press.moved;
        press.moved |= (to - press.from).hypot() > 3.0;
        if !press.moved {
            return;
        }
        if press.grabs {
            press.last = to;
            let by = (to - press.from) / camera.zoom;
            return self.haul(by, first);
        }
        let by = to - std::mem::replace(&mut press.last, to);
        if press.pan {
            self.let_go();
            return self.set_camera(Camera { x: camera.x + by.x, y: camera.y + by.y, ..camera });
        }
        let (from, kept) = (press.from, press.kept.clone().unwrap_or_default());
        let (from, to) = (self.to_page(from.x, from.y), self.to_page(to.x, to.y));
        if let Some(doc) = self.doc_mut() {
            let mut picked = doc.found(&kept);
            let boxed = doc.boxed(from, Rect::from_points(from, to));
            picked.extend(boxed.into_iter().filter(|node| !picked.contains(node)).collect::<Vec<_>>());
            doc.selection = picked;
        }
        (self.hover, self.stale) = (None, true);
    }

    pub fn mouse_up(&mut self) {
        self.stale = true;
        self.set_down(true);
        let Some(press) = self.press.take().filter(|press| !press.moved && !press.pan && self.playing.is_none()) else { return };
        let deeper = press.clicks > 1;
        if let Some(node) = press.name {
            return self.act(Action::Layer(node));
        }
        let point = self.to_page(press.from.x, press.from.y);
        let Some(doc) = self.doc() else { return };
        let picked = doc.pick(point, deeper);
        // A second click where there is nothing further in brings the layer close.
        if let (Some(node), Some(_)) = (picked, &press.kept) {
            return self.toggle(node);
        }
        if press.kept.is_some() {
            return;
        }
        if deeper && picked.is_some_and(|node| doc.selection == [node]) {
            return self.act(Action::ZoomSelection);
        }
        self.select(picked);
    }

    /// Whether the key did something.
    pub fn key(&mut self, key: Key, mods: Mods) -> bool {
        if let Some(palette) = &mut self.palette {
            match key {
                Key::Up | Key::Down => palette.step(key == Key::Down),
                Key::Enter => self.choose(),
                Key::Escape => self.palette = None,
                // What opens it closes it, and ⌘W closes what is in front.
                Key::Char('k' | 'K' | 'p' | 'P' | 'f' | 'F' | 'w' | 'W') if mods.command => self.palette = None,
                Key::Char(_) => return false,
            }
            self.refresh();
            return true;
        }
        if key == Key::Escape && self.docs.iter().any(|doc| doc.lift.is_some()) {
            // Back where it was, and the button that is still down does nothing more.
            self.press = None;
            self.set_down(false);
            return true;
        }
        let action = match (key, mods.command) {
            (Key::Char('p' | 'P'), false) => Action::Play,
            (Key::Char('v' | 'V'), false) => Action::Variants,
            (Key::Up | Key::Down, false) if self.optional() => {
                self.step_option(if key == Key::Down { 1 } else { -1 });
                self.refresh();
                return true;
            }
            (Key::Char('\t'), false) if self.optional() => {
                self.next_group();
                self.refresh();
                return true;
            }
            (Key::Escape, _) if self.playing.is_some() => Action::Rest,
            (Key::Char(letter), true) => match letter.to_ascii_lowercase() {
                'c' if mods.shift => Action::CopyReference,
                'c' if mods.option => Action::CopyCode,
                'c' => Action::CopyImage,
                'a' => Action::SelectAll,
                'e' => Action::Export,
                'k' | 'p' | 'f' => Action::Find(Scope::All),
                'o' => Action::Ask,
                'l' if self.active.is_some() => {
                    self.quit();
                    self.talk_key();
                    self.refresh();
                    return true;
                }
                '.' if self.talks() => Action::Talk(Say::Stop),
                'v' => Action::Paste,
                'z' if !mods.shift => Action::Undo,
                'n' => Action::Canvas(None),
                '0' => Action::ZoomFull,
                '=' | '+' => Action::ZoomIn,
                '-' => Action::ZoomOut,
                // With no tab left ⌘W is the window's.
                'w' => match self.active {
                    Some(at) => Action::CloseTab(at),
                    None => return false,
                },
                digit @ '1'..='9' => match digit as usize - '1' as usize {
                    at if at < self.docs.len() => Action::Tab(at),
                    _ => return true,
                },
                _ => return false,
            },
            (Key::Char('h' | 'H'), false) => Action::Highlight,
            (Key::Char('/'), _) => Action::Find(Scope::All),
            (Key::Char('!'), _) => Action::ZoomFit,
            // On the start screen it opens what that is about.
            (Key::Enter, _) if self.active.is_none() => match crate::start::now(self).about {
                Some(file) => Action::Open(file),
                None => return false,
            },
            (Key::Char('@'), _) | (Key::Enter, _) => Action::ZoomSelection,
            (Key::Escape, _) => {
                self.select(None);
                return true;
            }
            _ => return false,
        };
        self.act(action);
        true
    }
}

/// What starts an agent on a file, in Claude Code, Codex or any other with the skill.
pub fn prompt(file: &Path) -> String {
    format!("Use the fastpencil skill on \"{}\" and design ", file.display())
}

fn zoomed(camera: Camera, factor: f64, x: f64, y: f64) -> Camera {
    let zoom = (camera.zoom * factor).clamp(0.01, 256.0);
    let ratio = zoom / camera.zoom;
    Camera { x: x - (x - camera.x) * ratio, y: y - (y - camera.y) * ratio, zoom }
}

/// Where a cursor waits on a board.
fn head(board: Rect) -> Point {
    let inset = board.height().min(board.width()) * 0.12;
    Point::new(board.x0 + board.width() * 0.12, board.y0 + inset)
}

#[cfg(test)]
mod tests;
