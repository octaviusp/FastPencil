//! Reading a row or a column out of a frame with no auto layout, when its children sit cleanly
//! in one: no overlap along the main axis and one shared alignment across it.

/// A child's box in its parent's space.
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cross {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flow {
    pub column: bool,
    pub cross: Cross,
    /// The children in reading order.
    pub order: Vec<usize>,
    pub gap: f32,
    /// What each child after the first needs beyond the shared gap, in reading order.
    pub extra: Vec<f32>,
    /// Before the first child along the main axis, and at the aligned edge across it.
    pub lead: f32,
    pub inset: f32,
    /// The children sit in the middle of the main axis.
    pub centered: bool,
}

/// Positions within a unit are the same position to a designer.
const SLACK: f32 = 1.0;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= SLACK
}

/// `(start, length)` of a box along one axis.
fn along(rect: Rect, column: bool) -> (f32, f32) {
    if column { (rect.y, rect.h) } else { (rect.x, rect.w) }
}

fn cross_align(size: f32, spans: &[(f32, f32)]) -> Option<(Cross, f32)> {
    let (start, length) = *spans.first()?;
    if spans.iter().all(|&(s, l)| close(s + l / 2.0, size / 2.0)) {
        Some((Cross::Center, 0.0))
    } else if spans.iter().all(|&(s, _)| close(s, start)) {
        Some((Cross::Start, start))
    } else if spans.iter().all(|&(s, l)| close(s + l, start + length)) {
        Some((Cross::End, size - start - length))
    } else {
        None
    }
}

fn flow(size: (f32, f32), rects: &[Rect], column: bool) -> Option<Flow> {
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|&a, &b| along(rects[a], column).0.total_cmp(&along(rects[b], column).0));
    let main: Vec<(f32, f32)> = order.iter().map(|&at| along(rects[at], column)).collect();
    let gaps: Vec<f32> = main.windows(2).map(|pair| pair[1].0 - pair[0].0 - pair[0].1).collect();
    if gaps.iter().any(|&gap| gap < -SLACK) {
        return None;
    }
    let (length, breadth) = if column { (size.1, size.0) } else { (size.0, size.1) };
    let across: Vec<(f32, f32)> = rects.iter().map(|&rect| along(rect, !column)).collect();
    let (cross, inset) = cross_align(breadth, &across)?;
    let lead = main.first()?.0;
    let end = main.last().map(|&(start, len)| length - start - len)?;
    // Content that overflows or starts outside its frame is placed, not flowed.
    if lead < -SLACK || inset < -SLACK || end < -SLACK {
        return None;
    }
    let gap = gaps.iter().copied().fold(f32::INFINITY, f32::min);
    let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
    let extra = gaps.iter().map(|&each| if close(each, gap) { 0.0 } else { each - gap }).collect();
    Some(Flow { column, cross, order, gap, extra, lead: lead.max(0.0), inset: inset.max(0.0), centered: close(lead, end) })
}

/// The row or column the children make, preferring the axis they are spread along.
pub fn infer(size: (f32, f32), rects: &[Rect]) -> Option<Flow> {
    let spread = |column| {
        let starts = rects.iter().map(|&rect| along(rect, column).0);
        starts.clone().fold(f32::NEG_INFINITY, f32::max) - starts.fold(f32::INFINITY, f32::min)
    };
    let column = spread(true) >= spread(false);
    flow(size, rects, column).or_else(|| flow(size, rects, !column))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn reads_a_column_with_a_shared_left_edge() {
        let flow = infer((200.0, 100.0), &[rect(16.0, 48.0, 80.0, 20.0), rect(16.0, 16.0, 120.0, 24.0)]).unwrap();
        assert!(flow.column);
        assert_eq!((flow.cross, flow.order, flow.gap, flow.lead, flow.inset), (Cross::Start, vec![1, 0], 8.0, 16.0, 16.0));
    }

    #[test]
    fn centers_a_lone_label() {
        let flow = infer((120.0, 40.0), &[rect(30.0, 12.0, 60.0, 16.0)]).unwrap();
        assert_eq!((flow.cross, flow.centered), (Cross::Center, true));
    }

    #[test]
    fn keeps_uneven_gaps_as_margins() {
        let flow = infer((300.0, 20.0), &[rect(0.0, 0.0, 50.0, 20.0), rect(58.0, 0.0, 50.0, 20.0), rect(140.0, 0.0, 50.0, 20.0)]).unwrap();
        assert!(!flow.column);
        assert_eq!((flow.gap, flow.extra), (8.0, vec![0.0, 24.0]));
    }

    #[test]
    fn leaves_overlapping_or_unaligned_children_absolute() {
        assert!(infer((100.0, 100.0), &[rect(0.0, 0.0, 60.0, 60.0), rect(20.0, 20.0, 60.0, 60.0)]).is_none());
        assert!(infer((300.0, 300.0), &[rect(10.0, 10.0, 20.0, 20.0), rect(90.0, 200.0, 50.0, 20.0)]).is_none());
    }
}
