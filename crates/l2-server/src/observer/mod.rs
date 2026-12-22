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
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use l2_sim_clock::{SimClock, WallClock};
use serde_json::Value;

use crate::config::ObserverConfig;
use crate::data_loader::LoadedWorldData;
use crate::game_server::perf::{PerfCollector, SharedPerfCollector};
use crate::persistence::WorldStore;

mod actors;
mod assets;
mod icons;
mod kb;
mod server;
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
    /// Population count object (`hot`, `active`, `warm`, `cold`, `parties`,
    /// `merchants`, `services`, `total`, `persisted`, `coldQueue`,
    /// `targetCombat`, `partyRequests`, `raidSearch`, `marketState`).
    pub population: Value,
    /// Raid-boss snapshot `{generatedAt, total, counts, bosses}`.
    pub raid_bosses: Value,
    /// Clan overview rows returned by `/observer/api/clans`.
    pub clans: Vec<Value>,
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

impl Default for ObserverLive {
    fn default() -> Self {
        Self {
            epoch: String::new(),
            revision: 0,
            updated_at_ms: 0,
            players: Vec::new(),
            bots: Vec::new(),
            population: Value::Null,
            raid_bosses: Value::Null,
            clans: Vec::new(),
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

/// Shared observer state used by the HTTP handlers and by the game runtime.
pub struct ObserverShared {
    pub(crate) world_data: Arc<LoadedWorldData>,
    pub(crate) store: Arc<Mutex<WorldStore>>,
    pub(crate) config: ObserverConfig,
    pub(crate) started_at_ms: u64,
    pub(crate) epoch: String,
    /// Bounded world clock for observer timestamps: 1.0x = real time, scaled
    /// under `L2NODE_WORLD_TIME_SCALE` so accelerated runs report virtual time.
    pub(crate) world_clock: WallClock,
    pub(crate) live: RwLock<ObserverLive>,
    pub(crate) knowledge: kb::KnowledgeBase,
    pub(crate) icons: icons::IconCache,
    pub(crate) perf: RwLock<Option<SharedPerfCollector>>,
    pub(crate) perf_bots_enabled: AtomicBool,
    pub(crate) perf_tick_hz: AtomicU32,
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
        Arc::new(Self {
            world_data,
            store,
            config,
            started_at_ms: started,
            epoch,
            world_clock: WallClock::with_scale(world_time_scale),
            live: RwLock::new(ObserverLive::default()),
            knowledge,
            icons,
            perf: RwLock::new(None),
            perf_bots_enabled: AtomicBool::new(false),
            perf_tick_hz: AtomicU32::new(l2_hot_world_core::BASE_HZ),
        })
    }

    /// Attaches the runtime hot-path profiler backing `GET /observer/api/perf`.
    pub fn set_perf_collector(
        &self,
        perf: SharedPerfCollector,
        bots_enabled: bool,
        tick_hz: u32,
    ) {
        self.perf_bots_enabled.store(bots_enabled, Ordering::Relaxed);
        self.perf_tick_hz.store(tick_hz.max(1), Ordering::Relaxed);
        match self.perf.write() {
            Ok(mut guard) => *guard = Some(perf),
            Err(poisoned) => *poisoned.into_inner() = Some(perf),
        }
    }

    /// Builds the JSON snapshot returned by `GET /observer/api/perf`.
    pub fn perf_json(&self, now_ms: u64) -> Value {
        let bots_enabled = self.perf_bots_enabled.load(Ordering::Relaxed);
        let tick_hz = self.perf_tick_hz.load(Ordering::Relaxed).max(1);
        let collector = match self.perf.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        if let Some(perf) = collector {
            perf.snapshot_json(now_ms, bots_enabled, tick_hz)
        } else {
            PerfCollector::new(tick_hz).snapshot_json(now_ms, bots_enabled, tick_hz)
        }
    }

    /// Current simulation epoch milliseconds (virtual when world time is scaled).
    pub fn current_epoch_ms(&self) -> u64 {
        self.started_at_ms.saturating_add(self.world_clock.now_ms())
    }

    /// Replace only the online player list (cheap update on session changes).
    pub fn update_players(&self, players: Vec<Value>) {
        match self.live.write() {
            Ok(mut guard) => guard.players = players,
            Err(poisoned) => poisoned.into_inner().players = players,
        }
    }

    /// Publish a fresh live projection.  The previous value is replaced
    /// atomically for HTTP readers.
    pub fn set_live(&self, live: ObserverLive) {
        match self.live.write() {
            Ok(mut guard) => *guard = live,
            Err(poisoned) => *poisoned.into_inner() = live,
        }
    }

    /// Clone of the current live projection.
    pub fn live_snapshot(&self) -> ObserverLive {
        match self.live.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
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
        if live.epoch.trim().is_empty() {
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
