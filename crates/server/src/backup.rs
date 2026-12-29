//! A whole copy of what is kept, taken while the server runs: the database as of one moment, then
//! every blob it knows. The folder it makes is one a server can start on.

use std::fs::File;
use std::path::Path;

use crate::{blobs, db};

pub fn backup(data: &Path, to: &Path) -> Result<(), String> {
    let source = data.join(db::FILE);
    if !source.is_file() {
        return Err(format!("there is no database at {}: set FASTPENCIL_DATA to the server's folder", source.display()));
    }
    let failed = |error: &dyn std::fmt::Display| format!("the backup into {} did not finish: {error}", to.display());
    blobs::prepare(to).map_err(|error| failed(&error))?;
    if data.canonicalize().map_err(|error| failed(&error))? == to.canonicalize().map_err(|error| failed(&error))? {
        return Err("back up into another folder than the server's".into());
    }
    let target = File::create(to.join("server.lock")).map_err(|error| failed(&error))?;
    target.try_lock().map_err(|_| format!("a server is running on {}: back up into another folder", to.display()))?;
    // Held until the end: the server removes no blob meanwhile.
    let held = File::create(data.join("collect.lock")).map_err(|error| failed(&error))?;
    held.lock_shared().map_err(|error| failed(&error))?;

    let part = to.join(format!("{}.part", db::FILE));
    let _ = std::fs::remove_file(&part);
    let name = part.to_str().ok_or("the folder's name is not text")?;
    db::connect(&source).and_then(|db| db.execute("VACUUM INTO ?1", [name])).map_err(|error| failed(&error))?;

    let copy = rusqlite::Connection::open(&part).map_err(|error| failed(&error))?;
    let mut all = copy.prepare("SELECT hash FROM blobs").map_err(|error| failed(&error))?;
    let hashes = all.query_map([], |row| row.get::<_, String>(0)).map_err(|error| failed(&error))?;
    for hash in hashes {
        let hash = hash.map_err(|error| failed(&error))?;
        put(&blobs::place(data, &hash), &blobs::place(to, &hash)).map_err(|error| failed(&format!("blob {hash}: {error}")))?;
    }
    drop(all);
    drop(copy);

    // A log left by a server that ran here belongs to the old database.
    for old in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(to.join(format!("{}{old}", db::FILE)));
    }
    let finish = || {
        File::open(&part)?.sync_all()?;
        std::fs::rename(&part, to.join(db::FILE))?;
        File::open(to)?.sync_all()
    };
    finish().map_err(|error| failed(&error))
}

/// Copies a blob that is not there yet, whole or not at all.
fn put(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.is_file() && to.metadata()?.len() == from.metadata()?.len() {
        return Ok(());
    }
    let part = to.with_extension("part");
    std::fs::copy(from, &part)?;
    File::open(&part)?.sync_all()?;
    std::fs::rename(&part, to)?;
    to.parent().map_or(Ok(()), |dir| File::open(dir)?.sync_all())
}
