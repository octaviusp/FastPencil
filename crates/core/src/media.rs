//! Pictures, GIFs and videos on their way into a design. Only the head of a file is read here, by
//! hand: enough to know what it is, how large, and to say plainly why it cannot be used.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

/// More than this would make every later edit of the design slow.
pub const MOST: usize = 100 << 20;
const LONGEST: &str = "30";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
    /// MP4 and MOV.
    Video,
}

/// Why something cannot go in a design as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub says: String,
    /// Whether it is a picture that could be turned into one that can.
    pub picture: bool,
}

/// A file that can go in a design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    pub kind: Kind,
    /// In pixels, as it is seen: a photo taken on its side is told upright.
    pub size: (u32, u32),
    /// What the design knows it by: the SHA-1 of its bytes, as Figma does.
    pub hash: [u8; 20],
    pub bytes: Arc<Vec<u8>>,
}

/// What a script names after `src=`, read before the design is.
pub type Shelf = BTreeMap<String, Result<Media, String>>;

impl Kind {
    /// As the web names it.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Video => "video/mp4",
        }
    }
}

impl Media {
    pub fn new(bytes: Vec<u8>) -> Result<Self, Refused> {
        let no = |says: String| Refused { says, picture: false };
        if bytes.len() > MOST {
            return Err(no(format!("it is {} MB, and {} MB is the most a design takes: make it smaller first", bytes.len() >> 20, MOST >> 20)));
        }
        let (kind, size) = head(&bytes)?;
        if size.0 == 0 || size.1 == 0 {
            return Err(no("the file is damaged: it does not say its size".into()));
        }
        Ok(Self { kind, size, hash: sha1(&bytes), bytes: bytes.into() })
    }

    pub fn name(&self) -> String {
        let hash: String = self.hash.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("{}/{hash}", if self.kind == Kind::Video { "videos" } else { "images" })
    }
}

/// The SHA-256 of some bytes, in hexadecimal.
pub fn sha256(bytes: &[u8]) -> String {
    use std::ffi::{c_int, c_void};
    unsafe extern "C" {
        /// Of libSystem, as below. The context is 104 bytes, of words of 32 bits.
        fn CC_SHA256_Init(context: *mut c_void) -> c_int;
        fn CC_SHA256_Update(context: *mut c_void, data: *const u8, length: u32) -> c_int;
        fn CC_SHA256_Final(digest: *mut u8, context: *mut c_void) -> c_int;
    }
    let (mut context, mut digest) = ([0u64; 32], [0u8; 32]);
    let context = context.as_mut_ptr().cast();
    // SAFETY: the context has room and is begun first; each piece's length fits in 32 bits.
    unsafe {
        CC_SHA256_Init(context);
        bytes.chunks(1 << 30).for_each(|piece| _ = CC_SHA256_Update(context, piece.as_ptr(), piece.len() as u32));
        CC_SHA256_Final(digest.as_mut_ptr(), context);
    }
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha1(bytes: &[u8]) -> [u8; 20] {
    unsafe extern "C" {
        /// Of libSystem, which uses the processor's own instructions for it.
        fn CC_SHA1(data: *const u8, length: u32, digest: *mut u8) -> *mut u8;
    }
    let mut digest = [0; 20];
    // SAFETY: it reads `length` bytes, which fit in 32 bits by `MOST`, and writes twenty.
    unsafe { CC_SHA1(bytes.as_ptr(), bytes.len() as u32, digest.as_mut_ptr()) };
    digest
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?).into())
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// What a file is and how large, by its first bytes and not by its name.
pub fn head(bytes: &[u8]) -> Result<(Kind, (u32, u32)), Refused> {
    let damaged = |what: &str| Refused { says: format!("the {what} is damaged or was cut short"), picture: false };
    let turn = |what: &str| Refused { says: format!("{what} is not kept in a design: turn it into PNG or JPEG first (sips -s format png <file> --out <file.png>)"), picture: true };
    let no = |says: &str| Refused { says: says.into(), picture: false };
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).trim_start_matches('\u{feff}').trim_start().to_lowercase();
    match bytes {
        [] => Err(no("the file is empty")),
        [0x89, b'P', b'N', b'G', ..] => png(bytes).map(|size| (Kind::Png, size)).ok_or_else(|| damaged("PNG")),
        [0xff, 0xd8, 0xff, ..] => jpeg(bytes).map(|size| (Kind::Jpeg, size)).ok_or_else(|| damaged("JPEG")),
        [b'G', b'I', b'F', b'8', ..] => gif(bytes).map(|size| (Kind::Gif, size)).ok_or_else(|| damaged("GIF")),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => webp(bytes).map(|size| (Kind::Webp, size)).ok_or_else(|| damaged("WebP")),
        [_, _, _, _, b'f', b't', b'y', b'p', a, b, c, d, ..] => match &[*a, *b, *c, *d] {
            b"heic" | b"heix" | b"hevc" | b"mif1" | b"msf1" => Err(turn("HEIC")),
            b"avif" | b"avis" => Err(turn("AVIF")),
            _ => video(bytes).map(|size| (Kind::Video, size)).ok_or_else(|| damaged("video")),
        },
        // QuickTime from before `ftyp`.
        [_, _, _, _, b'm', b'o', b'o', b'v', ..] | [_, _, _, _, b'w', b'i', b'd', b'e', ..] | [_, _, _, _, b'm', b'd', b'a', b't', ..] => video(bytes).map(|size| (Kind::Video, size)).ok_or_else(|| damaged("video")),
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Err(no("WebM and MKV do not play on a Mac: turn it into MP4 first (ffmpeg -i <file> <file.mp4>)")),
        [b'I', b'I', b'*', 0, ..] | [b'M', b'M', 0, b'*', ..] => Err(turn("TIFF")),
        [b'B', b'M', ..] => Err(turn("BMP")),
        [b'%', b'P', b'D', b'F', ..] => Err(turn("PDF")),
        _ if start.contains("<svg") => Err(no("SVG is not taken yet: export it as PNG first")),
        _ if start.starts_with("<!doctype") || start.starts_with("<html") => Err(no("that is a web page, not a picture: open it, and copy the address of the picture itself")),
        _ => Err(no("it is no picture or video known here: use PNG, JPEG, GIF, WebP, MP4 or MOV")),
    }
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    (bytes.get(12..16)? == b"IHDR").then_some(())?;
    Some((be32(bytes, 16)?, be32(bytes, 20)?))
}

fn gif(bytes: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| Some(u32::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?)));
    Some((side(6)?, side(8)?))
}

/// How long each frame of a GIF or an animated WebP stays, in seconds. A still has one or none.
pub fn frames(bytes: &[u8]) -> Vec<f32> {
    match bytes {
        [b'G', b'I', b'F', b'8', ..] => gif_frames(bytes),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => webp_frames(bytes),
        _ => Vec::new(),
    }
}

/// What browsers do with frames that ask for no time at all.
fn stays(milliseconds: u32) -> f32 {
    if milliseconds <= 10 { 0.1 } else { milliseconds as f32 / 1000.0 }
}

fn gif_frames(bytes: &[u8]) -> Vec<f32> {
    let colors = |flags: u8| if flags & 0x80 == 0 { 0 } else { 3 << ((flags & 7) + 1) };
    let mut found = Vec::new();
    let mut read = || {
        let mut at = 13 + colors(*bytes.get(10)?);
        let mut wait = 0;
        loop {
            match *bytes.get(at)? {
                // An extension: the one before an image says how long it stays.
                0x21 => {
                    if *bytes.get(at + 1)? == 0xf9 {
                        wait = u32::from(u16::from_le_bytes([*bytes.get(at + 4)?, *bytes.get(at + 5)?])) * 10;
                    }
                    at += 2;
                }
                0x2c => {
                    found.push(stays(wait));
                    at += 11 + colors(*bytes.get(at + 9)?);
                }
                _ => return None::<()>,
            }
            // Both end in blocks that say their length, the last one empty.
            while *bytes.get(at)? != 0 {
                at += 1 + usize::from(bytes[at]);
            }
            at += 1;
        }
    };
    read();
    found
}

fn webp_frames(bytes: &[u8]) -> Vec<f32> {
    let mut found = Vec::new();
    let mut at = 12;
    while let Some(size) = bytes.get(at + 4..at + 8).and_then(|size| size.try_into().ok()).map(u32::from_le_bytes) {
        if let (Some(b"ANMF"), Some(&[a, b, c])) = (bytes.get(at..at + 4), bytes.get(at + 20..at + 23)) {
            found.push(stays(u32::from_le_bytes([a, b, c, 0])));
        }
        at += 8 + (size as usize).next_multiple_of(2);
    }
    found
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    let at = |at: usize| bytes.get(at).copied().map(u32::from);
    match bytes.get(12..16)? {
        b"VP8X" => Some((1 + (at(24)? | at(25)? << 8 | at(26)? << 16), 1 + (at(27)? | at(28)? << 8 | at(29)? << 16))),
        b"VP8L" => {
            let bits = at(21)? | at(22)? << 8 | at(23)? << 16 | at(24)? << 24;
            Some((1 + (bits & 0x3fff), 1 + (bits >> 14 & 0x3fff)))
        }
        b"VP8 " => Some(((at(26)? | at(27)? << 8) & 0x3fff, (at(28)? | at(29)? << 8) & 0x3fff)),
        _ => None,
    }
}

fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    let mut sideways = false;
    loop {
        // Any number of fill bytes may come before a marker.
        while *bytes.get(at)? == 0xff && *bytes.get(at + 1)? == 0xff {
            at += 1;
        }
        (*bytes.get(at)? == 0xff).then_some(())?;
        let (marker, length) = (*bytes.get(at + 1)?, be16(bytes, at + 2)? as usize);
        match marker {
            0xe1 => sideways |= bytes.get(at + 4..(at + 2 + length).min(bytes.len())).and_then(orientation).is_some_and(|way| way >= 5),
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                let (tall, wide) = (be16(bytes, at + 5)?, be16(bytes, at + 7)?);
                return Some(if sideways { (tall, wide) } else { (wide, tall) });
            }
            0xd9 | 0xda => return None,
            _ => {}
        }
        at += 2 + length.max(2);
    }
}

/// How a photo was held, by its EXIF: five and more is on its side.
fn orientation(exif: &[u8]) -> Option<u16> {
    let tiff = exif.strip_prefix(b"Exif\0\0")?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let two = |at: usize| tiff.get(at..at + 2)?.try_into().ok().map(|bytes| if big { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) });
    let four = |at: usize| tiff.get(at..at + 4)?.try_into().ok().map(|bytes| if big { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) } as usize);
    let first = four(4)?;
    let entries = usize::from(two(first)?);
    (0..entries).map(|entry| first + 2 + entry * 12).find(|&at| two(at) == Some(0x0112)).and_then(|at| two(at + 8))
}

/// The boxes of an MP4 or MOV, one after the other: what each is, and what it holds.
fn boxes(bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        let (length, name) = (be32(rest, 0)? as usize, rest.get(4..8)?);
        let (head, length) = match length {
            0 => (8, rest.len()),
            1 => (16, usize::try_from(u64::from_be_bytes(rest.get(8..16)?.try_into().ok()?)).ok()?),
            length => (8, length),
        };
        let held = rest.get(head..length.min(rest.len()))?;
        rest = rest.get(length..).unwrap_or_default();
        Some((name, held))
    })
}

fn inside<'a>(bytes: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    boxes(bytes).find(|(known, _)| *known == name).map(|(_, held)| held)
}

/// The size of the first track with a picture, turned as it says.
fn video(bytes: &[u8]) -> Option<(u32, u32)> {
    boxes(inside(bytes, b"moov")?).filter(|(name, _)| *name == b"trak").find_map(|(_, track)| {
        let seen = inside(inside(track, b"mdia")?, b"hdlr")?.get(8..12)? == b"vide";
        let head = inside(track, b"tkhd").filter(|_| seen)?;
        // Its dates take twice the room from version 1 on.
        let matrix = if head.first()? == &1 { 52 } else { 40 };
        let (wide, tall) = (be32(head, matrix + 36)? >> 16, be32(head, matrix + 40)? >> 16);
        // Where the matrix sends the point right of the origin: down, if it is on its side.
        let sideways = be32(head, matrix)? == 0 && be32(head, matrix + 4)? != 0;
        (wide > 0 && tall > 0).then_some(if sideways { (tall, wide) } else { (wide, tall) })
    })
}

/// Reads a path or an address.
pub fn load(from: &str) -> Result<Vec<u8>, String> {
    if from.starts_with("https://") || from.starts_with("http://") {
        return download(from);
    }
    if from.contains("://") {
        return Err("only http and https addresses are read".into());
    }
    let path = match from.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(from),
    };
    let found = std::fs::metadata(&path).map_err(|error| crate::said(&error))?;
    if found.is_dir() {
        return Err("it is a folder: name a file".into());
    }
    if found.len() > MOST as u64 {
        return Err(format!("it is {} MB, and {} MB is the most a design takes: make it smaller first", found.len() >> 20, MOST >> 20));
    }
    std::fs::read(&path).map_err(|error| crate::said(&error))
}

/// Fetches an address with the system's own curl, which brings no library along: with no settings
/// of the person's, nothing but the web, and an end to time and size.
fn download(from: &str) -> Result<Vec<u8>, String> {
    let most = MOST.to_string();
    let limits = ["-q", "--silent", "--fail", "--location", "--globoff", "--max-redirs", "5", "--connect-timeout", "8", "--max-time", LONGEST, "--max-filesize", &most, "--proto", "=https,http", "--proto-redir", "=https,http"];
    let done = Command::new("/usr/bin/curl").args(limits).args(["--write-out", "%{stderr}%{http_code}", "--url", from]).stdin(Stdio::null()).output();
    let done = done.map_err(|error| crate::said(&error))?;
    if done.status.success() {
        return Ok(done.stdout);
    }
    // Over HTTP/2 curl ends a refusal as it does a broken line, so the site's answer goes first.
    let answer: u16 = String::from_utf8_lossy(&done.stderr).trim().parse().unwrap_or(0);
    Err(match done.status.code() {
        _ if matches!(answer, 401 | 403) => "that site does not hand it out: save the picture, then use the file".into(),
        _ if matches!(answer, 404 | 410) => "there is nothing at that address (404): check it".into(),
        _ if answer >= 400 => format!("the site answered {answer}: check the address"),
        Some(3) => "that is not an address".into(),
        Some(6) => "there is no such site, or no network".into(),
        Some(7) => "the site does not answer".into(),
        Some(28) => format!("it took more than {LONGEST} s: save the picture, then use the file"),
        Some(63) => format!("it is more than {} MB, the most a design takes", MOST >> 20),
        Some(35 | 51 | 58 | 60) => "the site's certificate is not to be trusted".into(),
        _ => "it could not be downloaded".into(),
    })
}

/// Reads all that a script names, at once and each thing once, while nobody waits for the design.
pub fn gather(script: &str) -> Shelf {
    let named = crate::edit::sources(script);
    std::thread::scope(|scope| {
        let read: Vec<_> = named.into_iter().map(|from| (from.clone(), scope.spawn(move || Media::new(load(&from)?).map_err(|refused| refused.says)))).collect();
        read.into_iter().map(|(from, read)| (from, read.join().unwrap_or_else(|_| Err("it could not be read".into())))).collect()
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The head of a PNG, which is all that is read of it.
    pub fn a_png(wide: u32, tall: u32) -> Vec<u8> {
        [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &wide.to_be_bytes(), &tall.to_be_bytes(), &[8, 6, 0, 0, 0]].concat()
    }

    fn a_box(name: &[u8; 4], held: &[u8]) -> Vec<u8> {
        [&(held.len() as u32 + 8).to_be_bytes()[..], name, held].concat()
    }

    pub fn a_video(wide: u32, tall: u32, sideways: bool) -> Vec<u8> {
        let track = |kind: &[u8; 4], wide: u32, tall: u32| {
            let mut head = vec![0; 40];
            let (a, b) = if sideways { (0, 0x10000u32) } else { (0x10000u32, 0) };
            [a, b, 0, 0, 0, 0, 0, 0, 0x4000_0000, wide << 16, tall << 16].iter().for_each(|word: &u32| head.extend(word.to_be_bytes()));
            a_box(b"trak", &[a_box(b"tkhd", &head), a_box(b"mdia", &a_box(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat()))].concat())
        };
        [a_box(b"ftyp", b"isom\0\0\0\0"), a_box(b"free", &[0; 9]), a_box(b"mdat", &[7; 50]), a_box(b"moov", &[track(b"soun", 0, 0), track(b"vide", wide, tall)].concat())].concat()
    }

    #[test]
    fn a_hash_is_the_one_all_know() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn knows_a_file_by_its_head() {
        let gif = b"GIF89a\x40\x01\xf0\x00".to_vec();
        let mut jpeg = b"\xff\xd8\xff\xe0\0\x04AB\xff\xff\xc2\0\x11\x08".to_vec();
        jpeg.extend([0x01, 0x2c, 0x02, 0x58, 3]);
        // The same, held on its side by its EXIF.
        let exif = [&b"\xff\xd8\xff\xe1\0\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0"[..], &jpeg[2..]].concat();
        let webp = |kind: &[u8; 4], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", &kind[..], &[0; 4], rest].concat();
        for (bytes, kind, size) in [
            (a_png(800, 600), Kind::Png, (800, 600)),
            (gif, Kind::Gif, (320, 240)),
            (jpeg, Kind::Jpeg, (600, 300)),
            (exif, Kind::Jpeg, (300, 600)),
            (webp(b"VP8X", &[0, 0, 0, 0, 0x7f, 0x02, 0, 0xdf, 0x01, 0]), Kind::Webp, (640, 480)),
            (webp(b"VP8L", &[0x2f, 0x7f, 0xc2, 0x77, 0]), Kind::Webp, (640, 480)),
            (a_video(1920, 1080, false), Kind::Video, (1920, 1080)),
            (a_video(1920, 1080, true), Kind::Video, (1080, 1920)),
        ] {
            assert_eq!(head(&bytes), Ok((kind, size)), "{kind:?}");
            // Cut anywhere, it is told and never a crash.
            (0..bytes.len()).for_each(|end| _ = head(&bytes[..end]));
        }
    }

    #[test]
    fn says_why_a_file_cannot_be_used() {
        for (bytes, says, picture) in [
            (&b""[..], "empty", false),
            (b"\x89PNG\r\n", "PNG is damaged", false),
            (b"\0\0\0\x18ftypheic\0\0\0\0", "HEIC", true),
            (b"\x1a\x45\xdf\xa3rest", "MP4", false),
            (b"  <!DOCTYPE html><html>", "web page", false),
            (b"<?xml version=\"1.0\"?><svg>", "SVG", false),
            (b"hello", "PNG, JPEG, GIF", false),
        ] {
            let refused = head(bytes).unwrap_err();
            assert!(refused.says.contains(says) && refused.picture == picture, "{refused:?}");
        }
        assert!(load("ftp://a.b/c.png").unwrap_err().contains("http"));
        assert!(load("/nowhere/at/all.png").unwrap_err().contains("no such file"));
    }

    #[test]
    fn knows_how_long_each_frame_stays() {
        let frame = |wait: u8| [&[0x21, 0xf9, 4, 0, wait, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4c, 1, 0][..]].concat();
        let gif = [&b"GIF89a\x01\0\x01\0\x80\0\0"[..], &[0; 6], &frame(5), &frame(0), &[0x3b]].concat();
        assert_eq!(frames(&gif), [0.05, 0.1]);
        (0..gif.len()).for_each(|end| assert!(frames(&gif[..end]).len() <= 2));
        let webp = [&b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0"[..], &[0; 10], b"ANMF\x10\0\0\0", &[0; 12], &[40, 0, 0, 0]].concat();
        assert_eq!(frames(&webp), [0.04]);
        assert!(frames(&a_png(1, 1)).is_empty());
    }

    #[test]
    fn a_hash_is_the_one_everyone_has() {
        assert_eq!(sha1(b"abc")[..4], [0xa9, 0x99, 0x3e, 0x36]);
    }
}
