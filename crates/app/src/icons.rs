//! The interface's icons: seven by seven cells, drawn by the canvas's own renderer.

use kurbo::{Affine, BezPath, Rect, Shape};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Frame,
    Rect,
    Ellipse,
    Text,
    Component,
    Instance,
    Search,
    Plus,
    Minus,
    Close,
    Copy,
    Pages,
    Vector,
    Image,
    Group,
    Row,
    Column,
    Home,
    Folder,
    Open,
    Export,
    /// A design online.
    Cloud,
    Share,
    Code,
    Check,
    Play,
    /// What is highlighted.
    Mark,
    /// An agent's pointer, and the dark edge around it.
    Cursor,
    CursorEdge,
    /// The versions of something, one over the other.
    Variants,
    Send,
    Stop,
    Terminal,
    /// What is folded, and what is not.
    Folded,
    Unfolded,
    /// The marks of the agents' makers.
    Claude,
    Codex,
}

/// Cells on a side.
pub const CELLS: usize = 7;
/// How far the edge goes past the pointer's cells, as a share of one.
const EDGE: f64 = 0.5;

impl Icon {
    fn cells(self) -> [&'static str; CELLS] {
        match self {
            Self::Frame => ["##...##", "#.....#", ".......", ".......", ".......", "#.....#", "##...##"],
            Self::Rect => ["#######", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#######"],
            Self::Ellipse => ["..###..", ".#...#.", "#.....#", "#.....#", "#.....#", ".#...#.", "..###.."],
            Self::Text => ["#######", "#..#..#", "...#...", "...#...", "...#...", "...#...", "..###.."],
            Self::Component => ["...#...", "..#.#..", ".#.#.#.", "#.#.#.#", ".#.#.#.", "..#.#..", "...#..."],
            Self::Instance => ["...#...", "..#.#..", ".#...#.", "#.....#", ".#...#.", "..#.#..", "...#..."],
            Self::Search => [".###...", "#...#..", "#...#..", "#...#..", ".###...", ".....#.", "......#"],
            Self::Plus => [".......", "...#...", "...#...", ".#####.", "...#...", "...#...", "......."],
            Self::Minus => [".......", ".......", ".......", ".#####.", ".......", ".......", "......."],
            Self::Close => [".......", ".#...#.", "..#.#..", "...#...", "..#.#..", ".#...#.", "......."],
            Self::Copy => ["#####..", "#...#..", "#.#####", "#.#...#", "###...#", "..#...#", "..#####"],
            Self::Pages => ["..#####", ".......", ".#####.", ".......", "#####..", ".......", "......."],
            Self::Vector => ["....###", "....#.#", "..#####", ".#.....", "###....", "#.#....", "###...."],
            Self::Image => ["#######", "#.....#", "#.#...#", "#....##", "#..####", "#.#####", "#######"],
            Self::Group => ["##.#.##", "#.....#", "..###..", "#.###.#", "..###..", "#.....#", "##.#.##"],
            Self::Row => ["###.###", "#.#.#.#", "#.#.#.#", "#.#.#.#", "#.#.#.#", "#.#.#.#", "###.###"],
            Self::Column => ["#######", "#.....#", "#######", ".......", "#######", "#.....#", "#######"],
            Self::Home => ["...#...", "..#.#..", ".#...#.", "#.....#", ".#...#.", ".#...#.", ".#####."],
            Self::Folder => ["###....", "#..####", "#.....#", "#.....#", "#.....#", "#.....#", "#######"],
            Self::Open => [".......", "...####", ".....##", "....#.#", "...#..#", "..#....", ".#....."],
            Self::Export => ["...#...", "..###..", ".#.#.#.", "...#...", "#..#..#", "#.....#", "#######"],
            Self::Cloud => ["..###..", ".#...#.", "#..#..#", "#.###.#", ".#.#.#.", "...#...", "...#..."],
            Self::Share => [".....##", ".....##", "..##...", "##.....", "..##...", ".....##", ".....##"],
            Self::Code => [".......", "..#.#..", ".#...#.", "#.....#", ".#...#.", "..#.#..", "......."],
            Self::Check => [".......", "......#", ".....#.", "#...#..", ".#.#...", "..#....", "......."],
            Self::Play => [".#.....", ".###...", ".#####.", ".######", ".#####.", ".###...", ".#....."],
            Self::Mark => ["...#...", "...#...", "..#.#..", "##...##", "..#.#..", "...#...", "...#..."],
            Self::Variants => ["#####..", "#...#..", "#...###", "#...#.#", "#####.#", "..#...#", "..#####"],
            Self::Send => ["...#...", "..###..", ".#.#.#.", "#..#..#", "...#...", "...#...", "...#..."],
            Self::Stop => [".......", ".#####.", ".#####.", ".#####.", ".#####.", ".#####.", "......."],
            Self::Terminal => ["#......", ".#.....", "..#....", ".#.....", "#......", ".......", "...####"],
            Self::Folded => [".......", "..#....", "...#...", "....#..", "...#...", "..#....", "......."],
            Self::Unfolded => [".......", ".......", ".#...#.", "..#.#..", "...#...", ".......", "......."],
            // They have a drawing of their own.
            Self::Claude | Self::Codex => ["......."; CELLS],
            Self::Cursor | Self::CursorEdge => ["#......", "##.....", "###....", "####...", "#####..", "###....", "#..#..."],
        }
    }

    /// The drawing of a mark that is no cells, in a box as large as theirs.
    fn drawn(self) -> Option<BezPath> {
        let svg = match self {
            Self::Claude => include_str!("logos/claude.svg"),
            Self::Codex => include_str!("logos/codex.svg"),
            _ => return None,
        };
        let path = BezPath::from_svg(svg.split_once(" d=\"")?.1.split('"').next()?).ok()?;
        Some(Affine::scale(CELLS as f64 / 24.0) * path)
    }

    /// Its cells, each one unit wide: those side by side in a row are one box.
    pub fn outline(self) -> BezPath {
        if let Some(path) = self.drawn() {
            return path;
        }
        let mut path = BezPath::new();
        let edge = if self == Self::CursorEdge { EDGE } else { 0.0 };
        for (y, row) in self.cells().iter().enumerate() {
            let mut from = 0;
            for run in row.split('.') {
                let to = from + run.len();
                if !run.is_empty() {
                    path.extend(Rect::new(from as f64, y as f64, to as f64, y as f64 + 1.0).inset(edge).path_elements(0.1));
                }
                from = to + 1;
            }
        }
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_covers_its_cells_and_nothing_else() {
        for icon in [Icon::Home, Icon::Search, Icon::Component, Icon::Text, Icon::Mark, Icon::Cursor] {
            let (path, cells) = (icon.outline(), icon.cells());
            for (y, row) in cells.iter().enumerate() {
                assert_eq!(row.len(), CELLS, "{icon:?}");
                for (x, cell) in row.bytes().enumerate() {
                    let on = path.contains(kurbo::Point::new(x as f64 + 0.5, y as f64 + 0.5));
                    assert_eq!(on, cell == b'#', "{icon:?} at {x} {y}");
                }
            }
        }
        for mark in [Icon::Claude, Icon::Codex] {
            let around = mark.outline().bounding_box();
            assert!(around.width() > 6.0 && Rect::new(0.0, 0.0, 7.0, 7.0).inset(0.1).union(around).width() < 7.3, "{mark:?} {around:?}");
        }
        // The edge goes around all of the pointer.
        assert_eq!(Icon::CursorEdge.outline().bounding_box(), Icon::Cursor.outline().bounding_box().inset(EDGE));
    }
}
