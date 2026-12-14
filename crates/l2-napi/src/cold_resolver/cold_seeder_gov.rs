//! Thin, worker-safe Node-API adapter for `l2_cold_resolver_core::cold_seeder_gov`.
//! Zero global mutable state: `ColdResSgGovernor` is instantiated per JS isolate.

use l2_cold_resolver_core::cold_seeder_gov::{
    self, AdmitInput, AppearanceMigrationInput, BatchSlotInput, GovernorConfig, GovernorEngine,
    NameMigrationInput, PressureInput, CompleteInput,
};
use napi_derive::napi;

// ============================================================================
// BackgroundWorkGovernor N-API bindings
// ============================================================================

#[napi(object)]
pub struct SgGovernorConfigInput {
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

impl SgGovernorConfigInput {
    fn to_core(&self) -> GovernorConfig {
        GovernorConfig {
            enabled: self.enabled,
            window_ms: self.window_ms,
            player_budget_ms: self.player_budget_ms,
            idle_budget_ms: self.idle_budget_ms,
            player_siege: self.player_siege,
            lag_abort_ms: self.lag_abort_ms,
            player_db_queue_max: self.player_db_queue_max,
            idle_db_queue_max: self.idle_db_queue_max,
            developer_diagnostics: self.developer_diagnostics,
        }
    }
}

#[napi(object)]
pub struct SgGovernorAdmitInput {
    pub job: String,
    pub resource: String,
    pub requested_budget_ms: f64,
    pub minimum_budget_ms: f64,
    pub max_lag_ms: f64,
    pub force: bool,
    pub timestamp: f64,
    pub player_protected: bool,
    pub real_players: f64,
    pub lag_ms: f64,
    pub db_pending: f64,
}

#[napi(object)]
pub struct SgPressureSnapshot {
    pub player_protected: bool,
    pub real_players: f64,
    pub lag_ms: f64,
    pub db_pending: f64,
}

#[napi(object)]
pub struct SgGovernorLease {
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

#[napi(object)]
pub struct SgGovernorAdmitResult {
    pub ok: bool,
    pub budget_ms: f64,
    pub pressure: SgPressureSnapshot,
    pub lease: Option<SgGovernorLease>,
    pub job: String,
    pub reason: Option<String>,
    pub timestamp: f64,
}

#[napi(object)]
pub struct SgGovernorCompleteInput {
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

#[napi(object)]
pub struct SgGovernorCompleteResult {
    pub duration_ms: f64,
    pub overrun: bool,
}

#[napi(object)]
pub struct SgKeyNum {
    pub key: String,
    pub value: f64,
}

#[napi(object)]
pub struct SgJobMetric {
    pub key: String,
    pub admitted: f64,
    pub deferred: f64,
    pub completed: f64,
    pub overruns: f64,
    pub granted_ms: f64,
    pub actual_ms: f64,
    pub reasons: Vec<SgKeyNum>,
}

#[napi(object)]
pub struct SgGovernorSnapshotResult {
    pub enabled: bool,
    pub mode: String,
    pub window_ms: f64,
    pub window_age_ms: f64,
    pub used_ms: f64,
    pub available_ms: f64,
    pub cap_ms: f64,
    pub resources: Vec<SgKeyNum>,
    pub developer_diagnostics: bool,
    pub admitted: f64,
    pub deferred: f64,
    pub completed: f64,
    pub overruns: f64,
    pub granted_ms: f64,
    pub actual_ms: f64,
    pub deferral_reasons: Vec<SgKeyNum>,
    pub jobs: Vec<SgJobMetric>,
}

#[napi]
pub struct ColdResSgGovernor {
    engine: GovernorEngine,
}

#[napi]
impl ColdResSgGovernor {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            engine: GovernorEngine::new(),
        }
    }

    #[napi]
    pub fn reset(&mut self) {
        self.engine.reset();
    }

    #[napi]
    pub fn budget_ms(
        &self,
        player_protected: bool,
        player_budget_cfg: f64,
        idle_budget_cfg: f64,
        player_siege: bool,
    ) -> f64 {
        GovernorEngine::budget_ms(
            player_protected,
            player_budget_cfg,
            idle_budget_cfg,
            player_siege,
        )
    }

    #[napi]
    pub fn admit(
        &mut self,
        input: SgGovernorAdmitInput,
        cfg: SgGovernorConfigInput,
    ) -> SgGovernorAdmitResult {
        let out = self.engine.admit(
            AdmitInput {
                job: input.job,
                resource: input.resource,
                requested_budget_ms: input.requested_budget_ms,
                minimum_budget_ms: input.minimum_budget_ms,
                max_lag_ms: input.max_lag_ms,
                force: input.force,
                timestamp: input.timestamp,
                pressure: PressureInput {
                    player_protected: input.player_protected,
                    real_players: input.real_players,
                    lag_ms: input.lag_ms,
                    db_pending: input.db_pending,
                },
            },
            &cfg.to_core(),
        );

        SgGovernorAdmitResult {
            ok: out.ok,
            budget_ms: out.budget_ms,
            pressure: SgPressureSnapshot {
                player_protected: out.pressure.player_protected,
                real_players: out.pressure.real_players,
                lag_ms: out.pressure.lag_ms,
                db_pending: out.pressure.db_pending,
            },
            lease: out.lease.map(|l| SgGovernorLease {
                id: l.id,
                job: l.job,
                resource: l.resource,
                budget_ms: l.budget_ms,
                started_at: l.started_at,
                generation: l.generation,
                player_protected: l.player_protected,
                forced: l.forced,
                bypassed: l.bypassed,
            }),
            job: out.job,
            reason: out.reason,
            timestamp: out.timestamp,
        }
    }

    #[napi]
    pub fn complete(&mut self, input: SgGovernorCompleteInput) -> Option<SgGovernorCompleteResult> {
        self.engine
            .complete(CompleteInput {
                lease_id: input.lease_id,
                lease_job: input.lease_job,
                lease_resource: input.lease_resource,
                lease_budget_ms: input.lease_budget_ms,
                lease_started_at: input.lease_started_at,
                lease_generation: input.lease_generation,
                lease_bypassed: input.lease_bypassed,
                timestamp: input.timestamp,
                duration_ms: input.duration_ms,
                developer_diagnostics: input.developer_diagnostics,
            })
            .map(|c| SgGovernorCompleteResult {
                duration_ms: c.duration_ms,
                overrun: c.overrun,
            })
    }

    #[napi]
    pub fn snapshot(
        &mut self,
        timestamp: f64,
        cfg: SgGovernorConfigInput,
    ) -> SgGovernorSnapshotResult {
        let s = self.engine.snapshot(timestamp, &cfg.to_core());
        SgGovernorSnapshotResult {
            enabled: s.enabled,
            mode: s.mode.to_owned(),
            window_ms: s.window_ms,
            window_age_ms: s.window_age_ms,
            used_ms: s.used_ms,
            available_ms: s.available_ms,
            cap_ms: s.cap_ms,
            resources: s
                .resources
                .into_iter()
                .map(|(key, value)| SgKeyNum { key, value })
                .collect(),
            developer_diagnostics: s.developer_diagnostics,
            admitted: s.admitted,
            deferred: s.deferred,
            completed: s.completed,
            overruns: s.overruns,
            granted_ms: s.granted_ms,
            actual_ms: s.actual_ms,
            deferral_reasons: s
                .deferral_reasons
                .into_iter()
                .map(|(key, value)| SgKeyNum { key, value })
                .collect(),
            jobs: s
                .jobs
                .into_iter()
                .map(|j| SgJobMetric {
                    key: j.key,
                    admitted: j.admitted,
                    deferred: j.deferred,
                    completed: j.completed,
                    overruns: j.overruns,
                    granted_ms: j.granted_ms,
                    actual_ms: j.actual_ms,
                    reasons: j
                        .reasons
                        .entries()
                        .iter()
                        .map(|(key, value)| SgKeyNum {
                            key: key.clone(),
                            value: *value,
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

impl Default for ColdResSgGovernor {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// GeneratedColdSeeder N-API bindings
// ============================================================================

#[napi(object)]
pub struct SgClassPoolEntry {
    pub race: i32,
    pub class_id: i32,
    pub role: String,
}

#[napi(object)]
pub struct SgBaseSelection {
    pub race: i32,
    pub class_id: i32,
    pub role: String,
    pub sex: u32,
}

#[napi(object)]
pub struct SgProfileSelection {
    pub level: f64,
    pub band: String,
}

#[napi(object)]
pub struct SgCharCreateMath {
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

#[napi(object)]
pub struct SgTargetSpotChoice {
    pub from_guided: bool,
    pub index: i32,
}

#[napi(object)]
pub struct SgMigrationBaseInput {
    pub class_id: f64,
    pub stored_race: f64,
    pub raw_index: f64,
    pub stats_service_crafter: bool,
    pub has_craft_station_id: bool,
    pub activity: Option<String>,
    pub account_name: Option<String>,
    pub role: Option<String>,
}

#[napi(object)]
pub struct SgMigrationBaseResult {
    pub class_id: f64,
    pub race: Option<f64>,
    pub role: Option<String>,
    pub service_crafter: bool,
}

#[napi(object)]
pub struct SgNameMigrationInput {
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

#[napi(object)]
pub struct SgNameMigrationPlan {
    pub state_idx: u32,
    pub character_id: f64,
    pub index: f64,
    pub base: SgMigrationBaseResult,
}

#[napi(object)]
pub struct SgAppearanceMigrationInput {
    pub character_id: f64,
    pub appearance_version: f64,
    pub generated_cold: bool,
    pub generated_index: f64,
    pub sex_seed_str: String,
}

#[napi(object)]
pub struct SgAppearanceMigrationPlan {
    pub character_id: f64,
    pub sex: u32,
}

#[napi(object)]
pub struct SgCraftRefreshInput {
    pub has_existing: bool,
    pub has_existing_craft_shop: bool,
    pub existing_craft_station_id: Option<String>,
    pub existing_shop_station_id: Option<String>,
    pub shop_station_id: String,
    pub existing_shop_x: f64,
    pub existing_shop_y: f64,
    pub existing_shop_z: f64,
    pub shop_x: f64,
    pub shop_y: f64,
    pub shop_z: f64,
    pub existing_recipes: Vec<f64>,
    pub shop_recipes: Vec<f64>,
    pub existing_phase: Option<String>,
    pub existing_x: f64,
    pub existing_y: f64,
    pub existing_z: f64,
    pub existing_level: f64,
    pub state_level: f64,
    pub existing_class_id: f64,
    pub state_class_id: f64,
    pub existing_activity: Option<String>,
    pub existing_region: Option<String>,
}

#[napi(object)]
pub struct SgCraftRefreshResult {
    pub should_seed_state: bool,
    pub needs_station_refresh: bool,
    pub needs_service_profile: bool,
}

#[napi(object)]
pub struct SgStateDerivedFields {
    pub account_name: String,
    pub level_band: String,
    pub sp: f64,
    pub adena: f64,
    pub next_resolve_at: f64,
    pub activity: String,
    pub current_region: String,
}

#[napi(object)]
pub struct SgBatchSlotInput {
    pub starter_region: String,
    pub min_level: f64,
}

#[napi(object)]
pub struct SgClassCountInput {
    pub class_id: i32,
    pub count: f64,
}

#[napi(object)]
pub struct SgRegionalTargetInput {
    pub region: String,
    pub target: f64,
}

#[napi(object)]
pub struct SgPreparedBatchSlot {
    pub index: f64,
    pub username: String,
    pub race: i32,
    pub class_total: f64,
    pub level: f64,
    pub band: String,
}

#[napi]
pub fn cold_res_sg_sex_for_index(seed_str: String) -> u32 {
    cold_seeder_gov::sex_for_seed_str(&seed_str)
}

#[napi]
pub fn cold_res_sg_region_pool(starter_region: Option<String>) -> Vec<SgClassPoolEntry> {
    cold_seeder_gov::region_pool(starter_region.as_deref())
        .into_iter()
        .map(|e| SgClassPoolEntry {
            race: e.race,
            class_id: e.class_id,
            role: e.role.to_owned(),
        })
        .collect()
}

#[napi]
pub fn cold_res_sg_base_for_index(
    index: f64,
    sex_seed_str: String,
    starter_region: Option<String>,
) -> Option<SgBaseSelection> {
    cold_seeder_gov::base_for_index(index, &sex_seed_str, starter_region.as_deref()).map(|b| {
        SgBaseSelection {
            race: b.race,
            class_id: b.class_id,
            role: b.role.to_owned(),
            sex: b.sex,
        }
    })
}

#[napi]
pub fn cold_res_sg_profile_for_index(
    index: f64,
    service_crafter: bool,
    station_crafter_level: f64,
    seed_level: Option<f64>,
    seed_band: Option<String>,
    max_level_cap: f64,
) -> SgProfileSelection {
    let out = cold_seeder_gov::profile_for_index(
        index,
        service_crafter,
        station_crafter_level,
        seed_level,
        seed_band.as_deref(),
        max_level_cap,
    );
    SgProfileSelection {
        level: out.level,
        band: out.band,
    }
}

#[napi]
pub fn cold_res_sg_build_char_create(
    index: f64,
    base_max_hp: f64,
    base_max_mp: f64,
    level: f64,
    center_x: f64,
    center_y: f64,
    radius: f64,
) -> SgCharCreateMath {
    let out = cold_seeder_gov::build_char_create_math(
        index,
        base_max_hp,
        base_max_mp,
        level,
        center_x,
        center_y,
        radius,
    );
    SgCharCreateMath {
        face: out.face,
        hair: out.hair,
        hair_color: out.hair_color,
        hp: out.hp,
        max_hp: out.max_hp,
        mp: out.mp,
        max_mp: out.max_mp,
        loc_x: out.loc_x,
        loc_y: out.loc_y,
    }
}

#[napi]
pub fn cold_res_sg_select_target_spot_index(
    index: f64,
    level: f64,
    guided_scores: Vec<f64>,
    guided_penalties: Vec<f64>,
    profile_avg_levels: Vec<f64>,
    profile_densities: Vec<f64>,
) -> SgTargetSpotChoice {
    let out = cold_seeder_gov::select_target_spot_index(
        index,
        level,
        &guided_scores,
        &guided_penalties,
        &profile_avg_levels,
        &profile_densities,
    );
    SgTargetSpotChoice {
        from_guided: out.from_guided,
        index: out.index,
    }
}

#[napi]
pub fn cold_res_sg_migration_base_for(
    input: SgMigrationBaseInput,
    craft_service_count: u32,
    station_crafter_class_id: i32,
) -> SgMigrationBaseResult {
    let out = cold_seeder_gov::migration_base_for(
        input.class_id,
        input.stored_race,
        input.raw_index,
        input.stats_service_crafter,
        input.has_craft_station_id,
        input.activity.as_deref(),
        input.account_name.as_deref(),
        input.role.as_deref(),
        craft_service_count,
        station_crafter_class_id,
    );
    SgMigrationBaseResult {
        class_id: out.class_id,
        race: out.race,
        role: out.role,
        service_crafter: out.service_crafter,
    }
}

#[napi]
pub fn cold_res_sg_plan_name_migrations(
    candidates: Vec<SgNameMigrationInput>,
    craft_service_count: u32,
    station_crafter_class_id: i32,
) -> Vec<SgNameMigrationPlan> {
    let core_in: Vec<NameMigrationInput> = candidates
        .into_iter()
        .map(|c| NameMigrationInput {
            state_idx: c.state_idx,
            character_id: c.character_id,
            account_name: c.account_name,
            name_generator_version: c.name_generator_version,
            generated_cold: c.generated_cold,
            generated_index: c.generated_index,
            has_generated_index: c.has_generated_index,
            class_id: c.class_id,
            stored_race: c.stored_race,
            stats_service_crafter: c.stats_service_crafter,
            has_craft_station_id: c.has_craft_station_id,
            activity: c.activity,
            role: c.role,
        })
        .collect();

    cold_seeder_gov::plan_name_migrations(&core_in, craft_service_count, station_crafter_class_id)
        .into_iter()
        .map(|p| SgNameMigrationPlan {
            state_idx: p.state_idx,
            character_id: p.character_id,
            index: p.index,
            base: SgMigrationBaseResult {
                class_id: p.base.class_id,
                race: p.base.race,
                role: p.base.role,
                service_crafter: p.base.service_crafter,
            },
        })
        .collect()
}

#[napi]
pub fn cold_res_sg_plan_appearance_migrations(
    candidates: Vec<SgAppearanceMigrationInput>,
) -> Vec<SgAppearanceMigrationPlan> {
    let core_in: Vec<AppearanceMigrationInput> = candidates
        .into_iter()
        .map(|c| AppearanceMigrationInput {
            character_id: c.character_id,
            appearance_version: c.appearance_version,
            generated_cold: c.generated_cold,
            generated_index: c.generated_index,
            sex_seed_str: c.sex_seed_str,
        })
        .collect();

    cold_seeder_gov::plan_appearance_migrations(&core_in)
        .into_iter()
        .map(|p| SgAppearanceMigrationPlan {
            character_id: p.character_id,
            sex: p.sex,
        })
        .collect()
}

#[napi]
pub fn cold_res_sg_eval_craft_service_refresh(
    input: SgCraftRefreshInput,
) -> SgCraftRefreshResult {
    let out = cold_seeder_gov::eval_craft_service_refresh(
        input.has_existing,
        input.has_existing_craft_shop,
        input.existing_craft_station_id.as_deref(),
        input.existing_shop_station_id.as_deref(),
        &input.shop_station_id,
        (
            input.existing_shop_x,
            input.existing_shop_y,
            input.existing_shop_z,
        ),
        (input.shop_x, input.shop_y, input.shop_z),
        &input.existing_recipes,
        &input.shop_recipes,
        input.existing_phase.as_deref(),
        (input.existing_x, input.existing_y, input.existing_z),
        input.existing_level,
        input.state_level,
        input.existing_class_id,
        input.state_class_id,
        input.existing_activity.as_deref(),
        input.existing_region.as_deref(),
    );
    SgCraftRefreshResult {
        should_seed_state: out.should_seed_state,
        needs_station_refresh: out.needs_station_refresh,
        needs_service_profile: out.needs_service_profile,
    }
}

#[napi]
pub fn cold_res_sg_compute_state_fields(
    index: f64,
    level: f64,
    char_sp: f64,
    char_adena: f64,
    service_crafter: bool,
    now: f64,
) -> SgStateDerivedFields {
    let out = cold_seeder_gov::compute_state_fields(
        index,
        level,
        char_sp,
        char_adena,
        service_crafter,
        now,
    );
    SgStateDerivedFields {
        account_name: out.account_name,
        level_band: out.level_band,
        sp: out.sp,
        adena: out.adena,
        next_resolve_at: out.next_resolve_at,
        activity: out.activity.to_owned(),
        current_region: out.current_region.to_owned(),
    }
}

#[napi]
pub fn cold_res_sg_prepare_population_batch(
    slots: Vec<SgBatchSlotInput>,
    class_counts: Vec<SgClassCountInput>,
    regional_targets: Vec<SgRegionalTargetInput>,
    wave: f64,
    start_index: f64,
) -> Vec<SgPreparedBatchSlot> {
    let core_slots: Vec<BatchSlotInput> = slots
        .into_iter()
        .map(|s| BatchSlotInput {
            starter_region: s.starter_region,
            min_level: s.min_level,
        })
        .collect();
    let core_counts: Vec<(i32, f64)> = class_counts
        .into_iter()
        .map(|c| (c.class_id, c.count))
        .collect();
    let core_targets: Vec<(String, f64)> = regional_targets
        .into_iter()
        .map(|t| (t.region, t.target))
        .collect();

    cold_seeder_gov::prepare_population_batch(
        &core_slots,
        &core_counts,
        &core_targets,
        wave,
        start_index,
    )
    .into_iter()
    .map(|p| SgPreparedBatchSlot {
        index: p.index,
        username: p.username,
        race: p.race,
        class_total: p.class_total,
        level: p.level,
        band: p.band,
    })
    .collect()
}
