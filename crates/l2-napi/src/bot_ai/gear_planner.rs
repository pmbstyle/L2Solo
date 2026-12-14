//! Thin, stateless, `worker_threads`-safe Node-API adapters for
//! `l2_bot_ai_core::gear_planner` (`bot_ai_gear_*`).

use std::collections::HashMap;

use l2_bot_ai_core::gear_planner::{
    self, BridgeCandidateInput, CombatReadiness, EquipEntryInput, EvaluatedCandidateInput,
    GearItem, LevelingRecovery, NpcSlotCandidateInput, NpcSlotStateInput, PlanFailure,
    PlanSummary, PreferredItemIn, PreferredRecipeIn, RaidEstimateInput, RecoveryEntry,
    ReplanInputs, ShortlistCandidateInput, StaticNpcDecision, TargetProgress,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(object)]
pub struct BotAiGearItemIn {
    pub self_id: Option<f64>,
    pub slot: Option<i32>,
    pub rank: Option<String>,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub p_atk: Option<f64>,
    pub m_atk: Option<f64>,
    pub p_def: Option<f64>,
    pub m_def: Option<f64>,
    pub mp: Option<f64>,
    pub max_mp: Option<f64>,
    pub price: Option<f64>,
    pub is_real: Option<bool>,
}

impl BotAiGearItemIn {
    fn to_core(&self) -> GearItem {
        GearItem {
            self_id: self.self_id.unwrap_or(0.0),
            slot: self.slot.unwrap_or(0),
            rank: self.rank.clone().unwrap_or_else(|| "none".to_string()),
            kind: self.kind.clone().unwrap_or_default(),
            name: self.name.clone().unwrap_or_default(),
            p_atk: self.p_atk.unwrap_or(0.0),
            m_atk: self.m_atk.unwrap_or(0.0),
            p_def: self.p_def.unwrap_or(0.0),
            m_def: self.m_def.unwrap_or(0.0),
            mp: self.mp.unwrap_or(0.0),
            max_mp: self.max_mp.unwrap_or(0.0),
            price: self.price.unwrap_or(0.0),
            is_real: self.is_real.unwrap_or(false),
        }
    }
}

#[napi(object)]
pub struct BotAiGearCombatReadinessOut {
    pub role: String,
    pub has_weapon: bool,
    pub armor_count: u32,
    pub weapon_rank: u32,
    pub armor_rank: f64,
    pub effective_level: f64,
}

#[napi(object)]
pub struct BotAiGearCombatReadinessIn {
    pub role: Option<String>,
    pub has_weapon: Option<bool>,
    pub armor_count: Option<u32>,
    pub weapon_rank: Option<u32>,
    pub armor_rank: Option<f64>,
    pub effective_level: Option<f64>,
}

impl BotAiGearCombatReadinessIn {
    fn to_core(&self) -> CombatReadiness {
        let mut r = CombatReadiness {
            role: self.role.clone().unwrap_or_default(),
            has_weapon: self.has_weapon.unwrap_or(false),
            armor_count: self.armor_count.unwrap_or(0),
            weapon_rank: self.weapon_rank.unwrap_or(0),
            armor_rank: self.armor_rank.unwrap_or(0.0),
            effective_level: self.effective_level.unwrap_or(f64::NAN),
            solo_level_bound: 0.0,
        };
        r.solo_level_bound = gear_planner::solo_level_bound(&r);
        r
    }
}

#[napi(object)]
pub struct BotAiGearPartyNeedOut {
    pub need: String,
    pub reason: String,
}

#[napi(object)]
pub struct BotAiGearRaidEstimateIn {
    pub success_chance: Option<f64>,
    pub preparation_seconds: Option<f64>,
    pub fight_seconds: Option<f64>,
    pub recovery_seconds: Option<f64>,
}

#[napi(object)]
pub struct BotAiGearEquipEntryIn {
    pub item: BotAiGearItemIn,
    pub amount: Option<f64>,
    pub entry_slot: Option<i32>,
    pub equipped: Option<bool>,
    pub explicit_slots: Option<Vec<f64>>,
    pub is_starter: Option<bool>,
}

#[napi(object)]
pub struct BotAiGearEquipEntryOut {
    pub entry_index: u32,
    pub self_id: f64,
    pub equipped: bool,
    pub equipped_count: u32,
    pub equipped_slots: Vec<i32>,
    pub slot: i32,
    pub touched: bool,
}

#[napi(object)]
pub struct BotAiGearShortlistIn {
    pub index: u32,
    pub self_id: f64,
    pub slot: i32,
    pub price: f64,
}

#[napi(object)]
pub struct BotAiGearEvaluatedIn {
    pub index: u32,
    pub self_id: f64,
    pub slot: i32,
    pub price: f64,
    pub effort: f64,
    pub score: f64,
}

#[napi(object)]
pub struct BotAiGearBridgeCandidateIn {
    pub index: u32,
    pub self_id: f64,
    pub rank: Option<String>,
    pub cost: f64,
    pub score: f64,
}

#[napi(object)]
pub struct BotAiGearNpcSlotCandidateIn {
    pub candidate_index: u32,
    pub slot: i32,
    pub price: f64,
    pub item_score: f64,
}

#[napi(object)]
pub struct BotAiGearNpcSlotStateIn {
    pub slot: i32,
    pub has_current: bool,
    pub current_rank: Option<String>,
    pub current_score: f64,
    pub baseline_armor_score: Option<f64>,
    pub candidates: Vec<BotAiGearNpcSlotCandidateIn>,
}

#[napi(object)]
pub struct BotAiGearNpcDecisionOut {
    pub kind: String,
    pub slot: Option<i32>,
    pub candidate_index: Option<u32>,
    pub reason: Option<String>,
}

#[napi(object)]
pub struct BotAiGearRecoveryEntryIo {
    pub target_id: Option<f64>,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub reason: Option<String>,
    pub failed_at: Option<f64>,
    pub until: Option<f64>,
    pub wake: Option<Vec<i32>>,
}

impl BotAiGearRecoveryEntryIo {
    fn to_core(&self) -> RecoveryEntry {
        let wake = self.wake.as_ref().and_then(|w| {
            if w.len() == 3 {
                Some([w[0], w[1], w[2]])
            } else {
                None
            }
        });
        RecoveryEntry {
            target_id: self.target_id.unwrap_or(0.0),
            npc_id: self.npc_id,
            item_id: self.item_id,
            reason: self.reason.clone().unwrap_or_default(),
            failed_at: self.failed_at.unwrap_or(0.0),
            until: self.until,
            wake,
        }
    }

    fn from_core(e: &RecoveryEntry) -> Self {
        Self {
            target_id: Some(e.target_id),
            npc_id: e.npc_id,
            item_id: e.item_id,
            reason: Some(e.reason.clone()),
            failed_at: Some(e.failed_at),
            until: e.until,
            wake: e.wake.map(|w| vec![w[0], w[1], w[2]]),
        }
    }
}

#[napi(object)]
pub struct BotAiGearTargetProgressIo {
    pub npc_id: Option<f64>,
    pub resolves: Option<f64>,
    pub target_kills: Option<f64>,
}

impl BotAiGearTargetProgressIo {
    fn to_core(&self) -> TargetProgress {
        TargetProgress {
            npc_id: self.npc_id.unwrap_or(0.0),
            resolves: self.resolves.unwrap_or(0.0),
            target_kills: self.target_kills.unwrap_or(0.0),
        }
    }

    fn from_core(tp: &TargetProgress) -> Self {
        Self {
            npc_id: Some(tp.npc_id),
            resolves: Some(tp.resolves),
            target_kills: Some(tp.target_kills),
        }
    }
}

#[napi(object)]
pub struct BotAiGearLevelingRecoveryIo {
    pub reason: String,
    pub started_at: f64,
    pub resume_level: f64,
    pub resume_exp: f64,
    pub target_id: f64,
    pub npc_id: f64,
    pub spot_id: Option<String>,
}

impl BotAiGearLevelingRecoveryIo {
    fn to_core(&self) -> LevelingRecovery {
        LevelingRecovery {
            reason: self.reason.clone(),
            started_at: self.started_at,
            resume_level: self.resume_level,
            resume_exp: self.resume_exp,
            target_id: self.target_id,
            npc_id: self.npc_id,
            spot_id: self.spot_id.clone(),
        }
    }

    fn from_core(lr: &LevelingRecovery) -> Self {
        Self {
            reason: lr.reason.clone(),
            started_at: lr.started_at,
            resume_level: lr.resume_level,
            resume_exp: lr.resume_exp,
            target_id: lr.target_id,
            npc_id: lr.npc_id,
            spot_id: lr.spot_id.clone(),
        }
    }
}

#[napi(object)]
pub struct BotAiGearAmountEntryIn {
    pub id: String,
    pub amount: f64,
}

#[napi(object)]
pub struct BotAiGearPlanSummaryIn {
    pub status: Option<String>,
    pub strategy: Option<String>,
    pub reason: Option<String>,
    pub grade: Option<String>,
    pub planned_for_level: Option<f64>,
    pub rate_model_version: Option<f64>,
    pub rate_profile_signature: Option<String>,
    pub expected_kills: Option<f64>,
    pub expected_effort: Option<f64>,
    pub expected_kills_limit: Option<f64>,
    pub started_at: Option<f64>,
    pub party_need: Option<String>,
    pub party_need_reason: Option<String>,
    pub requires_party: Option<bool>,
    pub target_self_id: Option<f64>,
    pub target_slot: Option<i32>,
    pub combine_result_id: Option<f64>,
    pub next_spot_id: Option<String>,
    pub next_npc_id: Option<f64>,
    pub next_item_id: Option<f64>,
    pub next_source_kind: Option<String>,
    pub next_raid_boss: Option<bool>,
    pub next_raid_boss_template_id: Option<f64>,
    pub clan_id: Option<f64>,
    pub clan_goal_key: Option<String>,
    pub weapon_bridge: Option<bool>,
    pub target_progress: Option<BotAiGearTargetProgressIo>,
    pub recovery_targets: Option<Vec<BotAiGearRecoveryEntryIo>>,
    pub leveling_recovery: Option<BotAiGearLevelingRecoveryIo>,
    pub prog_baseline_level: Option<f64>,
    pub prog_baseline_exp: Option<f64>,
    pub stall_kills: Option<f64>,
    pub has_acquisition_progress: Option<bool>,
    pub acquisition_progress_amounts: Option<Vec<BotAiGearAmountEntryIn>>,
}

impl BotAiGearPlanSummaryIn {
    fn to_core(&self) -> PlanSummary {
        let mut amt_map = HashMap::new();
        if let Some(entries) = &self.acquisition_progress_amounts {
            for e in entries {
                amt_map.insert(e.id.clone(), e.amount);
            }
        }
        PlanSummary {
            status: self.status.clone().unwrap_or_default(),
            strategy: self.strategy.clone().unwrap_or_default(),
            reason: self.reason.clone(),
            grade: self.grade.clone(),
            planned_for_level: self.planned_for_level.unwrap_or(0.0),
            rate_model_version: self.rate_model_version.unwrap_or(0.0),
            rate_profile_signature: self.rate_profile_signature.clone().unwrap_or_default(),
            expected_kills: self.expected_kills.unwrap_or(0.0),
            expected_effort: self.expected_effort.unwrap_or(0.0),
            expected_kills_limit: self.expected_kills_limit,
            started_at: self.started_at,
            party_need: self.party_need.clone(),
            party_need_reason: self.party_need_reason.clone(),
            requires_party: self.requires_party.unwrap_or(false),
            target_self_id: self.target_self_id.unwrap_or(0.0),
            target_slot: self.target_slot.unwrap_or(0),
            combine_result_id: self.combine_result_id,
            next_spot_id: self.next_spot_id.clone(),
            next_npc_id: self.next_npc_id.unwrap_or(0.0),
            next_item_id: self.next_item_id.unwrap_or(0.0),
            next_source_kind: self.next_source_kind.clone(),
            next_raid_boss: self.next_raid_boss.unwrap_or(false),
            next_raid_boss_template_id: self.next_raid_boss_template_id.unwrap_or(0.0),
            clan_id: self.clan_id.unwrap_or(0.0),
            clan_goal_key: self.clan_goal_key.clone().unwrap_or_default(),
            weapon_bridge: self.weapon_bridge.unwrap_or(false),
            target_progress: self.target_progress.as_ref().map(|tp| tp.to_core()),
            recovery_targets: self
                .recovery_targets
                .as_ref()
                .map(|v| v.iter().map(|e| e.to_core()).collect())
                .unwrap_or_default(),
            leveling_recovery: self.leveling_recovery.as_ref().map(|lr| lr.to_core()),
            prog_baseline_level: self.prog_baseline_level,
            prog_baseline_exp: self.prog_baseline_exp,
            stall_kills: self.stall_kills,
            has_acquisition_progress: self.has_acquisition_progress.unwrap_or(false),
            acquisition_progress_amounts: amt_map,
        }
    }
}

#[napi(object)]
pub struct BotAiGearPlanFailureOut {
    pub reason: String,
    pub target_id: f64,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub resolves: f64,
    pub target_kills: f64,
    pub attempts: Option<f64>,
    pub age_ms: Option<f64>,
}

impl BotAiGearPlanFailureOut {
    fn from_core(f: &PlanFailure) -> Self {
        Self {
            reason: f.reason.clone(),
            target_id: f.target_id,
            npc_id: f.npc_id,
            item_id: f.item_id,
            resolves: f.resolves,
            target_kills: f.target_kills,
            attempts: f.attempts,
            age_ms: f.age_ms,
        }
    }
}

#[napi(object)]
pub struct BotAiGearReplanContextIn {
    pub previous_plan: Option<BotAiGearPlanSummaryIn>,
    pub current_grade: String,
    pub current_level: f64,
    pub current_rate_signature: String,
    pub wake: Vec<i32>,
    pub target_supported: bool,
    pub acquisition_allowed: bool,
    pub source_allowed: bool,
    pub source_viable: bool,
    pub is_raid_eligible_npc: bool,
    pub current_counter: Option<BotAiGearTargetProgressIo>,
    pub request_status: Option<String>,
    pub request_attempts: Option<f64>,
    pub request_target_id: Option<f64>,
    pub request_npc_id: Option<f64>,
    pub kills: f64,
    pub craft_amounts: Option<Vec<BotAiGearAmountEntryIn>>,
    pub exp: f64,
    pub acquisition_level: f64,
    pub exp_lost: f64,
    pub penalty_applied_at: f64,
    pub exp_before_death: f64,
    pub has_active_backoff: bool,
    pub death_pressure_reason: Option<String>,
    pub gear_mark_keys: Vec<f64>,
    pub timestamp: f64,
}

#[napi(object)]
pub struct BotAiGearReplanContextOut {
    pub leveling_recovery: Option<BotAiGearLevelingRecoveryIo>,
    pub plan_current: bool,
    pub route_current: bool,
    pub invalid_source_reason: Option<String>,
    pub invalid_source_npc_id: Option<f64>,
    pub failure: Option<BotAiGearPlanFailureOut>,
    pub recovery_targets: Vec<BotAiGearRecoveryEntryIo>,
    pub excluded_target_ids: Vec<f64>,
    pub excluded_material_ids: Vec<f64>,
    pub force_market_target_id: Option<f64>,
}

#[napi(object)]
pub struct BotAiGearFinalizeIn {
    pub previous_plan: Option<BotAiGearPlanSummaryIn>,
    pub raw_plan: BotAiGearPlanSummaryIn,
    pub context_recovery_targets: Vec<BotAiGearRecoveryEntryIo>,
    pub has_leveling_recovery: bool,
    pub clan_locked: bool,
    pub allow_clan_replan: bool,
    pub level: f64,
    pub exp: f64,
    pub wake: Vec<i32>,
    pub current_counter: Option<BotAiGearTargetProgressIo>,
    pub craft_amounts: Option<Vec<BotAiGearAmountEntryIn>>,
    pub kills: f64,
    pub stall_budget: f64,
    pub timestamp: f64,
}

#[napi(object)]
pub struct BotAiGearFinalizeOut {
    pub use_leveling_recovery: bool,
    pub keep_previous_clan_lock: bool,
    pub grade: String,
    pub update_craft_progress: bool,
    pub update_stall: bool,
    pub stall_kills: f64,
    pub keep_clan_goal: bool,
    pub started_at: f64,
    pub planned_for_level: f64,
    pub baseline_level: f64,
    pub baseline_exp: f64,
    pub recovery_targets: Vec<BotAiGearRecoveryEntryIo>,
    pub target_progress: Option<BotAiGearTargetProgressIo>,
}

#[napi(object)]
pub struct BotAiGearRawStrategyIn {
    pub target_rank: String,
    pub has_recipe: bool,
    pub has_direct: bool,
    pub direct_yield: f64,
    pub direct_effort: f64,
    pub direct_solo_safe: bool,
    pub direct_is_raid: bool,
    pub clan_crafting: bool,
    pub has_offer: bool,
    pub offer_price: f64,
    pub offer_effort: f64,
    pub spendable_upper_bound: f64,
    pub missing_indices: Vec<u32>,
    pub missing_efforts: Vec<f64>,
    pub has_key_missing: bool,
    pub has_ready_craft_component: bool,
}

#[napi(object)]
pub struct BotAiGearRawStrategyOut {
    pub strategy: String,
    pub status: String,
    pub buy: bool,
    pub ready_to_craft: bool,
    pub component_ready: bool,
    pub expected_kills: f64,
    pub expected_effort: f64,
    pub next_material_index: Option<u32>,
}

#[napi]
pub fn bot_ai_gear_equipped_slots_for(
    amount: Option<f64>,
    slot: Option<i32>,
    fallback_slot: Option<i32>,
    equipped: bool,
    explicit_slots: Option<Vec<f64>>,
) -> Vec<i32> {
    gear_planner::equipped_slots_for(
        amount,
        slot.unwrap_or(0),
        fallback_slot.unwrap_or(0),
        equipped,
        explicit_slots.as_deref(),
    )
}

#[napi]
pub fn bot_ai_gear_item_score(
    item: BotAiGearItemIn,
    role: String,
    class_id: Option<f64>,
) -> f64 {
    gear_planner::item_score(&item.to_core(), &role, class_id)
}

#[napi]
pub fn bot_ai_gear_is_real_catalog_item(
    self_id: Option<f64>,
    name: Option<String>,
    is_quest: bool,
) -> bool {
    if is_quest {
        return false;
    }
    let Some(id) = self_id else {
        return false;
    };
    if !id.is_finite() || id <= 0.0 || id.fract() != 0.0 {
        return false;
    }
    gear_planner::is_named_item(name.as_deref().unwrap_or(""))
}

#[napi]
pub fn bot_ai_gear_suitable(
    item: BotAiGearItemIn,
    role: String,
    class_id: Option<f64>,
    required_rank: String,
    has_two_handed_weapon: bool,
) -> bool {
    gear_planner::suitable_item(
        &item.to_core(),
        &role,
        class_id,
        &required_rank,
        has_two_handed_weapon,
    )
}

#[napi]
pub fn bot_ai_gear_owned_item_fits_build(
    item: BotAiGearItemIn,
    role: String,
    class_id: Option<f64>,
) -> bool {
    gear_planner::owned_item_fits_build(&item.to_core(), &role, class_id)
}

#[napi]
pub fn bot_ai_gear_is_slot_upgrade(
    item: BotAiGearItemIn,
    owned: Vec<BotAiGearItemIn>,
    role: String,
    class_id: Option<f64>,
) -> bool {
    let owned_core: Vec<GearItem> = owned.iter().map(|i| i.to_core()).collect();
    gear_planner::is_slot_upgrade(&item.to_core(), &owned_core, &role, class_id)
}

#[napi]
pub fn bot_ai_gear_current_slot_score(
    item: BotAiGearItemIn,
    owned: Vec<BotAiGearItemIn>,
    role: String,
    class_id: Option<f64>,
) -> f64 {
    let owned_core: Vec<GearItem> = owned.iter().map(|i| i.to_core()).collect();
    gear_planner::current_slot_score(&item.to_core(), &owned_core, &role, class_id)
}

#[napi]
pub fn bot_ai_gear_equipment_candidate(
    item: BotAiGearItemIn,
    level: f64,
    role: String,
    class_id: Option<f64>,
    has_two_handed_weapon: bool,
) -> bool {
    gear_planner::equipment_candidate(
        &item.to_core(),
        level,
        &role,
        class_id,
        has_two_handed_weapon,
    )
}

#[napi]
pub fn bot_ai_gear_equipment_item_better(
    item: BotAiGearItemIn,
    current: Option<BotAiGearItemIn>,
    role: String,
    class_id: Option<f64>,
) -> bool {
    let cur = current.as_ref().map(|c| c.to_core());
    gear_planner::equipment_item_better(&item.to_core(), cur.as_ref(), &role, class_id)
}

#[napi]
pub fn bot_ai_gear_progression_price_cap(rank: String, level: f64) -> f64 {
    gear_planner::progression_price_cap(&rank, level)
}

#[napi]
pub fn bot_ai_gear_combat_readiness(
    level: f64,
    role: String,
    class_id: Option<f64>,
    interim_role: String,
    equipped: Vec<BotAiGearItemIn>,
) -> BotAiGearCombatReadinessOut {
    let eq: Vec<GearItem> = equipped.iter().map(|i| i.to_core()).collect();
    let r = gear_planner::compute_combat_readiness(level, &role, class_id, &interim_role, &eq);
    BotAiGearCombatReadinessOut {
        role: r.role,
        has_weapon: r.has_weapon,
        armor_count: r.armor_count,
        weapon_rank: r.weapon_rank,
        armor_rank: r.armor_rank,
        effective_level: r.effective_level,
    }
}

#[napi]
pub fn bot_ai_gear_party_need_assessment(
    is_raid: bool,
    readiness: BotAiGearCombatReadinessIn,
    target_level: f64,
) -> BotAiGearPartyNeedOut {
    let core = readiness.to_core();
    let (need, reason) = gear_planner::party_need_assessment(is_raid, &core, target_level);
    BotAiGearPartyNeedOut {
        need: need.to_string(),
        reason: reason.to_string(),
    }
}

#[napi]
pub fn bot_ai_gear_source_effort(
    expected_yield: f64,
    is_raid: bool,
    raid_roster_size: f64,
    estimate: Option<BotAiGearRaidEstimateIn>,
    solo_safe: bool,
) -> f64 {
    let est = estimate.map(|e| RaidEstimateInput {
        success_chance: e.success_chance.unwrap_or(0.1),
        preparation_seconds: e.preparation_seconds.unwrap_or(0.0),
        fight_seconds: e.fight_seconds.unwrap_or(1.0),
        recovery_seconds: e.recovery_seconds.unwrap_or(0.0),
    });
    gear_planner::source_effort(expected_yield, is_raid, raid_roster_size, est, solo_safe)
}

#[napi]
pub fn bot_ai_gear_source_floors_below(gap: Option<f64>, min_level_gap: f64) -> u32 {
    gear_planner::source_floors_below(gap, min_level_gap)
}

#[napi]
pub fn bot_ai_gear_equip_upgrades(
    entries: Vec<BotAiGearEquipEntryIn>,
    level: f64,
    role: String,
    class_id: Option<f64>,
    state_has_two_handed_weapon: bool,
) -> Vec<BotAiGearEquipEntryOut> {
    let core_entries: Vec<EquipEntryInput> = entries
        .iter()
        .map(|e| EquipEntryInput {
            item: e.item.to_core(),
            amount: e.amount.unwrap_or(0.0),
            entry_slot: e.entry_slot.unwrap_or(0),
            equipped: e.equipped.unwrap_or(false),
            explicit_slots: e.explicit_slots.clone(),
            is_starter: e.is_starter.unwrap_or(false),
        })
        .collect();
    gear_planner::equip_upgrades_plan(
        &core_entries,
        level,
        &role,
        class_id,
        state_has_two_handed_weapon,
    )
    .into_iter()
    .map(|r| BotAiGearEquipEntryOut {
        entry_index: r.entry_index as u32,
        self_id: r.self_id,
        equipped: r.equipped,
        equipped_count: r.equipped_count,
        equipped_slots: r.equipped_slots,
        slot: r.slot,
        touched: r.touched,
    })
    .collect()
}

#[napi]
pub fn bot_ai_gear_shortlist_indices(
    candidates: Vec<BotAiGearShortlistIn>,
    by_recipe_id: bool,
    shortlist_offset: f64,
) -> Vec<u32> {
    let core: Vec<ShortlistCandidateInput> = candidates
        .iter()
        .map(|c| ShortlistCandidateInput {
            index: c.index as usize,
            self_id: c.self_id,
            slot: c.slot,
            price: c.price,
        })
        .collect();
    gear_planner::shortlist_candidate_indices(&core, by_recipe_id, shortlist_offset)
        .into_iter()
        .map(|i| i as u32)
        .collect()
}

#[napi]
pub fn bot_ai_gear_opportunity_score(
    item_score_val: f64,
    current_slot_score_val: f64,
    slot_priority_val: f64,
    price: f64,
    effort: f64,
    has_recipe: bool,
) -> f64 {
    gear_planner::opportunity_score(
        item_score_val,
        current_slot_score_val,
        slot_priority_val,
        price,
        effort,
        has_recipe,
    )
}

#[napi]
pub fn bot_ai_gear_pick_preferred_candidate(
    entries: Vec<BotAiGearEvaluatedIn>,
    live_availability: bool,
    character_id: f64,
) -> Option<u32> {
    let core: Vec<EvaluatedCandidateInput> = entries
        .into_iter()
        .map(|e| EvaluatedCandidateInput {
            index: e.index as usize,
            self_id: e.self_id,
            slot: e.slot,
            price: e.price,
            effort: e.effort,
            score: e.score,
        })
        .collect();
    gear_planner::pick_preferred_candidate(core, live_availability, character_id)
        .map(|i| i as u32)
}

#[napi]
pub fn bot_ai_gear_choose_bridge_index(
    candidates: Vec<BotAiGearBridgeCandidateIn>,
    spendable: f64,
    bridge_rank: u32,
    keep_id: f64,
) -> Option<u32> {
    let core: Vec<BridgeCandidateInput> = candidates
        .into_iter()
        .map(|c| BridgeCandidateInput {
            index: c.index as usize,
            self_id: c.self_id,
            rank: c.rank.unwrap_or_else(|| "none".to_string()),
            cost: c.cost,
            score: c.score,
        })
        .collect();
    gear_planner::choose_bridge_index(&core, spendable, bridge_rank as usize, keep_id)
        .map(|i| i as u32)
}

#[napi]
pub fn bot_ai_gear_static_npc_upgrade(
    slots: Vec<BotAiGearNpcSlotStateIn>,
    level: f64,
    target_rank: String,
    spendable: f64,
    required_dual: bool,
    has_dual_bridge: bool,
    dual_bridge_funded: bool,
    has_upgraded_weapon: bool,
) -> BotAiGearNpcDecisionOut {
    let core_slots: Vec<NpcSlotStateInput> = slots
        .into_iter()
        .map(|s| NpcSlotStateInput {
            slot: s.slot,
            has_current: s.has_current,
            current_rank: s.current_rank.unwrap_or_else(|| "none".to_string()),
            current_score: s.current_score,
            baseline_armor_score: s.baseline_armor_score,
            candidates: s
                .candidates
                .into_iter()
                .map(|c| NpcSlotCandidateInput {
                    candidate_index: c.candidate_index as usize,
                    slot: c.slot,
                    price: c.price,
                    item_score: c.item_score,
                })
                .collect(),
        })
        .collect();
    match gear_planner::static_npc_upgrade_decision(
        &core_slots,
        level,
        &target_rank,
        spendable,
        required_dual,
        has_dual_bridge,
        dual_bridge_funded,
        has_upgraded_weapon,
    ) {
        StaticNpcDecision::Candidate {
            slot,
            candidate_index,
            reason,
        } => BotAiGearNpcDecisionOut {
            kind: "candidate".to_string(),
            slot: Some(slot),
            candidate_index: Some(candidate_index as u32),
            reason: Some(reason.to_string()),
        },
        StaticNpcDecision::DualBridge => BotAiGearNpcDecisionOut {
            kind: "dual_bridge".to_string(),
            slot: None,
            candidate_index: None,
            reason: None,
        },
        StaticNpcDecision::None => BotAiGearNpcDecisionOut {
            kind: "none".to_string(),
            slot: None,
            candidate_index: None,
            reason: None,
        },
    }
}

#[napi]
pub fn bot_ai_gear_within_expected_kill_limit(
    strategy: String,
    expected_effort: Option<f64>,
    expected_kills: Option<f64>,
    persisted_limit: Option<f64>,
    max_expected_kills: Option<f64>,
) -> bool {
    gear_planner::within_expected_kill_limit(
        &strategy,
        expected_effort,
        expected_kills,
        persisted_limit,
        max_expected_kills,
    )
}

#[napi]
pub fn bot_ai_gear_recovery_wake(
    level: f64,
    equipped: Vec<BotAiGearItemIn>,
    in_party: bool,
) -> Vec<i32> {
    let eq: Vec<GearItem> = equipped.iter().map(|i| i.to_core()).collect();
    let w = gear_planner::recovery_wake(level, &eq, in_party);
    vec![w[0], w[1], w[2]]
}

#[napi]
pub fn bot_ai_gear_equipment_target_fulfilled(
    target_self_id: f64,
    combine_result_id: Option<f64>,
    target_slot: i32,
    equipped: bool,
    equipped_slots: Vec<i32>,
) -> bool {
    gear_planner::equipment_target_fulfilled(
        target_self_id,
        combine_result_id,
        target_slot,
        equipped,
        &equipped_slots,
    )
}

#[napi]
pub fn bot_ai_gear_is_clan_owned_plan(clan_id: Option<f64>, goal_key: Option<String>) -> bool {
    gear_planner::is_clan_owned_plan(clan_id.unwrap_or(0.0), goal_key.as_deref().unwrap_or(""))
}

#[napi]
pub fn bot_ai_gear_direct_plan_failure(
    plan: BotAiGearPlanSummaryIn,
    is_raid_eligible_npc: bool,
    current_counter: BotAiGearTargetProgressIo,
    timestamp: f64,
) -> Option<BotAiGearPlanFailureOut> {
    gear_planner::direct_plan_failure(
        &plan.to_core(),
        is_raid_eligible_npc,
        &current_counter.to_core(),
        timestamp,
    )
    .as_ref()
    .map(BotAiGearPlanFailureOut::from_core)
}

#[napi]
pub fn bot_ai_gear_party_route_failure(
    plan: BotAiGearPlanSummaryIn,
    request_status: Option<String>,
    request_attempts: f64,
    request_target_id: f64,
    request_npc_id: f64,
    timestamp: f64,
) -> Option<BotAiGearPlanFailureOut> {
    gear_planner::party_route_failure(
        &plan.to_core(),
        request_status.as_deref(),
        request_attempts,
        request_target_id,
        request_npc_id,
        timestamp,
    )
    .as_ref()
    .map(BotAiGearPlanFailureOut::from_core)
}

#[napi]
pub fn bot_ai_gear_craft_plan_failure(
    plan: BotAiGearPlanSummaryIn,
    kills: f64,
    current_amounts: Vec<BotAiGearAmountEntryIn>,
) -> Option<BotAiGearPlanFailureOut> {
    let map: HashMap<String, f64> = current_amounts
        .into_iter()
        .map(|e| (e.id, e.amount))
        .collect();
    gear_planner::craft_plan_failure(&plan.to_core(), kills, &map)
        .as_ref()
        .map(BotAiGearPlanFailureOut::from_core)
}

#[napi]
pub fn bot_ai_gear_leveling_recovery(
    plan: Option<BotAiGearPlanSummaryIn>,
    level: f64,
    exp: f64,
    acquisition_level: f64,
    exp_lost: f64,
    penalty_applied_at: f64,
    exp_before_death: f64,
    has_active_backoff: bool,
    death_pressure_reason: Option<String>,
    timestamp: f64,
) -> Option<BotAiGearLevelingRecoveryIo> {
    let p = plan.as_ref().map(|x| x.to_core());
    gear_planner::leveling_recovery_for(
        p.as_ref(),
        level,
        exp,
        acquisition_level,
        exp_lost,
        penalty_applied_at,
        exp_before_death,
        has_active_backoff,
        death_pressure_reason.as_deref(),
        timestamp,
    )
    .as_ref()
    .map(BotAiGearLevelingRecoveryIo::from_core)
}

#[napi]
pub fn bot_ai_gear_is_plan_source_eligible(
    plan: BotAiGearPlanSummaryIn,
    npc_eligible: bool,
    is_raid_boss: bool,
) -> bool {
    gear_planner::is_plan_source_eligible(&plan.to_core(), npc_eligible, is_raid_boss)
}

#[napi]
pub fn bot_ai_gear_replan_context(input: BotAiGearReplanContextIn) -> Result<BotAiGearReplanContextOut> {
    if input.wake.len() != 3 {
        return Err(Error::from_reason("wake must have 3 elements"));
    }
    let wake = [input.wake[0], input.wake[1], input.wake[2]];
    let prev = input.previous_plan.as_ref().map(|p| p.to_core());
    let lr = gear_planner::leveling_recovery_for(
        prev.as_ref(),
        input.current_level,
        input.exp,
        input.acquisition_level,
        input.exp_lost,
        input.penalty_applied_at,
        input.exp_before_death,
        input.has_active_backoff,
        input.death_pressure_reason.as_deref(),
        input.timestamp,
    );
    let df = prev.as_ref().and_then(|p| {
        input.current_counter.as_ref().and_then(|c| {
            gear_planner::direct_plan_failure(
                p,
                input.is_raid_eligible_npc,
                &c.to_core(),
                input.timestamp,
            )
        })
    });
    let pf = prev.as_ref().and_then(|p| {
        gear_planner::party_route_failure(
            p,
            input.request_status.as_deref(),
            input.request_attempts.unwrap_or(0.0),
            input.request_target_id.unwrap_or(0.0),
            input.request_npc_id.unwrap_or(0.0),
            input.timestamp,
        )
    });
    let cf = prev.as_ref().and_then(|p| {
        let amt_map: HashMap<String, f64> = input
            .craft_amounts
            .as_ref()
            .map(|v| v.iter().map(|e| (e.id.clone(), e.amount)).collect())
            .unwrap_or_default();
        gear_planner::craft_plan_failure(p, input.kills, &amt_map)
    });

    let res = gear_planner::build_replan_context(ReplanInputs {
        previous_plan: prev.as_ref(),
        current_grade: &input.current_grade,
        current_level: input.current_level,
        current_rate_signature: &input.current_rate_signature,
        wake,
        target_supported: input.target_supported,
        acquisition_allowed: input.acquisition_allowed,
        source_allowed: input.source_allowed,
        source_viable: input.source_viable,
        leveling_recovery: lr,
        direct_failure: df,
        party_failure: pf,
        craft_failure: cf,
        gear_mark_keys: &input.gear_mark_keys,
        timestamp: input.timestamp,
    });

    Ok(BotAiGearReplanContextOut {
        leveling_recovery: res
            .leveling_recovery
            .as_ref()
            .map(BotAiGearLevelingRecoveryIo::from_core),
        plan_current: res.plan_current,
        route_current: res.route_current,
        invalid_source_reason: res.invalid_source_reason,
        invalid_source_npc_id: res.invalid_source_npc_id,
        failure: res
            .failure
            .as_ref()
            .map(BotAiGearPlanFailureOut::from_core),
        recovery_targets: res
            .recovery_targets
            .iter()
            .map(BotAiGearRecoveryEntryIo::from_core)
            .collect(),
        excluded_target_ids: res.excluded_target_ids,
        excluded_material_ids: res.excluded_material_ids,
        force_market_target_id: res.force_market_target_id,
    })
}

#[napi]
pub fn bot_ai_gear_finalize_metadata(input: BotAiGearFinalizeIn) -> Result<BotAiGearFinalizeOut> {
    if input.wake.len() != 3 {
        return Err(Error::from_reason("wake must have 3 elements"));
    }
    let wake = [input.wake[0], input.wake[1], input.wake[2]];
    let prev = input.previous_plan.as_ref().map(|p| p.to_core());
    let raw = input.raw_plan.to_core();
    let ctx_rec: Vec<RecoveryEntry> = input
        .context_recovery_targets
        .iter()
        .map(|e| e.to_core())
        .collect();
    let cur_cnt = input.current_counter.as_ref().map(|c| c.to_core());
    let craft_map: Option<HashMap<String, f64>> = input
        .craft_amounts
        .map(|v| v.into_iter().map(|e| (e.id, e.amount)).collect());

    let out = gear_planner::compute_finalize_metadata(
        prev.as_ref(),
        &raw,
        &ctx_rec,
        input.has_leveling_recovery,
        input.clan_locked,
        input.allow_clan_replan,
        input.level,
        input.exp,
        wake,
        cur_cnt.as_ref(),
        craft_map.as_ref(),
        input.kills,
        input.stall_budget,
        input.timestamp,
    );

    Ok(BotAiGearFinalizeOut {
        use_leveling_recovery: out.use_leveling_recovery,
        keep_previous_clan_lock: out.keep_previous_clan_lock,
        grade: out.grade,
        update_craft_progress: out.update_craft_progress,
        update_stall: out.update_stall,
        stall_kills: out.stall_kills,
        keep_clan_goal: out.keep_clan_goal,
        started_at: out.started_at,
        planned_for_level: out.planned_for_level,
        baseline_level: out.baseline_level,
        baseline_exp: out.baseline_exp,
        recovery_targets: out
            .recovery_targets
            .iter()
            .map(BotAiGearRecoveryEntryIo::from_core)
            .collect(),
        target_progress: out
            .target_progress
            .as_ref()
            .map(BotAiGearTargetProgressIo::from_core),
    })
}

#[napi]
pub fn bot_ai_gear_should_finish_previous_plan(
    prev_grade: Option<String>,
    prev_strategy: Option<String>,
    refreshed_grade: Option<String>,
    refreshed_status: Option<String>,
    missing_counts: Vec<f64>,
    total_amounts: Vec<f64>,
) -> bool {
    gear_planner::should_finish_previous_plan(
        prev_grade.as_deref(),
        prev_strategy.as_deref(),
        refreshed_grade.as_deref(),
        refreshed_status.as_deref(),
        &missing_counts,
        &total_amounts,
    )
}

#[napi]
pub fn bot_ai_gear_score_spot(
    spot_id: Option<String>,
    plan_status: Option<String>,
    plan_spot_id: Option<String>,
) -> i32 {
    gear_planner::score_spot(
        spot_id.as_deref().unwrap_or(""),
        plan_status.as_deref().unwrap_or(""),
        plan_spot_id.as_deref().unwrap_or(""),
    )
}

#[napi]
pub fn bot_ai_gear_same_objective(
    left_target_id: Option<f64>,
    left_spot_id: Option<String>,
    right_target_id: Option<f64>,
    right_spot_id: Option<String>,
) -> bool {
    gear_planner::same_objective(
        left_target_id.unwrap_or(0.0),
        left_spot_id.as_deref().unwrap_or(""),
        right_target_id.unwrap_or(0.0),
        right_spot_id.as_deref().unwrap_or(""),
    )
}

#[napi(object)]
pub struct BotAiGearPreferredRecipeIn {
    pub index: u32,
    pub recipe_id: f64,
    pub product_id: f64,
    pub provider_rank: i32,
    pub success_rate: f64,
    pub needs_excluded_material: bool,
}

#[napi(object)]
pub struct BotAiGearPreferredItemIn {
    pub index: u32,
    pub item: BotAiGearItemIn,
    pub slot: i32,
    pub priority: i32,
    pub market_only: bool,
    pub has_source: bool,
    pub has_market_offer: bool,
    pub missing_paired_slot: i32,
    pub has_equipped_wish_slot: bool,
}

#[napi(object)]
pub struct BotAiGearPreferredFilterIn {
    pub recipes: Vec<BotAiGearPreferredRecipeIn>,
    pub items: Vec<BotAiGearPreferredItemIn>,
    pub owned_items: Vec<BotAiGearItemIn>,
    pub owned_amounts: Vec<BotAiGearAmountEntryIn>,
    pub level: f64,
    pub role: String,
    pub class_id: Option<f64>,
    pub acquisition_rank: String,
    pub required_rank: String,
    pub wish_target_id: Option<f64>,
    pub wish_slot: Option<i32>,
    pub recipe_id: Option<f64>,
    pub clan_crafting: bool,
    pub closes_c: bool,
    pub missing_dual_sword: bool,
    pub has_two_handed: bool,
    pub excluded_target_ids: Vec<f64>,
}

#[napi(object)]
pub struct BotAiGearPreferredCandidateOut {
    pub item_index: u32,
    pub slot: i32,
    pub recipe_index: Option<u32>,
}

#[napi(object)]
pub struct BotAiGearRetargetOut {
    pub blocked: bool,
    pub expected_kills: f64,
    pub expected_effort: f64,
    pub target_progress: Option<BotAiGearTargetProgressIo>,
}

#[napi]
pub fn bot_ai_gear_filter_preferred_candidates(
    input: BotAiGearPreferredFilterIn,
) -> Vec<BotAiGearPreferredCandidateOut> {
    let recipes: Vec<PreferredRecipeIn> = input
        .recipes
        .iter()
        .map(|r| PreferredRecipeIn {
            index: r.index as usize,
            recipe_id: r.recipe_id,
            product_id: r.product_id,
            provider_rank: r.provider_rank,
            success_rate: r.success_rate,
            needs_excluded_material: r.needs_excluded_material,
        })
        .collect();
    let items: Vec<PreferredItemIn> = input
        .items
        .iter()
        .map(|it| PreferredItemIn {
            index: it.index as usize,
            item: it.item.to_core(),
            slot: it.slot,
            priority: it.priority,
            market_only: it.market_only,
            has_source: it.has_source,
            has_market_offer: it.has_market_offer,
            missing_paired_slot: it.missing_paired_slot,
            has_equipped_wish_slot: it.has_equipped_wish_slot,
        })
        .collect();
    let owned: Vec<GearItem> = input.owned_items.iter().map(|i| i.to_core()).collect();
    let owned_amts: Vec<(f64, f64)> = input
        .owned_amounts
        .iter()
        .filter_map(|e| e.id.parse::<f64>().ok().map(|id| (id, e.amount)))
        .collect();
    gear_planner::filter_preferred_candidates(
        &recipes,
        &items,
        &owned,
        &owned_amts,
        input.level,
        &input.role,
        input.class_id,
        &input.acquisition_rank,
        &input.required_rank,
        input.wish_target_id,
        input.wish_slot,
        input.recipe_id,
        input.clan_crafting,
        input.closes_c,
        input.missing_dual_sword,
        input.has_two_handed,
        &input.excluded_target_ids,
    )
    .into_iter()
    .map(|c| BotAiGearPreferredCandidateOut {
        item_index: c.item_index as u32,
        slot: c.slot,
        recipe_index: c.recipe_index.map(|i| i as u32),
    })
    .collect()
}

#[napi]
pub fn bot_ai_gear_retarget_plan(
    strategy: String,
    expected_kills_limit: Option<f64>,
    prev_target_progress: Option<BotAiGearTargetProgressIo>,
    source_npc_id: f64,
    source_expected_yield: f64,
    source_effort_val: f64,
    current_counter: BotAiGearTargetProgressIo,
) -> BotAiGearRetargetOut {
    let prev = prev_target_progress.as_ref().map(|p| p.to_core());
    let cur = current_counter.to_core();
    let res = gear_planner::retarget_plan_decision(
        &strategy,
        expected_kills_limit,
        prev.as_ref(),
        source_npc_id,
        source_expected_yield,
        source_effort_val,
        &cur,
    );
    BotAiGearRetargetOut {
        blocked: res.blocked,
        expected_kills: res.expected_kills,
        expected_effort: res.expected_effort,
        target_progress: res
            .target_progress
            .as_ref()
            .map(BotAiGearTargetProgressIo::from_core),
    }
}

#[napi(object)]
pub struct BotAiGearAbandonOut {
    pub changed: bool,
    pub grade: String,
    pub recovery_targets: Vec<BotAiGearRecoveryEntryIo>,
}

#[napi]
pub fn bot_ai_gear_abandon_acquisition(
    plan: Option<BotAiGearPlanSummaryIn>,
    material_ids: Vec<f64>,
    item_id: f64,
    level: f64,
    wake: Vec<i32>,
    reason: String,
    timestamp: f64,
) -> Result<BotAiGearAbandonOut> {
    if wake.len() != 3 {
        return Err(Error::from_reason("wake must have 3 elements"));
    }
    let p = plan.as_ref().map(|x| x.to_core());
    let res = gear_planner::abandon_acquisition_plan(
        p.as_ref(),
        &material_ids,
        item_id,
        level,
        [wake[0], wake[1], wake[2]],
        &reason,
        timestamp,
    );
    Ok(BotAiGearAbandonOut {
        changed: res.changed,
        grade: res.grade,
        recovery_targets: res
            .recovery_targets
            .iter()
            .map(BotAiGearRecoveryEntryIo::from_core)
            .collect(),
    })
}

#[napi]
pub fn bot_ai_gear_clan_goal_plan_locked(
    plan: Option<BotAiGearPlanSummaryIn>,
    acquisition_allowed: bool,
    has_leveling_recovery: bool,
    target_fulfilled: bool,
    component_acquired: bool,
    source_viable: bool,
) -> bool {
    let p = plan.as_ref().map(|x| x.to_core());
    gear_planner::clan_goal_plan_locked(
        p.as_ref(),
        acquisition_allowed,
        has_leveling_recovery,
        target_fulfilled,
        component_acquired,
        source_viable,
    )
}

#[napi]
pub fn bot_ai_gear_clan_plan_kept_against(
    held_plan: Option<BotAiGearPlanSummaryIn>,
    incoming_goal_key: Option<String>,
    incoming_weapon_bridge: bool,
    bag_has_weapon: bool,
    bag_target_fulfilled: bool,
    held_locked: bool,
) -> bool {
    let p = held_plan.as_ref().map(|x| x.to_core());
    gear_planner::clan_plan_kept_against(
        p.as_ref(),
        incoming_goal_key.as_deref(),
        incoming_weapon_bridge,
        bag_has_weapon,
        bag_target_fulfilled,
        held_locked,
    )
}

#[napi]
pub fn bot_ai_gear_decide_no_grade_strategy(
    has_target: bool,
    has_source: bool,
    has_offer: bool,
    market_effort_val: f64,
    direct_effort_val: f64,
) -> String {
    gear_planner::decide_no_grade_strategy(
        has_target,
        has_source,
        has_offer,
        market_effort_val,
        direct_effort_val,
    )
    .to_string()
}

#[napi]
pub fn bot_ai_gear_decide_raw_plan_strategy(
    input: BotAiGearRawStrategyIn,
) -> BotAiGearRawStrategyOut {
    let pairs: Vec<(usize, f64)> = input
        .missing_indices
        .iter()
        .zip(input.missing_efforts.iter())
        .map(|(&idx, &eff)| (idx as usize, eff))
        .collect();
    let d = gear_planner::decide_raw_plan_strategy(
        &input.target_rank,
        input.has_recipe,
        input.has_direct,
        input.direct_yield,
        input.direct_effort,
        input.direct_solo_safe,
        input.direct_is_raid,
        input.clan_crafting,
        input.has_offer,
        input.offer_price,
        input.offer_effort,
        input.spendable_upper_bound,
        &pairs,
        input.has_key_missing,
        input.has_ready_craft_component,
    );
    BotAiGearRawStrategyOut {
        strategy: d.strategy.to_string(),
        status: d.status.to_string(),
        buy: d.buy,
        ready_to_craft: d.ready_to_craft,
        component_ready: d.component_ready,
        expected_kills: d.expected_kills,
        expected_effort: d.expected_effort,
        next_material_index: d.next_material_index.map(|i| i as u32),
    }
}
