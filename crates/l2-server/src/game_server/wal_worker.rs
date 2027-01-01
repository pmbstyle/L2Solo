//! Scheduled WAL maintenance uses its own SQLite connection. It never needs
//! the game state or the WorldStore mutex. Transactions still commit through
//! WorldStore, including pending hot updates on the normal simulation clock.
use crate::persistence::WorldStore;
use std::io;
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Mutex, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::perf::{SharedPerfCollector, elapsed_us};
use rusqlite::{Connection, OpenFlags};

/// Periodic maintenance must not stall a simulation tick on an in-flight
/// inventory transaction. False keeps the current deadline due for a retry.
/// Explicit durability barriers and the final shutdown flush are independent.
pub(super) fn try_periodic(
    store: &Mutex<WorldStore>,
    worker: Option<&mut WalWorker>,
    interval: Duration,
) -> io::Result<bool> {
    let mut store = match store.try_lock() {
        Ok(store) => store,
        Err(TryLockError::WouldBlock) => return Ok(false),
        Err(TryLockError::Poisoned(_)) => {
            return Err(io::Error::other("world store mutex poisoned"));
        }
    };
    store.flush_hot_wal()?;
    if !worker.is_some_and(|worker| worker.schedule(interval)) {
        store.checkpoint()?;
    }
    Ok(true)
}

pub(super) struct WalWorker {
    tx: Option<SyncSender<()>>,
    worker: Option<JoinHandle<()>>,
    last: Instant,
}

fn changed(db: &Connection, seen: &mut Option<i64>) -> bool {
    let version = db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0)).ok();
    if version.is_some() && version == *seen {
        return false;
    }
    *seen = version;
    true
}

impl WalWorker {
    pub fn start(path: &Path, perf: SharedPerfCollector, population: bool) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        // Never create or migrate a database on this auxiliary connection.
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
        db.execute_batch("PRAGMA synchronous = NORMAL").ok()?;
        let (tx, rx) = sync_channel(1);
        let worker = thread::Builder::new()
            .name("l2-wal".into())
            .spawn(move || {
                // The SQLite default runs a checkpoint on whichever commit
                // happens to cross 1,000 pages. In a busy world that can be
                // a single enchant, bid or player movement on the tick thread.
                // Observe committed writes only. Never request a game flush
                // or change the configured player persistence interval here.
                let mut seen = None;
                loop {
                    if population {
                        match rx.recv_timeout(Duration::from_millis(500)) {
                            Err(RecvTimeoutError::Disconnected) => break,
                            Err(RecvTimeoutError::Timeout) => {
                                if !changed(&db, &mut seen) { continue; }
                            }
                            Ok(()) => (),
                        }
                    } else if rx.recv().is_err() {
                        break;
                    }
                    let start = Instant::now();
                    if let Err(err) = db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
                    {
                        seen = None;
                        eprintln!("l2-server: WAL maintenance failed: {err}");
                    }
                    perf.record_sqlite_write_us(elapsed_us(start));
                }
            })
            .ok()?;
        Some(Self {
            tx: Some(tx),
            worker: Some(worker),
            last: Instant::now(),
        })
    }

    /// Coalesce redundant requests on slow disks. No game data is queued here.
    pub fn schedule(&mut self, interval: Duration) -> bool {
        if self.last.elapsed() < interval {
            return true;
        }
        self.last = Instant::now();
        !matches!(
            self.tx.as_ref().expect("WAL worker owns a sender").try_send(()),
            Err(TrySendError::Disconnected(_))
        )
    }
}

impl Drop for WalWorker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_writer_leaves_player_flush_due_until_a_tick_can_commit() {
        let dir = super::super::tests::TempDirGuard::new("periodic-busy");
        let path = dir.path.join("world.sqlite");
        let store = Mutex::new(WorldStore::open(&path).unwrap().0);
        let mut held = store.lock().unwrap();
        held.ensure_account("test", "pw").unwrap();
        let ch = held
            .create_character(crate::persistence::NewCharacterSpec {
                username: "test".into(),
                name: "Test".into(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 100.,
                max_hp: 100.,
                mp: 10.,
                max_mp: 10.,
                cp: 0.,
                max_cp: 0.,
                loc_x: 1,
                loc_y: 2,
                loc_z: 3,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        held.record_location(ch.id, 334, 546, 789, 0, false)
            .unwrap();
        let reader = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let loc = || {
            reader
                .query_row("SELECT locX FROM characters WHERE id=?1", [ch.id], |r| {
                    r.get::<_, i32>(0)
                })
                .unwrap()
        };
        assert!(!try_periodic(&store, None, Duration::ZERO).unwrap());
        assert_eq!(loc(), 1);
        assert_eq!(held.durable_hot_wal_seq(), 0);
        drop(held);
        assert!(try_periodic(&store, None, Duration::ZERO).unwrap());
        assert_eq!(loc(), 334);
        assert!(try_periodic(&store, None, Duration::ZERO).unwrap());
        assert_eq!(store.lock().unwrap().durable_hot_wal_seq(), 1);
    }

    #[test]
    fn population_worker_detects_commits_and_leaves_an_idle_database_alone() {
        let dir = super::super::tests::TempDirGuard::new("wal-change");
        let path = dir.path.join("world.sqlite");
        let mut store = WorldStore::open(&path).unwrap().0;
        store.set_background_checkpoint_limit().unwrap();
        let reader = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
        let mut state = None;
        assert!(changed(&reader, &mut state));
        assert!(!changed(&reader, &mut state));
        store.ensure_account("first", "pw").unwrap();
        assert!(changed(&reader, &mut state));
        reader.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())).unwrap();
        assert!(!changed(&reader, &mut state));
        store.ensure_account("second", "pw").unwrap();
        assert!(changed(&reader, &mut state));
    }

    #[test]
    fn scheduled_checkpoint_finishes_before_shutdown() {
        let path = std::env::temp_dir().join(format!(
            "l2-checkpoint-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE saved(id INTEGER); INSERT INTO saved VALUES (1);").unwrap();
        let perf = std::sync::Arc::new(crate::game_server::perf::PerfCollector::new(32));
        let mut worker = WalWorker::start(&path, std::sync::Arc::clone(&perf), false).unwrap();
        assert!(worker.schedule(Duration::ZERO));
        assert!(worker.schedule(Duration::from_secs(60)));
        drop(worker);
        assert_eq!(
            perf.snapshot_json(0, true, 32)["subsystems"]["sqlite_writes"]["count"],
            1
        );
        assert_eq!(
            db.query_row("SELECT id FROM saved", [], |r| r.get::<_, i32>(0))
                .unwrap(),
            1
        );
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
}
