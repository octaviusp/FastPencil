//! How text looks: aligned columns, and color only where a person is reading a terminal.

use std::io::IsTerminal as _;

#[derive(Clone, Copy)]
pub struct Ui {
    pub color: bool,
    pub width: usize,
}

#[cfg(unix)]
fn terminal_width() -> Option<usize> {
    #[repr(C)]
    struct Size {
        rows: u16,
        columns: u16,
        pixels: [u16; 2],
    }
    unsafe extern "C" {
        fn ioctl(descriptor: i32, request: u64, ...) -> i32;
    }
    const REQUEST: u64 = if cfg!(target_os = "macos") { 0x4008_7468 } else { 0x5413 };
    let mut size = Size { rows: 0, columns: 0, pixels: [0; 2] };
    // SAFETY: `TIOCGWINSZ` writes one `winsize`, whose layout `Size` repeats.
    let failed = unsafe { ioctl(1, REQUEST, &raw mut size) } != 0;
    (!failed && size.columns > 0).then_some(usize::from(size.columns))
}

#[cfg(not(unix))]
fn terminal_width() -> Option<usize> {
    None
}

impl Ui {
    pub fn new() -> Self {
        let terminal = std::io::stdout().is_terminal();
        let asked = std::env::var("COLUMNS").ok().and_then(|text| text.parse().ok());
        let width = asked.or_else(|| terminal.then(terminal_width).flatten()).unwrap_or(100);
        Self { color: terminal && std::env::var_os("NO_COLOR").is_none(), width }
    }

    fn style(self, code: &str, text: &str) -> String {
        if self.color { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_owned() }
    }

    pub fn bold(self, text: &str) -> String {
        self.style("1", text)
    }

    pub fn dim(self, text: &str) -> String {
        self.style("2", text)
    }
}

impl Ui {
    /// Adds dimmed text to a line being written.
    pub fn dim_onto(self, text: &str, out: &mut String) {
        match self.color {
            true => out.push_str(&self.dim(text)),
            false => out.push_str(text),
        }
    }
}

/// `text` cut to `width` characters, with an ellipsis where it was longer.
pub fn clip(text: &str, width: usize) -> String {
    // No text has more characters than bytes, so most need not be counted.
    let broken = text.contains('\n');
    if !broken && (text.len() <= width || text.chars().count() <= width) {
        return text.to_owned();
    }
    let text = text.replace('\n', "⏎");
    if text.chars().count() <= width {
        return text;
    }
    text.chars().take(width.saturating_sub(1)).chain(['…']).collect()
}

/// Rows with each column as wide as its widest cell. The last column is left as it is.
pub fn table(out: &mut String, indent: &str, rows: &[Vec<String>], ui: Ui) {
    let columns = rows.first().map_or(0, Vec::len);
    let widths: Vec<usize> = (0..columns).map(|at| rows.iter().map(|row| row[at].chars().count()).max().unwrap_or(0)).collect();
    for row in rows {
        out.push_str(indent);
        let mut line = String::new();
        for (at, cell) in row.iter().enumerate() {
            if at + 1 == columns {
                line.push_str(&ui.dim(cell));
            } else if widths[at] > 0 {
                line.push_str(cell);
                line.extend(std::iter::repeat_n(' ', widths[at] - cell.chars().count() + 2));
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
}
