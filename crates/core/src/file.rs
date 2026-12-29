//! An open `.fig` file: the document upstream's reader indexes, the archive's images, and a
//! writer that copies everything an edit leaves alone.

use std::fs::File;
use std::path::{Path, PathBuf};

use memmap2::Mmap;
use open_pencil_fig::kiwi::{Reader, Span};
use open_pencil_fig::{Canvas, Document, Kind, container};

use crate::kiwi::varuint;
use crate::{Error, Result};

/// One archive entry, by where its stored bytes sit in the file.
struct Entry {
    name: String,
    crc: u32,
    method: u16,
    data: std::ops::Range<usize>,
    size: u32,
}

/// A file's bytes: mapped, or read where another program may cut the file short meanwhile.
enum Bytes {
    Mapped(Mmap),
    Read(Vec<u8>),
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Mapped(map) => map,
            Self::Read(bytes) => bytes,
        }
    }
}

/// What tells one version of a file on disk from another.
type Stamp = (u64, u64, std::time::SystemTime);

fn stamp(metadata: &std::fs::Metadata) -> Option<Stamp> {
    #[cfg(unix)]
    let place = std::os::unix::fs::MetadataExt::ino(metadata);
    #[cfg(not(unix))]
    let place = 0;
    Some((place, metadata.len(), metadata.modified().ok()?))
}

/// A file written beside the one it will replace, and gone if it does not.
struct Ready {
    part: PathBuf,
    to: PathBuf,
    /// Whether it replaces the file it was read from.
    ours: bool,
    stamp: Option<Stamp>,
}

impl Drop for Ready {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Keeps other FastPencil processes from writing in a folder until it is dropped. The folder is
/// what is locked: saves replace the file itself, and a lock file would litter projects.
pub struct Lock(#[allow(dead_code)] File);

pub fn lock(path: &Path) -> Result<Lock> {
    let path = path.canonicalize().map_err(|error| Error::Io(path.to_path_buf(), error))?;
    lock_folder(path.parent().unwrap_or(&path))
}

/// As [`lock`], for the folder itself.
pub fn lock_folder(folder: &Path) -> Result<Lock> {
    let held = File::open(folder).and_then(|file| file.lock().map(|()| file));
    held.map(Lock).map_err(|error| Error::Io(folder.to_path_buf(), error))
}

fn map(file: &File) -> std::io::Result<Bytes> {
    // SAFETY: the map is read only, and saves replace the file by rename, so the bytes behind
    // a map stay those of the inode it opened. What is kept open maps a copy of its own.
    unsafe { Mmap::map(file) }.map(Bytes::Mapped)
}

pub struct FigFile {
    pub path: PathBuf,
    /// The first number of the ids of layers made from here on, where the design is also changed
    /// elsewhere. Without one a layer goes on from those near it.
    pub session: Option<u32>,
    /// The version this was read from or last written as.
    stamp: Option<Stamp>,
    pub doc: Document,
    /// The binary schema, kept to write the canvas back.
    schema: Vec<u8>,
    archive: Option<Bytes>,
    entries: Vec<Entry>,
    /// Pictures and videos put in since it was read: name, checksum and bytes.
    added: Vec<(String, u32, std::sync::Arc<Vec<u8>>)>,
    /// Every blob the message holds: path commands, vector networks.
    blobs: Vec<Span>,
}

fn read_entries(bytes: &[u8]) -> Result<Vec<Entry>> {
    let damaged = |_| Error::Fig(open_pencil_fig::Error::Archive);
    let archive = rawzip::ZipArchive::from_slice(bytes).map_err(damaged)?;
    let mut entries = Vec::new();
    for entry in archive.entries() {
        let entry = entry.map_err(damaged)?;
        let name = String::from_utf8_lossy(entry.file_path().as_ref()).into_owned();
        let method = match entry.compression_method() {
            rawzip::CompressionMethod::STORE => 0,
            rawzip::CompressionMethod::DEFLATE => 8,
            _ => return Err(open_pencil_fig::Error::Archive.into()),
        };
        let size = entry.uncompressed_size_hint() as u32;
        let stored = archive.get_entry(entry.wayfinder()).map_err(damaged)?;
        let data = stored.data();
        let start = data.as_ptr() as usize - bytes.as_ptr() as usize;
        entries.push(Entry { name, crc: entry.crc32(), method, data: start..start + data.len(), size });
    }
    Ok(entries)
}

impl FigFile {
    /// Opens a file to use it at once. To keep it open, use [`FigFile::open_kept`].
    pub fn open(path: &Path) -> Result<Self> {
        let context = |error| Error::Io(path.to_path_buf(), error);
        let file = File::open(path).map_err(context)?;
        let stamp = stamp(&file.metadata().map_err(context)?);
        Self::read(path, map(&file).map_err(context)?, stamp)
    }

    /// Opens a file to change it: every byte is read at once, so what other programs do to the
    /// file meanwhile cannot reach this copy.
    pub fn open_to_edit(path: &Path) -> Result<Self> {
        let context = |error| Error::Io(path.to_path_buf(), error);
        let mut file = File::open(path).map_err(context)?;
        let metadata = file.metadata().map_err(context)?;
        // A clone costs the same however large the file is, as one with videos can be.
        if metadata.len() > 8 << 20 {
            return Self::open_kept(path);
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
        std::io::Read::read_to_end(&mut file, &mut bytes).map_err(context)?;
        Self::read(path, Bytes::Read(bytes), stamp(&metadata))
    }

    /// Opens a file for as long as an editor needs. It reads a copy of its own, which APFS makes
    /// without copying: a program that writes over the original in place would otherwise pull the
    /// mapped bytes from under this one.
    pub fn open_kept(path: &Path) -> Result<Self> {
        static COPIES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let context = |error| Error::Io(path.to_path_buf(), error);
        let stamp = stamp(&std::fs::metadata(path).map_err(context)?);
        let count = COPIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let copy = std::env::temp_dir().join(format!("fastpencil-{}-{count}.fig", std::process::id()));
        let opened = std::fs::copy(path, &copy).and_then(|_| File::open(&copy));
        // The bytes live on while the map does; the name is not needed.
        let _ = std::fs::remove_file(&copy);
        Self::read(path, opened.and_then(|copy| map(&copy)).map_err(context)?, stamp)
    }

    fn read(path: &Path, archive: Bytes, stamp: Option<Stamp>) -> Result<Self> {
        let canvas = container::read_canvas(&archive)?;
        let entries = if archive.starts_with(b"PK") { read_entries(&archive)? } else { Vec::new() };
        let mut opened = Self::assemble(path.to_path_buf(), canvas, Some(archive), entries)?;
        opened.stamp = stamp;
        Ok(opened)
    }

    /// Whether another program wrote the file since this read or saved it.
    pub fn changed_on_disk(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|now| stamp(&now) != self.stamp)
    }

    /// Writes a design with one empty page. A file already there is left alone.
    pub fn create(path: &Path) -> Result<()> {
        let context = |error| Error::Io(path.to_path_buf(), error);
        let mut file = File::create_new(path).map_err(context)?;
        std::io::Write::write_all(&mut file, include_bytes!("../assets/blank.fig")).map_err(context)
    }

    fn assemble(path: PathBuf, canvas: Canvas, archive: Option<Bytes>, entries: Vec<Entry>) -> Result<Self> {
        let schema = canvas.schema.clone();
        let doc = Document::from_canvas(canvas)?;
        let mut file = Self { path, session: None, stamp: None, doc, schema, archive, entries, added: Vec::new(), blobs: Vec::new() };
        file.index_blobs()?;
        Ok(file)
    }

    /// Takes a message an edit produced; the archive and its images stay.
    pub fn replace_message(&mut self, message: Vec<u8>) -> Result<()> {
        let canvas = Canvas { kind: self.doc.kind, version: self.doc.version, schema: self.schema.clone(), message };
        self.doc = Document::from_canvas(canvas)?;
        self.index_blobs()
    }

    fn index_blobs(&mut self) -> Result<()> {
        let schema = &self.doc.schema;
        let message = schema.definition("Message");
        let wanted = schema.field(message, "blobs");
        let (Some(message), Some(wanted)) = (message, wanted) else { return Ok(()) };
        let mut spans = Vec::new();
        let mut reader = Reader::new(&self.doc.message);
        let size = self.doc.message.len();
        reader
            .message(schema, message, |reader, field| {
                if field != wanted {
                    return Ok(false);
                }
                // A blob is a struct of one byte array: its length, then its bytes.
                reader.array(|reader| {
                    let length = reader.varuint()?;
                    let start = reader.position;
                    reader.position = start + length as usize;
                    if reader.position > size {
                        return Err(open_pencil_fig::kiwi::Malformed);
                    }
                    spans.push(Span { start: start as u32, length });
                    Ok(())
                })?;
                Ok(true)
            })
            .map_err(|_| open_pencil_fig::Error::Message)?;
        self.blobs = spans;
        Ok(())
    }

    pub fn blob(&self, index: u32) -> Option<&[u8]> {
        self.blobs.get(index as usize).map(|span| &self.doc.message[span.range()])
    }

    /// Puts a picture or a video in the file, once however many layers show it.
    pub fn add_media(&mut self, media: &crate::media::Media) -> Result<()> {
        let name = media.name();
        if self.entries.iter().any(|entry| entry.name == name) || self.added.iter().any(|(known, ..)| *known == name) {
            return Ok(());
        }
        // The archive counts its places in 32 bits.
        let size = self.archive.as_ref().map_or(0, |archive| archive.len()) + self.added.iter().map(|(.., bytes)| bytes.len()).sum::<usize>() + media.bytes.len();
        if size > 3 << 30 {
            return Err(Error::Edit("the design would be more than 3 GB: put this in another file".into()));
        }
        self.added.push((name, crate::crc32(&media.bytes), std::sync::Arc::clone(&media.bytes)));
        Ok(())
    }

    /// The encoded bytes of an image or a video by its hash, straight from the mapped archive.
    pub fn image(&self, hash: &str) -> Option<std::borrow::Cow<'_, [u8]>> {
        let named = |name: &str| name.strip_prefix("images/").or_else(|| name.strip_prefix("videos/")) == Some(hash);
        if let Some((.., bytes)) = self.added.iter().find(|(name, ..)| named(name)) {
            return Some(bytes[..].into());
        }
        let archive = self.archive.as_ref()?;
        let entry = self.entries.iter().find(|entry| named(&entry.name))?;
        let data = &archive[entry.data.clone()];
        match entry.method {
            0 => Some(data.into()),
            _ => crate::inflate(data, entry.size as usize).map(Into::into),
        }
    }

    /// Every picture and video, by its name in the archive.
    pub fn media(&self) -> impl Iterator<Item = (&str, std::borrow::Cow<'_, [u8]>)> {
        let kept = self.entries.iter().map(|entry| &*entry.name).chain(self.added.iter().map(|(name, ..)| &**name));
        kept.filter_map(|name| Some((name, self.image(name.strip_prefix("images/").or_else(|| name.strip_prefix("videos/"))?)?)))
    }

    /// Puts in a picture or a video by the name it had in another file, unless it is there.
    pub fn keep(&mut self, name: &str, bytes: &[u8]) {
        if !self.entries.iter().any(|entry| entry.name == name) && !self.added.iter().any(|(known, ..)| known == name) {
            self.added.push((name.to_owned(), crate::crc32(bytes), std::sync::Arc::new(bytes.to_vec())));
        }
    }

    /// The design without its pictures and videos: what changes with each version.
    pub fn bare(&self) -> Vec<u8> {
        let canvas = self.canvas_bytes();
        let archive = self.archive.as_ref().filter(|_| !self.entries.is_empty());
        let Some(archive) = archive else { return canvas };
        let mut zip = ZipWriter::default();
        for entry in self.entries.iter().filter(|entry| !entry.name.starts_with("images/") && !entry.name.starts_with("videos/") && !matches!(entry.name.as_str(), "canvas.fig" | "canvas")) {
            zip.add(&entry.name, entry.method, entry.crc, entry.size, &archive[entry.data.clone()]);
        }
        let name = self.entries.iter().find(|entry| matches!(entry.name.as_str(), "canvas.fig" | "canvas")).map_or("canvas.fig", |entry| &entry.name);
        zip.add(name, 0, crate::crc32(&canvas), canvas.len() as u32, &canvas);
        zip.finish()
    }

    /// Whether both are written in the same version of the format.
    pub(crate) fn is_like(&self, other: &Self) -> bool {
        self.schema == other.schema && self.doc.kind == other.doc.kind
    }

    /// What is before and after the records in the message.
    pub(crate) fn around(&self) -> Result<(Vec<u8>, Vec<u8>)> {
        let records = self.record_array()?;
        Ok((self.doc.message[..records.start].to_vec(), self.doc.message[records.end..].to_vec()))
    }

    #[cfg(test)]
    pub fn media_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.name.contains('/')).count()
    }

    /// Writes the file beside its target, then renames it into place, so a reader sees the old
    /// file or the new one and never a part of either.
    pub fn save(&mut self, to: &Path) -> Result<()> {
        let ready = self.prepare(to)?;
        self.place(ready)
    }

    /// Writes several files or none: each is whole on disk before the first takes its place, and
    /// if one cannot, those before it go back.
    pub fn save_all(files: &mut [(&Path, Self)]) -> Result<()> {
        if let [(path, file)] = files {
            return file.save(path);
        }
        let mut ready = Vec::new();
        for (path, file) in files.iter() {
            ready.push(file.prepare(path)?);
        }
        let mut placed: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut failed = None;
        for ((_, file), ready) in files.iter_mut().zip(ready) {
            let to = ready.to.clone();
            let old = ready.part.with_extension("old");
            let kept = std::fs::hard_link(&to, &old).or_else(|_| std::fs::copy(&to, &old).map(drop)).map_err(|error| Error::Io(to.clone(), error));
            match kept.and_then(|()| file.place(ready)) {
                Ok(()) => placed.push((old, to)),
                Err(error) => {
                    let _ = std::fs::remove_file(&old);
                    failed = Some(error);
                    break;
                }
            }
        }
        for (old, to) in placed {
            let done = if failed.is_some() { std::fs::rename(&old, &to) } else { std::fs::remove_file(&old) };
            if let (Err(error), Some(_)) = (done, &failed) {
                failed = Some(Error::Edit(format!("{} was changed and could not be put back; it was kept as {}: {error}", to.display(), old.display())));
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Writes the file beside its target.
    fn prepare(&self, to: &Path) -> Result<Ready> {
        // A link stays a link: the file it names is what changes.
        let to = &to.canonicalize().unwrap_or_else(|_| to.to_path_buf());
        let context = |error| Error::Io(to.to_path_buf(), error);
        let name = to.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let part = to.with_file_name(format!(".{name}.{}.part", std::process::id()));
        let existing = std::fs::metadata(to).ok();
        if existing.as_ref().is_some_and(|existing| existing.permissions().readonly()) {
            return Err(context(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the file is read-only")));
        }
        let ours = self.path.canonicalize().is_ok_and(|path| path == *to);
        // What this read is still what the file starts with, or the check below refuses.
        let (kept, tail) = self.packed();
        let shared = if ours && self.stamp.is_some() && existing.is_some() { kept } else { 0 };
        let head = self.archive.as_ref().map_or(&[][..], |archive| &archive[shared..kept]);
        let write = || -> std::io::Result<std::fs::Metadata> {
            use std::io::{Seek, SeekFrom, Write};
            // A copy brings the permissions and tags along, and shares the bytes on disk that stay:
            // a file of many images costs no more to save than one of none.
            if existing.is_some() {
                std::fs::copy(to, &part)?;
            }
            let mut file = File::options().write(true).create(true).truncate(false).open(&part)?;
            file.set_len(shared as u64)?;
            file.seek(SeekFrom::End(0))?;
            file.write_all(head)?;
            file.write_all(&tail)?;
            file.metadata()
        };
        let mut ready = Ready { part: part.clone(), to: to.clone(), ours, stamp: None };
        // From here on a failure takes the part with it.
        let written = write().map_err(context)?;
        ready.stamp = stamp(&written);
        Ok(ready)
    }

    /// Renames what was prepared into place.
    fn place(&mut self, ready: Ready) -> Result<()> {
        // Looked at last, so another program has the least time to write in between.
        if ready.ours && self.stamp.is_some() && self.changed_on_disk() {
            return Err(Error::Edit(format!("{} was changed by another program meanwhile; nothing was written, run it again", ready.to.display())));
        }
        std::fs::rename(&ready.part, &ready.to).map_err(|error| Error::Io(ready.to.clone(), error))?;
        self.stamp = ready.stamp;
        Ok(())
    }

    /// The schema as the file has it, compressed: no edit changes it.
    fn packed_schema(&self) -> Option<&[u8]> {
        let archive = self.archive.as_deref()?;
        let canvas = match self.entries.iter().find(|entry| matches!(entry.name.as_str(), "canvas.fig" | "canvas")) {
            Some(entry) if entry.method == 0 => &archive[entry.data.clone()],
            Some(_) => return None,
            None => archive,
        };
        // Eight bytes of kind and four of version, then the chunk after its length.
        canvas.starts_with(b"fig-").then_some(())?;
        let length = u32::from_le_bytes(canvas.get(12..16)?.try_into().ok()?) as usize;
        canvas.get(16..16 + length)
    }

    fn canvas_bytes(&self) -> Vec<u8> {
        let schema = self.packed_schema().map_or_else(|| crate::deflate(&self.schema).into(), std::borrow::Cow::Borrowed);
        let message = zrip_encode::compress(&self.doc.message, 1).expect("level 1 is a level zstd has");
        let mut out = Vec::with_capacity(schema.len() + message.len() + 20);
        out.extend_from_slice(match self.doc.kind {
            Kind::Design => b"fig-kiwi",
            Kind::Board => b"fig-jam.",
            Kind::Slides => b"fig-deck",
        });
        out.extend_from_slice(&self.doc.version.to_le_bytes());
        for chunk in [&schema[..], &message] {
            out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        out
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let (kept, tail) = self.packed();
        let head = self.archive.as_ref().map_or(&[][..], |archive| &archive[..kept]);
        [head, &tail].concat()
    }

    /// The file as how much of the archive stays at its start, and what follows that. The canvas
    /// goes last, so from the second save on only it and the directory are written.
    fn packed(&self) -> (usize, Vec<u8>) {
        let canvas = self.canvas_bytes();
        if self.entries.is_empty() && self.added.is_empty() {
            return (0, canvas);
        }
        // What was no archive becomes one, to hold more than the canvas.
        let archive = self.archive.as_ref().filter(|_| !self.entries.is_empty()).map_or(&[][..], |archive| archive);
        let is_canvas = |entry: &&Entry| matches!(entry.name.as_str(), "canvas.fig" | "canvas");
        let mut zip = ZipWriter { old: archive, ..ZipWriter::default() };
        for entry in self.entries.iter().filter(|entry| !is_canvas(entry)) {
            zip.add(&entry.name, entry.method, entry.crc, entry.size, &archive[entry.data.clone()]);
        }
        for (name, crc, bytes) in &self.added {
            zip.add(name, 0, *crc, bytes.len() as u32, bytes);
        }
        let name = self.entries.iter().find(is_canvas).map_or("canvas.fig", |entry| &entry.name);
        zip.add(name, 0, crate::crc32(&canvas), canvas.len() as u32, &canvas);
        (zip.kept, zip.finish())
    }

    /// The message with some records' bytes replaced or dropped, and records added.
    pub fn splice(&self, mut records: Vec<(Span, Option<Vec<u8>>)>, added: &[Vec<u8>]) -> Result<Vec<u8>> {
        let old = &self.doc.message;
        records.sort_by_key(|(span, _)| span.start);
        let node_changes = self.record_array()?;
        let mut count_reader = Reader::at(old, node_changes.start);
        let count = count_reader.varuint().map_err(|_| open_pencil_fig::Error::Message)?;
        let first = count_reader.position;
        let removed = records.iter().filter(|(_, bytes)| bytes.is_none()).count();

        let mut out = Vec::with_capacity(old.len() + 4096);
        out.extend_from_slice(&old[..node_changes.start]);
        varuint(&mut out, u64::from(count) + added.len() as u64 - removed as u64);
        let mut at = first;
        for (span, bytes) in &records {
            out.extend_from_slice(&old[at..span.start as usize]);
            out.extend_from_slice(bytes.as_deref().unwrap_or_default());
            at = span.range().end;
        }
        out.extend_from_slice(&old[at..node_changes.end]);
        added.iter().for_each(|record| out.extend_from_slice(record));
        out.extend_from_slice(&old[node_changes.end..]);
        Ok(out)
    }

    fn record_array(&self) -> Result<std::ops::Range<usize>> {
        let schema = &self.doc.schema;
        let message = schema.definition("Message");
        let wanted = schema.field(message, "nodeChanges");
        let mut found = 0..0;
        Reader::new(&self.doc.message)
            .message(schema, message.ok_or(open_pencil_fig::Error::Schema("Message"))?, |reader, field| {
                if Some(field) != wanted {
                    return Ok(false);
                }
                found.start = reader.position;
                let ty = schema.definitions[message.unwrap_or_default()].fields[field].ty;
                reader.skip_typed(schema, ty, true)?;
                found.end = reader.position;
                Ok(true)
            })
            .map_err(|_| open_pencil_fig::Error::Message)?;
        Ok(found)
    }
}

/// Writes a zip from entries already compressed: this archive never re-encodes an image.
#[derive(Default)]
struct ZipWriter<'a> {
    /// The archive the entries come from, and how much of its start this one repeats.
    old: &'a [u8],
    kept: usize,
    out: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
}

impl ZipWriter<'_> {
    fn add(&mut self, name: &str, method: u16, crc: u32, size: u32, data: &[u8]) {
        let at = self.kept + self.out.len();
        let offset = at as u32;
        let mut common = Vec::with_capacity(26);
        // Version 2.0, UTF-8 names, and the zip epoch: equal documents give equal files.
        for word in [20u16, 0x0800, method, 0, 0x21] {
            common.extend_from_slice(&word.to_le_bytes());
        }
        for word in [crc, data.len() as u32, size] {
            common.extend_from_slice(&word.to_le_bytes());
        }
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        let header = [b"PK\x03\x04", &common[..], name.as_bytes()].concat();
        let body = at + header.len();
        // Compared by place, not content: data that lies where it would go is already there.
        let stays = self.out.is_empty() && self.old.get(at..body) == Some(&header[..]) && self.old.get(body..).is_some_and(|rest| std::ptr::eq(rest.as_ptr(), data.as_ptr()));
        if stays {
            self.kept = body + data.len();
        } else {
            self.out.extend_from_slice(&header);
            self.out.extend_from_slice(data);
        }
        self.directory.extend_from_slice(b"PK\x01\x02\x14\x00");
        self.directory.extend_from_slice(&common);
        self.directory.extend_from_slice(&[0; 10]);
        self.directory.extend_from_slice(&offset.to_le_bytes());
        self.directory.extend_from_slice(name.as_bytes());
        self.count += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let start = (self.kept + self.out.len()) as u32;
        self.out.extend_from_slice(&self.directory);
        self.out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&(self.directory.len() as u32).to_le_bytes());
        self.out.extend_from_slice(&start.to_le_bytes());
        self.out.extend_from_slice(&[0, 0]);
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kiwi::{Val, patch};

    fn fixture(name: &str) -> FigFile {
        FigFile::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name)).unwrap()
    }

    /// A save that writes only the end leaves the same file as one that writes it all, over any
    /// number of saves, and keeps every image.
    #[test]
    fn a_save_that_keeps_the_start_equals_a_whole_one() {
        let path = std::env::temp_dir().join(format!("fastpencil-tail-{}.fig", std::process::id()));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/gold-preview.fig");
        std::fs::copy(source, &path).unwrap();
        let mut kept = Vec::new();
        for round in 0..4 {
            let mut file = FigFile::open_to_edit(&path).unwrap();
            let images: Vec<_> = file.entries.iter().filter(|entry| !entry.name.starts_with("canvas")).map(|entry| (entry.name.clone(), file.archive.as_ref().unwrap()[entry.data.clone()].to_vec())).collect();
            crate::edit::run(&mut file, &format!("set 1:1094 name=\"Round {round} {}\"", "x".repeat(300 * (4 - round)))).unwrap();
            let whole = file.to_bytes();
            kept.push(file.packed().0);
            file.save(&path).unwrap();
            assert!(std::fs::read(&path).unwrap() == whole, "round {round}");
            // The same open file can be saved again, as a session does.
            file.save(&path).unwrap();
            assert!(std::fs::read(&path).unwrap() == whole, "round {round}, twice");
            let saved = FigFile::open(&path).unwrap();
            assert!(images.iter().all(|(name, data)| saved.entries.iter().any(|entry| entry.name == *name && saved.archive.as_ref().unwrap()[entry.data.clone()] == data[..])));
        }
        std::fs::remove_file(path).unwrap();
        assert!(kept[1] > 0 && kept[1..].iter().all(|&start| start == kept[1]), "{kept:?}");
    }

    #[test]
    fn saves_every_record_it_did_not_edit_byte_for_byte() {
        for name in ["circle-text.fig", "slots.fig", "gold-preview.fig", "variable-override-precedence.fig"] {
            let mut file = fixture(name);
            let out = std::env::temp_dir().join(format!("fastpencil-{}-{name}", std::process::id()));
            file.save(&out).unwrap();
            let again = FigFile::open(&out).unwrap();
            std::fs::remove_file(&out).unwrap();
            assert!(again.doc.message == file.doc.message, "{name}");
            assert_eq!(again.entries.len(), file.entries.len());
        }
    }

    #[test]
    fn an_edit_changes_its_field_and_nothing_else() {
        let mut file = fixture("slots.fig");
        let (id, record) = file.doc.index.records.iter_enumerated().find(|(_, r)| r.ty == file.doc.index.ids.symbol).unwrap();
        let (guid, span) = (record.guid, record.span);
        let before = file.doc.record(id).unwrap();
        let name = Some(Val::Str("Renamed".into()));
        let bytes = patch(&file.doc.schema, file.doc.index.ids.node_change, &file.doc.message[span.range()], &[("name", name)]).unwrap();
        let message = file.splice(vec![(span, Some(bytes))], &[]).unwrap();
        file.replace_message(message).unwrap();
        let mut after = file.doc.record(file.doc.index.find(guid).unwrap()).unwrap();
        assert_eq!(after.name().unwrap(), "Renamed");
        *after.name_mut().unwrap() = before.name().unwrap().clone();
        assert!(after == before);
    }
}
