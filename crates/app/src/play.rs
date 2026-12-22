//! Pictures that move: GIFs, animated WebPs and videos play while they are in view, muted and over
//! and over. Each has a thread of its own that sleeps from one frame to the next, and is gone when
//! nobody sees it, so what is off screen costs nothing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fastpencil_core::media;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_av_foundation::{AVAssetReader, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeVideo, AVURLAsset};
use objc2_core_foundation::CGAffineTransform;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use objc2_metal::{MTLStorageMode, MTLTextureUsage};

use crate::gpu::{self, Gpu, Texture};
use crate::images::{self, Pixels};

/// How many play at once: more than that is a wall of screens, and nobody looks at all of it.
pub const MOST: usize = 8;
/// The frames of a GIF are kept if all of them take less than this, and decoded each time if not.
const KEEP: usize = 32 << 20;
/// The textures a player writes in turn, as the GPU may still read the last ones.
const RING: usize = 4;

/// A file of a design and the picture in it.
pub type Name = (PathBuf, String);

pub struct Frame {
    pub name: Name,
    pixels: Arc<Pixels>,
}

struct Player {
    stop: Arc<AtomicBool>,
    /// The longer side it is shown at, in pixels.
    side: Arc<AtomicUsize>,
    ring: Vec<(Texture, (usize, usize))>,
    turn: usize,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// All that plays.
pub struct Theater {
    players: HashMap<Name, Player>,
    give: SyncSender<Frame>,
    frames: Receiver<Frame>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// Whether a file has more than a still in it.
pub fn moves(data: &[u8]) -> bool {
    is_video(data) || media::frames(data).len() > 1
}

fn is_video(data: &[u8]) -> bool {
    matches!(media::head(data), Ok((media::Kind::Video, _)))
}

impl Theater {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (give, frames) = sync_channel(MOST);
        Self { players: HashMap::new(), give, frames, wake: Arc::new(wake) }
    }

    /// Goes on with what is in view, begins what came into it and ends the rest.
    pub fn show(&mut self, seen: Vec<(Name, usize)>, data: impl Fn(&Name) -> Option<Vec<u8>>) {
        self.players.retain(|name, _| seen.iter().any(|(known, _)| known == name));
        for (name, side) in seen {
            if let Some(player) = self.players.get(&name) {
                player.side.store(side, Ordering::Relaxed);
                continue;
            }
            let Some(data) = data(&name) else { continue };
            let player = Player { stop: Arc::default(), side: Arc::new(AtomicUsize::new(side)), ring: Vec::new(), turn: 0 };
            let show = Show { name: name.clone(), stop: Arc::clone(&player.stop), side: Arc::clone(&player.side), give: self.give.clone(), wake: Arc::clone(&self.wake) };
            self.players.insert(name, player);
            std::thread::spawn(move || if is_video(&data) { show.video(&data) } else { show.frames(&data) });
        }
    }

    pub fn plays(&self, name: &Name) -> bool {
        self.players.get(name).is_some_and(|player| !player.ring.is_empty())
    }

    /// The frames that are due, on the GPU.
    pub fn take(&mut self, gpu: &Gpu) -> Vec<(Name, Texture)> {
        let mut shown: HashMap<Name, Arc<Pixels>> = HashMap::new();
        self.frames.try_iter().for_each(|frame| _ = shown.insert(frame.name, frame.pixels));
        let mut done = Vec::new();
        for (name, pixels) in shown {
            // It may have left the view on the way.
            let Some(player) = self.players.get_mut(&name) else { continue };
            let size = (pixels.width, pixels.height);
            if player.ring.first().is_none_or(|(_, known)| *known != size) {
                let made = || gpu::texture(&gpu.device, size.0, size.1, false, MTLTextureUsage::ShaderRead, MTLStorageMode::Shared);
                player.ring = (0..RING).filter_map(|_| Some((made().ok()?, size))).collect();
            }
            if player.ring.is_empty() {
                continue;
            }
            player.turn = (player.turn + 1) % player.ring.len();
            let texture = &player.ring[player.turn].0;
            gpu::fill(texture, size.0, size.1, &pixels.bytes);
            done.push((name, texture.clone()));
        }
        done
    }
}

/// One player's side of it, on its thread.
struct Show {
    name: Name,
    stop: Arc<AtomicBool>,
    side: Arc<AtomicUsize>,
    give: SyncSender<Frame>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Show {
    fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Shows a frame when it is due; whether to go on.
    fn at(&self, due: Instant, pixels: Arc<Pixels>) -> bool {
        // In short sleeps, so that one out of view is soon gone.
        while let Some(left) = due.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
            if self.over() {
                return false;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
        let sent = !self.over() && self.give.try_send(Frame { name: self.name.clone(), pixels }).map_or_else(|error| matches!(error, std::sync::mpsc::TrySendError::Full(_)), |()| true);
        (self.wake)();
        sent
    }

    fn frames(&self, data: &[u8]) {
        let stays = media::frames(data);
        let Some(source) = images::Source::new(data) else { return };
        let mut kept: Vec<Arc<Pixels>> = Vec::new();
        let (mut side, mut due) = (0, Instant::now());
        loop {
            for (at, stay) in stays.iter().enumerate() {
                let wanted = self.side.load(Ordering::Relaxed);
                if wanted != side {
                    kept.clear();
                    side = wanted;
                }
                let pixels = match kept.get(at) {
                    Some(pixels) => Arc::clone(pixels),
                    None => {
                        let Some(pixels) = autoreleasepool(|_| source.decode(at, side)).map(Arc::new) else { return };
                        if kept.len() == at && pixels.bytes.len() * stays.len() <= KEEP {
                            kept.push(Arc::clone(&pixels));
                        }
                        pixels
                    }
                };
                if !self.at(due, pixels) {
                    return;
                }
                // One that cannot keep up goes slower, and does not run after the time it lost.
                due = (due + Duration::from_secs_f32(*stay)).max(Instant::now());
            }
        }
    }

    fn video(&self, data: &[u8]) {
        let Some(film) = Film::new(data) else { return };
        let mut start = Instant::now();
        while !self.over() {
            let Some(reel) = film.reel(self.side.load(Ordering::Relaxed)) else { return };
            let mut last = 0.0;
            let mut shown = 0;
            while let Some((time, pixels)) = autoreleasepool(|_| reel.next()) {
                let step = (time - last).max(0.0);
                last = time;
                let due = start + Duration::from_secs_f64(time);
                // One that is late by more than its own time is left out.
                if due + Duration::from_secs_f64(step) < Instant::now() && shown > 0 {
                    continue;
                }
                shown += 1;
                if !self.at(due, Arc::new(pixels)) {
                    return;
                }
            }
            if shown < 2 {
                return;
            }
            // The last frame stays as long as those before it did.
            start = (start + Duration::from_secs_f64(last + last / f64::from(shown - 1))).max(Instant::now());
        }
    }
}

/// Removes the videos written for this window, at its end, and those of windows that were ended
/// before they could.
pub fn sweep() {
    unsafe extern "C" {
        fn kill(process: i32, signal: i32) -> i32;
    }
    for file in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let name = file.file_name();
        let process = name.to_str().and_then(|name| name.strip_prefix(FILM)?.strip_suffix(".mov")?.split_once('-')?.0.parse::<i32>().ok());
        // SAFETY: signal 0 is not sent: it only asks whether the process is there.
        let left = process.is_some_and(|process| process > 0 && (process == std::process::id() as i32 || unsafe { kill(process, 0) } != 0));
        if left {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

const FILM: &str = "fastpencil-film-";

/// A video in a file of its own, as the system only reads those; gone with this.
struct Film {
    path: PathBuf,
    track: Retained<AVAssetTrack>,
    asset: Retained<AVURLAsset>,
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

struct Reel {
    // The output reads for as long as its reader lives.
    _reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    turn: CGAffineTransform,
}

impl Film {
    fn new(data: &[u8]) -> Option<Self> {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{FILM}{}-{number}.mov", std::process::id()));
        std::fs::write(&path, data).ok()?;
        let opened = autoreleasepool(|_| {
            // SAFETY: plain calls on objects made here, used on this thread alone. Of a file that
            // is on the disk there is nothing to wait for.
            unsafe {
                let asset = AVURLAsset::URLAssetWithURL_options(&NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy())), None);
                #[allow(deprecated)]
                let track = asset.tracksWithMediaType(AVMediaTypeVideo?).firstObject()?;
                Some((asset, track))
            }
        });
        let Some((asset, track)) = opened else {
            let _ = std::fs::remove_file(&path);
            return None;
        };
        Some(Self { path, track, asset })
    }

    /// The video from its start, its longer side at most `side` pixels.
    fn reel(&self, side: usize) -> Option<Reel> {
        // SAFETY: as above; the settings are those the output documents, by its own names.
        unsafe {
            let size = self.track.naturalSize();
            let fit = (side as f64 / size.width.max(size.height).max(1.0)).min(1.0);
            let even = |length: f64| NSNumber::new_usize(((length * fit / 2.0).round() as usize * 2).max(2));
            let (format, wide, tall) = (NSNumber::new_u32(kCVPixelFormatType_32BGRA), even(size.width), even(size.height));
            let keys: [&NSString; 3] = [kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelBufferHeightKey].map(|key| &*(&raw const *key).cast());
            let values: [&AnyObject; 3] = [&format, &wide, &tall];
            let settings = NSDictionary::from_slices(&keys, &values);
            let reader = AVAssetReader::assetReaderWithAsset_error(&self.asset).ok()?;
            let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(&self.track, Some(&settings));
            output.setAlwaysCopiesSampleData(false);
            reader.addOutput(&output);
            reader.startReading().then(|| Reel { _reader: reader, output, turn: self.track.preferredTransform() })
        }
    }
}

impl Reel {
    /// The next frame, and when it is due.
    fn next(&self) -> Option<(f64, Pixels)> {
        loop {
            // SAFETY: the buffer is the output's, and kept while it is read.
            unsafe {
                let sample = self.output.copyNextSampleBuffer()?;
                // Some carry no picture, as those that mark an edit.
                if let Some(picture) = sample.image_buffer() {
                    return Some((sample.presentation_time_stamp().seconds().max(0.0), upright(&picture, self.turn)?));
                }
            }
        }
    }
}

/// A frame's pixels, turned as the video says: a phone films on its side.
fn upright(picture: &CVPixelBuffer, turn: CGAffineTransform) -> Option<Pixels> {
    let (w, h, row) = (CVPixelBufferGetWidth(picture), CVPixelBufferGetHeight(picture), CVPixelBufferGetBytesPerRow(picture));
    // SAFETY: the memory is read between the lock and the unlock, `h` rows of `row` bytes.
    unsafe {
        if CVPixelBufferLockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
        let base = CVPixelBufferGetBaseAddress(picture).cast::<u8>();
        let pixels = (!base.is_null()).then(|| turned(std::slice::from_raw_parts(base, row * h), (w, h, row), [turn.a, turn.b, turn.c, turn.d].map(|value| value.round() as i64)));
        CVPixelBufferUnlockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly);
        pixels
    }
}

fn turned(from: &[u8], (w, h, row): (usize, usize, usize), [a, b, c, d]: [i64; 4]) -> Pixels {
    if a == 1 && d == 1 || a * d - b * c == 0 {
        let bytes = from.chunks(row).take(h).flat_map(|line| &line[..w * 4]).copied().collect();
        return Pixels { width: w, height: h, bytes };
    }
    let (width, height) = if a == 0 { (h, w) } else { (w, h) };
    let mut bytes = vec![0; width * height * 4];
    // Where the first pixel goes, and how far each step along a row or down takes.
    let start = (if a + c < 0 { width as i64 - 1 } else { 0 }) + (if b + d < 0 { height as i64 - 1 } else { 0 }) * width as i64;
    let (across, down) = (a + b * width as i64, c + d * width as i64);
    for y in 0..h {
        let line = &from[y * row..y * row + w * 4];
        for (x, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
            let to = (start + x as i64 * across + y as i64 * down) as usize * 4;
            bytes[to..to + 4].copy_from_slice(pixel);
        }
    }
    Pixels { width, height, bytes }
}

/// The first picture of a video.
pub fn poster(data: &[u8], side: usize) -> Option<Pixels> {
    let film = Film::new(data)?;
    autoreleasepool(|_| film.reel(side)?.next()).map(|(_, pixels)| pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_films_nobody_watches_are_swept() {
        let film = |process: u32| std::env::temp_dir().join(format!("{FILM}{process}-0.mov"));
        // No process has such a number; the one that started this is there.
        let (left, watched) = (film(i32::MAX as u32), film(std::os::unix::process::parent_id()));
        [&left, &watched].iter().for_each(|film| std::fs::write(film, "").unwrap());
        sweep();
        assert!(!left.exists() && watched.exists());
        std::fs::remove_file(watched).unwrap();
    }

    #[test]
    fn a_frame_is_turned_as_the_video_says() {
        // Two across and one down, with a byte of padding that is no picture.
        let from = [1, 1, 1, 1, 2, 2, 2, 2, 9, 9];
        let first = |turn| {
            let done = turned(&from, (2, 1, 10), turn);
            (done.width, done.height, done.bytes.chunks(4).map(|pixel| pixel[0]).collect::<Vec<_>>())
        };
        assert_eq!(first([1, 0, 0, 1]), (2, 1, vec![1, 2]));
        assert_eq!(first([0, 1, -1, 0]), (1, 2, vec![1, 2]));
        assert_eq!(first([0, -1, 1, 0]), (1, 2, vec![2, 1]));
        assert_eq!(first([-1, 0, 0, -1]), (2, 1, vec![2, 1]));
    }
}
