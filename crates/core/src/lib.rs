//! FastPencil's document core: open a `.fig`, build what a screen or a terminal shows from it,
//! and write edits back without touching the rest of the file.

pub mod ascii;
pub mod code;
pub mod components;
pub mod coretext;
pub mod edit;
pub mod file;
pub mod kiwi;
pub mod live;
pub mod page;
pub mod path;
pub mod scene;
pub mod select;
pub mod tokens;
pub mod workspace;

pub use file::FigFile;

use std::path::PathBuf;

#[derive(Debug)]
pub enum Error {
    Io(PathBuf, std::io::Error),
    Fig(open_pencil_fig::Error),
    /// A request the document cannot take, in words the person asking can act on.
    Edit(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Fig(error) => error.fmt(f),
            Self::Edit(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

impl From<open_pencil_fig::Error> for Error {
    fn from(error: open_pencil_fig::Error) -> Self {
        Self::Fig(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn deflate(bytes: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(bytes, 6)
}

fn inflate(bytes: &[u8], size: usize) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_with_limit(bytes, size).ok()
}

fn crc32(bytes: &[u8]) -> u32 {
    rawzip::crc32(bytes)
}
