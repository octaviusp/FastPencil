//! The interface's icons: strokes on a 16-unit square, drawn by the canvas's own renderer.

use kurbo::{BezPath, Cap, Join, Stroke, StrokeOpts};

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
    Close,
    Copy,
    Layers,
    Vector,
    Image,
    Group,
    Row,
    Column,
    Home,
    Folder,
    Export,
    Code,
    Check,
    Play,
    /// A light, on what is highlighted.
    Spark,
    /// An agent's pointer, and the line around it.
    Cursor,
    CursorEdge,
}

impl Icon {
    fn drawing(self) -> &'static str {
        match self {
            Self::Frame => "M5 2 V14 M11 2 V14 M2 5 H14 M2 11 H14",
            Self::Rect => "M4.5 3 H11.5 A1.5 1.5 0 0 1 13 4.5 V11.5 A1.5 1.5 0 0 1 11.5 13 H4.5 A1.5 1.5 0 0 1 3 11.5 V4.5 A1.5 1.5 0 0 1 4.5 3 Z",
            Self::Ellipse => "M13.2 8 A5.2 5.2 0 0 1 2.8 8 A5.2 5.2 0 0 1 13.2 8 Z",
            Self::Text => "M3.5 5 V3.2 H12.5 V5 M8 3.2 V12.8 M6.3 12.8 H9.7",
            Self::Component => "M8 1.8 L10.2 4 L8 6.2 L5.8 4 Z M12 5.8 L14.2 8 L12 10.2 L9.8 8 Z M8 9.8 L10.2 12 L8 14.2 L5.8 12 Z M4 5.8 L6.2 8 L4 10.2 L1.8 8 Z",
            Self::Instance => "M8 2.2 L13.8 8 L8 13.8 L2.2 8 Z",
            Self::Search => "M11 7 A4 4 0 0 1 3 7 A4 4 0 0 1 11 7 Z M10 10 L13.2 13.2",
            Self::Plus => "M8 3.5 V12.5 M3.5 8 H12.5",
            Self::Close => "M4.8 4.8 L11.2 11.2 M11.2 4.8 L4.8 11.2",
            Self::Copy => "M7 5.5 H12 A1.3 1.3 0 0 1 13.3 6.8 V12 A1.3 1.3 0 0 1 12 13.3 H7 A1.3 1.3 0 0 1 5.7 12 V6.8 A1.3 1.3 0 0 1 7 5.5 Z M3.6 10.3 A1.2 1.2 0 0 1 2.7 9.1 V4 A1.3 1.3 0 0 1 4 2.7 H9.1 A1.2 1.2 0 0 1 10.3 3.6",
            Self::Layers => "M8 2.4 L14 5.6 L8 8.8 L2 5.6 Z M2.6 8.6 L8 11.4 L13.4 8.6 M2.6 11 L8 13.8 L13.4 11",
            Self::Vector => "M3 12.5 C3 6.5 6 3.5 12.5 3.5 M1.8 11.3 H4.2 V13.7 H1.8 Z M11.3 2.3 H13.7 V4.7 H11.3 Z",
            Self::Image => "M4 3 H12 A1.2 1.2 0 0 1 13.2 4.2 V11.8 A1.2 1.2 0 0 1 12 13 H4 A1.2 1.2 0 0 1 2.8 11.8 V4.2 A1.2 1.2 0 0 1 4 3 Z M3 11 L6.4 7.6 L9 10.2 L10.4 8.8 L13 11.4",
            Self::Group => "M3 5 V3 H5 M11 3 H13 V5 M13 11 V13 H11 M5 13 H3 V11 M6 6 H10 V10 H6 Z",
            Self::Row => "M3 4 H6.4 V12 H3 Z M9.6 4 H13 V12 H9.6 Z",
            Self::Column => "M4 3 H12 V6.4 H4 Z M4 9.6 H12 V13 H4 Z",
            Self::Home => "M2.8 7.4 L8 3 L13.2 7.4 M4.2 6.4 V13 H11.8 V6.4",
            Self::Folder => "M2.4 4.6 A1 1 0 0 1 3.4 3.6 H6.2 L7.6 5.2 H12.6 A1 1 0 0 1 13.6 6.2 V11.4 A1 1 0 0 1 12.6 12.4 H3.4 A1 1 0 0 1 2.4 11.4 Z",
            Self::Export => "M8 10 V2.6 M5 5.4 L8 2.4 L11 5.4 M3 9.6 V12 A1.2 1.2 0 0 0 4.2 13.2 H11.8 A1.2 1.2 0 0 0 13 12 V9.6",
            Self::Code => "M5.6 4.4 L2 8 L5.6 11.6 M10.4 4.4 L14 8 L10.4 11.6",
            Self::Check => "M3.4 8.4 L6.6 11.6 L12.8 4.8",
            Self::Play => "M5 3.4 L12.4 8 L5 12.6 Z",
            Self::Spark => "M8 1.8 C8.5 5.6 10.4 7.5 14.2 8 C10.4 8.5 8.5 10.4 8 14.2 C7.5 10.4 5.6 8.5 1.8 8 C5.6 7.5 7.5 5.6 8 1.8 Z",
            Self::Cursor | Self::CursorEdge => "M2 2 L14.2 6.9 L8.9 8.9 L6.9 14.2 Z",
        }
    }

    pub fn outline(self) -> BezPath {
        let path = BezPath::from_svg(self.drawing()).expect("the drawings above are valid");
        if self == Self::Cursor {
            return path;
        }
        let style = Stroke::new(if self == Self::CursorEdge { 2.6 } else { 1.25 }).with_caps(Cap::Round).with_join(Join::Round);
        kurbo::stroke(path, &style, &StrokeOpts::default(), 0.01)
    }
}
