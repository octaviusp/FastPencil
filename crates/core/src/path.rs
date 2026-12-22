//! Outlines: Figma's path command blobs and vector networks as Bézier paths.

use kurbo::{BezPath, Point, Vec2};

/// Words of a blob, read in order; a blob that ends early reads as none.
struct Words<'a>(&'a [u8]);

impl Words<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    fn word(&mut self) -> Option<[u8; 4]> {
        let (word, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*word)
    }

    fn uint(&mut self) -> Option<u32> {
        self.word().map(u32::from_le_bytes)
    }

    fn point(&mut self) -> Option<Point> {
        let x = f32::from_le_bytes(self.word()?);
        let y = f32::from_le_bytes(self.word()?);
        (x.is_finite() && y.is_finite()).then(|| Point::new(f64::from(x), f64::from(y)))
    }
}

/// A path from a command blob: `0` closes, `1` moves, `2` draws a line, `3` a quadratic, `4` a
/// cubic, each followed by its points.
pub fn commands(blob: &[u8]) -> Option<BezPath> {
    let mut words = Words(blob);
    let mut path = BezPath::new();
    while let Some(command) = words.byte() {
        if !matches!(command, 0 | 1) && path.elements().is_empty() {
            return None;
        }
        match command {
            // Figma starts a letter's outline by closing nothing.
            0 if path.elements().is_empty() => {}
            0 => path.close_path(),
            1 => path.move_to(words.point()?),
            2 => path.line_to(words.point()?),
            3 => path.quad_to(words.point()?, words.point()?),
            4 => path.curve_to(words.point()?, words.point()?, words.point()?),
            _ => return None,
        }
    }
    Some(path)
}

struct Segment {
    start: u32,
    end: u32,
    leave: Vec2,
    arrive: Vec2,
}

/// A closed area of a vector, filled by one winding rule.
pub struct Region {
    pub path: BezPath,
    pub even_odd: bool,
}

/// A vector's regions to fill and its segments to stroke.
pub struct Network {
    pub regions: Vec<Region>,
    pub strokes: BezPath,
}

/// Reads a vector network blob, scaled to the size its layer has.
pub fn network(blob: &[u8], scale: Vec2) -> Option<Network> {
    let mut words = Words(blob);
    let (vertices, segments, regions) = (words.uint()?, words.uint()?, words.uint()?);
    // A vertex takes 12 bytes, so counts past the blob are damaged.
    if (vertices as usize) > blob.len() / 12 || (segments as usize) > blob.len() / 28 {
        return None;
    }
    let mut points = Vec::with_capacity(vertices as usize);
    for _ in 0..vertices {
        words.uint()?;
        let point = words.point()?;
        points.push(Point::new(point.x * scale.x, point.y * scale.y));
    }
    let tangent = |point: Point| Vec2::new(point.x * scale.x, point.y * scale.y);
    let mut list = Vec::with_capacity(segments as usize);
    for _ in 0..segments {
        words.uint()?;
        let start = words.uint()?;
        let leave = tangent(words.point()?);
        let end = words.uint()?;
        let arrive = tangent(words.point()?);
        if start >= vertices || end >= vertices {
            return None;
        }
        list.push(Segment { start, end, leave, arrive });
    }
    let mut filled = Vec::new();
    for _ in 0..regions {
        let rule = words.uint()?;
        let mut path = BezPath::new();
        for _ in 0..words.uint()? {
            let count = words.uint()?;
            let mut order = Vec::new();
            for _ in 0..count {
                order.push(words.uint()? as usize);
            }
            chain(&points, &list, &order, true, &mut path)?;
        }
        filled.push(Region { path, even_odd: rule & 1 == 0 });
    }
    let order = stroke_order(&list);
    let mut strokes = BezPath::new();
    for run in &order {
        let closed = run.len() > 1 && closes(&list, run);
        chain(&points, &list, run, closed, &mut strokes)?;
    }
    Some(Network { regions: filled, strokes })
}

/// Segments in runs that share vertices, so joins and dashes follow through.
fn stroke_order(list: &[Segment]) -> Vec<Vec<usize>> {
    let mut used = vec![false; list.len()];
    let mut runs = Vec::new();
    for first in 0..list.len() {
        if std::mem::replace(&mut used[first], true) {
            continue;
        }
        let mut run = vec![first];
        let mut tail = list[first].end;
        // Segments come in drawing order, so the next one is nearly always the one sought.
        while let Some(next) = (first + 1..list.len()).find(|&at| !used[at] && (list[at].start == tail || list[at].end == tail)) {
            used[next] = true;
            tail = if list[next].start == tail { list[next].end } else { list[next].start };
            run.push(next);
            if tail == list[first].start {
                break;
            }
        }
        runs.push(run);
    }
    runs
}

fn closes(list: &[Segment], run: &[usize]) -> bool {
    let mut tail = list[run[0]].end;
    for &at in &run[1..] {
        tail = if list[at].start == tail { list[at].end } else { list[at].start };
    }
    tail == list[run[0]].start
}

/// Draws segments one after another, turning those saved against the direction of travel.
fn chain(points: &[Point], list: &[Segment], order: &[usize], close: bool, path: &mut BezPath) -> Option<()> {
    let first = list.get(*order.first()?)?;
    // The first segment runs so that its end meets the second.
    let turned = order.get(1).and_then(|&at| list.get(at)).is_some_and(|next| {
        first.end != next.start && first.end != next.end && (first.start == next.start || first.start == next.end)
    });
    let mut at = if turned { first.end } else { first.start };
    path.move_to(points[at as usize]);
    for &index in order {
        let segment = list.get(index)?;
        let (leave, arrive, to) = if segment.start == at {
            (segment.leave, segment.arrive, segment.end)
        } else {
            (segment.arrive, segment.leave, segment.start)
        };
        let (from, end) = (points[at as usize], points[to as usize]);
        if leave == Vec2::ZERO && arrive == Vec2::ZERO {
            path.line_to(end);
        } else {
            path.curve_to(from + leave, end + arrive, end);
        }
        at = to;
    }
    if close {
        path.close_path();
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_blobs_read_as_none() {
        assert!(commands(&[2, 0, 0]).is_none());
        assert!(commands(&[1, 0, 0]).is_none());
        assert!(network(&[255; 40], Vec2::new(1.0, 1.0)).is_none());
        assert!(network(&[], Vec2::new(1.0, 1.0)).is_none());
    }
}
