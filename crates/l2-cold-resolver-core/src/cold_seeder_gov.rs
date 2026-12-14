#![forbid(unsafe_code)]
//! Pure-safe Rust kernels for:
//! - `BackgroundWorkGovernor`: per-isolate window/budget/pressure/lease state machine
//! - `GeneratedColdSeeder`: deterministic appearance, class pool, profile, vitals,
//!   target spot selection, population migration planning, craft-service diffing,
//!   and batch wave preparation.

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};

// ============================================================================
// BackgroundWorkGovernor
// ============================================================================

pub const DIAGNOSTIC_KEY_LIMIT: usize = 64;
pub const DIAGNOSTIC_KEY_CHARS: usize = 96;

/// Truncates a string to at most `max_units` UTF-16 code units, matching JS `String.prototype.slice(0, max_units)`.
fn slice_utf16(input: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for ch in input.chars() {
        let len16 = ch.len_utf16();
        if count + len16 > max_units {
            break;
        }
        out.push(ch);
        count += len16;
    }
    out
}

/// Ordered diagnostic counter map matching JS `DiagnosticMetricMap` (bounded to 64 keys, `'other'` overflow, insertion order).
#[derive(Debug, Clone, Default)]
pub struct DiagnosticMap {
    entries: Vec<(String, f64)>,
}

impl DiagnosticMap {
    fn resolve_key(&self, raw: &str) -> String {
        let key = slice_utf16(raw, DIAGNOSTIC_KEY_CHARS);
        if self.entries.iter().any(|(k, _)| k == &key)
            || self.entries.len() < DIAGNOSTIC_KEY_LIMIT - 1
        {
            key
        } else {
            "other".to_owned()
        }
    }

    pub fn increment(&mut self, raw_key: &str, amount: f64) {
        if raw_key.is_empty() {
            return;
        }
        let key = self.resolve_key(raw_key);
        if let Some((_, val)) = self.entries.iter_mut().find(|(k, _)| k == &key) {
            *val += amount;
        } else {
            self.entries.push((key, amount));
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn entries(&self) -> &[(String, f64)] {
        &self.entries
    }
}

#[derive(Debug, Clone)]
pub struct JobMetricEntry {
    pub key: String,
    pub admitted: f64,
    pub deferred: f64,
    pub completed: f64,
    pub overruns: f64,
    pub granted_ms: f64,
    pub actual_ms: f64,
    pub reasons: DiagnosticMap,
}

#[derive(Debug, Clone, Default)]
pub struct JobMetricsMap {
    entries: Vec<JobMetricEntry>,
}

impl JobMetricsMap {
    fn resolve_key(&self, raw: &str) -> String {
        let key = slice_utf16(raw, DIAGNOSTIC_KEY_CHARS);
        if self.entries.iter().any(|e| e.key == key)
            || self.entries.len() < DIAGNOSTIC_KEY_LIMIT - 1
        {
            key
        } else {
            "other".to_owned()
        }
    }

    pub fn get_or_insert_mut(&mut self, raw_job: &str) -> &mut JobMetricEntry {
        let job_str = if raw_job.is_empty() { "unknown" } else { raw_job };
        let key = self.resolve_key(job_str);
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            return &mut self.entries[pos];
        }
        self.entries.push(JobMetricEntry {
            key,
            admitted: 0.0,
            deferred: 0.0,
            completed: 0.0,
            overruns: 0.0,
            granted_ms: 0.0,
            actual_ms: 0.0,
            reasons: DiagnosticMap::default(),
        });
        let last = self.entries.len() - 1;
        &mut self.entries[last]
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn entries(&self) -> &[JobMetricEntry] {
        &self.entries
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GovernorMode {
    Idle,
    Player,
}

impl GovernorMode {
    pub fn as_str(self) -> &'static str {
        match self {
            GovernorMode::Idle => "idle",
            GovernorMode::Player => "player",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GovernorConfig {
    pub enabled: bool,
    pub window_ms: f64,
    pub player_budget_ms: f64,
    pub idle_budget_ms: f64,
    pub player_siege: bool,
    pub lag_abort_ms: f64,
    pub player_db_queue_max: f64,
    pub idle_db_queue_max: f64,
    pub developer_diagnostics: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct PressureInput {
    pub player_protected: bool,
    pub real_players: f64,
    pub lag_ms: f64,
    pub db_pending: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct PressureSnapshot {
    pub player_protected: bool,
    pub real_players: f64,
    pub lag_ms: f64,
    pub db_pending: f64,
}

#[derive(Debug, Clone)]
pub struct AdmitInput {
    pub job: String,
    pub resource: String,
    pub requested_budget_ms: f64,
    pub minimum_budget_ms: f64,
    pub max_lag_ms: f64,
    pub force: bool,
    pub timestamp: f64,
    pub pressure: PressureInput,
}

#[derive(Debug, Clone)]
pub struct GovernorLease {
    pub id: f64,
    pub job: String,
    pub resource: String,
    pub budget_ms: f64,
    pub started_at: f64,
    pub generation: f64,
    pub player_protected: bool,
    pub forced: bool,
    pub bypassed: bool,
}

#[derive(Debug, Clone)]
pub struct AdmitOutcome {
    pub ok: bool,
    pub budget_ms: f64,
    pub pressure: PressureSnapshot,
    pub lease: Option<GovernorLease>,
    pub job: String,
    pub reason: Option<String>,
    pub timestamp: f64,
}

#[derive(Debug, Clone)]
pub struct CompleteInput {
    pub lease_id: f64,
    pub lease_job: String,
    pub lease_resource: String,
    pub lease_budget_ms: f64,
    pub lease_started_at: f64,
    pub lease_generation: f64,
    pub lease_bypassed: bool,
    pub timestamp: f64,
    pub duration_ms: Option<f64>,
    pub developer_diagnostics: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct CompleteOutcome {
    pub duration_ms: f64,
    pub overrun: bool,
}

#[derive(Debug, Clone)]
pub struct GovernorSnapshot {
    pub enabled: bool,
    pub mode: &'static str,
    pub window_ms: f64,
    pub window_age_ms: f64,
    pub used_ms: f64,
    pub available_ms: f64,
    pub cap_ms: f64,
    pub resources: Vec<(String, f64)>,
    pub developer_diagnostics: bool,
    pub admitted: f64,
    pub deferred: f64,
    pub completed: f64,
    pub overruns: f64,
    pub granted_ms: f64,
    pub actual_ms: f64,
    pub deferral_reasons: Vec<(String, f64)>,
    pub jobs: Vec<JobMetricEntry>,
}

#[derive(Debug, Clone)]
pub struct GovernorEngine {
    window_started_at: f64,
    generation: f64,
    used_ms: f64,
    mode: GovernorMode,
    next_lease_id: f64,
    resources: Vec<(String, f64)>,
    admitted: f64,
    deferred: f64,
    completed: f64,
    overruns: f64,
    granted_ms: f64,
    actual_ms: f64,
    deferral_reasons: DiagnosticMap,
    jobs: JobMetricsMap,
}

impl Default for GovernorEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

impl GovernorEngine {
    pub fn new() -> Self {
        Self {
            window_started_at: 0.0,
            generation: 0.0,
            used_ms: 0.0,
            mode: GovernorMode::Idle,
            next_lease_id: 1.0,
            resources: Vec::new(),
            admitted: 0.0,
            deferred: 0.0,
            completed: 0.0,
            overruns: 0.0,
            granted_ms: 0.0,
            actual_ms: 0.0,
            deferral_reasons: DiagnosticMap::default(),
            jobs: JobMetricsMap::default(),
        }
    }

    pub fn reset(&mut self) {
        self.window_started_at = 0.0;
        self.generation = 0.0;
        self.used_ms = 0.0;
        self.mode = GovernorMode::Idle;
        self.next_lease_id = 1.0;
        self.resources.clear();
        self.admitted = 0.0;
        self.deferred = 0.0;
        self.completed = 0.0;
        self.overruns = 0.0;
        self.granted_ms = 0.0;
        self.actual_ms = 0.0;
        self.deferral_reasons.clear();
        self.jobs.clear();
    }

    pub fn window_ms(raw_window_ms: f64) -> f64 {
        js_max(100.0, finite_or(raw_window_ms, 1000.0).floor())
    }

    pub fn budget_ms(
        player_protected: bool,
        player_budget_cfg: f64,
        idle_budget_cfg: f64,
        player_siege: bool,
    ) -> f64 {
        let base = if player_protected {
            js_max(1.0, finite_or(player_budget_cfg, 80.0).floor())
        } else {
            js_max(1.0, finite_or(idle_budget_cfg, 250.0).floor())
        };
        if !player_protected || !player_siege {
            return base;
        }
        js_min(base, js_max(10.0, (base * 0.75).floor()))
    }

    fn refresh_window(&mut self, now: f64, raw_window_ms: f64) -> f64 {
        let win = Self::window_ms(raw_window_ms);
        if self.window_started_at == 0.0
            || !self.window_started_at.is_finite()
            || now < self.window_started_at
            || now - self.window_started_at >= win
        {
            self.window_started_at = now;
            self.generation += 1.0;
            self.used_ms = 0.0;
        }
        now
    }

    fn defer_job(
        &mut self,
        job: String,
        reason: &str,
        pressure: PressureSnapshot,
        timestamp: f64,
        developer_diagnostics: bool,
    ) -> AdmitOutcome {
        if developer_diagnostics {
            self.deferred += 1.0;
            self.deferral_reasons.increment(reason, 1.0);
            let per_job = self.jobs.get_or_insert_mut(&job);
            per_job.deferred += 1.0;
            per_job.reasons.increment(reason, 1.0);
        }
        AdmitOutcome {
            ok: false,
            budget_ms: 0.0,
            pressure,
            lease: None,
            job,
            reason: Some(reason.to_owned()),
            timestamp,
        }
    }

    pub fn admit(&mut self, input: AdmitInput, cfg: &GovernorConfig) -> AdmitOutcome {
        let requested_budget_ms =
            js_max(1.0, finite_or(input.requested_budget_ms, 1.0).floor());
        let minimum_budget_ms = js_max(
            1.0,
            js_min(
                requested_budget_ms,
                finite_or(input.minimum_budget_ms, 1.0).floor(),
            ),
        );
        let pressure = PressureSnapshot {
            player_protected: input.pressure.player_protected,
            real_players: js_max(0.0, finite_or(input.pressure.real_players, 0.0).floor()),
            lag_ms: js_max(0.0, finite_or(input.pressure.lag_ms, 0.0)),
            db_pending: js_max(0.0, finite_or(input.pressure.db_pending, 0.0).floor()),
        };
        let timestamp = self.refresh_window(input.timestamp, cfg.window_ms);
        let job = if input.job.is_empty() {
            "unknown".to_owned()
        } else {
            input.job
        };
        let resource = input.resource;

        if !cfg.enabled {
            return AdmitOutcome {
                ok: true,
                budget_ms: requested_budget_ms,
                pressure,
                lease: Some(GovernorLease {
                    id: 0.0,
                    job: job.clone(),
                    resource,
                    budget_ms: requested_budget_ms,
                    started_at: timestamp,
                    generation: self.generation,
                    player_protected: false,
                    forced: false,
                    bypassed: true,
                }),
                job,
                reason: None,
                timestamp,
            };
        }

        self.mode = if pressure.player_protected {
            GovernorMode::Player
        } else {
            GovernorMode::Idle
        };

        if input.force {
            let lease_id = self.next_lease_id;
            self.next_lease_id += 1.0;
            self.used_ms += requested_budget_ms;
            return AdmitOutcome {
                ok: true,
                budget_ms: requested_budget_ms,
                pressure,
                lease: Some(GovernorLease {
                    id: lease_id,
                    job: job.clone(),
                    resource: String::new(),
                    budget_ms: requested_budget_ms,
                    started_at: timestamp,
                    generation: self.generation,
                    player_protected: pressure.player_protected,
                    forced: true,
                    bypassed: false,
                }),
                job,
                reason: None,
                timestamp,
            };
        }

        let max_lag = if input.max_lag_ms.is_nan() {
            f64::INFINITY
        } else {
            input.max_lag_ms
        };
        let lag_abort_ms = js_max(
            1.0,
            js_min(finite_or(cfg.lag_abort_ms, 120.0), max_lag),
        );
        if pressure.lag_ms >= lag_abort_ms {
            return self.defer_job(
                job,
                "event_loop_lag",
                pressure,
                timestamp,
                cfg.developer_diagnostics,
            );
        }

        let db_queue_max = js_max(
            0.0,
            finite_or(
                if pressure.player_protected {
                    cfg.player_db_queue_max
                } else {
                    cfg.idle_db_queue_max
                },
                8.0,
            )
            .floor(),
        );
        if pressure.db_pending > db_queue_max {
            return self.defer_job(
                job,
                "database_queue",
                pressure,
                timestamp,
                cfg.developer_diagnostics,
            );
        }

        if !resource.is_empty() && self.resources.iter().any(|(r, _)| r == &resource) {
            return self.defer_job(
                job,
                "resource_busy",
                pressure,
                timestamp,
                cfg.developer_diagnostics,
            );
        }

        let cap_ms = Self::budget_ms(
            pressure.player_protected,
            cfg.player_budget_ms,
            cfg.idle_budget_ms,
            cfg.player_siege,
        );
        let available_ms = js_max(0.0, cap_ms - self.used_ms);
        if available_ms < minimum_budget_ms {
            return self.defer_job(
                job,
                "budget_exhausted",
                pressure,
                timestamp,
                cfg.developer_diagnostics,
            );
        }

        let granted_budget_ms = js_max(
            minimum_budget_ms,
            js_min(requested_budget_ms, available_ms.floor()),
        );
        let lease_id = self.next_lease_id;
        self.next_lease_id += 1.0;
        self.used_ms += granted_budget_ms;
        if !resource.is_empty() {
            if let Some(pos) = self.resources.iter().position(|(r, _)| r == &resource) {
                self.resources[pos].1 = lease_id;
            } else {
                self.resources.push((resource.clone(), lease_id));
            }
        }
        if cfg.developer_diagnostics {
            self.admitted += 1.0;
            self.granted_ms += granted_budget_ms;
            let per_job = self.jobs.get_or_insert_mut(&job);
            per_job.admitted += 1.0;
            per_job.granted_ms += granted_budget_ms;
        }

        AdmitOutcome {
            ok: true,
            budget_ms: granted_budget_ms,
            pressure,
            lease: Some(GovernorLease {
                id: lease_id,
                job: job.clone(),
                resource,
                budget_ms: granted_budget_ms,
                started_at: timestamp,
                generation: self.generation,
                player_protected: pressure.player_protected,
                forced: false,
                bypassed: false,
            }),
            job,
            reason: None,
            timestamp,
        }
    }

    pub fn complete(&mut self, input: CompleteInput) -> Option<CompleteOutcome> {
        if input.lease_bypassed {
            return None;
        }
        let finished_at = input.timestamp;
        let started_at = finite_or(input.lease_started_at, finished_at);
        let raw_duration = match input.duration_ms {
            Some(d) if d.is_finite() => d,
            _ => finished_at - started_at,
        };
        let duration_ms = js_max(0.0, raw_duration);
        let lease_budget = finite_or(input.lease_budget_ms, 0.0);

        if !input.lease_resource.is_empty() {
            if let Some(pos) = self
                .resources
                .iter()
                .position(|(r, id)| r == &input.lease_resource && *id == input.lease_id)
            {
                self.resources.remove(pos);
            }
        }

        if input.lease_generation == self.generation {
            self.used_ms = js_max(0.0, self.used_ms - lease_budget + duration_ms);
        }

        let overrun = duration_ms > lease_budget;
        if input.developer_diagnostics {
            self.completed += 1.0;
            self.actual_ms += duration_ms;
            let per_job = self.jobs.get_or_insert_mut(&input.lease_job);
            per_job.completed += 1.0;
            per_job.actual_ms += duration_ms;
            if overrun {
                self.overruns += 1.0;
                per_job.overruns += 1.0;
            }
        }

        Some(CompleteOutcome {
            duration_ms,
            overrun,
        })
    }

    pub fn snapshot(&mut self, timestamp: f64, cfg: &GovernorConfig) -> GovernorSnapshot {
        let now = self.refresh_window(timestamp, cfg.window_ms);
        let window_ms = Self::window_ms(cfg.window_ms);
        let cap_ms = Self::budget_ms(
            self.mode == GovernorMode::Player,
            cfg.player_budget_ms,
            cfg.idle_budget_ms,
            cfg.player_siege,
        );
        GovernorSnapshot {
            enabled: cfg.enabled,
            mode: self.mode.as_str(),
            window_ms,
            window_age_ms: js_max(0.0, now - self.window_started_at),
            used_ms: js_round(self.used_ms),
            available_ms: js_max(0.0, js_round(cap_ms - self.used_ms)),
            cap_ms,
            resources: self.resources.clone(),
            developer_diagnostics: cfg.developer_diagnostics,
            admitted: self.admitted,
            deferred: self.deferred,
            completed: self.completed,
            overruns: self.overruns,
            granted_ms: js_round(self.granted_ms),
            actual_ms: js_round(self.actual_ms),
            deferral_reasons: self.deferral_reasons.entries().to_vec(),
            jobs: self.jobs.entries().to_vec(),
        }
    }
}

// ============================================================================
// GeneratedColdSeeder Kernels
// ============================================================================

pub const NAME_GENERATOR_VERSION: u32 = 3;
pub const APPEARANCE_VERSION: u32 = 2;
pub const TARGET_SPOT_SCORE_BAND: f64 = 90.0;
pub const TARGET_SPOT_SHORTLIST_LIMIT: usize = 12;
pub const CRAFT_SERVICE_INDEX_BASE: f64 = 10000.0;
pub const TRADER_LEVEL: f64 = 19.0;
pub const TRADER_INDEX_BASE: f64 = 11000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassPoolEntry {
    pub race: i32,
    pub class_id: i32,
    pub role: &'static str,
}

pub const CLASS_POOL: [ClassPoolEntry; 9] = [
    ClassPoolEntry { race: 0, class_id: 0, role: "dps" },
    ClassPoolEntry { race: 0, class_id: 10, role: "mage" },
    ClassPoolEntry { race: 1, class_id: 18, role: "dps" },
    ClassPoolEntry { race: 1, class_id: 25, role: "mage" },
    ClassPoolEntry { race: 2, class_id: 31, role: "dps" },
    ClassPoolEntry { race: 2, class_id: 38, role: "mage" },
    ClassPoolEntry { race: 3, class_id: 44, role: "dps" },
    ClassPoolEntry { race: 3, class_id: 49, role: "buffer" },
    ClassPoolEntry { race: 4, class_id: 53, role: "dps" },
];

pub fn starter_region_race(region: Option<&str>) -> Option<i32> {
    match region? {
        "human" => Some(0),
        "elf" => Some(1),
        "dark_elf" => Some(2),
        "orc" => Some(3),
        "dwarf" => Some(4),
        _ => None,
    }
}

pub fn region_pool(region: Option<&str>) -> Vec<ClassPoolEntry> {
    match starter_region_race(region) {
        Some(race) => CLASS_POOL.iter().copied().filter(|e| e.race == race).collect(),
        None => CLASS_POOL.to_vec(),
    }
}

/// Exact parity with JS `stableAppearanceNumber(value)`:
/// iterates UTF-16 code points' leading UTF-16 unit with FNV-1a + Murmur3 finalizer.
pub fn stable_appearance_number(value: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    let mut buf = [0u16; 2];
    for ch in value.chars() {
        let code = ch.encode_utf16(&mut buf)[0] as u32;
        hash ^= code;
        hash = hash.wrapping_mul(16_777_619);
    }
    hash = (hash ^ (hash >> 16)).wrapping_mul(2_246_822_507);
    hash = (hash ^ (hash >> 13)).wrapping_mul(3_266_489_909);
    hash ^ (hash >> 16)
}

#[inline]
pub fn sex_for_seed_str(seed_str: &str) -> u32 {
    stable_appearance_number(seed_str) & 1
}

#[inline]
fn js_mod_idx(index: f64, len: usize) -> Option<usize> {
    if len == 0 || !index.is_finite() {
        return None;
    }
    let rem = index % (len as f64);
    if rem < 0.0 || rem.fract() != 0.0 {
        return None;
    }
    Some(rem as usize)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaseSelection {
    pub race: i32,
    pub class_id: i32,
    pub role: &'static str,
    pub sex: u32,
}

pub fn base_for_index(
    index: f64,
    sex_seed_str: &str,
    starter_region: Option<&str>,
) -> Option<BaseSelection> {
    let pool = region_pool(starter_region);
    let pos = js_mod_idx(index, pool.len())?;
    let entry = pool[pos];
    Some(BaseSelection {
        race: entry.race,
        class_id: entry.class_id,
        role: entry.role,
        sex: sex_for_seed_str(sex_seed_str),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileSelection {
    pub level: f64,
    pub band: String,
}

pub fn profile_for_index(
    index: f64,
    service_crafter: bool,
    station_crafter_level: f64,
    seed_level: Option<f64>,
    seed_band: Option<&str>,
    max_level_cap: f64,
) -> ProfileSelection {
    if service_crafter {
        return ProfileSelection {
            level: station_crafter_level,
            band: "craft_service".to_owned(),
        };
    }
    if let Some(lvl) = seed_level.filter(|l| !l.is_nan() && *l != 0.0) {
        let clamped = js_max(1.0, js_min(lvl, max_level_cap));
        let band = match seed_band {
            Some(b) if !b.is_empty() => b.to_owned(),
            _ => "population_wave".to_owned(),
        };
        return ProfileSelection {
            level: clamped,
            band,
        };
    }
    let roll = index % 20.0;
    if roll < 2.0 {
        ProfileSelection {
            level: 2.0 + (index % 2.0),
            band: "newbie".to_owned(),
        }
    } else if roll < 11.0 {
        ProfileSelection {
            level: 4.0 + (index % 5.0),
            band: "low".to_owned(),
        }
    } else if roll < 18.0 {
        ProfileSelection {
            level: 8.0 + (index % 5.0),
            band: "main".to_owned(),
        }
    } else {
        ProfileSelection {
            level: 13.0 + (index % 4.0),
            band: "ahead".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharCreateMath {
    pub face: f64,
    pub hair: f64,
    pub hair_color: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub loc_x: f64,
    pub loc_y: f64,
}

pub fn build_char_create_math(
    index: f64,
    base_max_hp: f64,
    base_max_mp: f64,
    level: f64,
    center_x: f64,
    center_y: f64,
    radius: f64,
) -> CharCreateMath {
    let max_hp = js_max(1.0, js_round(base_max_hp + (level - 1.0) * 34.0));
    let max_mp = js_max(1.0, js_round(base_max_mp + (level - 1.0) * 14.0));
    let angle = (index * 2.399963229728653_f64) % std::f64::consts::TAU;
    let dist = 120.0 + ((index * 97.0) % radius);
    let loc_x = js_round(center_x + angle.cos() * dist);
    let loc_y = js_round(center_y + angle.sin() * dist);
    CharCreateMath {
        face: index % 3.0,
        hair: index % 5.0,
        hair_color: index % 4.0,
        hp: max_hp,
        max_hp,
        mp: max_mp,
        max_mp,
        loc_x,
        loc_y,
    }
}

/// Returns the selected index into `guided_*` (if `guided_scores` is non-empty, encoded as `0..guided.len()`)
/// or into `profile_*` (encoded as `0..profile.len()`, with `from_guided = false`), or `-1` if both empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetSpotChoice {
    pub from_guided: bool,
    pub index: i32,
}

pub fn select_target_spot_index(
    index: f64,
    level: f64,
    guided_scores: &[f64],
    guided_penalties: &[f64],
    profile_avg_levels: &[f64],
    profile_densities: &[f64],
) -> TargetSpotChoice {
    let n_guided = guided_scores.len().min(guided_penalties.len());
    if n_guided > 0 {
        let best_score = guided_scores[0];
        let mut shortlist = Vec::with_capacity(TARGET_SPOT_SHORTLIST_LIMIT);
        for i in 0..n_guided {
            if guided_penalties[i] <= 0.0
                && guided_scores[i] >= best_score - TARGET_SPOT_SCORE_BAND
            {
                shortlist.push(i);
                if shortlist.len() >= TARGET_SPOT_SHORTLIST_LIMIT {
                    break;
                }
            }
        }
        if !shortlist.is_empty() {
            let pick_at = js_mod_idx(index, shortlist.len()).unwrap_or(0);
            return TargetSpotChoice {
                from_guided: true,
                index: shortlist[pick_at] as i32,
            };
        }
        let pick_at = js_mod_idx(index, n_guided).unwrap_or(0);
        return TargetSpotChoice {
            from_guided: true,
            index: pick_at as i32,
        };
    }

    let n_profiles = profile_avg_levels.len().min(profile_densities.len());
    if n_profiles == 0 {
        return TargetSpotChoice {
            from_guided: false,
            index: -1,
        };
    }

    let mut order: Vec<usize> = (0..n_profiles).collect();
    order.sort_by(|&a, &b| {
        let a_gap = (profile_avg_levels[a] - level).abs();
        let b_gap = (profile_avg_levels[b] - level).abs();
        let ord = f64_cmp_asc(a_gap, b_gap);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
        f64_cmp_desc(profile_densities[a], profile_densities[b])
    });
    let pick_at = js_mod_idx(index, n_profiles).unwrap_or(0);
    TargetSpotChoice {
        from_guided: false,
        index: order[pick_at] as i32,
    }
}

pub fn infer_race_from_class_id(class_id: f64) -> Option<i32> {
    if !class_id.is_finite() {
        return None;
    }
    if (0.0..=17.0).contains(&class_id) || (88.0..=98.0).contains(&class_id) {
        Some(0)
    } else if (18.0..=30.0).contains(&class_id) || (99.0..=105.0).contains(&class_id) {
        Some(1)
    } else if (31.0..=43.0).contains(&class_id) || (106.0..=112.0).contains(&class_id) {
        Some(2)
    } else if (44.0..=52.0).contains(&class_id) || (113.0..=116.0).contains(&class_id) {
        Some(3)
    } else if (53.0..=57.0).contains(&class_id) || (117.0..=118.0).contains(&class_id) {
        Some(4)
    } else {
        None
    }
}

#[inline]
fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

#[derive(Debug, Clone, PartialEq)]
pub struct MigrationBaseResult {
    pub class_id: f64,
    pub race: Option<f64>,
    pub role: Option<String>,
    pub service_crafter: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn migration_base_for(
    class_id: f64,
    stored_race: f64,
    raw_index: f64,
    stats_service_crafter: bool,
    has_craft_station_id: bool,
    activity: Option<&str>,
    account_name: Option<&str>,
    role: Option<&str>,
    craft_service_count: u32,
    station_crafter_class_id: i32,
) -> MigrationBaseResult {
    let inferred_race = infer_race_from_class_id(class_id).map(|r| r as f64);
    let is_craft_service = stats_service_crafter
        || has_craft_station_id
        || activity == Some("crafting")
        || (raw_index >= CRAFT_SERVICE_INDEX_BASE
            && raw_index < CRAFT_SERVICE_INDEX_BASE + f64::from(craft_service_count))
        || account_name.is_some_and(|a| starts_with_ignore_ascii_case(a, "bot_craft_"));

    MigrationBaseResult {
        class_id: if is_craft_service {
            f64::from(station_crafter_class_id)
        } else {
            class_id
        },
        race: if is_craft_service {
            Some(4.0)
        } else if stored_race.is_finite() {
            Some(stored_race)
        } else {
            inferred_race
        },
        role: if is_craft_service {
            Some("crafter".to_owned())
        } else {
            role.map(str::to_owned)
        },
        service_crafter: is_craft_service,
    }
}

#[derive(Debug, Clone)]
pub struct NameMigrationInput {
    pub state_idx: u32,
    pub character_id: f64,
    pub account_name: String,
    pub name_generator_version: f64,
    pub generated_cold: bool,
    pub generated_index: f64,
    pub has_generated_index: bool,
    pub class_id: f64,
    pub stored_race: f64,
    pub stats_service_crafter: bool,
    pub has_craft_station_id: bool,
    pub activity: Option<String>,
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NameMigrationPlan {
    pub state_idx: u32,
    pub character_id: f64,
    pub index: f64,
    pub base: MigrationBaseResult,
}

pub fn plan_name_migrations(
    candidates: &[NameMigrationInput],
    craft_service_count: u32,
    station_crafter_class_id: i32,
) -> Vec<NameMigrationPlan> {
    let mut out = Vec::new();
    for c in candidates {
        let is_bot = starts_with_ignore_ascii_case(&c.account_name, "bot_pop_")
            || starts_with_ignore_ascii_case(&c.account_name, "bot_scale_")
            || starts_with_ignore_ascii_case(&c.account_name, "bot_craft_")
            || c.generated_cold
            || c.generated_index >= 10000.0;
        let name_ver = if c.name_generator_version.is_nan() {
            0.0
        } else {
            c.name_generator_version
        };
        let needs_update = name_ver < f64::from(NAME_GENERATOR_VERSION);
        if !(is_bot && needs_update) {
            continue;
        }
        let raw_idx = if c.has_generated_index {
            c.generated_index
        } else if c.character_id.is_finite() {
            c.character_id
        } else {
            0.0
        };
        let index = if raw_idx.is_finite() && raw_idx != 0.0 {
            raw_idx
        } else {
            0.0
        };
        let base = migration_base_for(
            c.class_id,
            c.stored_race,
            c.generated_index,
            c.stats_service_crafter,
            c.has_craft_station_id,
            c.activity.as_deref(),
            Some(&c.account_name),
            c.role.as_deref(),
            craft_service_count,
            station_crafter_class_id,
        );
        out.push(NameMigrationPlan {
            state_idx: c.state_idx,
            character_id: c.character_id,
            index,
            base,
        });
    }
    out
}

#[derive(Debug, Clone)]
pub struct AppearanceMigrationInput {
    pub character_id: f64,
    pub appearance_version: f64,
    pub generated_cold: bool,
    pub generated_index: f64,
    pub sex_seed_str: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceMigrationPlan {
    pub character_id: f64,
    pub sex: u32,
}

pub fn plan_appearance_migrations(
    candidates: &[AppearanceMigrationInput],
) -> Vec<AppearanceMigrationPlan> {
    let mut out = Vec::new();
    for c in candidates {
        let is_generated = c.generated_cold || c.generated_index >= 10000.0;
        let app_ver = if c.appearance_version.is_nan() {
            0.0
        } else {
            c.appearance_version
        };
        let stale = app_ver < f64::from(APPEARANCE_VERSION);
        if is_generated && stale && c.generated_index.is_finite() {
            out.push(AppearanceMigrationPlan {
                character_id: c.character_id,
                sex: sex_for_seed_str(&c.sex_seed_str),
            });
        }
    }
    out
}

#[inline]
pub fn same_loc(
    ax: f64,
    ay: f64,
    az: f64,
    bx: f64,
    by: f64,
    bz: f64,
) -> bool {
    ax == bx && ay == by && az == bz
}

pub fn same_recipe_entries(left: &[f64], right: &[f64]) -> bool {
    let mut l: Vec<f64> = left.iter().copied().filter(|x| x.is_finite()).collect();
    let mut r: Vec<f64> = right.iter().copied().filter(|x| x.is_finite()).collect();
    if l.len() != r.len() {
        return false;
    }
    l.sort_by(|a, b| f64_cmp_asc(*a, *b));
    r.sort_by(|a, b| f64_cmp_asc(*a, *b));
    l.iter().zip(r.iter()).all(|(a, b)| a == b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftServiceRefreshFlags {
    pub should_seed_state: bool,
    pub needs_station_refresh: bool,
    pub needs_service_profile: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_craft_service_refresh(
    has_existing: bool,
    has_existing_craft_shop: bool,
    existing_craft_station_id: Option<&str>,
    existing_shop_station_id: Option<&str>,
    shop_station_id: &str,
    existing_shop_loc: (f64, f64, f64),
    shop_loc: (f64, f64, f64),
    existing_recipes: &[f64],
    shop_recipes: &[f64],
    existing_phase: Option<&str>,
    existing_loc: (f64, f64, f64),
    existing_level: f64,
    state_level: f64,
    existing_class_id: f64,
    state_class_id: f64,
    existing_activity: Option<&str>,
    existing_region: Option<&str>,
) -> CraftServiceRefreshFlags {
    let should_seed_state = !has_existing || !has_existing_craft_shop;
    let needs_station_refresh = existing_craft_station_id != Some(shop_station_id)
        || existing_shop_station_id != Some(shop_station_id)
        || !same_loc(
            existing_shop_loc.0,
            existing_shop_loc.1,
            existing_shop_loc.2,
            shop_loc.0,
            shop_loc.1,
            shop_loc.2,
        )
        || !same_recipe_entries(existing_recipes, shop_recipes)
        || (existing_phase == Some("cold")
            && !same_loc(
                existing_loc.0,
                existing_loc.1,
                existing_loc.2,
                shop_loc.0,
                shop_loc.1,
                shop_loc.2,
            ));

    let e_lvl = if existing_level.is_finite() && existing_level != 0.0 {
        existing_level
    } else {
        0.0
    };
    let e_cls = if existing_class_id.is_finite() && existing_class_id != 0.0 {
        existing_class_id
    } else {
        0.0
    };
    let needs_service_profile = e_lvl != state_level
        || e_cls != state_class_id
        || existing_activity != Some("crafting")
        || existing_region != Some("Giran");

    CraftServiceRefreshFlags {
        should_seed_state,
        needs_station_refresh,
        needs_service_profile,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StateDerivedFields {
    pub account_name: String,
    pub level_band: String,
    pub sp: f64,
    pub adena: f64,
    pub next_resolve_at: f64,
    pub activity: &'static str,
    pub current_region: &'static str,
}

pub fn username_for(index: f64) -> String {
    let s = if index.is_nan() {
        "NaN".to_owned()
    } else if index == f64::INFINITY {
        "Infinity".to_owned()
    } else if index == f64::NEG_INFINITY {
        "-Infinity".to_owned()
    } else if index == 0.0 {
        "0".to_owned()
    } else if index.fract() == 0.0 && index >= 0.0 && index <= 9_007_199_254_740_991.0 {
        format!("{:.0}", index)
    } else {
        format!("{index}")
    };
    let padded = if s.len() < 4 {
        format!("{s:0>4}")
    } else {
        s
    };
    let full = format!("bot_scale_{padded}");
    slice_utf16(&full, 16)
}

pub fn compute_state_fields(
    index: f64,
    level: f64,
    char_sp: f64,
    char_adena: f64,
    service_crafter: bool,
    now: f64,
) -> StateDerivedFields {
    let low_band = js_max(1.0, level - 2.0);
    let high_band = level + 2.0;
    let level_band = format!("{low_band}-{high_band}");
    let sp = if char_sp.is_finite() && char_sp != 0.0 {
        char_sp
    } else {
        js_round(level * level * 3.0)
    };
    let adena = if char_adena.is_finite() && char_adena != 0.0 {
        char_adena
    } else {
        js_round(level * 85.0)
    };
    let next_resolve_at = now + 30000.0 + ((index * 7919.0) % 90000.0);
    StateDerivedFields {
        account_name: username_for(index),
        level_band,
        sp,
        adena,
        next_resolve_at,
        activity: if service_crafter { "crafting" } else { "hunting" },
        current_region: if service_crafter { "Giran" } else { "Wandering" },
    }
}

#[derive(Debug, Clone)]
pub struct BatchSlotInput {
    pub starter_region: String,
    pub min_level: f64,
}

#[derive(Debug, Clone)]
pub struct PreparedBatchSlot {
    pub index: f64,
    pub username: String,
    pub race: i32,
    pub class_total: f64,
    pub level: f64,
    pub band: String,
}

/// Computes `bot_pop_<base36>` sliced to 16 chars (safe for integers 0..=2^53-1).
pub fn pop_username_for(index: f64) -> String {
    let mut n = if index.is_finite() && index >= 0.0 {
        index.trunc() as u64
    } else {
        0
    };
    if n == 0 {
        return "bot_pop_0".to_owned();
    }
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut buf = [0u8; 16];
    let mut pos = buf.len();
    while n > 0 && pos > 0 {
        pos -= 1;
        buf[pos] = DIGITS[(n % 36) as usize];
        n /= 36;
    }
    let suffix = std::str::from_utf8(&buf[pos..]).unwrap_or("0");
    let full = format!("bot_pop_{suffix}");
    slice_utf16(&full, 16)
}

pub fn prepare_population_batch(
    slots: &[BatchSlotInput],
    class_counts: &[(i32, f64)],
    regional_targets: &[(String, f64)],
    wave: f64,
    start_index: f64,
) -> Vec<PreparedBatchSlot> {
    let mut regional_class_totals = [0.0f64; 5];
    for profile in CLASS_POOL {
        let count = class_counts
            .iter()
            .find(|(cid, _)| *cid == profile.class_id)
            .map(|(_, v)| finite_or(*v, 0.0))
            .unwrap_or(0.0);
        regional_class_totals[profile.race as usize] += count;
    }

    let mut regional_intake: std::collections::HashMap<&str, f64> =
        std::collections::HashMap::new();
    for slot in slots {
        *regional_intake
            .entry(slot.starter_region.as_str())
            .or_insert(0.0) += 1.0;
    }

    let band = format!("wave_{wave}");
    let mut next_index = start_index;
    let mut out = Vec::with_capacity(slots.len());
    for slot in slots {
        let index = next_index;
        next_index += 1.0;
        let race = starter_region_race(Some(&slot.starter_region)).unwrap_or(-1);
        let target_val = regional_targets
            .iter()
            .find(|(r, _)| r == &slot.starter_region)
            .map(|(_, v)| finite_or(*v, 0.0))
            .unwrap_or(0.0);
        let intake_val = regional_intake
            .get(slot.starter_region.as_str())
            .copied()
            .unwrap_or(0.0);
        let regional_class_total = if (0..5).contains(&race) {
            regional_class_totals[race as usize]
        } else {
            0.0
        };
        let class_total = js_max(target_val, regional_class_total + intake_val);
        out.push(PreparedBatchSlot {
            index,
            username: pop_username_for(index),
            race,
            class_total,
            level: js_max(1.0, finite_or(slot.min_level, 1.0)),
            band: band.clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg() -> GovernorConfig {
        GovernorConfig {
            enabled: true,
            window_ms: 1000.0,
            player_budget_ms: 30.0,
            idle_budget_ms: 100.0,
            player_siege: false,
            lag_abort_ms: 120.0,
            player_db_queue_max: 0.0,
            idle_db_queue_max: 4.0,
            developer_diagnostics: true,
        }
    }

    #[test]
    fn governor_window_budget_defer_and_complete_parity() {
        let mut gov = GovernorEngine::new();
        let mut cfg = test_cfg();

        let action = gov.admit(
            AdmitInput {
                job: "clan_actions".into(),
                resource: "sqlite-heavy".into(),
                requested_budget_ms: 80.0,
                minimum_budget_ms: 10.0,
                max_lag_ms: f64::INFINITY,
                force: false,
                timestamp: 1000.0,
                pressure: PressureInput {
                    player_protected: false,
                    real_players: 0.0,
                    lag_ms: 0.0,
                    db_pending: 0.0,
                },
            },
            &cfg,
        );
        assert!(action.ok);
        assert_eq!(action.budget_ms, 80.0);
        let lease1 = action.lease.unwrap();

        let busy = gov.admit(
            AdmitInput {
                job: "goal_metadata".into(),
                resource: "sqlite-heavy".into(),
                requested_budget_ms: 50.0,
                minimum_budget_ms: 25.0,
                max_lag_ms: f64::INFINITY,
                force: false,
                timestamp: 1001.0,
                pressure: PressureInput {
                    player_protected: false,
                    real_players: 0.0,
                    lag_ms: 0.0,
                    db_pending: 0.0,
                },
            },
            &cfg,
        );
        assert!(!busy.ok);
        assert_eq!(busy.reason.as_deref(), Some("resource_busy"));

        let comp1 = gov
            .complete(CompleteInput {
                lease_id: lease1.id,
                lease_job: lease1.job,
                lease_resource: lease1.resource,
                lease_budget_ms: lease1.budget_ms,
                lease_started_at: lease1.started_at,
                lease_generation: lease1.generation,
                lease_bypassed: false,
                timestamp: 1040.0,
                duration_ms: Some(40.0),
                developer_diagnostics: true,
            })
            .unwrap();
        assert_eq!(comp1.duration_ms, 40.0);
        assert!(!comp1.overrun);

        // Unused reservation returned to shared window
        let goal = gov.admit(
            AdmitInput {
                job: "goal_metadata".into(),
                resource: "sqlite-heavy".into(),
                requested_budget_ms: 50.0,
                minimum_budget_ms: 25.0,
                max_lag_ms: f64::INFINITY,
                force: false,
                timestamp: 1041.0,
                pressure: PressureInput {
                    player_protected: false,
                    real_players: 0.0,
                    lag_ms: 0.0,
                    db_pending: 0.0,
                },
            },
            &cfg,
        );
        assert!(goal.ok);
        assert_eq!(goal.budget_ms, 50.0);
        let lease2 = goal.lease.unwrap();
        gov.complete(CompleteInput {
            lease_id: lease2.id,
            lease_job: lease2.job,
            lease_resource: lease2.resource,
            lease_budget_ms: lease2.budget_ms,
            lease_started_at: lease2.started_at,
            lease_generation: lease2.generation,
            lease_bypassed: false,
            timestamp: 1091.0,
            duration_ms: Some(50.0),
            developer_diagnostics: true,
        });

        // Mode switch in same window preserves used_ms
        let exhausted = gov.admit(
            AdmitInput {
                job: "clan_founders".into(),
                resource: "sqlite-heavy".into(),
                requested_budget_ms: 10.0,
                minimum_budget_ms: 5.0,
                max_lag_ms: f64::INFINITY,
                force: false,
                timestamp: 1092.0,
                pressure: PressureInput {
                    player_protected: true,
                    real_players: 1.0,
                    lag_ms: 0.0,
                    db_pending: 0.0,
                },
            },
            &cfg,
        );
        assert_eq!(exhausted.reason.as_deref(), Some("budget_exhausted"));

        // Siege throttling
        cfg.player_siege = true;
        let siege = gov.admit(
            AdmitInput {
                job: "clan_actions".into(),
                resource: String::new(),
                requested_budget_ms: 30.0,
                minimum_budget_ms: 10.0,
                max_lag_ms: f64::INFINITY,
                force: false,
                timestamp: 5004.0,
                pressure: PressureInput {
                    player_protected: true,
                    real_players: 1.0,
                    lag_ms: 0.0,
                    db_pending: 0.0,
                },
            },
            &cfg,
        );
        assert!(siege.ok);
        assert_eq!(siege.budget_ms, 22.0);
    }

    #[test]
    fn diagnostic_map_truncates_and_caps_in_insertion_order() {
        let mut map = DiagnosticMap::default();
        let long_key = "a".repeat(120);
        map.increment(&long_key, 2.0);
        assert_eq!(map.entries()[0].0.len(), 96);
        assert_eq!(map.entries()[0].1, 2.0);

        for i in 1..64 {
            map.increment(&format!("k{i}"), 1.0);
        }
        assert_eq!(map.entries().len(), 64);
        assert_eq!(map.entries()[63].0, "other");
        map.increment("extra_overflow", 3.0);
        assert_eq!(map.entries().len(), 64);
        assert_eq!(map.entries()[63].1, 4.0);
    }

    #[test]
    fn stable_appearance_and_sex_determinism() {
        assert_eq!(stable_appearance_number("0"), 1_693_486_945);
        assert_eq!(stable_appearance_number("123456:sex"), 4_131_935_437);
        assert_eq!(sex_for_seed_str("700:sex"), 0);
        assert_eq!(sex_for_seed_str("10003:sex"), 1);

        // Check both sexes appear across 1000 consecutive indices for every region
        for region in ["human", "elf", "dark_elf", "orc", "dwarf"] {
            let mut seen_sexes = [false; 2];
            for idx in 2_000_000..2_001_000 {
                let b = base_for_index(idx as f64, &format!("{idx}:sex"), Some(region)).unwrap();
                seen_sexes[b.sex as usize] = true;
            }
            assert_eq!(seen_sexes, [true, true], "region {region} must see both sexes");
        }
    }

    #[test]
    fn governor_bypass_force_lag_db_and_reset() {
        let mut gov = GovernorEngine::new();
        let mut cfg = test_cfg();
        cfg.enabled = false;
        let bypassed = gov.admit(
            AdmitInput {
                job: "clan_actions".into(),
                resource: "r1".into(),
                requested_budget_ms: 40.0,
                minimum_budget_ms: 10.0,
                max_lag_ms: f64::INFINITY,
                force: false,
                timestamp: 1000.0,
                pressure: PressureInput {
                    player_protected: true,
                    real_players: 1.0,
                    lag_ms: 500.0,
                    db_pending: 99.0,
                },
            },
            &cfg,
        );
        assert!(bypassed.ok);
        let b_lease = bypassed.lease.unwrap();
        assert!(b_lease.bypassed);
        assert!(gov
            .complete(CompleteInput {
                lease_id: b_lease.id,
                lease_job: b_lease.job,
                lease_resource: b_lease.resource,
                lease_budget_ms: b_lease.budget_ms,
                lease_started_at: b_lease.started_at,
                lease_generation: b_lease.generation,
                lease_bypassed: b_lease.bypassed,
                timestamp: 1020.0,
                duration_ms: Some(20.0),
                developer_diagnostics: true,
            })
            .is_none());

        cfg.enabled = true;
        let forced = gov.admit(
            AdmitInput {
                job: "wal_truncate".into(),
                resource: "r1".into(),
                requested_budget_ms: 50.0,
                minimum_budget_ms: 10.0,
                max_lag_ms: f64::INFINITY,
                force: true,
                timestamp: 1050.0,
                pressure: PressureInput {
                    player_protected: true,
                    real_players: 1.0,
                    lag_ms: 999.0,
                    db_pending: 99.0,
                },
            },
            &cfg,
        );
        assert!(forced.ok);
        let f_lease = forced.lease.unwrap();
        assert!(f_lease.forced);
        assert!(f_lease.resource.is_empty());

        let lag = gov.admit(
            AdmitInput {
                job: "j".into(),
                resource: String::new(),
                requested_budget_ms: 10.0,
                minimum_budget_ms: 5.0,
                max_lag_ms: 20.0,
                force: false,
                timestamp: 2000.0,
                pressure: PressureInput {
                    player_protected: false,
                    real_players: 0.0,
                    lag_ms: 20.0,
                    db_pending: 0.0,
                },
            },
            &cfg,
        );
        assert_eq!(lag.reason.as_deref(), Some("event_loop_lag"));

        let dbq = gov.admit(
            AdmitInput {
                job: "j".into(),
                resource: String::new(),
                requested_budget_ms: 10.0,
                minimum_budget_ms: 5.0,
                max_lag_ms: f64::INFINITY,
                force: false,
                timestamp: 2001.0,
                pressure: PressureInput {
                    player_protected: true,
                    real_players: 1.0,
                    lag_ms: 0.0,
                    db_pending: 1.0,
                },
            },
            &cfg,
        );
        assert_eq!(dbq.reason.as_deref(), Some("database_queue"));

        gov.reset();
        cfg.developer_diagnostics = false;
        let snap = gov.snapshot(3000.0, &cfg);
        assert_eq!(snap.used_ms, 0.0);
        assert_eq!(snap.mode, "idle");
        assert!(!snap.developer_diagnostics);
    }

    #[test]
    fn usernames_profile_and_state_fields_parity() {
        assert_eq!(username_for(7.0), "bot_scale_0007");
        assert_eq!(username_for(1234567.0), "bot_scale_123456");
        assert_eq!(pop_username_for(0.0), "bot_pop_0");
        assert_eq!(pop_username_for(1_760_000_000_000.0).len(), 16);

        let prof = profile_for_index(15.0, false, 70.0, None, None, 78.0);
        assert_eq!(prof.band, "main");
        assert_eq!(prof.level, 8.0);

        let state_fields = compute_state_fields(10.0, 12.0, 0.0, 0.0, false, 1000.0);
        assert_eq!(state_fields.level_band, "10-14");
        assert_eq!(state_fields.sp, 432.0);
        assert_eq!(state_fields.adena, 1020.0);
        assert_eq!(state_fields.activity, "hunting");
        assert_eq!(state_fields.current_region, "Wandering");

        let create = build_char_create_math(10.0, 100.0, 50.0, 5.0, 1000.0, 2000.0, 900.0);
        assert_eq!(create.max_hp, 236.0);
        assert_eq!(create.max_mp, 106.0);
        assert_eq!(create.face, 1.0);
        assert_eq!(create.hair, 0.0);
        assert_eq!(create.hair_color, 2.0);
    }

    #[test]
    fn target_spot_selection_nan_safe_and_shortlist_bounded() {
        let choice = select_target_spot_index(
            13.0,
            10.0,
            &[200.0, 180.0, 100.0],
            &[0.0, 1.0, 0.0],
            &[],
            &[],
        );
        // idx 0 (score 200, penalty 0) and idx 2 (score 100 >= 110? No, 100 < 110) => shortlist = [0]
        assert!(choice.from_guided);
        assert_eq!(choice.index, 0);

        // Fallback sorting with NaN avgLevel must never panic
        let fallback = select_target_spot_index(
            1.0,
            15.0,
            &[],
            &[],
            &[f64::NAN, 16.0, 14.0, 14.0],
            &[10.0, 5.0, 20.0, 30.0],
        );
        assert!(!fallback.from_guided);
        // Nearest to 15: gap=1 for indices 1,2,3; densities: idx 3 (30), idx 2 (20), idx 1 (5) => order [3, 2, 1, 0], index 1 => 2
        assert_eq!(fallback.index, 2);
    }

    #[test]
    fn migration_planning_filters_and_infers_race() {
        let name_plans = plan_name_migrations(
            &[
                NameMigrationInput {
                    state_idx: 0,
                    character_id: 1.0,
                    account_name: "bot_pop_1".into(),
                    name_generator_version: 2.0,
                    generated_cold: true,
                    generated_index: 100.0,
                    has_generated_index: true,
                    class_id: 31.0,
                    stored_race: f64::NAN,
                    stats_service_crafter: false,
                    has_craft_station_id: false,
                    activity: None,
                    role: Some("dps".into()),
                },
                NameMigrationInput {
                    state_idx: 1,
                    character_id: 2.0,
                    account_name: "bot_pop_2".into(),
                    name_generator_version: 3.0,
                    generated_cold: true,
                    generated_index: 101.0,
                    has_generated_index: true,
                    class_id: 0.0,
                    stored_race: 0.0,
                    stats_service_crafter: false,
                    has_craft_station_id: false,
                    activity: None,
                    role: None,
                },
            ],
            35,
            57,
        );
        assert_eq!(name_plans.len(), 1);
        assert_eq!(name_plans[0].base.race, Some(2.0));
        assert!(!name_plans[0].base.service_crafter);

        let app_plans = plan_appearance_migrations(&[
            AppearanceMigrationInput {
                character_id: 11.0,
                appearance_version: f64::NAN,
                generated_cold: true,
                generated_index: 700.0,
                sex_seed_str: "700:sex".into(),
            },
            AppearanceMigrationInput {
                character_id: 15.0,
                appearance_version: f64::NAN,
                generated_cold: true,
                generated_index: f64::NAN,
                sex_seed_str: "undefined:sex".into(),
            },
        ]);
        assert_eq!(app_plans.len(), 1);
        assert_eq!(app_plans[0].character_id, 11.0);
    }

    #[test]
    fn craft_service_refresh_and_batch_prep() {
        let flags = eval_craft_service_refresh(
            true,
            true,
            Some("d_heavy"),
            Some("d_heavy"),
            "d_heavy",
            (10.0, 20.0, 30.0),
            (10.0, 20.0, 30.0),
            &[79.0, 81.0],
            &[81.0, 79.0],
            Some("cold"),
            (10.0, 20.0, 30.0),
            70.0,
            70.0,
            57.0,
            57.0,
            Some("crafting"),
            Some("Giran"),
        );
        assert!(!flags.should_seed_state);
        assert!(!flags.needs_station_refresh);
        assert!(!flags.needs_service_profile);

        let batch = prepare_population_batch(
            &[BatchSlotInput {
                starter_region: "human".into(),
                min_level: 3.0,
            }],
            &[(0, 10.0), (10, 5.0)],
            &[("human".into(), 20.0)],
            2.0,
            1000.0,
        );
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].race, 0);
        assert_eq!(batch[0].class_total, 20.0);
        assert_eq!(batch[0].username, pop_username_for(1000.0));
        assert_eq!(batch[0].band, "wave_2");
    }

    #[test]
    fn infinity_thresholds_usernames_and_unknown_region_intake_parity() {
        let inf_prof = profile_for_index(0.0, false, 70.0, Some(f64::INFINITY), None, 78.0);
        assert_eq!(inf_prof.level, 78.0);
        assert_eq!(inf_prof.band, "population_wave");

        let neg_inf_prof =
            profile_for_index(0.0, false, 70.0, Some(f64::NEG_INFINITY), Some("w"), 78.0);
        assert_eq!(neg_inf_prof.level, 1.0);
        assert_eq!(neg_inf_prof.band, "w");

        assert_eq!(username_for(f64::INFINITY), "bot_scale_Infini");
        assert_eq!(username_for(f64::NEG_INFINITY), "bot_scale_-Infin");
        assert_eq!(username_for(-0.0), "bot_scale_0000");

        let name_plans = plan_name_migrations(
            &[NameMigrationInput {
                state_idx: 0,
                character_id: 1.0,
                account_name: "bot_pop_1".into(),
                name_generator_version: f64::INFINITY,
                generated_cold: true,
                generated_index: 100.0,
                has_generated_index: true,
                class_id: 0.0,
                stored_race: 0.0,
                stats_service_crafter: false,
                has_craft_station_id: false,
                activity: None,
                role: None,
            }],
            35,
            57,
        );
        assert!(name_plans.is_empty());

        let app_plans = plan_appearance_migrations(&[AppearanceMigrationInput {
            character_id: 11.0,
            appearance_version: f64::INFINITY,
            generated_cold: true,
            generated_index: 700.0,
            sex_seed_str: "700:sex".into(),
        }]);
        assert!(app_plans.is_empty());

        let unknown_batch = prepare_population_batch(
            &[
                BatchSlotInput {
                    starter_region: "custom_zone".into(),
                    min_level: 5.0,
                },
                BatchSlotInput {
                    starter_region: "custom_zone".into(),
                    min_level: 5.0,
                },
            ],
            &[],
            &[],
            1.0,
            10.0,
        );
        assert_eq!(unknown_batch.len(), 2);
        assert_eq!(unknown_batch[0].race, -1);
        assert_eq!(unknown_batch[0].class_total, 2.0);
    }
}
