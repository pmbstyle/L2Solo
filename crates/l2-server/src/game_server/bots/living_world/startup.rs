//! Restore equipment from a read-only WAL snapshot while the main thread
//! reads life, shops and personas. Join before publishing the first profile.
//! Missing WAL support and failed reads fall back to the primary connection.
use super::*;
use crate::game_server::perf::elapsed_us;
use crate::persistence::StoredBotKit;
use std::thread::JoinHandle;
use std::time::Instant;

pub(super) mod rates;

type Kits = HashMap<i64, StoredBotKit>;

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Timings {
    pub catalog: u64,
    pub rates: u64,
    pub read: u64,
    pub actors: u64,
    pub profiles: u64,
    pub shops: u64,
    kit_reader: u64,
    kit_wait: u64,
    social: u64,
    total: u64,
}
pub(super) struct Load {
    start: Instant,
    mark: Instant,
    kits: Option<JoinHandle<(std::io::Result<Kits>, u64)>>,
}

impl Load {
    pub(super) fn begin(enabled: bool, db: &Mutex<WorldStore>) -> Self {
        let start = Instant::now();
        let kits = if enabled {
            db.lock()
                .ok()
                .and_then(|st| st.inventory_reader())
                .and_then(|reader| {
                    std::thread::Builder::new()
                        .name("l2-boot-kits".into())
                        .spawn(move || {
                            let started = Instant::now();
                            let result = reader.boot_kits();
                            (result, elapsed_us(started))
                        })
                        .ok()
                })
        } else {
            None
        };
        Self {
            start,
            mark: start,
            kits,
        }
    }
    pub(super) fn lap(&mut self) -> u64 {
        let n = elapsed_us(self.mark);
        self.mark = Instant::now();
        n
    }
    pub(super) fn join(&mut self, t: &mut Timings) -> Option<Kits> {
        let (result, cost) = self.kits.take()?.join().ok()?;
        t.kit_reader = cost;
        t.kit_wait = self.lap();
        result
            .map_err(|err| {
                eprintln!("l2-server: failed to prefetch kits, retrying on primary: {err}")
            })
            .ok()
    }
    pub(super) fn finish(&mut self, t: &mut Timings, count: usize) {
        t.social = self.lap();
        t.total = elapsed_us(self.start);
        if count > 0 {
            eprintln!(
                "l2-server: restored {count} bots in {:.2}ms (profiles {:.2}ms, kit wait {:.2}ms)",
                t.total as f64 / 1000.,
                t.profiles as f64 / 1000.,
                t.kit_wait as f64 / 1000.
            );
        }
    }
}
