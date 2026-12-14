//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_party_core::party_loot_pvp`.

use l2_bot_party_core::party_loot_pvp::{
    self, OwnedItemScoreEntry, PartyLootCandidate, PartyLootDropAction, PartyLootScoreInput,
    PvpAllowedMember, PvpApplyHitInput, PvpEnemyEntry, PvpFinalizeFighterIn, PvpFinalizeInput,
    PvpIncidentIn, PvpOwnSideMember, PvpSideView, PvpTurnFighter, PvpTurnOutcome,
    RoundLootExistingAddRow, RoundLootIncomingAddItem, RoundLootInstanceIn, RoundLootKeepDrop,
    RoundLootRemoveItemIn, RoundLootRemoveRowIn, SevenSignsCandidateRow, SevenSignsForecastInput,
    SevenSignsFormationMember, SevenSignsHuntRow, SevenSignsMeasuredSample,
    SevenSignsOwnerRefill, SevenSignsPullTrial, SevenSignsShotIn, SevenSignsSummaryRow,
    StateInventoryEntry, SurvivalFloorEvalInput, VisibleLook, COLD_PVP_CLEAR_GAP,
    COLD_PVP_FLAG_MS, COLD_PVP_MAX_ACTIONS, COLD_PVP_MAX_DURATION_MS, COLD_PVP_RECOVERY_MS,
    FIRST_WEIGHT_STEP, SOLO_BAG_SLOTS,
};
use napi_derive::napi;

// ============================================================================
// 1. RoundLoot N-API exports (`bot_round_loot_*`)
// ============================================================================

#[napi(object)]
pub struct JsRoundLootKeepDropIn {
    pub self_id: f64,
    pub stackable: bool,
    pub amount: f64,
    pub mass: f64,
    pub initially_held: bool,
}

#[napi(object)]
pub struct JsRoundLootKeepOut {
    pub kept_indices: Vec<u32>,
    pub refused: u32,
}

#[napi]
pub fn bot_round_loot_keep(
    initial_slots: f64,
    initial_load: f64,
    limit: f64,
    max_load: f64,
    drops: Vec<JsRoundLootKeepDropIn>,
) -> JsRoundLootKeepOut {
    let core_drops: Vec<RoundLootKeepDrop> = drops
        .into_iter()
        .map(|d| RoundLootKeepDrop {
            self_id: d.self_id,
            stackable: d.stackable,
            amount: d.amount,
            mass: d.mass,
            initially_held: d.initially_held,
        })
        .collect();
    let res = party_loot_pvp::round_loot_keep(initial_slots, initial_load, limit, max_load, &core_drops);
    JsRoundLootKeepOut {
        kept_indices: res.kept_indices,
        refused: res.refused,
    }
}

#[napi(object)]
pub struct JsRoundLootExistingAddRowIn {
    pub key: String,
    pub amount: f64,
    pub starter_mob_loot_amount: f64,
    pub kind: String,
    pub rank: String,
    pub slot: f64,
    pub name: String,
}

#[napi(object)]
pub struct JsRoundLootIncomingAddItemIn {
    pub key: String,
    pub self_id: f64,
    pub amount: f64,
    pub source_mob_level: f64,
    pub kind: String,
    pub fallback_kind: Option<String>,
    pub rank: String,
    pub fallback_rank: Option<String>,
    pub stackable: bool,
    pub slot: f64,
    pub name: String,
    pub fallback_name: Option<String>,
    pub orig_index: u32,
}

#[napi(object)]
pub struct JsRoundLootAddPlanOut {
    pub key: String,
    pub item_index: u32,
    pub amount: f64,
    pub starter_mob_loot_amount: f64,
    pub kind: String,
    pub rank: String,
    pub stackable: bool,
    pub slot: f64,
    pub name: String,
}

#[napi]
pub fn bot_round_loot_add_plan(
    existing: Vec<JsRoundLootExistingAddRowIn>,
    items: Vec<JsRoundLootIncomingAddItemIn>,
) -> Vec<JsRoundLootAddPlanOut> {
    let core_existing: Vec<RoundLootExistingAddRow> = existing
        .into_iter()
        .map(|r| RoundLootExistingAddRow {
            key: r.key,
            amount: r.amount,
            starter_mob_loot_amount: r.starter_mob_loot_amount,
            kind: r.kind,
            rank: r.rank,
            slot: r.slot,
            name: r.name,
        })
        .collect();
    let core_items: Vec<RoundLootIncomingAddItem> = items
        .into_iter()
        .map(|i| RoundLootIncomingAddItem {
            key: i.key,
            self_id: i.self_id,
            amount: i.amount,
            source_mob_level: i.source_mob_level,
            kind: i.kind,
            fallback_kind: i.fallback_kind.unwrap_or_default(),
            rank: i.rank,
            fallback_rank: i.fallback_rank.unwrap_or_default(),
            stackable: i.stackable,
            slot: i.slot,
            name: i.name,
            fallback_name: i.fallback_name.unwrap_or_default(),
            orig_index: i.orig_index,
        })
        .collect();
    party_loot_pvp::round_loot_add_plan(&core_existing, &core_items)
        .into_iter()
        .map(|p| JsRoundLootAddPlanOut {
            key: p.key,
            item_index: p.item_index,
            amount: p.amount,
            starter_mob_loot_amount: p.starter_mob_loot_amount,
            kind: p.kind,
            rank: p.rank,
            stackable: p.stackable,
            slot: p.slot,
            name: p.name,
        })
        .collect()
}

#[napi(object)]
pub struct JsRoundLootInstanceIn {
    pub id: f64,
    pub equipped: bool,
    pub enchant: f64,
}

#[napi(object)]
pub struct JsRoundLootRemoveRowIn {
    pub key: String,
    pub amount: f64,
    pub equipped_count: f64,
    pub instances: Vec<JsRoundLootInstanceIn>,
}

#[napi(object)]
pub struct JsRoundLootRemoveItemIn {
    pub key: String,
    pub count: f64,
    pub enchant: f64,
    pub object_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsRoundLootRemoveUpdateOut {
    pub key: String,
    pub amount: f64,
    pub kept_instance_indices: Option<Vec<u32>>,
}

#[napi]
pub fn bot_round_loot_remove_from(
    existing: Vec<JsRoundLootRemoveRowIn>,
    items: Vec<JsRoundLootRemoveItemIn>,
) -> Vec<JsRoundLootRemoveUpdateOut> {
    let core_existing: Vec<RoundLootRemoveRowIn> = existing
        .into_iter()
        .map(|r| RoundLootRemoveRowIn {
            key: r.key,
            amount: r.amount,
            equipped_count: r.equipped_count,
            instances: r
                .instances
                .into_iter()
                .map(|inst| RoundLootInstanceIn {
                    id: inst.id,
                    equipped: inst.equipped,
                    enchant: inst.enchant,
                })
                .collect(),
        })
        .collect();
    let core_items: Vec<RoundLootRemoveItemIn> = items
        .into_iter()
        .map(|i| RoundLootRemoveItemIn {
            key: i.key,
            count: i.count,
            enchant: i.enchant,
            object_ids: i.object_ids,
        })
        .collect();
    party_loot_pvp::round_loot_remove_from(&core_existing, &core_items)
        .into_iter()
        .map(|u| JsRoundLootRemoveUpdateOut {
            key: u.key,
            amount: u.amount,
            kept_instance_indices: u.kept_instance_indices,
        })
        .collect()
}

// ============================================================================
// 2. SurvivalFloor N-API exports (`bot_survival_floor_*`)
// ============================================================================

#[napi(object)]
pub struct JsSurvivalFloorConstants {
    pub first_weight_step: f64,
    pub solo_bag_slots: u32,
}

#[napi]
pub fn bot_survival_floor_constants() -> JsSurvivalFloorConstants {
    JsSurvivalFloorConstants {
        first_weight_step: FIRST_WEIGHT_STEP,
        solo_bag_slots: SOLO_BAG_SLOTS,
    }
}

#[napi]
pub fn bot_survival_floor_weight_penalty(load: f64, max_load: f64) -> u32 {
    party_loot_pvp::weight_penalty_grade(load, max_load)
}

#[napi]
pub fn bot_survival_floor_load_limit(max_load: f64) -> f64 {
    party_loot_pvp::load_limit(max_load)
}

#[napi(object)]
pub struct JsSurvivalFloorEvalIn {
    pub dead: bool,
    pub hp: f64,
    pub mp: f64,
    pub mana_required: bool,
    pub cast_costs: Vec<f64>,
    pub slots: f64,
    pub slot_limit: f64,
    pub load: f64,
    pub max_load: f64,
}

#[napi(object)]
pub struct JsSurvivalFloorOut {
    pub reason: String,
    pub action: String,
    pub slots: Option<f64>,
    pub limit: Option<f64>,
    pub load: Option<f64>,
    pub max_load: Option<f64>,
    pub weight_penalty: Option<u32>,
}

#[napi]
pub fn bot_survival_floor_evaluate(input: JsSurvivalFloorEvalIn) -> Option<JsSurvivalFloorOut> {
    let core_in = SurvivalFloorEvalInput {
        dead: input.dead,
        hp: input.hp,
        mp: input.mp,
        mana_required: input.mana_required,
        cast_costs: input.cast_costs,
        slots: input.slots,
        slot_limit: input.slot_limit,
        load: input.load,
        max_load: input.max_load,
    };
    party_loot_pvp::survival_floor_evaluate(&core_in).map(|r| JsSurvivalFloorOut {
        reason: r.reason.to_string(),
        action: r.action.to_string(),
        slots: r.slots,
        limit: r.limit,
        load: r.load,
        max_load: r.max_load,
        weight_penalty: r.weight_penalty,
    })
}

#[napi(object)]
pub struct JsStateInventoryEntryIn {
    pub amount: f64,
    pub stackable_false: bool,
    pub instances_len: Option<f64>,
    pub mass: f64,
}

#[napi(object)]
pub struct JsStateInventoryOut {
    pub slots: f64,
    pub load: f64,
}

#[napi]
pub fn bot_survival_floor_state_inventory(
    entries: Vec<JsStateInventoryEntryIn>,
) -> JsStateInventoryOut {
    let core_entries: Vec<StateInventoryEntry> = entries
        .into_iter()
        .map(|e| StateInventoryEntry {
            amount: e.amount,
            stackable_false: e.stackable_false,
            instances_len: e.instances_len,
            mass: e.mass,
        })
        .collect();
    let res = party_loot_pvp::state_inventory_counts(&core_entries);
    JsStateInventoryOut {
        slots: res.slots,
        load: res.load,
    }
}

#[napi(object)]
pub struct JsBagMarksOut {
    pub weight: u32,
    pub full: u32,
}

#[napi]
pub fn bot_survival_floor_bag_marks(
    slots: f64,
    load: f64,
    slot_limit: f64,
    max_load: f64,
) -> JsBagMarksOut {
    let res = party_loot_pvp::bag_marks(slots, load, slot_limit, max_load);
    JsBagMarksOut {
        weight: res.weight,
        full: res.full,
    }
}

// ============================================================================
// 3. PartyLootAllocator N-API exports (`bot_party_loot_*`)
// ============================================================================

#[napi]
pub fn bot_party_loot_slot_priority(slot: f64) -> u32 {
    party_loot_pvp::slot_priority(slot)
}

#[napi(object)]
pub struct JsOwnedScoreEntryIn {
    pub slot: f64,
    pub score: f64,
}

#[napi(object)]
pub struct JsPartyLootScoreIn {
    pub target_self_id: f64,
    pub item_self_id: f64,
    pub item_slot: f64,
    pub item_score: f64,
    pub party_gear_received: f64,
    pub owned: Vec<JsOwnedScoreEntryIn>,
}

#[napi]
pub fn bot_party_loot_recipient_score(input: JsPartyLootScoreIn) -> f64 {
    party_loot_pvp::party_loot_recipient_score(&PartyLootScoreInput {
        target_self_id: input.target_self_id,
        item_self_id: input.item_self_id,
        item_slot: input.item_slot,
        item_score: input.item_score,
        party_gear_received: input.party_gear_received,
        owned: input
            .owned
            .into_iter()
            .map(|o| OwnedItemScoreEntry {
                slot: o.slot,
                score: o.score,
            })
            .collect(),
    })
}

#[napi(object)]
pub struct JsPartyLootCandidateIn {
    pub member_index: u32,
    pub character_id: f64,
    pub score: f64,
}

#[napi(object)]
pub struct JsPartyLootDropDecisionOut {
    pub action: String,
    pub recipient_index: u32,
}

#[napi]
pub fn bot_party_loot_decide_drop(
    candidates: Vec<JsPartyLootCandidateIn>,
    source_index: u32,
    source_fits: bool,
) -> JsPartyLootDropDecisionOut {
    let core_cands: Vec<PartyLootCandidate> = candidates
        .into_iter()
        .map(|c| PartyLootCandidate {
            member_index: c.member_index,
            character_id: c.character_id,
            score: c.score,
        })
        .collect();
    let res = party_loot_pvp::party_loot_decide_drop(&core_cands, source_index, source_fits);
    let action = match res.action {
        PartyLootDropAction::Transfer => "transfer",
        PartyLootDropAction::KeepSource => "keep_source",
        PartyLootDropAction::Refuse => "refuse",
    };
    JsPartyLootDropDecisionOut {
        action: action.to_string(),
        recipient_index: res.recipient_index,
    }
}

// ============================================================================
// 4. SevenSignsHunt N-API exports (`bot_seven_signs_hunt_*`)
// ============================================================================

#[napi]
pub fn bot_seven_signs_hunt_objective_key(level: f64, default_level_range: f64) -> String {
    party_loot_pvp::seven_signs_objective_key(level, default_level_range)
}

#[napi(object)]
pub struct JsSevenSignsOwnerRefillIn {
    pub max_hp: f64,
    pub regen_hp: f64,
}

#[napi(object)]
pub struct JsSevenSignsPullTrialIn {
    pub size: f64,
    pub part: f64,
    pub fight_seconds: f64,
    pub seconds: f64,
}

#[napi(object)]
pub struct JsSevenSignsHuntRowIn {
    pub count: f64,
    pub pulls: Vec<JsSevenSignsPullTrialIn>,
    pub exp_reward: f64,
    pub adena: f64,
    pub drop_value: f64,
    pub stone_sale: f64,
    pub stones: f64,
    pub spoil_value: f64,
    pub spoil_chance: f64,
}

#[napi(object)]
pub struct JsSevenSignsShotIn {
    pub character_id: f64,
    pub per_action: f64,
    pub normal_attack_ms: f64,
}

#[napi(object)]
pub struct JsSevenSignsShotOut {
    pub character_id: f64,
    pub per_hour: f64,
}

#[napi(object)]
pub struct JsSevenSignsForecastIn {
    pub owners: Vec<JsSevenSignsOwnerRefillIn>,
    pub rows: Vec<JsSevenSignsHuntRowIn>,
    pub shots: Vec<JsSevenSignsShotIn>,
    pub tick_seconds: f64,
    pub price_exchange: f64,
    pub walk_seconds: f64,
    pub cap: Option<f64>,
    pub healer_mode: u32,
    pub rate_exp: f64,
}

#[napi(object)]
pub struct JsSevenSignsForecastOut {
    pub kills: f64,
    pub worst_pull: f64,
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub spoil: f64,
    pub stones: f64,
    pub shots: Vec<JsSevenSignsShotOut>,
}

#[napi]
pub fn bot_seven_signs_hunt_forecast(
    input: JsSevenSignsForecastIn,
) -> Option<JsSevenSignsForecastOut> {
    let core_in = SevenSignsForecastInput {
        owners: input
            .owners
            .into_iter()
            .map(|o| SevenSignsOwnerRefill {
                max_hp: o.max_hp,
                regen_hp: o.regen_hp,
            })
            .collect(),
        rows: input
            .rows
            .into_iter()
            .map(|r| SevenSignsHuntRow {
                count: r.count,
                pulls: r
                    .pulls
                    .into_iter()
                    .map(|p| SevenSignsPullTrial {
                        size: p.size,
                        part: p.part,
                        fight_seconds: p.fight_seconds,
                        seconds: p.seconds,
                    })
                    .collect(),
                exp_reward: r.exp_reward,
                adena: r.adena,
                drop_value: r.drop_value,
                stone_sale: r.stone_sale,
                stones: r.stones,
                spoil_value: r.spoil_value,
                spoil_chance: r.spoil_chance,
            })
            .collect(),
        shots: input
            .shots
            .into_iter()
            .map(|s| SevenSignsShotIn {
                character_id: s.character_id,
                per_action: s.per_action,
                normal_attack_ms: s.normal_attack_ms,
            })
            .collect(),
        tick_seconds: input.tick_seconds,
        price_exchange: input.price_exchange,
        walk_seconds: input.walk_seconds,
        cap: input.cap,
        healer_mode: input.healer_mode,
        rate_exp: input.rate_exp,
    };
    party_loot_pvp::seven_signs_forecast(&core_in).map(|out| JsSevenSignsForecastOut {
        kills: out.kills,
        worst_pull: out.worst_pull,
        exp: out.exp,
        adena: out.adena,
        loot: out.loot,
        spoil: out.spoil,
        stones: out.stones,
        shots: out
            .shots
            .into_iter()
            .map(|s| JsSevenSignsShotOut {
                character_id: s.character_id,
                per_hour: s.per_hour,
            })
            .collect(),
    })
}

#[napi(object)]
pub struct JsSevenSignsSummaryRowIn {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub spoil: f64,
    pub stones: f64,
    pub worst_pull: f64,
}

impl From<JsSevenSignsSummaryRowIn> for SevenSignsSummaryRow {
    fn from(r: JsSevenSignsSummaryRowIn) -> Self {
        Self {
            exp: r.exp,
            adena: r.adena,
            loot: r.loot,
            spoil: r.spoil,
            stones: r.stones,
            worst_pull: r.worst_pull,
        }
    }
}

#[napi]
pub fn bot_seven_signs_hunt_gain(
    candidate: JsSevenSignsSummaryRowIn,
    field: JsSevenSignsSummaryRowIn,
    price_interest: f64,
) -> f64 {
    party_loot_pvp::seven_signs_gain(&candidate.into(), &field.into(), price_interest)
}

#[napi(object)]
pub struct JsMeasuredSampleIn {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub cycle_ms: f64,
}

#[napi(object)]
pub struct JsMeasuredOut {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub spoil: f64,
}

#[napi]
pub fn bot_seven_signs_hunt_measured(
    samples: Vec<JsMeasuredSampleIn>,
    party_bonus: f64,
) -> JsMeasuredOut {
    let core_samples: Vec<SevenSignsMeasuredSample> = samples
        .into_iter()
        .map(|s| SevenSignsMeasuredSample {
            exp: s.exp,
            adena: s.adena,
            loot: s.loot,
            cycle_ms: s.cycle_ms,
        })
        .collect();
    let res = party_loot_pvp::seven_signs_measured(&core_samples, party_bonus);
    JsMeasuredOut {
        exp: res.exp,
        adena: res.adena,
        loot: res.loot,
        spoil: res.spoil,
    }
}

#[napi(object)]
pub struct JsSevenSignsCandidateIn {
    pub index: u32,
    pub is_gnosis: bool,
    pub forecast: JsSevenSignsSummaryRowIn,
}

#[napi(object)]
pub struct JsSevenSignsChooseIn {
    pub baseline: Option<JsSevenSignsSummaryRowIn>,
    pub lived: Option<JsSevenSignsSummaryRowIn>,
    pub candidates: Vec<JsSevenSignsCandidateIn>,
    pub training: bool,
    pub has_caster_support: bool,
    pub price_interest: f64,
}

#[napi]
pub fn bot_seven_signs_hunt_choose(input: JsSevenSignsChooseIn) -> Option<u32> {
    let cands: Vec<SevenSignsCandidateRow> = input
        .candidates
        .into_iter()
        .map(|c| SevenSignsCandidateRow {
            index: c.index,
            is_gnosis: c.is_gnosis,
            forecast: c.forecast.into(),
        })
        .collect();
    party_loot_pvp::seven_signs_choose(
        input.baseline.map(Into::into),
        input.lived.map(Into::into),
        &cands,
        input.training,
        input.has_caster_support,
        input.price_interest,
    )
}

#[napi(object)]
pub struct JsFormationMemberIn {
    pub is_party_caster_support: bool,
    pub is_tank: bool,
    pub is_mage: bool,
    pub is_archer: bool,
    pub is_healer: bool,
}

#[napi]
pub fn bot_seven_signs_hunt_formation_gate(
    priority: String,
    reason: String,
    members: Vec<JsFormationMemberIn>,
) -> bool {
    let core_members: Vec<SevenSignsFormationMember> = members
        .into_iter()
        .map(|m| SevenSignsFormationMember {
            is_party_caster_support: m.is_party_caster_support,
            is_tank: m.is_tank,
            is_mage: m.is_mage,
            is_archer: m.is_archer,
            is_healer: m.is_healer,
        })
        .collect();
    party_loot_pvp::seven_signs_formation_gate(&priority, &reason, &core_members)
}

// ============================================================================
// 5. ColdPvpResolver N-API exports (`bot_cold_pvp_*`)
// ============================================================================

#[napi(object)]
pub struct JsColdPvpConstants {
    pub clear_gap: f64,
    pub max_actions: u32,
    pub max_duration_ms: f64,
    pub recovery_ms: f64,
    pub flag_ms: f64,
}

#[napi]
pub fn bot_cold_pvp_constants() -> JsColdPvpConstants {
    JsColdPvpConstants {
        clear_gap: COLD_PVP_CLEAR_GAP,
        max_actions: COLD_PVP_MAX_ACTIONS,
        max_duration_ms: COLD_PVP_MAX_DURATION_MS,
        recovery_ms: COLD_PVP_RECOVERY_MS,
        flag_ms: COLD_PVP_FLAG_MS,
    }
}

#[napi(object)]
pub struct JsPvpAllowedMemberIn {
    pub phase_cold: bool,
    pub hp: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub in_peace_zone: bool,
    pub clan_id: f64,
}

#[napi]
pub fn bot_cold_pvp_allowed(
    side0: Vec<JsPvpAllowedMemberIn>,
    side1: Vec<JsPvpAllowedMemberIn>,
    war: bool,
) -> bool {
    let map_side = |side: Vec<JsPvpAllowedMemberIn>| -> Vec<PvpAllowedMember> {
        side.into_iter()
            .map(|m| PvpAllowedMember {
                phase_cold: m.phase_cold,
                hp: m.hp,
                loc_x: m.loc_x,
                loc_y: m.loc_y,
                in_peace_zone: m.in_peace_zone,
                clan_id: m.clan_id,
            })
            .collect()
    };
    party_loot_pvp::cold_pvp_allowed(&map_side(side0), &map_side(side1), war)
}

#[napi(object)]
pub struct JsVisibleLook {
    pub weapon: i32,
    pub glow: i32,
    pub body: i32,
}

#[napi(object)]
pub struct JsPvpOwnSideMemberIn {
    pub hp: f64,
    pub max_hp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub mana_dependent: bool,
    pub look: JsVisibleLook,
    pub people: f64,
}

#[napi(object)]
pub struct JsPvpSideView {
    pub look: JsVisibleLook,
    pub people: f64,
    pub strength: f64,
}

impl From<JsPvpSideView> for PvpSideView {
    fn from(v: JsPvpSideView) -> Self {
        Self {
            look: VisibleLook {
                weapon: v.look.weapon,
                glow: v.look.glow,
                body: v.look.body,
            },
            people: v.people,
            strength: v.strength,
        }
    }
}

#[napi]
pub fn bot_cold_pvp_own_side(
    members: Vec<JsPvpOwnSideMemberIn>,
    coarse: bool,
) -> JsPvpSideView {
    let core_members: Vec<PvpOwnSideMember> = members
        .into_iter()
        .map(|m| PvpOwnSideMember {
            hp: m.hp,
            max_hp: m.max_hp,
            cp: m.cp,
            max_cp: m.max_cp,
            mp: m.mp,
            max_mp: m.max_mp,
            mana_dependent: m.mana_dependent,
            look: VisibleLook {
                weapon: m.look.weapon,
                glow: m.look.glow,
                body: m.look.body,
            },
            people: m.people,
        })
        .collect();
    let res = party_loot_pvp::cold_pvp_own_side(&core_members, coarse);
    JsPvpSideView {
        look: JsVisibleLook {
            weapon: res.look.weapon,
            glow: res.look.glow,
            body: res.look.body,
        },
        people: res.people,
        strength: res.strength,
    }
}

#[napi]
pub fn bot_cold_pvp_clearly_weaker(mine: JsPvpSideView, theirs: JsPvpSideView) -> bool {
    party_loot_pvp::cold_pvp_clearly_weaker(mine.into(), theirs.into())
}

#[napi]
pub fn bot_cold_pvp_open_gate(
    resuming: bool,
    weaker: bool,
    gate_roll: f64,
    aggression: f64,
) -> Option<String> {
    party_loot_pvp::cold_pvp_open_gate(resuming, weaker, gate_roll, aggression).map(str::to_string)
}

#[napi(object)]
pub struct JsPvpBudgetOut {
    pub window_ms: f64,
    pub action_budget: u32,
}

#[napi]
pub fn bot_cold_pvp_window_budget(
    has_step: bool,
    step_until: f64,
    step_expires_at: f64,
    timestamp: f64,
    step_max_actions: Option<f64>,
) -> JsPvpBudgetOut {
    let res = party_loot_pvp::cold_pvp_window_budget(
        has_step,
        step_until,
        step_expires_at,
        timestamp,
        step_max_actions,
    );
    JsPvpBudgetOut {
        window_ms: res.window_ms,
        action_budget: res.action_budget,
    }
}

#[napi(object)]
pub struct JsPvpTurnFighterIn {
    pub id: f64,
    pub side: u32,
    pub hp: f64,
    pub max_hp: f64,
    pub ready_at: f64,
    pub caution: f64,
}

#[napi(object)]
pub struct JsPvpPickTurnIn {
    pub fighters: Vec<JsPvpTurnFighterIn>,
    pub actions: u32,
    pub action_budget: u32,
    pub window_ms: f64,
    pub timestamp: f64,
    pub has_step: bool,
    pub step_resuming: bool,
    pub step_expires_at: f64,
    pub side0_principal_id: f64,
    pub side1_principal_id: f64,
    pub mutual_war_matrix: Option<Vec<bool>>,
    pub aggression: f64,
}

#[napi(object)]
pub struct JsPvpPickTurnOut {
    pub kind: String,
    pub outcome: Option<String>,
    pub losing_side: Option<u32>,
    pub stop_time: Option<f64>,
    pub attacker_idx: Option<u32>,
    pub target_idx: Option<u32>,
    pub opponent_indices: Option<Vec<u32>>,
}

#[napi]
pub fn bot_cold_pvp_pick_turn(input: JsPvpPickTurnIn) -> JsPvpPickTurnOut {
    let fighters: Vec<PvpTurnFighter> = input
        .fighters
        .into_iter()
        .map(|f| PvpTurnFighter {
            id: f.id,
            side: f.side,
            hp: f.hp,
            max_hp: f.max_hp,
            ready_at: f.ready_at,
            caution: f.caution,
        })
        .collect();
    match party_loot_pvp::cold_pvp_pick_turn(
        &fighters,
        input.actions,
        input.action_budget,
        input.window_ms,
        input.timestamp,
        input.has_step,
        input.step_resuming,
        input.step_expires_at,
        input.side0_principal_id,
        input.side1_principal_id,
        input.mutual_war_matrix.as_deref(),
        input.aggression,
    ) {
        PvpTurnOutcome::Stop {
            outcome,
            losing_side,
            stop_time,
        } => JsPvpPickTurnOut {
            kind: "stop".to_string(),
            outcome: Some(outcome.to_string()),
            losing_side,
            stop_time,
            attacker_idx: None,
            target_idx: None,
            opponent_indices: None,
        },
        PvpTurnOutcome::Act {
            attacker_idx,
            target_idx,
            opponent_indices,
        } => JsPvpPickTurnOut {
            kind: "act".to_string(),
            outcome: None,
            losing_side: None,
            stop_time: None,
            attacker_idx: Some(attacker_idx),
            target_idx: Some(target_idx),
            opponent_indices: Some(opponent_indices),
        },
    }
}

#[napi(object)]
pub struct JsPvpApplyHitIn {
    pub timestamp: f64,
    pub time: f64,
    pub delay: f64,
    pub raw_damage: f64,
    pub has_skill: bool,
    pub target_reflect_dam: f64,
    pub attacker_bow: bool,
    pub war: bool,
    pub has_step: bool,
    pub attacker_idx: u32,
    pub attacker_side: u32,
    pub attacker_hp: f64,
    pub attacker_cp: f64,
    pub attacker_karma: f64,
    pub attacker_flagged: bool,
    pub attacker_flag_until: f64,
    pub attacker_last_victim_id: f64,
    pub attacker_last_victim_at: f64,
    pub target_idx: u32,
    pub target_id: f64,
    pub target_side: u32,
    pub target_hp: f64,
    pub target_max_hp: f64,
    pub target_cp: f64,
    pub target_karma: f64,
    pub target_flagged: bool,
    pub target_last_victim_id: f64,
    pub target_last_victim_at: f64,
    pub mutual_war: bool,
    pub target_side_other_alive: bool,
    pub attacker_side_other_alive: bool,
    pub target_rescued_id: Option<f64>,
    pub target_rescued_hp: f64,
    pub target_rescued_max_hp: f64,
    pub attacker_rescued_id: Option<f64>,
    pub attacker_rescued_hp: f64,
    pub attacker_rescued_max_hp: f64,
}

#[napi(object)]
pub struct JsPvpRecordedKillOut {
    pub killer_idx: u32,
    pub victim_idx: u32,
    pub outcome: String,
}

#[napi(object)]
pub struct JsPvpHelpEventOut {
    pub source_id: f64,
    pub target_idx: u32,
}

#[napi(object)]
pub struct JsPvpApplyHitOut {
    pub attacker_hp: f64,
    pub attacker_cp: f64,
    pub attacker_flagged: bool,
    pub attacker_flag_until: f64,
    pub attacker_last_victim_id: f64,
    pub attacker_last_victim_at: f64,
    pub target_hp: f64,
    pub target_cp: f64,
    pub recoil_incident: bool,
    pub help_events: Vec<JsPvpHelpEventOut>,
    pub kills: Vec<JsPvpRecordedKillOut>,
    pub losing_side: Option<u32>,
    pub outcome: Option<String>,
    pub time: f64,
    pub break_loop: bool,
}

#[napi]
pub fn bot_cold_pvp_apply_hit(input: JsPvpApplyHitIn) -> JsPvpApplyHitOut {
    let res = party_loot_pvp::cold_pvp_apply_hit(&PvpApplyHitInput {
        timestamp: input.timestamp,
        time: input.time,
        delay: input.delay,
        raw_damage: input.raw_damage,
        has_skill: input.has_skill,
        target_reflect_dam: input.target_reflect_dam,
        attacker_bow: input.attacker_bow,
        war: input.war,
        has_step: input.has_step,
        attacker_idx: input.attacker_idx,
        attacker_side: input.attacker_side,
        attacker_hp: input.attacker_hp,
        attacker_cp: input.attacker_cp,
        attacker_karma: input.attacker_karma,
        attacker_flagged: input.attacker_flagged,
        attacker_flag_until: input.attacker_flag_until,
        attacker_last_victim_id: input.attacker_last_victim_id,
        attacker_last_victim_at: input.attacker_last_victim_at,
        target_idx: input.target_idx,
        target_id: input.target_id,
        target_side: input.target_side,
        target_hp: input.target_hp,
        target_max_hp: input.target_max_hp,
        target_cp: input.target_cp,
        target_karma: input.target_karma,
        target_flagged: input.target_flagged,
        target_last_victim_id: input.target_last_victim_id,
        target_last_victim_at: input.target_last_victim_at,
        mutual_war: input.mutual_war,
        target_side_other_alive: input.target_side_other_alive,
        attacker_side_other_alive: input.attacker_side_other_alive,
        target_rescued_id: input.target_rescued_id,
        target_rescued_hp: input.target_rescued_hp,
        target_rescued_max_hp: input.target_rescued_max_hp,
        attacker_rescued_id: input.attacker_rescued_id,
        attacker_rescued_hp: input.attacker_rescued_hp,
        attacker_rescued_max_hp: input.attacker_rescued_max_hp,
    });
    JsPvpApplyHitOut {
        attacker_hp: res.attacker_hp,
        attacker_cp: res.attacker_cp,
        attacker_flagged: res.attacker_flagged,
        attacker_flag_until: res.attacker_flag_until,
        attacker_last_victim_id: res.attacker_last_victim_id,
        attacker_last_victim_at: res.attacker_last_victim_at,
        target_hp: res.target_hp,
        target_cp: res.target_cp,
        recoil_incident: res.recoil_incident,
        help_events: res
            .help_events
            .into_iter()
            .map(|h| JsPvpHelpEventOut {
                source_id: h.source_id,
                target_idx: h.target_idx,
            })
            .collect(),
        kills: res
            .kills
            .into_iter()
            .map(|k| JsPvpRecordedKillOut {
                killer_idx: k.killer_idx,
                victim_idx: k.victim_idx,
                outcome: k.outcome.to_string(),
            })
            .collect(),
        losing_side: res.losing_side,
        outcome: res.outcome.map(str::to_string),
        time: res.time,
        break_loop: res.break_loop,
    }
}

#[napi(object)]
pub struct JsPvpEnemyEntry {
    pub id: f64,
    pub name: String,
    pub attacks: f64,
    pub kills: f64,
    pub last_attack_at: Option<f64>,
    pub last_seen_at: f64,
    pub last_kill_at: Option<f64>,
}

impl From<JsPvpEnemyEntry> for PvpEnemyEntry {
    fn from(e: JsPvpEnemyEntry) -> Self {
        Self {
            id: e.id,
            name: e.name,
            attacks: e.attacks,
            kills: e.kills,
            last_attack_at: e.last_attack_at,
            last_seen_at: e.last_seen_at,
            last_kill_at: e.last_kill_at,
        }
    }
}

impl From<PvpEnemyEntry> for JsPvpEnemyEntry {
    fn from(e: PvpEnemyEntry) -> Self {
        Self {
            id: e.id,
            name: e.name,
            attacks: e.attacks,
            kills: e.kills,
            last_attack_at: e.last_attack_at,
            last_seen_at: e.last_seen_at,
            last_kill_at: e.last_kill_at,
        }
    }
}

#[napi(object)]
pub struct JsPvpIncidentIn {
    pub source_id: f64,
    pub target_id: f64,
    pub target_name: String,
    pub killed: bool,
}

#[napi(object)]
pub struct JsPvpFinalizeFighterIn {
    pub id: f64,
    pub hp: f64,
    pub cp: f64,
    pub ready_at: f64,
    pub flagged: bool,
    pub flag_until: f64,
    pub last_victim_id: f64,
    pub last_victim_at: f64,
    pub charges: f64,
    pub charge_expires_at: Option<f64>,
    pub prior_deaths: f64,
    pub prior_enemies: Vec<JsPvpEnemyEntry>,
}

#[napi(object)]
pub struct JsPvpFinalizeIn {
    pub timestamp: f64,
    pub time: f64,
    pub has_step: bool,
    pub step_until: f64,
    pub step_expires_at: f64,
    pub actions: u32,
    pub action_budget: u32,
    pub losing_side: Option<u32>,
    pub outcome: String,
    pub step_seen: Vec<String>,
    pub incidents: Vec<JsPvpIncidentIn>,
    pub fighters: Vec<JsPvpFinalizeFighterIn>,
}

#[napi(object)]
pub struct JsPvpFinalizeFighterOut {
    pub dead: bool,
    pub activity: String,
    pub deaths: f64,
    pub rest_until: f64,
    pub pvp_enemies: Vec<JsPvpEnemyEntry>,
    pub cold_pvp_at: f64,
    pub cold_pvp_until: f64,
    pub cold_pvp_outcome: String,
    pub last_victim_id: f64,
    pub last_victim_at: f64,
    pub ready_at: f64,
    pub flag_until: f64,
    pub recover_until: Option<f64>,
    pub cp: f64,
    pub cp_at: f64,
    pub charges: f64,
    pub charge_expires_at: Option<f64>,
}

#[napi(object)]
pub struct JsPvpFinalizeOut {
    pub ongoing: bool,
    pub outcome: String,
    pub duration_ms: f64,
    pub until: f64,
    pub fighters: Vec<JsPvpFinalizeFighterOut>,
}

#[napi]
pub fn bot_cold_pvp_finalize(input: JsPvpFinalizeIn) -> JsPvpFinalizeOut {
    let res = party_loot_pvp::cold_pvp_finalize(&PvpFinalizeInput {
        timestamp: input.timestamp,
        time: input.time,
        has_step: input.has_step,
        step_until: input.step_until,
        step_expires_at: input.step_expires_at,
        actions: input.actions,
        action_budget: input.action_budget,
        losing_side: input.losing_side,
        outcome: input.outcome,
        step_seen: input.step_seen,
        incidents: input
            .incidents
            .into_iter()
            .map(|i| PvpIncidentIn {
                source_id: i.source_id,
                target_id: i.target_id,
                target_name: i.target_name,
                killed: i.killed,
            })
            .collect(),
        fighters: input
            .fighters
            .into_iter()
            .map(|f| PvpFinalizeFighterIn {
                id: f.id,
                hp: f.hp,
                cp: f.cp,
                ready_at: f.ready_at,
                flagged: f.flagged,
                flag_until: f.flag_until,
                last_victim_id: f.last_victim_id,
                last_victim_at: f.last_victim_at,
                charges: f.charges,
                charge_expires_at: f.charge_expires_at,
                prior_deaths: f.prior_deaths,
                prior_enemies: f.prior_enemies.into_iter().map(Into::into).collect(),
            })
            .collect(),
    });
    JsPvpFinalizeOut {
        ongoing: res.ongoing,
        outcome: res.outcome,
        duration_ms: res.duration_ms,
        until: res.until,
        fighters: res
            .fighters
            .into_iter()
            .map(|f| JsPvpFinalizeFighterOut {
                dead: f.dead,
                activity: f.activity.to_string(),
                deaths: f.deaths,
                rest_until: f.rest_until,
                pvp_enemies: f.pvp_enemies.into_iter().map(Into::into).collect(),
                cold_pvp_at: f.cold_pvp_at,
                cold_pvp_until: f.cold_pvp_until,
                cold_pvp_outcome: f.cold_pvp_outcome,
                last_victim_id: f.last_victim_id,
                last_victim_at: f.last_victim_at,
                ready_at: f.ready_at,
                flag_until: f.flag_until,
                recover_until: f.recover_until,
                cp: f.cp,
                cp_at: f.cp_at,
                charges: f.charges,
                charge_expires_at: f.charge_expires_at,
            })
            .collect(),
    }
}
