//! Opening the files a command is about, at once.

use std::path::{Path, PathBuf};

use fastpencil_core::FigFile;
use fastpencil_core::select::{Outline, RecordId};

/// Runs `work` on every file in parallel and returns the results in the files' order. One file
/// that cannot be read fails the command: a silent gap would read as "not there".
pub fn each<T: Send>(paths: &[PathBuf], work: impl Fn(&FigFile) -> fastpencil_core::Result<T> + Sync) -> Result<Vec<T>, String> {
    let open = |path: &Path| FigFile::open(path).and_then(|file| {
        let found = work(&file);
        // The process ends soon after; freeing the document first is time spent on nothing.
        std::mem::forget(file);
        found
    });
    at_once(paths, |path| open(path).map_err(|error| describe(path, error))).into_iter().collect()
}

/// An error with the file it is about, where it does not say.
pub fn describe(path: &Path, error: fastpencil_core::Error) -> String {
    match error {
        fastpencil_core::Error::Fig(error) => format!("{}: {error}", path.display()),
        other => other.to_string(),
    }
}

/// Runs `work` on every path at once, and returns the results in order.
pub fn at_once<T: Send>(paths: &[PathBuf], work: impl Fn(&PathBuf) -> T + Sync) -> Vec<T> {
    if let [path] = paths {
        return vec![work(path)];
    }
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
    let mut done = Vec::with_capacity(paths.len());
    for batch in paths.chunks(threads) {
        std::thread::scope(|scope| {
            let workers: Vec<_> = batch.iter().map(|path| scope.spawn(|| work(path))).collect();
            done.extend(workers.into_iter().map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))));
        });
    }
    done
}

/// Below this many records a thread costs more than it saves.
const PARALLEL_RECORDS: usize = 2500;

/// Runs `work` on every page of a large file at once, in page order.
pub fn pages<T: Send>(file: &FigFile, outline: &Outline, work: impl Fn(RecordId, &str) -> T + Sync) -> Vec<T> {
    let pages: Vec<(RecordId, &str)> = outline.pages().map(|(_, record, name)| (record, name)).collect();
    if file.doc.index.records.len() < PARALLEL_RECORDS || pages.len() < 2 {
        return pages.into_iter().map(|(record, name)| work(record, name)).collect();
    }
    // A few threads, this one among them, take the next page each: one thread a page costs more
    // to start than most pages take to read.
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get).min(pages.len()).min(4);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let take = || {
        let mut done = Vec::new();
        while let Some(&(record, name)) = pages.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            done.push((record, work(record, name)));
        }
        done
    };
    let mut done = std::thread::scope(|scope| {
        let workers: Vec<_> = (1..threads).map(|_| scope.spawn(take)).collect();
        let mut done = take();
        for worker in workers {
            done.extend(worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        }
        done
    });
    let place = |record: RecordId| pages.iter().position(|(page, _)| *page == record);
    done.sort_by_key(|(record, _)| place(*record));
    done.into_iter().map(|(_, found)| found).collect()
}

/// Runs `work` on equal runs of a long list at once, and returns the results in order.
pub fn spread<T: Sync, R: Send>(items: &[T], work: impl Fn(&[T]) -> R + Sync) -> Vec<R> {
    const RUNS: usize = 4;
    /// Reading fewer layers than this takes less than starting a thread.
    const LEAST: usize = 200;
    let mut runs = items.chunks(items.len().div_ceil(RUNS).max(LEAST));
    let first = runs.next().unwrap_or_default();
    std::thread::scope(|scope| {
        let work = &work;
        let workers: Vec<_> = runs.map(|run| scope.spawn(move || work(run))).collect();
        let mut done = vec![work(first)];
        done.extend(workers.into_iter().map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))));
        done
    })
}

static WHOLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Names files by their whole path from here on when two of them share a file name, as those of
/// several workspaces do.
pub fn tell_apart(files: &[PathBuf]) {
    let mut seen = std::collections::HashSet::new();
    let shared = files.iter().any(|file| !seen.insert(file.file_name()));
    WHOLE.store(shared, std::sync::atomic::Ordering::Relaxed);
}

/// The file name, which is how results name their file.
pub fn name(path: &Path) -> String {
    if WHOLE.load(std::sync::atomic::Ordering::Relaxed) {
        return path.display().to_string();
    }
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}
