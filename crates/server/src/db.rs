//! The database: one connection that writes, a few that read, all of them in WAL.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::error::{Error, Result};

pub const FILE: &str = "fastpencil.db";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS keys (id TEXT PRIMARY KEY, name TEXT NOT NULL, role INTEGER NOT NULL, hash BLOB NOT NULL UNIQUE, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sessions (hash BLOB PRIMARY KEY, key TEXT REFERENCES keys(id) ON DELETE CASCADE, env BLOB, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS designs (id TEXT PRIMARY KEY, name TEXT NOT NULL, folder TEXT NOT NULL, version INTEGER NOT NULL,
    updated INTEGER NOT NULL, by TEXT NOT NULL, deleted INTEGER);
CREATE UNIQUE INDEX IF NOT EXISTS designs_name ON designs (folder, name) WHERE deleted IS NULL;
CREATE TABLE IF NOT EXISTS versions (design TEXT NOT NULL REFERENCES designs(id) ON DELETE CASCADE, version INTEGER NOT NULL,
    at INTEGER NOT NULL, by TEXT NOT NULL, who TEXT NOT NULL, manifest TEXT NOT NULL, PRIMARY KEY (design, version));
-- What each design names: `last` is the latest version that does.
CREATE TABLE IF NOT EXISTS refs (design TEXT NOT NULL REFERENCES designs(id) ON DELETE CASCADE, hash TEXT NOT NULL,
    last INTEGER NOT NULL, kind INTEGER NOT NULL, type TEXT, PRIMARY KEY (design, hash)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS refs_hash ON refs (hash);
-- `seen` is when it was last sent or asked after: what starts its day of grace.
CREATE TABLE IF NOT EXISTS blobs (hash TEXT PRIMARY KEY, size INTEGER NOT NULL, seen INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS shares (id TEXT PRIMARY KEY, design TEXT NOT NULL REFERENCES designs(id) ON DELETE CASCADE,
    hash BLOB NOT NULL UNIQUE, at INTEGER NOT NULL, by TEXT NOT NULL);
PRAGMA user_version = 1;
";

pub struct Db {
    writer: Mutex<Connection>,
    readers: Vec<Mutex<Connection>>,
    turn: AtomicUsize,
}

pub fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")?;
    db.set_prepared_statement_cache_capacity(64);
    Ok(db)
}

/// A panic aborts the process, so a poisoned lock is never seen; this says so without one.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Db {
    pub fn open(data: &Path) -> Result<Self> {
        let path = data.join(FILE);
        let writer = connect(&path)?;
        let version: i64 = writer.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > 1 {
            return Err(Error::internal(format!("{} was written by a newer server: run that one", path.display())));
        }
        writer.execute_batch(SCHEMA)?;
        let readers = (0..4).map(|_| connect(&path).map(Mutex::new)).collect::<rusqlite::Result<_>>()?;
        Ok(Self { writer: Mutex::new(writer), readers, turn: AtomicUsize::new(0) })
    }

    /// Reads one state of the database, whatever is written meanwhile.
    pub fn read<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let free = self.readers.iter().find_map(|reader| reader.try_lock().ok());
        let next = self.turn.fetch_add(1, Ordering::Relaxed) % self.readers.len().max(1);
        let reader = match free {
            Some(reader) => reader,
            None => lock(self.readers.get(next).unwrap_or(&self.writer)),
        };
        let turn = reader.unchecked_transaction()?;
        work(&turn)
    }

    pub fn write<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        self.write_then(work, |_| {})
    }

    /// All of `work` or nothing, one writer at a time. `then` runs once it is kept and before
    /// anyone else writes, for what must happen in the order of the writes.
    pub fn write_then<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>, then: impl FnOnce(&T)) -> Result<T> {
        let mut writer = lock(&self.writer);
        let turn = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = work(&turn)?;
        turn.commit()?;
        then(&done);
        Ok(done)
    }
}
