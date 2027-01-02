#![forbid(unsafe_code)]
//! Lightweight, allocation-free hot-path profiler for `l2-server`.
//!
//! Tracks fixed-window rolling latency samples (ring buffer of 256 microsecond
//! observations) per subsystem and per decoded C4 request opcode.
//! [`PerfMetric::record_us`] is strictly zero-allocation;
//! [`PerfCollector::record_packet`] allocates at most once per distinct static
//! opcode key (when inserting into the opcode map);
//! [`PerfCollector::snapshot_json`] allocates only after releasing the lock.
//! The collector uses a leaf-only `std::sync::Mutex` that is never held
//! across `WorldState`, `WorldStore`, or I/O (including slow-tick stderr
//! warnings and JSON serialization).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// Fixed ring-buffer window size per metric.
pub const PERF_RING_CAP: usize = 256;

/// Maximum number of opcode entries returned in `topOpcodes`.
const TOP_OPCODES_LIMIT: usize = 20;

/// Minimum interval between slow-tick warnings emitted to stderr.
pub const SLOW_TICK_LOG_INTERVAL: Duration = Duration::from_secs(5);

/// Shared handle to a runtime [`PerfCollector`].
pub type SharedPerfCollector = Arc<PerfCollector>;

/// Immutable point-in-time summary of a [`PerfMetric`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PerfMetricSnapshot {
    pub count: u64,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub last_ms: f64,
    pub total_ms: f64,
}

impl PerfMetricSnapshot {
    pub fn to_json(self) -> Value {
        json!({
            "count": self.count,
            "avg_ms": self.avg_ms,
            "p95_ms": self.p95_ms,
            "max_ms": self.max_ms,
            "last_ms": self.last_ms,
            "total_ms": self.total_ms,
        })
    }
}

/// Fixed-size ring-buffer metric (zero heap allocation on record or snapshot).
#[derive(Clone, Debug)]
pub struct PerfMetric {
    samples: [u64; PERF_RING_CAP],
    count: u64,
    total_us: u64,
    max_us: u64,
    last_us: u64,
    cursor: usize,
    filled: usize,
}

impl Default for PerfMetric {
    fn default() -> Self {
        Self::new()
    }
}

impl PerfMetric {
    pub const fn new() -> Self {
        Self {
            samples: [0u64; PERF_RING_CAP],
            count: 0,
            total_us: 0,
            max_us: 0,
            last_us: 0,
            cursor: 0,
            filled: 0,
        }
    }

    #[inline]
    pub fn record_us(&mut self, us: u64) {
        self.samples[self.cursor] = us;
        self.cursor = (self.cursor + 1) % PERF_RING_CAP;
        if self.filled < PERF_RING_CAP {
            self.filled += 1;
        }
        self.count = self.count.saturating_add(1);
        self.total_us = self.total_us.saturating_add(us);
        if us > self.max_us {
            self.max_us = us;
        }
        self.last_us = us;
    }

    pub fn snapshot(&self) -> PerfMetricSnapshot {
        if self.count == 0 || self.filled == 0 {
            return PerfMetricSnapshot::default();
        }
        let n = self.filled;
        let mut buf = [0u64; PERF_RING_CAP];
        buf[..n].copy_from_slice(&self.samples[..n]);
        buf[..n].sort_unstable();
        let p95_idx = ((n - 1) * 95) / 100;
        let p95_us = buf[p95_idx];
        PerfMetricSnapshot {
            count: self.count,
            avg_ms: (self.total_us as f64) / (self.count as f64) / 1000.0,
            p95_ms: (p95_us as f64) / 1000.0,
            max_ms: (self.max_us as f64) / 1000.0,
            last_ms: (self.last_us as f64) / 1000.0,
            total_ms: (self.total_us as f64) / 1000.0,
        }
    }
}

// Non-overlapping buckets allow a client to subtract two snapshots and
// bound tail latency over the entire interval, excluding startup.
const TICK_BOUNDS_US: [u64; 15] = [
    100, 250, 500, 1_000, 2_000, 4_000, 6_000, 8_000, 12_000, 16_000,
    24_000, 31_250, 50_000, 100_000, 250_000,
];

#[derive(Default)]
struct PerfState {
    tick_buckets: [u64; TICK_BOUNDS_US.len() + 1],
    tick_total: PerfMetric,
    packets: PerfMetric,
    packet_wait: PerfMetric,
    opcodes: HashMap<&'static str, PerfMetric>,
    npc_day_night_spawns: PerfMetric,
    npc_lifecycle: PerfMetric,
    npc_wander: PerfMetric,
    combat_skills_effects: PerfMetric,
    geodata: PerfMetric,
    sqlite_writes: PerfMetric,
    observer: PerfMetric,
    bots: PerfMetric,
    slow_ticks: u64,
    last_slow_log_at: Option<Instant>,
}

/// Thread-safe runtime performance collector.
pub struct PerfCollector {
    slow_tick_threshold_us: u64,
    state: Mutex<PerfState>,
}

impl Default for PerfCollector {
    fn default() -> Self {
        Self::new(32)
    }
}

impl PerfCollector {
    /// Creates a collector whose slow-tick threshold is `1_000_000 / tick_hz.max(1)` microseconds.
    pub fn new(tick_hz: u32) -> Self {
        let hz = u64::from(tick_hz.max(1));
        Self::with_threshold_us(1_000_000 / hz)
    }

    /// Creates a collector with an explicit slow-tick threshold in microseconds.
    pub fn with_threshold_us(slow_tick_threshold_us: u64) -> Self {
        Self {
            slow_tick_threshold_us,
            state: Mutex::new(PerfState::default()),
        }
    }

    #[inline]
    pub fn slow_tick_threshold_us(&self) -> u64 {
        self.slow_tick_threshold_us
    }

    #[inline]
    fn with_state<R>(&self, f: impl FnOnce(&mut PerfState) -> R) -> R {
        match self.state.lock() {
            Ok(mut guard) => f(&mut guard),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }

    /// Records a completed tick duration and checks the slow-tick warning threshold.
    ///
    /// Any warning message is formatted and printed to `stderr` strictly after
    /// releasing the collector mutex.
    pub fn record_tick_total(
        &self, total_us: u64, phases: &[(&'static str, u64)], detail: Option<&dyn std::fmt::Display>,
    ) {
        if let Some(warning) = self.record_tick_total_at(total_us, phases, Instant::now()) {
            if let Some(detail) = detail {
                eprintln!("{warning}{detail}");
            } else {
                eprintln!("{warning}");
            }
        }
    }

    /// Inner helper that returns the formatted slow-tick warning if rate-limit allows.
    pub(crate) fn record_tick_total_at(
        &self,
        total_us: u64,
        phases: &[(&'static str, u64)],
        now: Instant,
    ) -> Option<String> {
        let (should_log, slow_ticks) = self.with_state(|st| {
            st.tick_total.record_us(total_us);
            let bucket = TICK_BOUNDS_US.partition_point(|&limit| limit < total_us);
            st.tick_buckets[bucket] += 1;
            if total_us <= self.slow_tick_threshold_us {
                return (false, st.slow_ticks);
            }
            st.slow_ticks = st.slow_ticks.saturating_add(1);
            let allowed = st
                .last_slow_log_at
                .is_none_or(|last| now.saturating_duration_since(last) >= SLOW_TICK_LOG_INTERVAL);
            if allowed {
                st.last_slow_log_at = Some(now);
            }
            (allowed, st.slow_ticks)
        });
        if !should_log {
            return None;
        }
        let mut sorted: Vec<(&'static str, u64)> = phases
            .iter()
            .copied()
            .filter(|&(_, us)| us > 0)
            .collect();
        sorted.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let summary = if sorted.is_empty() {
            "none".to_string()
        } else {
            sorted
                .iter()
                .take(5)
                .map(|&(name, us)| format!("{name}={:.2}ms", (us as f64) / 1000.0))
                .collect::<Vec<_>>()
                .join(", ")
        };
        Some(format!(
            "l2-server: slow tick #{slow_ticks}: total={:.2}ms (threshold={:.2}ms) [{summary}]",
            (total_us as f64) / 1000.0,
            (self.slow_tick_threshold_us as f64) / 1000.0,
        ))
    }

    #[inline]
    pub fn record_packet(&self, opcode: &'static str, us: u64) {
        self.record_packet_timing(opcode, us, None);
    }

    /// Separate contention for the world lock from the packet handler.
    /// Both samples share one collector lock. An unmeasured wait is absent.
    #[inline]
    pub(super) fn record_packet_timing(&self, opcode: &'static str, us: u64, wait: Option<u64>) {
        self.with_state(|st| {
            if let Some(wait) = wait {
                st.packet_wait.record_us(wait);
            }
            st.packets.record_us(us);
            st.opcodes.entry(opcode).or_default().record_us(us);
        });
    }

    #[inline]
    pub fn record_npc_day_night_spawns_us(&self, us: u64) {
        self.with_state(|st| st.npc_day_night_spawns.record_us(us));
    }

    #[inline]
    pub fn record_npc_lifecycle_us(&self, us: u64) {
        self.with_state(|st| st.npc_lifecycle.record_us(us));
    }

    #[inline]
    pub fn record_npc_wander_us(&self, us: u64) {
        self.with_state(|st| st.npc_wander.record_us(us));
    }

    #[inline]
    pub fn record_combat_skills_effects_us(&self, us: u64) {
        self.with_state(|st| st.combat_skills_effects.record_us(us));
    }

    #[inline]
    pub fn record_geodata_us(&self, us: u64) {
        self.with_state(|st| st.geodata.record_us(us));
    }

    #[inline]
    pub fn record_sqlite_write_us(&self, us: u64) {
        self.with_state(|st| st.sqlite_writes.record_us(us));
    }

    #[inline]
    pub fn record_observer_us(&self, us: u64) {
        self.with_state(|st| st.observer.record_us(us));
    }

    #[inline]
    pub fn record_bots_us(&self, us: u64) {
        self.with_state(|st| st.bots.record_us(us));
    }

    /// Produces the JSON payload exposed at `GET /observer/api/perf`.
    ///
    /// Copies immutable metric snapshots under the lock and releases the mutex
    /// before sorting opcodes or allocating `serde_json::Value`.
    pub fn snapshot_json(&self, generated_at_ms: u64, bots_enabled: bool, tick_hz: u32) -> Value {
        struct RawSnapshot {
            tick_buckets: [u64; TICK_BOUNDS_US.len() + 1],
            tick_total: PerfMetricSnapshot,
            packets: PerfMetricSnapshot,
            packet_wait: PerfMetricSnapshot,
            npc_day_night_spawns: PerfMetricSnapshot,
            npc_lifecycle: PerfMetricSnapshot,
            npc_wander: PerfMetricSnapshot,
            combat_skills_effects: PerfMetricSnapshot,
            geodata: PerfMetricSnapshot,
            sqlite_writes: PerfMetricSnapshot,
            observer: PerfMetricSnapshot,
            bots: PerfMetricSnapshot,
            opcodes: Vec<(&'static str, PerfMetricSnapshot)>,
            slow_ticks: u64,
        }

        let raw = self.with_state(|st| RawSnapshot {
            tick_buckets: st.tick_buckets,
            tick_total: st.tick_total.snapshot(),
            packets: st.packets.snapshot(),
            packet_wait: st.packet_wait.snapshot(),
            npc_day_night_spawns: st.npc_day_night_spawns.snapshot(),
            npc_lifecycle: st.npc_lifecycle.snapshot(),
            npc_wander: st.npc_wander.snapshot(),
            combat_skills_effects: st.combat_skills_effects.snapshot(),
            geodata: st.geodata.snapshot(),
            sqlite_writes: st.sqlite_writes.snapshot(),
            observer: st.observer.snapshot(),
            bots: st.bots.snapshot(),
            opcodes: st
                .opcodes
                .iter()
                .map(|(&name, metric)| (name, metric.snapshot()))
                .collect(),
            slow_ticks: st.slow_ticks,
        });

        let mut subsystems = Map::with_capacity(11);
        subsystems.insert("tick_total".to_string(), raw.tick_total.to_json());
        subsystems.insert("packets".to_string(), raw.packets.to_json());
        subsystems.insert("packet_wait".to_string(), raw.packet_wait.to_json());
        subsystems.insert(
            "npc_day_night_spawns".to_string(),
            raw.npc_day_night_spawns.to_json(),
        );
        subsystems.insert("npc_lifecycle".to_string(), raw.npc_lifecycle.to_json());
        subsystems.insert("npc_wander".to_string(), raw.npc_wander.to_json());
        subsystems.insert(
            "combat_skills_effects".to_string(),
            raw.combat_skills_effects.to_json(),
        );
        subsystems.insert("geodata".to_string(), raw.geodata.to_json());
        subsystems.insert("sqlite_writes".to_string(), raw.sqlite_writes.to_json());
        subsystems.insert("observer".to_string(), raw.observer.to_json());
        subsystems.insert("bots".to_string(), raw.bots.to_json());

        let mut opcodes = raw.opcodes;
        opcodes.sort_unstable_by(|a, b| {
            b.1.total_ms
                .total_cmp(&a.1.total_ms)
                .then_with(|| a.0.cmp(b.0))
        });
        let top_opcodes: Vec<Value> = opcodes
            .into_iter()
            .take(TOP_OPCODES_LIMIT)
            .map(|(opcode, s)| {
                json!({
                    "opcode": opcode,
                    "count": s.count,
                    "avg_ms": s.avg_ms,
                    "p95_ms": s.p95_ms,
                    "max_ms": s.max_ms,
                    "last_ms": s.last_ms,
                    "total_ms": s.total_ms,
                })
            })
            .collect();

        json!({
            "generatedAt": generated_at_ms,
            "tickHz": tick_hz,
            "slowTickThresholdMs": (self.slow_tick_threshold_us as f64) / 1000.0,
            "slowTicks": raw.slow_ticks,
            "tickHistogram": {"upperUs": TICK_BOUNDS_US, "counts": raw.tick_buckets},
            "botsEnabled": bots_enabled,
            "subsystems": Value::Object(subsystems),
            "topOpcodes": top_opcodes,
        })
    }
}

#[inline]
pub(super) fn elapsed_us(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// Parses Linux `/proc/self/status` `VmRSS:` line into bytes (`None` if absent or malformed).
pub fn parse_vm_rss_bytes(status: &str) -> Option<u64> {
    for line in status.lines() {
        let Some(rest) = line.strip_prefix("VmRSS:") else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let kb = parts.next()?.parse::<u64>().ok()?;
        let unit = parts.next()?;
        return if unit.eq_ignore_ascii_case("kB") {
            Some(kb.saturating_mul(1024))
        } else {
            None
        };
    }
    None
}

/// Reads current process resident set size (`VmRSS`) in bytes on Linux without `unsafe`.
pub fn read_process_rss_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_vm_rss_bytes(&status)
}

/// Reads SQLite main database and `-wal` sidecar sizes in bytes (`None` for `:memory:` or missing DB).
pub fn read_sqlite_file_bytes(db_path: &std::path::Path) -> (Option<u64>, Option<u64>) {
    if db_path.as_os_str().is_empty() || db_path == std::path::Path::new(":memory:") {
        return (None, None);
    }
    let db_bytes = match std::fs::metadata(db_path) {
        Ok(meta) => Some(meta.len()),
        Err(_) => return (None, None),
    };
    let mut wal_os = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_path = std::path::PathBuf::from(wal_os);
    let wal_bytes = match std::fs::metadata(&wal_path) {
        Ok(meta) => Some(meta.len()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(0),
        Err(_) => None,
    };
    (db_bytes, wal_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perf_metric_accuracy_and_ring_wraparound() {
        let mut m = PerfMetric::new();
        assert_eq!(m.snapshot(), PerfMetricSnapshot::default());

        // Record 1..=100 us: avg = 50.5 us, max = 100 us, last = 100 us, p95 index = (99*95)/100 = 94 -> 95 us.
        for us in 1..=100u64 {
            m.record_us(us);
        }
        let s = m.snapshot();
        assert_eq!(s.count, 100);
        assert!((s.avg_ms - 0.0505).abs() < 1e-9);
        assert!((s.p95_ms - 0.095).abs() < 1e-9);
        assert!((s.max_ms - 0.1).abs() < 1e-9);
        assert!((s.last_ms - 0.1).abs() < 1e-9);
        assert!((s.total_ms - 5.05).abs() < 1e-9);

        // Wrap around past 256 samples with 256 new samples of 2000..=2255 us.
        // Total count = 356, max_us stays >= 2255, rolling p95 uses only the newest 256 samples.
        for us in 2000..2256u64 {
            m.record_us(us);
        }
        let s2 = m.snapshot();
        assert_eq!(s2.count, 356);
        assert!((s2.last_ms - 2.255).abs() < 1e-9);
        assert!((s2.max_ms - 2.255).abs() < 1e-9);
        // Sorted window is 2000..=2255 (len 256); idx = (255 * 95) / 100 = 242 -> 2242 us.
        assert!((s2.p95_ms - 2.242).abs() < 1e-9);
    }

    #[test]
    fn slow_tick_counter_and_warning_throttle() {
        let perf = PerfCollector::new(32);
        assert_eq!(perf.slow_tick_threshold_us(), 31_250);
        let t0 = Instant::now();

        // Below threshold: no warning, slow_ticks stays 0.
        assert!(perf.record_tick_total_at(31_250, &[("npc_wander", 500)], t0).is_none());
        let snap0 = perf.snapshot_json(100, false, 32);
        assert_eq!(snap0["slowTicks"], 0);
        let limits = snap0["tickHistogram"]["upperUs"].as_array().unwrap();
        let index = limits.iter().position(|v| *v == 31_250).unwrap();
        assert_eq!(snap0["tickHistogram"]["counts"][index], 1);

        // First slow tick logs immediately.
        let warn1 = perf
            .record_tick_total_at(45_000, &[("npc_wander", 1_000), ("bots", 30_000)], t0)
            .expect("first slow tick emits warning");
        assert!(warn1.contains("slow tick #1"));
        assert!(warn1.contains("bots=30.00ms"));
        assert!(warn1.contains("npc_wander=1.00ms"));

        // Second slow tick within 5s increments counter but suppresses log.
        assert!(perf
            .record_tick_total_at(50_000, &[("bots", 40_000)], t0 + Duration::from_secs(2))
            .is_none());
        let snap2 = perf.snapshot_json(200, false, 32);
        assert_eq!(snap2["slowTicks"], 2);

        // After 5s elapsed, warning logs again.
        let warn3 = perf
            .record_tick_total_at(60_000, &[("observer", 20_000)], t0 + Duration::from_secs(5))
            .expect("warning re-enabled after 5s");
        assert!(warn3.contains("slow tick #3"));
        assert!(warn3.contains("observer=20.00ms"));
    }

    #[test]
    fn top_opcodes_sorted_capped_and_bots_stays_zero() {
        let perf = PerfCollector::new(32);
        // Record 25 distinct opcodes with distinct totals.
        const NAMES: [&str; 25] = [
            "Op00", "Op01", "Op02", "Op03", "Op04", "Op05", "Op06", "Op07", "Op08", "Op09",
            "Op10", "Op11", "Op12", "Op13", "Op14", "Op15", "Op16", "Op17", "Op18", "Op19",
            "Op20", "Op21", "Op22", "Op23", "Op24",
        ];
        for (i, &name) in NAMES.iter().enumerate() {
            perf.record_packet_timing(name, ((i as u64) + 1) * 100, (i == 0).then_some(7_125));
        }
        let snap = perf.snapshot_json(1234, false, 32);
        assert_eq!(snap["generatedAt"], 1234);
        assert_eq!(snap["tickHz"], 32);
        assert_eq!(snap["botsEnabled"], false);
        assert_eq!(snap["subsystems"]["packets"]["count"], 25);
        let wait = &snap["subsystems"]["packet_wait"];
        assert_eq!(wait["count"], 1);
        assert_eq!(wait["max_ms"], 7.125);
        assert_eq!(snap["subsystems"]["packets"]["max_ms"], 2.5);
        assert_eq!(snap["subsystems"]["bots"]["count"], 0);
        assert_eq!(snap["subsystems"]["bots"]["total_ms"], 0.0);

        let top = snap["topOpcodes"].as_array().expect("topOpcodes array");
        assert_eq!(top.len(), 20);
        assert_eq!(top[0]["opcode"], "Op24");
        assert_eq!(top[19]["opcode"], "Op05");
        assert!(top[0]["total_ms"].as_f64().unwrap() > top[1]["total_ms"].as_f64().unwrap());
    }

    #[test]
    fn all_subsystems_record_independently_with_positive_controls() {
        let perf = PerfCollector::new(32);
        let t0 = Instant::now();
        let _ = perf.record_tick_total_at(100, &[], t0);
        perf.record_packet_timing("MoveToLocation", 200, Some(1_100));
        perf.record_npc_day_night_spawns_us(300);
        perf.record_npc_lifecycle_us(400);
        perf.record_npc_wander_us(500);
        perf.record_combat_skills_effects_us(600);
        perf.record_geodata_us(700);
        perf.record_sqlite_write_us(800);
        perf.record_observer_us(900);
        perf.record_bots_us(1_000);

        let snap = perf.snapshot_json(5_000, true, 32);
        let subs = snap["subsystems"].as_object().expect("subsystems object");
        assert_eq!(subs.len(), 11);

        let expected = [
            ("tick_total", 0.1),
            ("packets", 0.2),
            ("packet_wait", 1.1),
            ("npc_day_night_spawns", 0.3),
            ("npc_lifecycle", 0.4),
            ("npc_wander", 0.5),
            ("combat_skills_effects", 0.6),
            ("geodata", 0.7),
            ("sqlite_writes", 0.8),
            ("observer", 0.9),
            ("bots", 1.0),
        ];
        for (name, total_ms) in expected {
            let entry = &subs[name];
            assert_eq!(entry["count"], 1, "{name} count mismatch");
            assert!(
                (entry["total_ms"].as_f64().unwrap() - total_ms).abs() < 1e-9,
                "{name} total_ms mismatch: got {}, expected {total_ms}",
                entry["total_ms"]
            );
            assert!(
                (entry["last_ms"].as_f64().unwrap() - total_ms).abs() < 1e-9,
                "{name} last_ms mismatch"
            );
        }

        let top = snap["topOpcodes"].as_array().expect("topOpcodes array");
        assert_eq!(top.len(), 1);
        assert_eq!(top[0]["opcode"], "MoveToLocation");
        assert_eq!(top[0]["count"], 1);
        assert!((top[0]["total_ms"].as_f64().unwrap() - 0.2).abs() < 1e-9);
    }

    #[test]
    fn process_rss_and_sqlite_wal_byte_helpers() {
        let sample = "Name:\tl2-server\nVmSize:\t512000 kB\nVmRSS:\t  12345 kB\n";
        assert_eq!(parse_vm_rss_bytes(sample), Some(12345 * 1024));
        assert_eq!(parse_vm_rss_bytes("Name:\tl2-server\n"), None);
        assert_eq!(parse_vm_rss_bytes("VmRSS:\t100 MB\n"), None);
        #[cfg(target_os = "linux")]
        assert!(read_process_rss_bytes().is_some_and(|b| b > 0));

        assert_eq!(
            read_sqlite_file_bytes(std::path::Path::new(":memory:")),
            (None, None)
        );
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "l2_perf_wal_test_{}_{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("world.sqlite");
        assert_eq!(read_sqlite_file_bytes(&db), (None, None));
        std::fs::write(&db, vec![0u8; 4096]).unwrap();
        assert_eq!(read_sqlite_file_bytes(&db), (Some(4096), Some(0)));
        let wal = dir.join("world.sqlite-wal");
        std::fs::write(&wal, vec![1u8; 2048]).unwrap();
        assert_eq!(read_sqlite_file_bytes(&db), (Some(4096), Some(2048)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
