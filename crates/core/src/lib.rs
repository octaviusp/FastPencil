//! FastPencil's document core: open a `.fig`, build what a screen or a terminal shows from it,
//! and write edits back without touching the rest of the file.

pub mod acts;
pub mod ascii;
pub mod code;
pub mod components;
pub mod coretext;
pub mod edit;
pub mod file;
pub mod gradient;
pub mod highlight;
pub mod json;
pub mod kiwi;
pub mod life;
pub mod lint;
pub mod live;
pub mod media;
pub mod online;
pub mod pack;
pub mod page;
pub mod path;
pub mod project;
pub mod rig;
pub mod scene;
pub mod select;
pub mod shader;
pub mod tokens;
pub mod variants;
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
            Self::Io(path, error) => write!(f, "{}: {}", path.display(), said(error)),
            Self::Fig(error) => error.fmt(f),
            Self::Edit(message) => f.write_str(message),
        }
    }
}

/// What the system answered, in words that say what to do next.
pub fn said(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match error.kind() {
        // One of ours says more already.
        _ if error.raw_os_error().is_none() => error.to_string(),
        ErrorKind::NotFound => "there is no such file or folder".into(),
        ErrorKind::AlreadyExists => "it is there already: use it, or take another name".into(),
        ErrorKind::PermissionDenied => "this Mac does not let you read or write there: use another folder".into(),
        ErrorKind::StorageFull => "the disk is full, so nothing was written: free some room and send it again".into(),
        ErrorKind::ReadOnlyFilesystem => "that disk cannot be written: use another folder".into(),
        ErrorKind::IsADirectory => "it is a folder: name a file".into(),
        ErrorKind::NotADirectory => "a part of that path is a file, not a folder".into(),
        _ => error.to_string(),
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
