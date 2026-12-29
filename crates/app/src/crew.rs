//! The agents at work on a design: a cursor for each, which goes to every layer it touches.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fastpencil_core::live::{self, Event, State};
use fastpencil_core::page::Rgba;
use fastpencil_core::select;
use kurbo::{Point, Vec2};

use crate::motion::ease;
use crate::ui::rgb;

/// How long an agent stays on screen after the last that was heard of it.
pub const STAY: Duration = Duration::from_secs(15 * 60);
/// One with no area of its own, which nothing tells is done.
const PASSING: Duration = Duration::from_secs(150);
/// One that gave the areas out, once their agents are at it.
const HANDED: Duration = Duration::from_secs(4);
/// After this long without a word nobody can say it still works. Agents think for a minute and
/// more before a large edit.
const QUIET: u64 = 90;
/// How often the words about time change.
const TICK: Duration = Duration::from_secs(5);
/// The front that uncovers a layer passes over it in this long.
pub const SHOWS: f32 = 0.7;
/// What a change of state takes to show.
pub const TURN: f32 = 0.7;
/// From the event to the first layer.
const FIRST: f32 = 0.08;
/// What a layer takes when there are few, and the most an edit may take, however large: agents
/// send a whole screen at once, and it is drawn at a pace that can be watched.
const HAND: f32 = 0.16;
const LONGEST: f32 = 8.0;
/// With less motion, all of it comes in about this long.
const BRIEF: f32 = 0.34;
/// What is left of an edit when the next one comes is done within this.
const HURRY: f32 = 1.2;
/// How long the name of the layer being drawn stays, to be read.
pub const NAMED: f32 = 0.42;
/// An idle hand rests this long, then goes from one thing it made to another.
const REST: f32 = 1.4;
const STROLL: f32 = 2.8;
/// Stops nearer in time than this are passed by.
const STOP: f32 = 0.09;
/// How long a word for the work stays, in seconds.
const WORD: f32 = 4.2;

/// Bright enough for ink on them, and apart from the bone that is the person's.
pub const COLORS: [Rgba; 12] = [
    rgb(0xC6F432),
    rgb(0x35D6FF),
    rgb(0xFF7A3D),
    rgb(0xA98BFF),
    rgb(0xFFD23F),
    rgb(0xFF7AB8),
    rgb(0x2FE6A8),
    rgb(0x7FA6FF),
    rgb(0xFFAE94),
    rgb(0xE58CFF),
    rgb(0x9FD8C8),
    rgb(0xD9B25F),
];
/// How many kinds of marks there are.
const KINDS: usize = 4;

/// What agents that give no name go by.
const NAMES: [&str; 20] = [
    "Claude", "Picasso", "Frida", "Vincent", "Leonardo", "Rembrandt", "Matisse", "Klimt", "Dalí", "Warhol", "Basquiat", "Hokusai", "Kandinsky", "Miró", "Magritte", "Botticelli", "Vermeer", "Tarsila",
    "Kusama", "Xul Solar",
];

const WORDS: [&str; 20] = [
    "Working", "Cooking", "Creating", "Makinifying", "Perfectionating", "Sketching", "Mixing colors", "Kerning", "Pixel pushing", "Polishing", "Squinting", "Vibing", "Nudging", "Composing",
    "Rounding corners", "Daydreaming", "Aligning", "Varnishing", "Framing", "Masterpiecing",
];

pub struct Agent {
    pub file: PathBuf,
    who: String,
    pub area: Option<String>,
    /// What the person reads by the cursor.
    pub name: String,
    /// What it works on: its area or, without one, the board it last touched.
    pub board: Option<u64>,
    pub title: String,
    /// The component its last edit was in, by name.
    pub part: Option<String>,
    /// It drew or finished on a page that nobody has looked at since.
    pub unseen: bool,
    color: usize,
    /// The page it was last on, by its id.
    pub page: u64,
    /// The page its cursor has a place on.
    pub placed: u64,
    pub seen: Instant,
    pub state: State,
    /// Since when it is in this state.
    since: Instant,
    from: Point,
    /// When it set out on its way.
    walked: Instant,
    /// Where it goes, and when it gets there, in seconds since it set out.
    way: Vec<(f32, Point)>,
    /// The layers of its last edit, and when it gets to each.
    pub touched: Vec<(u64, f32)>,
}

/// How an agent does, in words.
pub struct Status {
    pub text: String,
    /// The time since its last edit, once that says something.
    pub ago: String,
    /// How long the text has been this one, in seconds.
    pub age: f32,
}

/// The layers an agent goes to, and when it gets to each, in seconds.
pub type Plan = Vec<(u64, f32)>;

/// When an agent that names these layers gets to each, after what it has `left` to do.
pub fn plan(left: Plan, layers: &[String], calm: bool) -> Plan {
    let mut seen: std::collections::HashSet<u64> = left.iter().map(|(id, _)| *id).collect();
    let mut ids: Vec<u64> = layers.iter().filter_map(|id| select::parse_id(select::holder(id))).collect();
    ids.retain(|id| seen.insert(*id));
    let count = ids.len().max(1) as f32;
    let whole = if calm { BRIEF.min(count * 0.12) } else { LONGEST * (1.0 - (-count * HAND / LONGEST).exp()) };
    let from = left.last().map_or(FIRST, |(_, at)| at + whole / count);
    left.into_iter().chain(ids.into_iter().enumerate().map(|(at, id)| (id, from + at as f32 * whole / count))).collect()
}

impl Agent {
    pub fn color(&self) -> Rgba {
        COLORS[self.color % COLORS.len()]
    }

    /// Its own marks, by number: 0 dots, 1 lines, 2 cells, 3 rings.
    pub fn marks(&self) -> usize {
        self.color % KINDS
    }

    /// What it has not got to yet, from now on.
    pub fn pending(&self) -> impl Iterator<Item = (u64, f32)> {
        let age = self.age();
        self.touched.iter().filter(move |(_, at)| *at > age).map(move |(id, at)| (*id, at - age))
    }

    /// The same, in a hurry.
    pub fn left_over(&self) -> Plan {
        let last = self.touched.last().map_or(0.0, |(_, at)| at - self.age());
        let pace = if last > HURRY { HURRY / last } else { 1.0 };
        self.pending().map(|(id, at)| (id, at * pace)).collect()
    }

    /// Whether its last edit is still being drawn.
    pub fn building(&self) -> bool {
        self.touched.last().is_some_and(|(_, at)| self.age() < at + 0.2)
    }

    /// Seconds since its last edit was drawn.
    pub fn rested(&self) -> f32 {
        self.touched.last().map_or(f32::MAX, |(_, at)| self.age() - at)
    }

    /// It said so, and all it did has been drawn.
    pub fn done(&self) -> bool {
        self.state == State::Done && !self.building()
    }

    /// The layer its hand is at, or was at last.
    pub fn at_layer(&self) -> Option<u64> {
        let reached = self.touched.partition_point(|(_, at)| *at <= self.age());
        self.touched.get(reached.saturating_sub(1)).map(|(layer, _)| *layer)
    }

    /// The layer to name as the one being drawn, and for how long it has been that.
    pub fn drawing(&self) -> Option<(u64, f32)> {
        let age = self.age();
        let slot = (age / NAMED).floor() * NAMED;
        // The first is named as soon as it is reached.
        let at = self.touched.iter().rev().find(|(_, at)| *at <= slot.max(FIRST) && *at <= age).filter(|_| self.building())?;
        Some((at.0, age - slot.max(at.1)))
    }

    /// Whether it goes by that name.
    pub fn is_named(&self, name: &str) -> bool {
        self.who == name
    }

    pub fn is(&self, event: &Event) -> bool {
        // An area is one agent's, whoever made it.
        self.file == event.file && self.area == event.area && (self.area.is_some() || self.who == event.who)
    }

    /// Whether it is time to take it off the screen; `handed` when others have areas in its file.
    pub fn left(&self, handed: bool) -> bool {
        self.seen.elapsed() > self.stay(handed)
    }

    fn stay(&self, handed: bool) -> Duration {
        match (&self.area, handed) {
            (Some(_), _) => STAY,
            (None, true) => HANDED,
            (None, false) => PASSING,
        }
    }

    /// It came, and is not known to have finished.
    pub fn works(&self) -> bool {
        matches!(self.state, State::Starting | State::Designing) || self.state == State::Done && self.building()
    }

    pub fn quiet(&self) -> bool {
        self.works() && self.seen.elapsed().as_secs() >= QUIET
    }

    /// At work as far as anyone can tell.
    pub fn busy(&self) -> bool {
        self.works() && !self.quiet()
    }

    /// Seconds since its state changed.
    pub fn turned(&self) -> f32 {
        self.since.elapsed().as_secs_f32()
    }

    pub fn status(&self) -> Status {
        let seconds = self.seen.elapsed().as_secs();
        let ago = match seconds / TICK.as_secs() * TICK.as_secs() {
            0..10 => String::new(),
            seconds @ 10..60 => format!("{seconds} s"),
            seconds => format!("{} min", seconds / 60),
        };
        let still = |text: &str| Status { text: text.into(), ago: String::new(), age: self.turned() };
        match self.state {
            State::Waiting => still("Waiting for an agent"),
            _ if self.building() && self.touched.len() > 2 => {
                let reached = self.touched.len() - self.pending().count();
                Status { text: format!("Drawing {reached} of {}", self.touched.len()), ago: String::new(), age: self.age() }
            }
            State::Done => still("Done"),
            _ if self.quiet() => still(&format!("No activity for {ago}")),
            State::Starting => still("Reading the brief"),
            State::Designing => {
                let turned = self.turned();
                let word = (turned / WORD) as usize;
                // Each starts at a word of its own, and seven steps on is never the same one.
                let text = WORDS[(hashed(&self.name) as usize % WORDS.len() + word * 7) % WORDS.len()];
                Status { text: text.into(), ago, age: turned % WORD }
            }
        }
    }

    /// When something about it changes that time alone brings.
    pub fn wake(&self, handed: bool) -> Duration {
        let since = self.seen.elapsed();
        let left = self.stay(handed).saturating_sub(since);
        let tick = TICK.as_millis() as u64;
        if self.works() { left.min(Duration::from_millis(tick - since.as_millis() as u64 % tick)) } else { left }
    }

    /// Takes the news in; a new agent on an area takes it over.
    pub fn hear(&mut self, event: &Event) {
        // The areas are asked for again while their agents are at it.
        if event.state == State::Waiting && self.busy() {
            return;
        }
        let then = Instant::now().checked_sub(event.age()).unwrap_or_else(Instant::now);
        if self.state != event.state {
            // It is done once what it did has been drawn.
            let drawn = self.touched.last().filter(|_| event.state == State::Done && self.building()).map(|(_, at)| self.walked + Duration::from_secs_f32(at + 0.2));
            (self.state, self.since) = (event.state, drawn.map_or(then, |drawn| drawn.max(then)));
        }
        self.seen = then;
        if event.who != self.who && !live::HOSTS.contains(&event.who.as_str()) {
            self.name.clone_from(&event.who);
        }
        self.who.clone_from(&event.who);
    }

    /// `Picasso · Pricing · Claude`: everything there is to say of who it is.
    pub fn full(&self) -> String {
        let who = if self.name == self.who { "" } else { &self.who };
        [&self.name, &self.title, who].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
    }

    pub fn age(&self) -> f32 {
        self.walked.elapsed().as_secs_f32()
    }

    /// Whether it still walks, or something it did still shows.
    pub fn moving(&self) -> bool {
        let last = self.way.last().map_or(0.0, |(at, _)| *at);
        let shows = self.touched.last().map_or(0.0, |(_, at)| at + SHOWS);
        self.age() < last.max(shows) + 0.05 || self.turned() < TURN
    }

    /// Where the cursor is on the page.
    pub fn at(&self) -> Point {
        let age = self.age();
        let (mut from, mut left) = (self.from, 0.0);
        for &(arrives, to) in &self.way {
            if age < arrives {
                let t = f64::from(ease((age - left) / (arrives - left)));
                // A hand moves in a slight arc.
                let line = to - from;
                let bow = Vec2::new(-line.y, line.x) * (0.12 * (t * std::f64::consts::PI).sin());
                return from + line * t + bow;
            }
            (from, left) = (to, arrives);
        }
        if self.way.is_empty() { from } else { self.stroll(age - left) }
    }

    /// Where an idle hand is, this long after its work: it looks over what it made.
    fn stroll(&self, idle: f32) -> Point {
        let spot = |leg: usize| if leg == 0 { self.way.len() - 1 } else { hashed((self.color, leg)) as usize % self.way.len() };
        let Some(last) = self.way.last() else { return Point::ZERO };
        // It stops where it is once nobody can say it works.
        let on = (idle.min(QUIET as f32) - REST) / STROLL;
        if on <= 0.0 {
            return last.1;
        }
        let (a, b) = (self.way[spot(on as usize)].1, self.way[spot(on as usize + 1)].1);
        let t = f64::from((on.fract() * STROLL / 1.1).min(1.0));
        let line = b - a;
        a + line * (t * t * (3.0 - 2.0 * t)) + Vec2::new(-line.y, line.x) * (0.08 * (t * std::f64::consts::PI).sin())
    }

    /// How long ago an idle hand came to rest on something, in seconds.
    pub fn looked(&self) -> Option<f32> {
        let on = (self.age() - self.way.last()?.0 - REST) / STROLL;
        Some(on.fract() * STROLL - 1.1).filter(|since| on > 0.0 && *since > 0.0 && self.busy())
    }

    /// Sets out for the stops or, `calm`, is at the last one.
    pub fn go(&mut self, stops: impl IntoIterator<Item = (f32, Point)>, calm: bool) {
        self.from = self.at();
        let mut way: Vec<(f32, Point)> = Vec::new();
        for (at, point) in stops {
            match way.last_mut() {
                Some(last) if at - last.0 < STOP => last.1 = point,
                _ => way.push((at, point)),
            }
        }
        if calm {
            self.from = way.last().map_or(self.from, |(_, point)| *point);
            way.clear();
        }
        self.way = way;
        self.walked = Instant::now();
    }
}

fn hashed(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The first of `count` things nobody has, counted from where `seed` falls; past the last one
/// they are shared.
fn free(count: usize, seed: u64, taken: impl Fn(usize) -> bool) -> usize {
    let first = (seed % count as u64) as usize;
    (0..count).map(|step| (first + step) % count).find(|at| !taken(*at)).unwrap_or(first)
}

/// The agent an event is about, there already or new.
pub fn find<'a>(crew: &'a mut Vec<Agent>, event: &Event, start: Point) -> &'a mut Agent {
    if let Some(at) = crew.iter().position(|agent| agent.is(event)) {
        return &mut crew[at];
    }
    // The same each time the window opens, and apart from the rest.
    let seed = hashed((&event.file, event.area.as_ref().unwrap_or(&event.who)));
    let color = free(COLORS.len(), crew.len() as u64, |color| crew.iter().any(|agent| agent.color == color));
    let name = match live::HOSTS.contains(&event.who.as_str()) {
        true => NAMES[free(NAMES.len(), seed, |name| crew.iter().any(|agent| agent.name == NAMES[name]))].to_owned(),
        false => event.who.clone(),
    };
    let now = Instant::now();
    crew.push(Agent {
        file: event.file.clone(),
        who: event.who.clone(),
        area: event.area.clone(),
        name,
        board: None,
        title: String::new(),
        part: None,
        unseen: false,
        color,
        page: 0,
        placed: 0,
        seen: now,
        state: event.state,
        since: now.checked_sub(event.age()).unwrap_or(now),
        from: start,
        walked: now,
        way: Vec::new(),
        touched: Vec::new(),
    });
    let last = crew.len() - 1;
    &mut crew[last]
}

/// Whether an agent without an area gave out some, or works beside those who have one.
pub fn handed(crew: &[Agent], agent: &Agent) -> bool {
    agent.area.is_none() && crew.iter().any(|other| other.area.is_some() && other.file == agent.file && (other.works() || other.seen >= agent.seen))
}

pub fn on<'a>(crew: &'a [Agent], file: &'a Path) -> impl Iterator<Item = &'a Agent> {
    crew.iter().filter(move |agent| agent.file == file)
}

/// `2 designing, 1 waiting, 1 done`, of a file or of all.
pub fn summary(crew: &[Agent], file: Option<&Path>) -> String {
    let mine = |agent: &&Agent| file.is_none_or(|file| agent.file == file);
    let count = |test: &dyn Fn(&Agent) -> bool| crew.iter().filter(mine).filter(|agent| test(agent)).count();
    let parts = [
        (count(&Agent::busy), "designing"),
        (count(&Agent::quiet), "quiet"),
        (count(&|agent| agent.state == State::Waiting), "waiting"),
        (count(&Agent::done), "done"),
    ];
    parts.iter().filter(|(count, _)| *count > 0).map(|(count, name)| format!("{count} {name}")).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(state: State, who: &str, area: &str) -> Event {
        Event::new(state, "/w/shop.fig".into(), who.into(), Some(area.to_owned()).filter(|area| !area.is_empty()), Vec::new())
    }

    fn hear(crew: &mut Vec<Agent>, event: &Event) {
        find(crew, event, Point::ZERO).hear(event);
    }

    #[test]
    fn each_area_has_one_agent_with_a_name_and_a_color_of_its_own() {
        let mut crew = Vec::new();
        for area in 0..20 {
            hear(&mut crew, &told(State::Waiting, "Claude", &format!("1:{area}")));
            hear(&mut crew, &told(State::Starting, "Codex", &format!("1:{area}")));
        }
        assert_eq!(crew.len(), 20);
        let names: std::collections::HashSet<&str> = crew.iter().map(|agent| agent.name.as_str()).collect();
        assert_eq!(names.len(), 20);
        let colors: std::collections::HashSet<usize> = crew[..12].iter().map(|agent| agent.color).collect();
        assert_eq!(colors.len(), 12);
        hear(&mut crew, &told(State::Starting, "Codex", "1:99"));
        assert!(NAMES.contains(&crew[20].name.as_str()));
        // The one with a name keeps it.
        hear(&mut crew, &told(State::Designing, "Lola", "1:3"));
        assert_eq!(crew[3].name, "Lola");
    }

    #[test]
    fn a_silent_agent_is_never_shown_at_work() {
        let mut crew = Vec::new();
        let mut event = told(State::Designing, "Claude", "1:2");
        hear(&mut crew, &event);
        assert!(crew[0].busy() && WORDS.contains(&crew[0].status().text.as_str()));
        event.when -= 91_000;
        hear(&mut crew, &event);
        assert!(!crew[0].busy());
        assert_eq!((crew[0].status().text.as_str(), summary(&crew, None).as_str()), ("No activity for 1 min", "1 quiet"));
        // Its area is offered again, then done.
        hear(&mut crew, &told(State::Waiting, "Claude", "1:2"));
        assert_eq!(summary(&crew, None), "1 waiting");
        hear(&mut crew, &told(State::Designing, "Claude", "1:2"));
        hear(&mut crew, &told(State::Waiting, "Claude", "1:2"));
        assert_eq!(summary(&crew, None), "1 designing");
        hear(&mut crew, &told(State::Done, "Claude", "1:2"));
        assert_eq!((summary(&crew, None).as_str(), crew[0].works()), ("1 done", false));
    }

    #[test]
    fn whoever_gave_out_areas_is_not_counted_once_they_are_done() {
        let mut crew = Vec::new();
        hear(&mut crew, &told(State::Designing, "Claude", ""));
        assert!(!handed(&crew, &crew[0]));
        hear(&mut crew, &told(State::Waiting, "Claude", "1:2"));
        hear(&mut crew, &told(State::Done, "Claude", "1:2"));
        assert!(handed(&crew, &crew[0]));
    }

    #[test]
    fn a_large_edit_is_drawn_at_a_pace_to_watch_and_the_next_one_hurries_it() {
        let ids = |from: usize, count: usize| (from..from + count).map(|id| format!("1:{id}")).collect::<Vec<_>>();
        let ends = |plan: &Plan| plan.last().unwrap().1;
        let (few, many, huge) = (plan(Vec::new(), &ids(1, 3), false), plan(Vec::new(), &ids(1, 116), false), plan(Vec::new(), &ids(1, 400), false));
        assert!(ends(&few) < 0.6 && ends(&many) > 5.0 && ends(&huge) < LONGEST + FIRST);
        assert!(ends(&plan(Vec::new(), &ids(1, 400), true)) < 0.5);
        let mut crew = Vec::new();
        let mut event = told(State::Designing, "Claude", "");
        event.layers = ids(1, 116);
        let agent = find(&mut crew, &event, Point::ZERO);
        agent.hear(&event);
        agent.go([(0.1, Point::ZERO)], false);
        agent.touched = many;
        assert!(agent.building() && agent.status().text.starts_with("Drawing "));
        // It said it was done while it was still being drawn.
        agent.hear(&told(State::Done, "Claude", ""));
        assert!(agent.busy() && !agent.done());
        let next = plan(agent.left_over(), &ids(100, 40), false);
        assert_eq!(next.len(), 139);
        assert!(next.windows(2).all(|pair| pair[0].1 <= pair[1].1) && next[115].1 < HURRY + 0.1);
        agent.touched.clear();
        assert!(agent.done() && !agent.busy());
    }

    #[test]
    fn a_cursor_stops_at_each_layer_or_is_there_at_once() {
        let mut crew = Vec::new();
        let event = told(State::Designing, "Claude", "1:2");
        let agent = find(&mut crew, &event, Point::ZERO);
        let stops = [(0.0, Point::new(10.0, 0.0)), (0.2, Point::new(20.0, 0.0))];
        agent.go(stops, true);
        assert_eq!(agent.at(), Point::new(20.0, 0.0));
        agent.go([(9.0, Point::new(100.0, 0.0))], false);
        assert!(agent.at().x < 100.0 && agent.moving());
    }
}
