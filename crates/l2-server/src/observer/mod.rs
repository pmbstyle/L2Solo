#![forbid(unsafe_code)]
//! Standalone WorldObserver HTTP server for the pure-Rust `l2-server`.
//!
//! The observer exposes the same JSON API and static front-end as
//! `src/WorldObserver/WorldObserverServer.js`.  Static front-end assets are
//! served from `ObserverConfig::static_dir`; database-backed reads go through
//! the shared `WorldStore`; live game state is published by the runtime with
//! [`ObserverShared::set_live`] as an [`ObserverLive`] snapshot.
//!
//! # Live data contract
//!
//! The runtime is expected to fill the fields of [`ObserverLive`] with compact
//! actor objects / response fragments.  Empty fields fall back to a
//! schema-compliant idle world (static merchant bot, static market, static
//! castles, one raid boss), so a freshly started observer never returns
//! malformed JSON.  When the runtime runs with `[BotPopulation] enabled = false`
//! it sets `ObserverLive::bots_enabled = false`, which suppresses the static
//! demo merchant and market fallbacks so the observer reports an empty
//! no-bots world.  Players are represented by the same compact object shape
//! as `/observer/api/actor/player/:id` plus `party`/`vitals`; bots use the
//! compact hot/cold actor shape described in the module documentation of
//! `views.rs`.  The exact keys the observer reads from each value are
//! documented on the fields below.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

use l2_sim_clock::{SimClock, WallClock};
use serde_json::Value;

use crate::config::ObserverConfig;
use crate::data_loader::LoadedWorldData;
use crate::game_server::perf::{PerfCollector, SharedPerfCollector};
use crate::persistence::WorldStore;

pub(crate) mod bot_row;
mod actors;
mod assets;
mod changes;
pub(crate) use assets::area;
#[cfg(feature = "bots")]
mod clans;
mod icons;
mod kb;
mod server;
#[cfg(feature = "bots")]
pub(crate) mod orders;
mod tests;
mod views;

pub use server::ObserverServer;

/// Live world projection published by the game runtime for the observer.
///
/// All fields are optional.  `Default::default()` is a valid, idle world and
/// still produces the exact JSON schema expected by the WorldObserver
/// front-end.  The runtime may publish as often as it likes; the observer
/// swaps the whole value atomically through [`ObserverShared::set_live`].
#[derive(Clone, Debug)]
pub struct ObserverLive {
    /// Observer epoch string advertised in status/bootstrap/changes.  When
    /// empty the observer uses its process-local epoch.
    pub epoch: String,
    /// Monotonic observer revision. Used by `/observer/api/world/changes` and
    /// advertised as `revision` in bootstrap.
    pub revision: u64,
    /// Wall-clock time (milliseconds since the Unix epoch) of this publish.
    pub updated_at_ms: u64,
    /// Compact player actor objects.  Expected keys mirror the actor-detail
    /// response (`id`, `name`, `level`, `classId`, `className`, `raceId`,
    /// `exp`, `adena`, `equipmentValue`, `loc`, `area`, `vitals`, `online`,
    /// `intent`, `isPk`, `party`, `phase`, `mode`, `role`, `region`, ...).
    pub players: Vec<Value>,
    /// Compact bot actor objects.  Expected keys mirror `compactHotBot` /
    /// `compactStateBot`: at least `id`, `name`, `phase`, `mode`, `intent`,
    /// `role`, `level`, `classId`, `className`, `raceId`, `exp`, `adena`,
    /// `equipmentValue`, `loc`, `area`, `region`, `home`, `vitals`, `target`,
    /// `party`, `spot`, `movement`, `nearby`, `trade`, `blockers`,
    /// `staticService`, `isPk`, `updatedAt`.
    pub bots: Vec<Value>,
    pub(crate) bot_rows: Arc<Vec<bot_row::BotRow>>,
    /// Population count object (`hot`, `active`, `warm`, `cold`, `parties`,
    /// `merchants`, `services`, `total`, `persisted`, `coldQueue`,
    /// `targetCombat`, `partyRequests`, `raidSearch`, `marketState`).
    pub population: Value,
    /// Raid-boss snapshot `{generatedAt, total, counts, bosses}`.
    pub raid_bosses: Value,
    /// Clan overview rows returned by `/observer/api/clans`.
    pub clans: Vec<Value>,
    // Only the leading autonomous clans reference the immutable actor
    // buffer. Player-managed clans already carry their saved member rows.
    pub(crate) bot_clan_rows: Arc<Vec<Vec<usize>>>,
    /// Clan totals object (`members`, `bots`, `players`, `online`,
    /// `autonomous`, `playerManaged`, `levels`).
    pub clan_totals: Value,
    /// Clan-war response fields `{enabled, revision, declarations, clans,
    /// events, campaigns}`.
    pub clan_wars: Value,
    /// Clan social state `{enabled}` (only `enabled` is exposed).
    pub clan_social: Value,
    /// Castle siege rows `{id, name, startsAt, endsAt, nextSiegeAt, active,
    /// registrationOpen, owner, taxRate, treasury, taxIncome24h,
    /// registrations}`.  `name` must be present for each castle.
    pub sieges: Vec<Value>,
    /// Market item rows (`/observer/api/market` -> `items`).
    pub market_items: Vec<Value>,
    /// Market store rows (`/observer/api/market` -> `stores`).
    pub market_stores: Vec<Value>,
    /// Recent market trades (`/observer/api/market` -> `transactions.recent`).
    pub market_transactions_recent: Vec<Value>,
    /// Per-item trade totals (`transactions.byItem`).
    pub market_transactions_by_item: Vec<Value>,
    /// Per-town trade totals (`transactions.byTown`).
    pub market_transactions_by_town: Value,
    /// Market summary numbers (`/observer/api/market` -> `summary`).
    pub market_summary: Value,
    /// Optional per-town market summary override; the observer always exposes
    /// the canonical 15-town key set.
    pub market_by_town: Value,
    /// Optional `{counters, adena}` economy projection.
    pub market_economy: Value,
    /// Optional `{retentionDays, since, byEvent, byItem, recent}` history.
    pub market_store_history: Value,
    /// Optional `{itemId: {from, to, rangeMs, bucketMs, summary, channels,
    /// buckets, item}}` per-item market history lookup.
    pub market_history: Value,
    /// Market history scope string (`persistent_90d` / `server_start`).
    pub market_history_scope: String,
    /// Snapshot event rows (`{type, summary, createdAt, weight}`).
    pub events: Vec<Value>,
    /// Seven Signs Mammon snapshot `{revision, npcs}`.
    pub mammon: Value,
    /// Optional area catalog override for bootstrap/snapshot `areas`.
    pub areas: Vec<Value>,
    /// Optional native runtime health metrics (`world/status`, `world/bootstrap`, and `snapshot` -> `runtime`).
    pub runtime: Value,
    /// Whether the live bot population runtime is enabled. The idle observer
    /// keeps a static demo merchant and fixed market listings for standalone
    /// use; a server running with `[BotPopulation] enabled = false` sets this
    /// to `false` so the observer reports no bots, merchants, or AFK stores.
    pub bots_enabled: bool,
}

impl ObserverLive {
    fn expanded_clans(&self) -> Vec<Value> {
        let mut clans = self.clans.clone();
        for (clan, slots) in clans.iter_mut().zip(self.bot_clan_rows.iter()) {
            let leader = clan["leaderId"].as_i64();
            clan["members"] = Value::Array(slots.iter()
                .filter_map(|&i| self.bot_rows.get(i))
                .map(|b| serde_json::json!({
                    "id": b.id, "name": b.name, "level": b.level,
                    "classId": b.class_id, "className": b.class_name,
                    "online": true, "leader": Some(b.id) == leader,
                }))
                .collect());
        }
        clans
    }
}

impl Default for ObserverLive {
    fn default() -> Self {
        Self {
            epoch: String::new(),
            revision: 0,
            updated_at_ms: 0,
            players: Vec::new(),
            bots: Vec::new(),
            bot_rows: Arc::default(),
            population: Value::Null,
            raid_bosses: Value::Null,
            clans: Vec::new(),
            bot_clan_rows: Arc::default(),
            clan_totals: Value::Null,
            clan_wars: Value::Null,
            clan_social: Value::Null,
            sieges: Vec::new(),
            market_items: Vec::new(),
            market_stores: Vec::new(),
            market_transactions_recent: Vec::new(),
            market_transactions_by_item: Vec::new(),
            market_transactions_by_town: Value::Null,
            market_summary: Value::Null,
            market_by_town: Value::Null,
            market_economy: Value::Null,
            market_store_history: Value::Null,
            market_history: Value::Null,
            market_history_scope: String::new(),
            events: Vec::new(),
            mammon: Value::Null,
            areas: Vec::new(),
            runtime: Value::Null,
            bots_enabled: true,
        }
    }
}

/// Minimum real-time interval between periodic `ObserverLive` publishes while
/// an observer HTTP client is active. Using monotonic wall time ensures
/// accelerated runs (`world_time_scale > 1.0`) do not publish on every tick.
pub const OBSERVER_PUBLISH_INTERVAL: Duration = Duration::from_millis(500);

/// Duration after the most recent live `/observer/api/*` HTTP request during
/// which the runtime continues periodic snapshot publishing.
pub const OBSERVER_ACTIVE_WINDOW: Duration = Duration::from_secs(10);

/// Maximum age of an existing snapshot served immediately without waking the
/// runtime tick for a fresh publish.
const OBSERVER_STALE_AFTER: Duration = Duration::from_millis(1_500);

/// Bounded wait for a fresh publish when a live HTTP request wakes an idle
/// runtime publisher.
const OBSERVER_WAKE_TIMEOUT: Duration = Duration::from_millis(500);

const OBSERVER_PUBLISH_INTERVAL_MS: u64 = OBSERVER_PUBLISH_INTERVAL.as_millis() as u64;
const OBSERVER_ACTIVE_WINDOW_MS: u64 = OBSERVER_ACTIVE_WINDOW.as_millis() as u64;
const OBSERVER_STALE_AFTER_MS: u64 = OBSERVER_STALE_AFTER.as_millis() as u64;

#[derive(Default)]
struct LivePublishState {
    publish_seq: u64,
}

/// Shared observer state used by the HTTP handlers and by the game runtime.
pub struct ObserverShared {
    pub(crate) world_data: Arc<LoadedWorldData>,
    pub(crate) store: Arc<Mutex<WorldStore>>,
    db_path: Option<PathBuf>,
    pub(crate) config: ObserverConfig,
    pub(crate) started_at_ms: u64,
    pub(crate) epoch: String,
    /// Bounded world clock for observer timestamps: 1.0x = real time, scaled
    /// under `L2NODE_WORLD_TIME_SCALE` so accelerated runs report virtual time.
    pub(crate) world_clock: WallClock,
    /// Real monotonic origin for subscriber-lease tracking and publish cadence.
    mono_origin: Instant,
    #[cfg(test)]
    mono_offset_ms: AtomicU64,
    publisher_attached: AtomicBool,
    /// Monotonic milliseconds since `mono_origin`, shifted by `+1` (`0` = never).
    last_live_request_ms: AtomicU64,
    /// Monotonic milliseconds since `mono_origin`, shifted by `+1` (`0` = never).
    last_published_ms: AtomicU64,
    publish_requested: AtomicBool,
    /// Leaf lock coordinating wakeups between HTTP readers and `set_live` /
    /// `detach_publisher`. Never held across `self.live`.
    live_sync: (Mutex<LivePublishState>, Condvar),
    pub(crate) live: RwLock<ObserverLive>,
    // Accessed by map readers only. Never held by the world publisher.
    map_history: Mutex<changes::History>,
    #[cfg(feature = "bots")]
    spare_bots: Mutex<Vec<bot_row::BotRow>>,
    #[cfg(feature = "bots")]
    pub(crate) orders: orders::Inbox,
    #[cfg(feature = "bots")]
    clan_panels: clans::Panels,
    pub(crate) knowledge: kb::KnowledgeBase,
    pub(crate) icons: icons::IconCache,
    pub(crate) perf: RwLock<(Option<SharedPerfCollector>, bool, u32)>,
}

impl ObserverShared {
    /// Create the shared observer state.  No knowledge-base or icon files are
    /// read here; they are parsed lazily on the first request that needs them.
    pub fn new(
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        config: ObserverConfig,
        started_at_ms: u64,
    ) -> Arc<Self> {
        Self::with_world_time_scale(world_data, store, config, started_at_ms, 1.0)
    }

    /// Create observer state whose timestamps follow a bounded world time scale.
    ///
    /// At `1.0` the observer reports real epoch time (unchanged behavior). Under
    /// acceleration it tracks the same virtual epoch as the game runtime, so
    /// raid/siege countdowns and `generatedAt`/`uptimeMs` remain consistent with
    /// the accelerated living world.
    pub fn with_world_time_scale(
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        config: ObserverConfig,
        started_at_ms: u64,
        world_time_scale: f64,
    ) -> Arc<Self> {
        let started = if started_at_ms == 0 {
            now_ms()
        } else {
            started_at_ms
        };
        let epoch = format!("l2-{}-{:x}", std::process::id(), now_ms());
        let knowledge = kb::KnowledgeBase::new(knowledge_dir(&config.static_dir));
        let icons = icons::IconCache::new(config.static_dir.clone());
        let db_path = {
            let st = match store.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            let path = st.db_path().to_path_buf();
            (!path.as_os_str().is_empty() && path != Path::new(":memory:")).then_some(path)
        };
        Arc::new(Self {
            world_data,
            store,
            db_path,
            config,
            started_at_ms: started,
            epoch,
            world_clock: WallClock::with_scale(world_time_scale),
            mono_origin: Instant::now(),
            #[cfg(test)]
            mono_offset_ms: AtomicU64::new(0),
            publisher_attached: AtomicBool::new(false),
            last_live_request_ms: AtomicU64::new(0),
            last_published_ms: AtomicU64::new(0),
            publish_requested: AtomicBool::new(false),
            live_sync: (Mutex::new(LivePublishState::default()), Condvar::new()),
            live: RwLock::new(ObserverLive::default()),
            map_history: Mutex::default(),
            #[cfg(feature = "bots")]
            spare_bots: Mutex::default(),
            #[cfg(feature = "bots")]
            orders: orders::Inbox::default(),
            #[cfg(feature = "bots")]
            clan_panels: clans::Panels::default(),
            knowledge,
            icons,
            perf: RwLock::new((None, false, l2_hot_world_core::BASE_HZ)),
        })
    }

    /// Attaches the runtime hot-path profiler backing `GET /observer/api/perf`.
    pub fn set_perf_collector(
        &self,
        perf: SharedPerfCollector,
        bots_enabled: bool,
        tick_hz: u32,
    ) {
        let state = (Some(perf), bots_enabled, tick_hz.max(1));
        match self.perf.write() {
            Ok(mut guard) => *guard = state,
            Err(poisoned) => *poisoned.into_inner() = state,
        }
    }

    /// Builds the JSON snapshot returned by `GET /observer/api/perf`.
    pub fn perf_json(&self, now_ms: u64) -> Value {
        let (collector, bots_enabled, tick_hz) = match self.perf.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        let tick_hz = tick_hz.max(1);
        let mut payload = if let Some(perf) = collector {
            perf.snapshot_json(now_ms, bots_enabled, tick_hz)
        } else {
            PerfCollector::new(tick_hz).snapshot_json(now_ms, bots_enabled, tick_hz)
        };
        let rss_bytes = crate::game_server::perf::read_process_rss_bytes();
        let (sqlite_db_bytes, sqlite_wal_bytes) = self
            .db_path
            .as_deref()
            .map(crate::game_server::perf::read_sqlite_file_bytes)
            .unwrap_or((None, None));
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "process".to_string(),
                serde_json::json!({
                    "vmRssBytes": rss_bytes,
                    "sqliteDbBytes": sqlite_db_bytes,
                    "sqliteWalBytes": sqlite_wal_bytes,
                }),
            );
        }
        payload
    }

    /// Current simulation epoch milliseconds (virtual when world time is scaled).
    pub fn current_epoch_ms(&self) -> u64 {
        self.started_at_ms.saturating_add(self.world_clock.now_ms())
    }

    #[inline]
    fn mono_now_ms(&self) -> u64 {
        let base = self
            .mono_origin
            .elapsed()
            .as_millis()
            .min(u128::from(u64::MAX - 1)) as u64;
        #[cfg(test)]
        let base = base
            .saturating_add(self.mono_offset_ms.load(Ordering::Relaxed))
            .min(u64::MAX - 1);
        base
    }

    #[inline]
    fn is_live_fresh(&self, now_mono_ms: u64) -> bool {
        let last_pub = self.last_published_ms.load(Ordering::Acquire);
        last_pub != 0
            && now_mono_ms.saturating_sub(last_pub.saturating_sub(1)) <= OBSERVER_STALE_AFTER_MS
    }

    /// Marks that a live `GameRuntime` tick thread is attached and will satisfy
    /// on-demand publish wakeups.
    pub fn attach_publisher(&self) {
        let _sync = match self.live_sync.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.publisher_attached.store(true, Ordering::Release);
    }

    /// Marks the attached `GameRuntime` publisher detached and wakes any HTTP
    /// readers waiting for a snapshot so shutdown completes promptly.
    /// Stores happen under `live_sync.0` so an in-flight `live_snapshot_for_request`
    /// cannot set `publish_requested = true` after `detach_publisher` returns.
    pub fn detach_publisher(&self) {
        let mut sync = match self.live_sync.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.publisher_attached.store(false, Ordering::Release);
        self.publish_requested.store(false, Ordering::Release);
        sync.publish_seq = sync.publish_seq.wrapping_add(1);
        self.live_sync.1.notify_all();
    }

    /// Returns `true` when at least one live `/observer/api/*` client has
    /// polled within [`OBSERVER_ACTIVE_WINDOW`] (or is waiting for a publish).
    /// Idle fast-path is a single atomic load with zero allocations or locks.
    #[inline]
    pub fn is_live_active(&self) -> bool {
        let last_req = self.last_live_request_ms.load(Ordering::Acquire);
        if last_req == 0 {
            return false;
        }
        if self.publish_requested.load(Ordering::Acquire) {
            return true;
        }
        self.mono_now_ms()
            .saturating_sub(last_req.saturating_sub(1))
            <= OBSERVER_ACTIVE_WINDOW_MS
    }

    /// Returns `true` when the runtime tick should build and publish a fresh
    /// [`ObserverLive`] projection (active client + real-time publish interval
    /// elapsed, or an explicit on-demand wakeup request).
    /// Idle fast-path is a single atomic load with zero allocations or locks.
    #[inline]
    pub fn should_publish(&self) -> bool {
        let last_req = self.last_live_request_ms.load(Ordering::Acquire);
        if last_req == 0 {
            return false;
        }
        if self.publish_requested.load(Ordering::Acquire) {
            return true;
        }
        let now = self.mono_now_ms();
        if now.saturating_sub(last_req.saturating_sub(1)) > OBSERVER_ACTIVE_WINDOW_MS {
            return false;
        }
        let last_pub = self.last_published_ms.load(Ordering::Acquire);
        last_pub == 0
            || now.saturating_sub(last_pub.saturating_sub(1)) >= OBSERVER_PUBLISH_INTERVAL_MS
    }

    /// Records live HTTP subscriber activity, wakes the attached runtime
    /// publisher if the current snapshot is stale (bounded wait), and returns a
    /// cloned [`ObserverLive`].
    pub fn live_snapshot_for_request(&self) -> ObserverLive {
        let now = self.mono_now_ms();
        self.last_live_request_ms
            .store(now.saturating_add(1), Ordering::Release);
        if self.publisher_attached.load(Ordering::Acquire) && !self.is_live_fresh(now) {
            let (lock, cvar) = &self.live_sync;
            let mut guard = match lock.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if self.publisher_attached.load(Ordering::Acquire)
                && !self.is_live_fresh(self.mono_now_ms())
            {
                let start_seq = guard.publish_seq;
                self.publish_requested.store(true, Ordering::Release);
                let deadline = Instant::now() + OBSERVER_WAKE_TIMEOUT;
                while guard.publish_seq == start_seq {
                    if !self.publisher_attached.load(Ordering::Acquire) {
                        break;
                    }
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    guard = match cvar.wait_timeout(guard, remaining) {
                        Ok((g, _)) => g,
                        Err(poisoned) => poisoned.into_inner().0,
                    };
                }
            }
        }
        self.http_snapshot()
    }

    /// Replace only the online player list (cheap update on session changes).
    pub fn update_players(&self, players: Vec<Value>) {
        let mut live = self.live.write().unwrap_or_else(|e| e.into_inner());
        if live.players != players {
            live.players = players;
            live.revision = live.revision.saturating_add(1);
        }
    }

    /// Publish a fresh live projection.  The previous value is replaced
    /// atomically for HTTP readers and any waiters are notified after swap.
    pub fn set_live(&self, mut live: ObserverLive) {
        let previous = {
            let mut guard = self.live.write().unwrap_or_else(|e| e.into_inner());
            // Login/logout publications and worlds with the bot scheduler
            // disabled must still advance the map revision.
            // Keep the order across world reloads as well. A request holding
            // the previous epoch can finish after the first new publication.
            live.revision = live.revision.max(guard.revision.saturating_add(1));
            std::mem::replace(&mut *guard, live)
        };
        // Reuse row and string capacities without waiting for outstanding HTTP
        // requests or mutating a revision that is still being read.
        #[cfg(feature = "bots")]
        self.recycle_rows(previous.bot_rows);
        let mut sync = match self.live_sync.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let now = self.mono_now_ms();
        self.last_published_ms
            .store(now.saturating_add(1), Ordering::Release);
        self.publish_requested.store(false, Ordering::Release);
        sync.publish_seq = sync.publish_seq.wrapping_add(1);
        self.live_sync.1.notify_all();
        #[cfg(not(feature = "bots"))]
        drop(previous);
    }

    #[cfg(feature = "bots")]
    fn recycle_rows(&self, rows: Arc<Vec<bot_row::BotRow>>) {
        if let Ok(mut rows) = Arc::try_unwrap(rows) {
            let mut spare = self.spare_bots.lock().unwrap_or_else(|e| e.into_inner());
            if rows.capacity() >= spare.capacity() {
                std::mem::swap(&mut *spare, &mut rows);
            }
            // Cleanup of any unused buffer happens outside the mutex.
        }
    }

    #[cfg(feature = "bots")]
    pub(crate) fn take_bot_buffer(&self) -> Vec<bot_row::BotRow> {
        std::mem::take(&mut *self.spare_bots.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Clone of the current live projection without marking subscriber demand.
    pub fn live_snapshot(&self) -> ObserverLive {
        let mut live = self.http_snapshot();
        if !live.bot_clan_rows.is_empty() {
            live.clans = live.expanded_clans();
            live.bot_clan_rows = Arc::default();
        }
        if !live.bot_rows.is_empty() {
            live.bots = views::effective_bots(&live, live.updated_at_ms);
            live.bot_rows = Arc::default();
        }
        live
    }

    fn http_snapshot(&self) -> ObserverLive {
        match self.live.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    #[cfg(test)]
    pub(crate) fn advance_mono_ms_for_test(&self, delta_ms: u64) {
        self.mono_offset_ms.fetch_add(delta_ms, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn is_publisher_attached_for_test(&self) -> bool {
        self.publisher_attached.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn is_publish_requested_for_test(&self) -> bool {
        self.publish_requested.load(Ordering::Acquire)
    }

    /// The configured observer settings.
    pub fn config(&self) -> &ObserverConfig {
        &self.config
    }

    /// Uptime origin in milliseconds since the Unix epoch.
    pub fn started_at_ms(&self) -> u64 {
        self.started_at_ms
    }

    /// Effective observer epoch: live epoch when published, else process epoch.
    pub(crate) fn epoch_of(&self, live: &ObserverLive) -> String {
        if matches!(live.epoch.trim(), "" | "native-0" | "native-base") {
            self.epoch.clone()
        } else {
            live.epoch.clone()
        }
    }
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// Locate `data/KnowledgeBase` relative to the configured static directory.
/// The canonical layout is `server/src/WorldObserver/public` so
/// `public/../../../data/KnowledgeBase` is `server/data/KnowledgeBase`.
fn knowledge_dir(static_dir: &Path) -> PathBuf {
    let candidates = [
        static_dir.join("../../../data/KnowledgeBase"),
        static_dir.join("../../data/KnowledgeBase"),
        PathBuf::from("data/KnowledgeBase"),
    ];
    for candidate in candidates {
        if candidate.join("items.json").is_file() {
            return candidate;
        }
    }
    static_dir.join("../../../data/KnowledgeBase")
}
