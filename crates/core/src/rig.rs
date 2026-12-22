//! What layers do, as the GPU takes it: a pose for each layer that moves, worked out anew for a
//! frame and laid over primitives that never change. A page of a thousand layers with one that
//! spins sends the GPU two hundred bytes.

use kurbo::{Affine, Vec2};

use crate::acts::{Act, Ease, On, REST, Sample, number::*};
use crate::page::{Kind, NONE, Page, Rgba};

/// A layer with a pose of its own. Those inside it go along.
#[derive(Debug, Clone, PartialEq)]
pub struct Joint {
    pub node: u32,
    /// The pose it lies on, which comes before it; 0 is the page.
    pub parent: u32,
    pub acts: Vec<Act>,
    pub world: Affine,
    pub size: [f32; 2],
    pub opacity: f32,
    /// The deviation of its blur as drawn.
    pub blur: f32,
}

/// Where a layer is in what it does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Now {
    /// Seconds since it came in, and since it was first seen.
    pub enter: f32,
    pub time: f32,
    /// How far each has gone, its curve counted in.
    pub hover: f32,
    pub press: f32,
    /// The pointer, in parts of the layer's sides.
    pub mouse: [f32; 2],
    /// How far a hand has moved it over the page.
    pub by: Vec2,
}

impl Now {
    /// As drawn.
    pub const REST: Self = Self { enter: f32::INFINITY, time: 0.0, hover: 0.0, press: 0.0, mouse: [0.5; 2], by: Vec2::ZERO };
}

impl Joint {
    fn act(&self, on: On) -> Option<&Act> {
        self.acts.iter().find(|act| act.on == on)
    }

    /// How far a hover or a press has gone, `age` seconds after it began.
    pub fn reach(&self, on: On, age: f32) -> f32 {
        // A shader that follows the pointer has none of its own to say how.
        self.act(on).map_or_else(|| Ease::Bezier([0.0, 0.0, 0.2, 1.0]).at(age / 0.25), |act| act.ease.at(((age - act.delay) / act.time).clamp(0.0, 1.0)))
    }

    /// How long that takes, all counted.
    pub fn takes(&self, on: On) -> f32 {
        self.act(on).map_or(0.25, Act::length)
    }

    /// Whether the pointer over the layer `over` is over this one, or over what it goes along with.
    pub fn is_over(&self, page: &Page, over: u32, on: On) -> bool {
        let holds = |node: u32| (node..page.nodes[node as usize].end).contains(&over);
        holds(self.node) || self.act(on).is_some_and(|act| act.group) && holds(host(page, self.node))
    }

    /// Whether it still comes in, `age` seconds after it began to.
    pub fn comes(&self, age: f32) -> bool {
        self.act(On::Enter).is_some_and(|act| age < act.length())
    }

    /// Whether it still goes round, `age` seconds after it began to.
    pub fn turns(&self, age: f32) -> bool {
        self.act(On::Loop).is_some_and(|act| act.times.is_none() || age < act.length())
    }
}

/// What a layer of a group goes along with: the nearest around it that answers the pointer or is a
/// component, or else the one it is in.
pub fn host(page: &Page, node: u32) -> u32 {
    let parent = page.nodes[node as usize].parent;
    let mut at = parent;
    while at != NONE {
        let around = &page.nodes[at as usize];
        let answers = around.acts.as_ref().is_some_and(|acts| acts.on(On::Hover).is_some() || acts.on(On::Press).is_some());
        if answers || matches!(around.kind, Kind::Component | Kind::Instance) {
            return at;
        }
        at = around.parent;
    }
    if parent == NONE { node } else { parent }
}

/// A moment to draw without a window.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Take {
    /// Seconds after it came in or, with something under the pointer, after that.
    pub at: Option<f32>,
    pub hover: Option<u32>,
    pub press: Option<u32>,
}

impl Take {
    pub fn now(&self, page: &Page, joint: &Joint) -> Now {
        let pointed = self.hover.or(self.press);
        // Off the middle of what it is over, for what leans to the pointer to be seen to.
        let mouse = pointed.map_or(Now::REST.mouse, |node| {
            let over = &page.nodes[node as usize];
            let own = joint.world.inverse() * over.world * kurbo::Point::new(f64::from(over.w) * 0.72, f64::from(over.h) * 0.3);
            [own.x as f32 / joint.size[0].max(1.0), own.y as f32 / joint.size[1].max(1.0)]
        });
        let reach = |on: On, node: Option<u32>| node.filter(|&node| joint.is_over(page, node, on)).map_or(0.0, |_| joint.reach(on, self.at.unwrap_or(f32::MAX)));
        Now {
            enter: if pointed.is_some() { f32::INFINITY } else { self.at.unwrap_or(f32::INFINITY) },
            time: self.at.unwrap_or(0.0),
            hover: reach(On::Hover, self.hover.or(self.press)),
            press: reach(On::Press, self.press),
            mouse,
            by: Now::REST.by,
        }
    }

    /// How long what happens on some layers takes, so that a film shows all of it. What enters does
    /// it once and fast: beside it a loop, which comes back, does not count.
    pub fn length(&self, page: &Page, joints: &[Joint], nodes: &[u32]) -> f32 {
        let within = |joint: &&Joint| nodes.is_empty() || nodes.iter().any(|&node| (node..page.nodes[node as usize].end).contains(&joint.node));
        let within = || joints.iter().filter(within);
        let enters = within().any(|joint| joint.act(On::Enter).is_some());
        let lengths = within().flat_map(|joint| {
            let over = |on: On, node: Option<u32>| node.is_some_and(|node| joint.is_over(page, node, on));
            let shows = move |act: &&Act| match act.on {
                On::Hover => over(On::Hover, self.hover.or(self.press)),
                On::Press => over(On::Press, self.press),
                On::Enter => self.hover.is_none() && self.press.is_none(),
                On::Loop => !enters && self.hover.is_none() && self.press.is_none(),
            };
            joint.acts.iter().filter(shows).map(Act::length)
        });
        lengths.reduce(f32::max).unwrap_or(2.0)
    }
}

/// The layout is the shader's.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// From the page as drawn to where it lies now, by columns. The last of each is its blur, its
    /// opacity and its radius.
    pub to: [[f32; 4]; 3],
    /// And back. The last of each is how much of the radius, the fill and the stroke there is.
    pub back: [[f32; 4]; 3],
    pub fill: Rgba,
    pub stroke: Rgba,
    /// How much shows of the shadow and of the fill each act brings, in the order of [`On::ALL`].
    pub shadows: [f32; 4],
    pub paints: [f32; 4],
    /// The pointer in it, and how much it is hovered and pressed.
    pub pointer: [f32; 4],
}

type Turn = [[f64; 3]; 3];

const STILL: Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn times(a: &Turn, b: &Turn) -> Turn {
    std::array::from_fn(|row| std::array::from_fn(|column| (0..3).map(|at| a[row][at] * b[at][column]).sum()))
}

fn flat(affine: Affine) -> Turn {
    let [a, b, c, d, x, y] = affine.as_coeffs();
    [[a, c, x], [b, d, y], [0.0, 0.0, 1.0]]
}

fn inverse(m: &Turn) -> Turn {
    let minor = |row: usize, column: usize| {
        let (a, b, c, d) = ((row + 1) % 3, (row + 2) % 3, (column + 1) % 3, (column + 2) % 3);
        m[a][c] * m[b][d] - m[a][d] * m[b][c]
    };
    let whole: f64 = (0..3).map(|column| m[0][column] * minor(0, column)).sum();
    // One seen edge on, or scaled to nothing, shows nothing: any way back will do.
    let whole = if whole.abs() < 1e-12 { 1e-12 } else { whole };
    std::array::from_fn(|row| std::array::from_fn(|column| minor(column, row) / whole))
}

fn columns(m: &Turn, last: [f32; 3]) -> [[f32; 4]; 3] {
    std::array::from_fn(|column| [m[0][column] as f32, m[1][column] as f32, m[2][column] as f32, last[column]])
}

impl Pose {
    pub const REST: Self = Self {
        to: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]],
        back: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        fill: [0.0; 4],
        stroke: [0.0; 4],
        shadows: [0.0; 4],
        paints: [0.0; 4],
        pointer: [0.5, 0.5, 0.0, 0.0],
    };

    pub fn blur(&self) -> f32 {
        self.to[0][3]
    }

    pub fn opacity(&self) -> f32 {
        self.to[1][3]
    }

    /// Whether it lies where it was drawn.
    pub fn is_flat(&self) -> bool {
        let place = |m: &[[f32; 4]; 3]| m.map(|[a, b, c, _]| [a, b, c]);
        place(&self.to) == place(&Self::REST.to)
    }

    /// How much larger than drawn it is.
    pub fn scale(&self) -> f32 {
        self.to[0][0].hypot(self.to[0][1]).max(self.to[1][0].hypot(self.to[1][1]))
    }

    /// Where a point of the page as drawn is now.
    pub fn place(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let row = |at: usize| self.to[0][at] * x + self.to[1][at] * y + self.to[2][at];
        let far = row(2).max(1e-6);
        [row(0) / far, row(1) / far]
    }
}

/// How a layer lies, about its middle, in its own space.
fn lie(lies: &[f32; OPACITY], [w, h]: [f32; 2], mouse: [f32; 2]) -> Turn {
    let turned = |at: usize| f64::from(lies[at]).to_radians();
    let lean = turned(TILT);
    let away = [mouse[0], mouse[1]].map(|part| (f64::from(part) * 2.0 - 1.0).clamp(-1.0, 1.0));
    let (x, y, z) = (turned(ROTATE_X) - away[1] * lean, turned(ROTATE_Y) + away[0] * lean, turned(ROTATE));
    let (w, h) = (f64::from(w), f64::from(h));
    let spin = |turn: f64| [[turn.cos(), -turn.sin()], [turn.sin(), turn.cos()]];
    let (sx, sy, sz) = (spin(x), spin(y), spin(z));
    let about_x = [[1.0, 0.0, 0.0], [0.0, sx[0][0], sx[0][1]], [0.0, sx[1][0], sx[1][1]]];
    let about_y = [[sy[0][0], 0.0, sy[1][0]], [0.0, 1.0, 0.0], [sy[0][1], 0.0, sy[1][1]]];
    let about_z = [[sz[0][0], sz[0][1], 0.0], [sz[1][0], sz[1][1], 0.0], [0.0, 0.0, 1.0]];
    let space = times(&times(&about_x, &about_y), &about_z);
    // Seen from a few times its size away, so a card and a page lean alike.
    let eye = (w.max(h) * 2.5).max(500.0);
    let seen = [[space[0][0], space[0][1], 0.0], [space[1][0], space[1][1], 0.0], [-space[2][0] / eye, -space[2][1] / eye, 1.0]];
    let to = Affine::translate((w / 2.0 + f64::from(lies[X]) + w * f64::from(lies[X_PART]), h / 2.0 + f64::from(lies[Y]) + h * f64::from(lies[Y_PART])));
    let within = Affine::skew(turned(SKEW).tan(), 0.0) * Affine::scale_non_uniform(lies[SCALE_X].into(), lies[SCALE_Y].into()) * Affine::translate((-w / 2.0, -h / 2.0));
    times(&times(&flat(to), &seen), &flat(within))
}

/// The poses of a frame, that of the page itself first.
pub fn poses(joints: &[Joint], mut now: impl FnMut(&Joint) -> Now) -> Vec<Pose> {
    let mut made = Vec::with_capacity(joints.len() + 1);
    let mut turns: Vec<Turn> = Vec::with_capacity(joints.len() + 1);
    made.push(Pose::REST);
    turns.push(STILL);
    for joint in joints {
        let now = now(joint);
        let mut lies = REST;
        let mut pulled = [(joint.opacity, 1.0), (joint.blur, 1.0), (0.0, 0.0f32)];
        let mut pose = Pose::REST;
        let (mut fill, mut stroke) = (([0.0; 4], 0.0f32), ([0.0; 4], 0.0f32));
        for act in &joint.acts {
            let sample = match act.on {
                On::Enter if now.enter >= act.length() => continue,
                On::Enter => act.at(((now.enter - act.delay) / act.time).clamp(0.0, 1.0)),
                On::Loop => act.at(act.turn(now.time)),
                On::Hover | On::Press => {
                    let far = if act.on == On::Hover { now.hover } else { now.press };
                    if far == 0.0 {
                        continue;
                    }
                    Sample::part(act.at(1.0), far)
                }
            };
            for (at, lie) in lies.iter_mut().enumerate() {
                if matches!(at, SCALE_X | SCALE_Y) { *lie *= sample.lies[at] } else { *lie += sample.lies[at] }
            }
            for ((value, much), (to, by)) in pulled.iter_mut().zip(sample.pulls) {
                // What there is none of yet is not mixed in.
                *value = if *much == 0.0 { to } else { *value + (to - *value) * by };
                *much = 1.0 - (1.0 - *much) * (1.0 - by);
            }
            over(&mut fill, sample.fill);
            over(&mut stroke, sample.stroke);
            let at = On::ALL.iter().position(|on| *on == act.on).unwrap_or(0);
            (pose.shadows[at], pose.paints[at]) = (sample.shadow, sample.paint);
        }
        let above: &Pose = &made[joint.parent as usize];
        let mut whole = turns[joint.parent as usize];
        if now.by != Now::REST.by {
            whole = times(&whole, &flat(Affine::translate(now.by)));
        }
        if lies != REST {
            let own = times(&times(&flat(joint.world), &lie(&lies, joint.size, now.mouse)), &flat(joint.world.inverse()));
            whole = times(&whole, &own);
        }
        let [(opacity, _), (blur, _), (radius, rounded)] = pulled;
        pose.to = columns(&whole, [blur.max(0.0), above.opacity() * opacity.clamp(0.0, 1.0), radius]);
        pose.back = columns(&inverse(&whole), [rounded, fill.1, stroke.1]);
        (pose.fill, pose.stroke) = (fill.0, stroke.0);
        pose.pointer = [now.mouse[0], now.mouse[1], now.hover.clamp(0.0, 1.0), now.press.clamp(0.0, 1.0)];
        made.push(pose);
        turns.push(whole);
    }
    made
}

/// Lays some of a color over what there is of another.
fn over(under: &mut (Rgba, f32), (color, much): (Rgba, f32)) {
    // Less than a byte can show, and nothing to divide by.
    if much < 1e-4 {
        return;
    }
    let whole = 1.0 - (1.0 - under.1) * (1.0 - much);
    under.0 = std::array::from_fn(|at| (under.0[at] * under.1 * (1.0 - much) + color[at] * much) / whole);
    under.1 = whole;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joint(parent: u32, world: Affine, acts: &[(On, &str)]) -> Joint {
        Joint { node: 0, parent, acts: acts.iter().map(|(on, text)| Act::read(*on, text).unwrap()).collect(), world, size: [100.0, 50.0], opacity: 0.8, blur: 0.0 }
    }

    fn near([a, b]: [f32; 2], [c, d]: [f32; 2]) {
        assert!((a - c).abs() < 0.01 && (b - d).abs() < 0.01, "{a}, {b} is not {c}, {d}");
    }

    #[test]
    fn a_pose_moves_about_the_middle_and_takes_what_is_inside_along() {
        let at = Affine::translate((200.0, 100.0));
        let joints = [joint(0, at, &[(On::Hover, "scale=2 x=10 opacity=0.4")]), joint(1, at * Affine::translate((10.0, 10.0)), &[(On::Loop, "rotate=90 1s linear")])];
        let made = poses(&joints, |_| Now { hover: 1.0, time: 0.5, ..Now::REST });
        near(made[1].place([250.0, 125.0]), [260.0, 125.0]);
        near(made[1].place([200.0, 100.0]), [160.0, 75.0]);
        assert!((made[1].opacity() - 0.4).abs() < 1e-6 && (made[2].opacity() - 0.32).abs() < 1e-6);
        // Its own middle stays where the one around it takes it.
        near(made[2].place([260.0, 135.0]), made[1].place([260.0, 135.0]));
        assert_eq!(poses(&joints, |_| Now::REST)[1].to, columns(&STILL, [0.0, 0.8, 0.0]));
    }

    #[test]
    fn a_turn_in_space_goes_there_and_back() {
        let joints = [joint(0, Affine::translate((40.0, 60.0)), &[(On::Hover, "rotateY=50 rotateX=20 tilt=10 skew=5")])];
        let pose = poses(&joints, |_| Now { hover: 1.0, mouse: [1.0, 0.0], ..Now::REST })[1];
        let to = pose.place([140.0, 60.0]);
        near(Pose { to: pose.back, ..Pose::REST }.place(to), [140.0, 60.0]);
        // The side that goes away looks smaller.
        let tall = |x: f32| pose.place([x, 110.0])[1] - pose.place([x, 60.0])[1];
        assert!((tall(140.0) - tall(40.0)).abs() > 1.0);
    }

    #[test]
    fn colors_lie_over_each_other() {
        let mut under = ([1.0, 0.0, 0.0, 1.0], 1.0);
        over(&mut under, ([0.0, 0.0, 1.0, 1.0], 0.25));
        assert_eq!(under, ([0.75, 0.0, 0.25, 1.0], 1.0));
        let mut none = ([0.0; 4], 0.0);
        over(&mut none, ([1.0; 4], 1e-12));
        assert_eq!(none, ([0.0; 4], 0.0));
        let joints = [joint(0, Affine::IDENTITY, &[(On::Enter, "opacity=0 1s linear"), (On::Press, "fill=#FF0000 radius=8")])];
        let pose = poses(&joints, |_| Now { enter: 0.5, press: 0.5, ..Now::REST })[1];
        assert!((pose.opacity() - 0.4).abs() < 1e-3 && pose.back[1][3] == 0.5 && (pose.to[2][3], pose.back[0][3]) == (8.0, 0.5));
    }
}
