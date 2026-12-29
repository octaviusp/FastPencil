//! What is alive on the page shown: layers that come in, go round, and answer the pointer. The
//! page is drawn once; here is only where each of them is by now.

use std::collections::HashMap;

use kurbo::{Point, Rect, Vec2};

use crate::acts::On;
use crate::page::{Kind, NONE, Page};
use crate::rig::{self, Joint, Now, Pose};

/// The time programs have as they begin: most show little of themselves at 0.
pub const SETTLED: f32 = 4.0;
/// How fast what follows the pointer catches up with it, a second.
const FOLLOWS: f64 = 14.0;

/// Seconds that only go forward, from some moment before all that asks.
#[cfg(not(target_arch = "wasm32"))]
fn seconds() -> f64 {
    static BEGAN: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    BEGAN.elapsed().as_secs_f64()
}

/// A browser has the clock, and gives it.
#[cfg(target_arch = "wasm32")]
fn seconds() -> f64 {
    #[link(wasm_import_module = "page")]
    unsafe extern "C" {
        fn seconds() -> f64;
    }
    // SAFETY: it takes nothing and answers a number.
    unsafe { seconds() }
}

/// A hover or a press on its way there or back.
#[derive(Debug, Clone, Copy, Default)]
struct Swing {
    from: f32,
    to: f32,
    since: f64,
}

impl Swing {
    fn at(&self, joint: &Joint, on: On, now: f64) -> f32 {
        if self.from == self.to { self.to } else { self.from + (self.to - self.from) * joint.reach(on, (now - self.since) as f32) }
    }

    /// Turns to where it should go, from where it is; whether it is under way.
    fn turn(&mut self, to: f32, joint: &Joint, on: On, now: f64) -> bool {
        if self.to != to {
            *self = Self { from: self.at(joint, on, now), to, since: now };
        } else if now - self.since >= f64::from(joint.takes(on)) {
            self.from = to;
        }
        self.from != self.to
    }
}

#[derive(Debug, Clone)]
struct Body {
    /// What tells the layer apart from one version of the page to the next.
    name: String,
    hover: Swing,
    press: Swing,
    mouse: [f32; 2],
    /// When it came in, or is to.
    entered: Option<f64>,
    /// It comes in otherwise than it did in the version before, or was not there.
    fresh: bool,
}

/// What the person does over the page.
#[derive(Debug, Clone, Copy, Default)]
pub struct Touch {
    pub at: Option<Point>,
    pub pressed: bool,
}

pub struct Life {
    began: f64,
    joints: Vec<Joint>,
    bodies: Vec<Body>,
    /// When what goes round began to.
    turning: f64,
    ticked: f64,
    /// Some of it is on its way because of the person, or comes in.
    pub busy: bool,
    pub poses: Vec<Pose>,
    /// The layers a hand moves, and how far it has.
    pub held: (Vec<u32>, Vec2),
    /// The time programs have.
    pub time: f32,
}

impl Default for Life {
    fn default() -> Self {
        Self { began: seconds(), joints: Vec::new(), bodies: Vec::new(), turning: 0.0, ticked: 0.0, busy: false, poses: vec![Pose::REST], held: Default::default(), time: SETTLED }
    }
}

impl Life {
    /// Takes the joints of another version of the page. What was under way goes on.
    pub fn take(&mut self, page: &Page, joints: &[Joint]) {
        let mut known: HashMap<String, (Body, Joint)> = self.bodies.drain(..).zip(self.joints.drain(..)).map(|(body, joint)| (body.name.clone(), (body, joint))).collect();
        self.joints = joints.to_vec();
        self.bodies.extend(joints.iter().map(|joint| {
            let name = page.address(joint.node);
            let enter = |joint: &Joint| joint.acts.iter().find(|act| act.on == On::Enter).cloned();
            match known.remove(&name) {
                Some((body, before)) => Body { fresh: enter(joint) != enter(&before), ..body },
                None => Body { name, hover: Swing::default(), press: Swing::default(), mouse: Now::REST.mouse, entered: None, fresh: true },
            }
        }));
        self.pose(false);
    }

    fn now(&self) -> f64 {
        seconds() - self.began
    }

    /// What is new comes in now, each layer when the edit that brought it draws it.
    pub fn arrive(&mut self, page: &Page, starts: &HashMap<u64, f32>) {
        let now = self.now();
        for (joint, body) in self.joints.iter().zip(&mut self.bodies).filter(|(_, body)| body.fresh) {
            let start = page.ancestry(joint.node).into_iter().filter_map(|node| starts.get(&page.nodes[node as usize].guid)).fold(0.0f32, |a, b| a.max(*b));
            body.entered = Some(now + f64::from(start));
        }
    }

    /// Plays all in a layer from its beginning.
    pub fn replay(&mut self, page: &Page, node: u32) {
        let now = self.now();
        let end = page.nodes[node as usize].end;
        self.turning = now;
        for (_, body) in self.joints.iter().zip(&mut self.bodies).filter(|(joint, _)| (node..end).contains(&joint.node)) {
            body.entered = Some(now);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.joints.is_empty()
    }

    /// Whether something in a layer moves or answers.
    pub fn within(&self, page: &Page, node: u32) -> bool {
        self.joints.iter().any(|joint| (node..page.nodes[node as usize].end).contains(&joint.node))
    }

    /// Goes to this moment; whether what is seen changes from here on without anyone's doing.
    /// `programs`: one that changes by itself is in view.
    pub fn step(&mut self, page: &Page, touch: Touch, seen: Rect, programs: bool, calm: bool) -> bool {
        let now = self.now();
        let passed = now - std::mem::replace(&mut self.ticked, now);
        if !calm {
            // In turns of two hours: a program counts finely only near 0.
            self.time = SETTLED + (now % 7200.0) as f32;
        }
        let over = touch.at.filter(|_| !self.joints.is_empty()).and_then(|at| Some((at, topmost(page, at)?)));
        let mut runs = false;
        self.busy = false;
        for (joint, body) in self.joints.iter().zip(&mut self.bodies) {
            let is_over = |on: On| over.is_some_and(|(_, node)| joint.is_over(page, node, on));
            let (hovered, pressed) = (is_over(On::Hover), touch.pressed && is_over(On::Press));
            let was_out = !hovered && body.hover.from == 0.0 && body.hover.to == 0.0;
            let mut busy = body.hover.turn(f32::from(u8::from(hovered)), joint, On::Hover, now);
            busy |= body.press.turn(f32::from(u8::from(pressed)), joint, On::Press, now);
            if let Some((at, _)) = over.filter(|_| hovered) {
                let own = joint.world.inverse() * at;
                let to = [own.x as f32 / joint.size[0].max(1.0), own.y as f32 / joint.size[1].max(1.0)];
                let share = if was_out || calm || body.hover.since == now { 1.0 } else { (1.0 - (-passed * FOLLOWS).exp()) as f32 };
                for (mouse, to) in body.mouse.iter_mut().zip(to) {
                    *mouse += (to - *mouse) * share;
                    busy |= (to - *mouse).abs() > 0.002;
                }
            }
            if calm {
                // There at once, without the way.
                (body.hover.from, body.press.from, body.entered) = (body.hover.to, body.press.to, None);
                continue;
            }
            let around = joint.world.transform_rect_bbox(Rect::new(0.0, 0.0, joint.size[0].into(), joint.size[1].into()));
            let far = around.width().max(around.height());
            let shown = around.inflate(far, far).overlaps(seen);
            let age = body.entered.map_or(f32::INFINITY, |entered| (now - entered) as f32);
            busy |= shown && joint.comes(age);
            runs |= shown && joint.turns((now - self.turning) as f32);
            self.busy |= busy;
        }
        self.pose(calm);
        self.busy || runs || programs && !calm
    }

    fn pose(&mut self, calm: bool) {
        let now = self.now();
        let turning = self.turning;
        let (held, by) = &self.held;
        let mut bodies = self.bodies.iter();
        self.poses = rig::poses(&self.joints, |joint| {
            let Some(body) = bodies.next() else { return Now::REST };
            Now {
                enter: body.entered.map_or(f32::INFINITY, |entered| (now - entered) as f32),
                time: if calm { 0.0 } else { (now - turning) as f32 },
                hover: body.hover.at(joint, On::Hover, now),
                press: body.press.at(joint, On::Press, now),
                mouse: body.mouse,
                by: if held.contains(&joint.node) { *by } else { Now::REST.by },
            }
        });
    }
}

/// The uppermost layer with something to it at a point of the page, each where it was drawn: one
/// that moves away from the pointer stays under it.
fn topmost(page: &Page, point: Point) -> Option<u32> {
    let mut found = None;
    let mut at = 0;
    while at < page.nodes.len() {
        let node = &page.nodes[at];
        let local = node.world.inverse() * point;
        let within = local.x >= 0.0 && local.y >= 0.0 && local.x <= node.w.into() && local.y <= node.h.into();
        if !node.visible || (node.clips && !within) {
            at = node.end as usize;
            continue;
        }
        let shows = node.parent == NONE || node.acts.is_some() || node.filter.is_some() || node.text.is_some() || !node.fills.is_empty() || node.stroke.is_some();
        if within && (shows || matches!(node.kind, Kind::Component | Kind::Instance)) {
            found = Some(at as u32);
        }
        at += 1;
    }
    found
}
