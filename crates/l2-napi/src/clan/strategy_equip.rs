//! Thin Node-API bindings for `l2-clan-core::strategy_equip`
//! (`ClanEquipmentPlanner` and `ClanStrategyPolicy`).

use l2_clan_core::strategy_equip::{
    self, CraftProviderRef, CraftRecipeRef, EquipmentTargetCandidateInput,
    EquipmentUpgradeTarget, FallbackCandidate, InventoryEntry, LeaderSummary, OpenHallInput,
    PlanMaterialInput, ProgressInput, ProgressUpgradeCheck, RetainedRecipeInput,
    RouteContextInput, SelectionUpgradeCandidate, ShouldReviewInput, SnapshotInput,
    StrategyTarget, SummaryInput, SummaryMemberInput, TargetKeyInput, UpgradeTargetRef,
    WarehouseRow,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ===========================================================================
// ClanEquipmentPlanner Bindings (`clan_equip_planner_*`)
// ===========================================================================

#[napi(object)]
pub struct JsPlannerWarehouseRow {
    pub self_id: f64,
    pub name: Option<String>,
    pub amount: f64,
    pub reserved_amount: f64,
}

#[napi(object)]
pub struct JsPlannerInventoryEntry {
    pub self_id: f64,
    pub name: Option<String>,
    pub amount: f64,
}

#[napi(object)]
pub struct JsPlannerMaterialInput {
    pub self_id: f64,
    pub missing: f64,
}

#[napi(object)]
pub struct JsPlannerOverlayMaterial {
    pub self_id: f64,
    pub amount: f64,
    pub new_inventory_amount: f64,
    pub resolved_name: String,
}

#[napi]
pub fn clan_equip_planner_budget(spendable: f64, clan_share: f64) -> f64 {
    strategy_equip::clan_budget(spendable, clan_share)
}

#[napi]
pub fn clan_equip_planner_warehouse_available(
    rows: Vec<JsPlannerWarehouseRow>,
    self_id: f64,
) -> f64 {
    let wh: Vec<WarehouseRow> = rows
        .into_iter()
        .map(|r| WarehouseRow {
            self_id: r.self_id,
            name: r.name,
            amount: r.amount,
            reserved_amount: r.reserved_amount,
        })
        .collect();
    strategy_equip::warehouse_available(&wh, self_id)
}

#[napi]
pub fn clan_equip_planner_overlay_materials(
    inventory: Vec<JsPlannerInventoryEntry>,
    plan_strategy: Option<String>,
    plan_recipe_id: f64,
    materials: Vec<JsPlannerMaterialInput>,
    warehouse_rows: Vec<JsPlannerWarehouseRow>,
) -> Vec<JsPlannerOverlayMaterial> {
    let inv: Vec<InventoryEntry> = inventory
        .into_iter()
        .map(|e| InventoryEntry {
            self_id: e.self_id,
            name: e.name,
            amount: e.amount,
        })
        .collect();
    let mats: Vec<PlanMaterialInput> = materials
        .into_iter()
        .map(|m| PlanMaterialInput {
            self_id: m.self_id,
            missing: m.missing,
        })
        .collect();
    let wh: Vec<WarehouseRow> = warehouse_rows
        .into_iter()
        .map(|r| WarehouseRow {
            self_id: r.self_id,
            name: r.name,
            amount: r.amount,
            reserved_amount: r.reserved_amount,
        })
        .collect();
    strategy_equip::overlay_warehouse_materials(
        &inv,
        plan_strategy.as_deref(),
        plan_recipe_id,
        &mats,
        &wh,
    )
    .into_iter()
    .map(|o| JsPlannerOverlayMaterial {
        self_id: o.self_id,
        amount: o.amount,
        new_inventory_amount: o.new_inventory_amount,
        resolved_name: o.resolved_name,
    })
    .collect()
}

#[napi]
pub fn clan_equip_planner_keep_planned_town(
    planned_town: Option<String>,
    planned_source_type: Option<String>,
    planned_price: f64,
    current_source_type: Option<String>,
    current_price: f64,
) -> Option<String> {
    strategy_equip::keep_planned_town(
        planned_town.as_deref(),
        planned_source_type.as_deref(),
        planned_price,
        current_source_type.as_deref(),
        current_price,
    )
}

#[napi(object)]
pub struct JsCraftRecipeRef {
    pub recipe_id: f64,
    pub product_id: f64,
}

#[napi(object)]
pub struct JsCraftProviderRef {
    pub recipe_id: f64,
    pub known: bool,
    pub public_station: bool,
}

#[napi(object)]
pub struct JsRetainedRecipeInput {
    pub previous_strategy: Option<String>,
    pub previous_status: Option<String>,
    pub previous_recipe_id: f64,
    pub previous_target_self_id: f64,
    pub previous_target_slot: f64,
    pub ignore_existing_plan: bool,
    pub has_strategic_target: bool,
    pub strategic_item_id: f64,
    pub strategic_slot: f64,
    pub allowed_recipe_ids: Option<Vec<f64>>,
    pub craft_recipes: Option<Vec<JsCraftRecipeRef>>,
    pub craft_providers: Vec<JsCraftProviderRef>,
    pub old_recipe_product_id: Option<f64>,
    pub acquisition_target_allowed: bool,
    pub excluded_target_ids: Vec<f64>,
}

#[napi]
pub fn clan_equip_planner_retained_recipe(input: JsRetainedRecipeInput) -> Option<f64> {
    let core_in = RetainedRecipeInput {
        previous_strategy: input.previous_strategy,
        previous_status: input.previous_status,
        previous_recipe_id: input.previous_recipe_id,
        previous_target_self_id: input.previous_target_self_id,
        previous_target_slot: input.previous_target_slot,
        ignore_existing_plan: input.ignore_existing_plan,
        has_strategic_target: input.has_strategic_target,
        strategic_item_id: input.strategic_item_id,
        strategic_slot: input.strategic_slot,
        allowed_recipe_ids: input.allowed_recipe_ids,
        craft_recipes: input.craft_recipes.map(|vec| {
            vec.into_iter()
                .map(|r| CraftRecipeRef {
                    recipe_id: r.recipe_id,
                    product_id: r.product_id,
                })
                .collect()
        }),
        craft_providers: input
            .craft_providers
            .into_iter()
            .map(|p| CraftProviderRef {
                recipe_id: p.recipe_id,
                known: p.known,
                public_station: p.public_station,
            })
            .collect(),
        old_recipe_product_id: input.old_recipe_product_id,
        acquisition_target_allowed: input.acquisition_target_allowed,
        excluded_target_ids: input.excluded_target_ids,
    };
    strategy_equip::retained_recipe(&core_in)
}

#[napi(object)]
pub struct JsRouteContextInput {
    pub member_level: f64,
    pub level_gap: f64,
    pub spendable: f64,
    pub clan_share: f64,
    pub opt_max_expected_kills: f64,
    pub default_max_expected_kills: f64,
    pub has_existing: bool,
    pub existing_strategy: Option<String>,
    pub existing_status: Option<String>,
    pub existing_grade: Option<String>,
    pub existing_target_self_id: f64,
    pub existing_rate_model_version: f64,
    pub existing_rate_profile_signature: Option<String>,
    pub current_rate_model_version: f64,
    pub current_rate_profile_signature: String,
    pub excluded_target_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsRouteContext {
    pub max_expected_kills: f64,
    pub max_source_level: f64,
    pub max_market_price: f64,
    pub rate_profile_current: bool,
    pub should_try_craft_upgrade: bool,
    pub should_replan_stale_direct_drop: bool,
    pub is_blocked: bool,
    pub is_active_routable: bool,
    pub target_excluded: bool,
    pub excluded_with_target: Vec<f64>,
    pub excluded_with_target_non_zero: Vec<f64>,
}

#[napi]
pub fn clan_equip_planner_route_context(input: JsRouteContextInput) -> JsRouteContext {
    let ctx = strategy_equip::route_context(&RouteContextInput {
        member_level: input.member_level,
        level_gap: input.level_gap,
        spendable: input.spendable,
        clan_share: input.clan_share,
        opt_max_expected_kills: input.opt_max_expected_kills,
        default_max_expected_kills: input.default_max_expected_kills,
        has_existing: input.has_existing,
        existing_strategy: input.existing_strategy,
        existing_status: input.existing_status,
        existing_grade: input.existing_grade,
        existing_target_self_id: input.existing_target_self_id,
        existing_rate_model_version: input.existing_rate_model_version,
        existing_rate_profile_signature: input.existing_rate_profile_signature,
        current_rate_model_version: input.current_rate_model_version,
        current_rate_profile_signature: input.current_rate_profile_signature,
        excluded_target_ids: input.excluded_target_ids,
    });
    JsRouteContext {
        max_expected_kills: ctx.max_expected_kills,
        max_source_level: ctx.max_source_level,
        max_market_price: ctx.max_market_price,
        rate_profile_current: ctx.rate_profile_current,
        should_try_craft_upgrade: ctx.should_try_craft_upgrade,
        should_replan_stale_direct_drop: ctx.should_replan_stale_direct_drop,
        is_blocked: ctx.is_blocked,
        is_active_routable: ctx.is_active_routable,
        target_excluded: ctx.target_excluded,
        excluded_with_target: ctx.excluded_with_target,
        excluded_with_target_non_zero: ctx.excluded_with_target_non_zero,
    }
}

#[napi]
pub fn clan_equip_planner_market_affordable(
    plan_strategy: Option<String>,
    bridge_cost: Option<f64>,
    market_price: Option<f64>,
    budget: f64,
) -> bool {
    strategy_equip::market_affordable(
        plan_strategy.as_deref(),
        bridge_cost,
        market_price,
        budget,
    )
}

#[napi]
pub fn clan_equip_planner_target_matches(
    has_target: bool,
    target_item_id: f64,
    target_slot: f64,
    plan_target_self_id: f64,
    plan_target_slot: f64,
) -> bool {
    strategy_equip::target_matches(
        has_target,
        target_item_id,
        target_slot,
        plan_target_self_id,
        plan_target_slot,
    )
}

// ===========================================================================
// ClanStrategyPolicy Bindings (`clan_strategy_policy_*`)
// ===========================================================================

#[napi(object)]
pub struct JsStrategyLabels {
    #[napi(js_name = "advance_clan")]
    pub advance_clan: String,
    #[napi(js_name = "equip_roster")]
    pub equip_roster: String,
    #[napi(js_name = "raid_preparation")]
    pub raid_preparation: String,
    #[napi(js_name = "recruit")]
    pub recruit: String,
    #[napi(js_name = "treasury")]
    pub treasury: String,
    #[napi(js_name = "clan_hall")]
    pub clan_hall: String,
    #[napi(js_name = "maintain")]
    pub maintain: String,
}

#[napi]
pub fn clan_strategy_policy_labels() -> JsStrategyLabels {
    let get = |k: &str| strategy_equip::label_for(k).unwrap_or("").to_string();
    JsStrategyLabels {
        advance_clan: get("advance_clan"),
        equip_roster: get("equip_roster"),
        raid_preparation: get("raid_preparation"),
        recruit: get("recruit"),
        treasury: get("treasury"),
        clan_hall: get("clan_hall"),
        maintain: get("maintain"),
    }
}

#[napi]
pub fn clan_strategy_policy_reasons() -> Vec<String> {
    strategy_equip::REASONS
        .iter()
        .map(|&s| s.to_string())
        .collect()
}

#[napi]
pub fn clan_strategy_policy_sha256_hex24(input: String) -> String {
    strategy_equip::sha256_hex24(input.as_bytes())
}

#[napi]
pub fn clan_strategy_policy_upgrade_key(member_id: f64, item_id: f64, slot: f64) -> String {
    strategy_equip::upgrade_key(member_id, item_id, slot)
}

#[napi(object)]
pub struct JsUpgradeTargetRef {
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
}

#[napi(object)]
pub struct JsTargetKeyInput {
    pub objective: Option<String>,
    pub upgrades: Option<Vec<JsUpgradeTargetRef>>,
    pub raw_target_json: Option<String>,
    pub target_is_null: bool,
    pub target_level: Option<f64>,
    pub target_roles: Option<Vec<String>>,
    pub target_members: Option<f64>,
    pub target_adena: Option<f64>,
    pub target_hall_id: Option<f64>,
}

#[napi]
pub fn clan_strategy_policy_target_key(input: JsTargetKeyInput) -> String {
    strategy_equip::target_key(&TargetKeyInput {
        objective: input.objective,
        upgrades: input.upgrades.map(|vec| {
            vec.into_iter()
                .map(|u| UpgradeTargetRef {
                    member_id: u.member_id,
                    item_id: u.item_id,
                    slot: u.slot,
                })
                .collect()
        }),
        raw_target_json: input.raw_target_json,
        target_is_null: input.target_is_null,
        target_level: input.target_level,
        target_roles: input.target_roles,
        target_members: input.target_members,
        target_adena: input.target_adena,
        target_hall_id: input.target_hall_id,
    })
}

#[napi]
pub fn clan_strategy_policy_trial_ready(
    leader_id: f64,
    member_ids: Float64Array,
    member_levels: Float64Array,
    bot_level: f64,
) -> Result<bool> {
    if member_ids.len() != member_levels.len() {
        return Err(Error::from_reason(
            "clan_strategy_policy_trial_ready array length mismatch",
        ));
    }
    Ok(strategy_equip::trial_ready(
        leader_id,
        &member_ids,
        &member_levels,
        bot_level,
    ))
}

#[napi]
pub fn clan_strategy_policy_is_active(
    strategic_management_enabled: bool,
    mode: Option<String>,
    strategy_version: Option<f64>,
) -> bool {
    strategy_equip::is_active(
        strategic_management_enabled,
        mode.as_deref(),
        strategy_version,
    )
}

#[napi(object)]
pub struct JsLeaderTraitsInput {
    pub sociability: Option<f64>,
    pub commitment: Option<f64>,
    pub caution: Option<f64>,
    pub ambition: Option<f64>,
    pub assertiveness: Option<f64>,
    pub empathy: Option<f64>,
    pub resilience: Option<f64>,
}

#[napi(object)]
pub struct JsLeaderTraits {
    pub sociability: u32,
    pub commitment: u32,
    pub caution: u32,
    pub ambition: u32,
    pub assertiveness: u32,
    pub empathy: u32,
    pub resilience: u32,
}

#[napi(object)]
pub struct JsLeaderSummary {
    pub id: f64,
    pub drive: String,
    pub traits: JsLeaderTraits,
}

fn decode_trait_array(t: Option<&JsLeaderTraitsInput>) -> [Option<f64>; 7] {
    match t {
        Some(x) => [
            x.sociability,
            x.commitment,
            x.caution,
            x.ambition,
            x.assertiveness,
            x.empathy,
            x.resilience,
        ],
        None => [None; 7],
    }
}

fn encode_leader(l: LeaderSummary) -> JsLeaderSummary {
    JsLeaderSummary {
        id: l.id,
        drive: l.drive,
        traits: JsLeaderTraits {
            sociability: l.traits[0],
            commitment: l.traits[1],
            caution: l.traits[2],
            ambition: l.traits[3],
            assertiveness: l.traits[4],
            empathy: l.traits[5],
            resilience: l.traits[6],
        },
    }
}

#[napi]
pub fn clan_strategy_policy_leader(
    leader_id: f64,
    primary_drive: Option<String>,
    traits: Option<JsLeaderTraitsInput>,
) -> JsLeaderSummary {
    let arr = decode_trait_array(traits.as_ref());
    encode_leader(strategy_equip::leader_summary(
        leader_id,
        primary_drive.as_deref(),
        arr,
    ))
}

#[napi(object)]
pub struct JsEquippedPair {
    pub self_id: f64,
    pub slot: f64,
}

#[napi(object)]
pub struct JsSummaryMemberInput {
    pub id: f64,
    pub class_id: f64,
    pub level: f64,
    pub role: String,
    pub is_available: bool,
    pub cap_tank: bool,
    pub cap_healer: bool,
    pub cap_buffer: bool,
    pub equipped: Vec<JsEquippedPair>,
    pub plan_target_self_id: f64,
}

#[napi(object)]
pub struct JsSummaryInput {
    pub clan_level_raw: f64,
    pub clan_capacity_level: f64,
    pub leader_id: f64,
    pub leader_drive: Option<String>,
    pub leader_traits: Option<JsLeaderTraitsInput>,
    pub members: Vec<JsSummaryMemberInput>,
    pub warehouse: Vec<JsPlannerWarehouseRow>,
    pub hall_id: Option<f64>,
    pub maintenance: f64,
    pub income: f64,
    pub failure_counts: Vec<f64>,
}

#[napi(object)]
pub struct JsRoleTriplet {
    pub tank: u32,
    pub healer: u32,
    pub buffer: u32,
}

#[napi(object)]
pub struct JsRoleKeyCount {
    pub key: String,
    pub count: u32,
}

#[napi(object)]
pub struct JsRosterEntry {
    pub id: f64,
    pub class_id: f64,
    pub level_band: f64,
    pub equipped: Vec<JsEquippedPair>,
    pub plan_target_self_id: f64,
}

#[napi(object)]
pub struct JsClanSummary {
    pub leader: JsLeaderSummary,
    pub level: f64,
    pub members: u32,
    pub capacity: u32,
    pub available: u32,
    pub levels: Vec<f64>,
    pub roles: Vec<JsRoleKeyCount>,
    pub ready: JsRoleTriplet,
    pub capable: JsRoleTriplet,
    pub wallet: f64,
    pub maintenance: f64,
    pub income: f64,
    pub hall_id: Option<f64>,
    pub failures: f64,
    pub roster: Vec<JsRosterEntry>,
}

fn decode_summary_input(input: JsSummaryInput) -> SummaryInput {
    let leader_traits = decode_trait_array(input.leader_traits.as_ref());
    SummaryInput {
        clan_level_raw: input.clan_level_raw,
        clan_capacity_level: input.clan_capacity_level,
        leader_id: input.leader_id,
        leader_drive: input.leader_drive,
        leader_traits,
        members: input
            .members
            .into_iter()
            .map(|m| SummaryMemberInput {
                id: m.id,
                class_id: m.class_id,
                level: m.level,
                role: m.role,
                is_available: m.is_available,
                cap_tank: m.cap_tank,
                cap_healer: m.cap_healer,
                cap_buffer: m.cap_buffer,
                equipped: m
                    .equipped
                    .into_iter()
                    .map(|p| (p.self_id, p.slot))
                    .collect(),
                plan_target_self_id: m.plan_target_self_id,
            })
            .collect(),
        warehouse: input
            .warehouse
            .into_iter()
            .map(|r| WarehouseRow {
                self_id: r.self_id,
                name: r.name,
                amount: r.amount,
                reserved_amount: r.reserved_amount,
            })
            .collect(),
        hall_id: input.hall_id,
        maintenance: input.maintenance,
        income: input.income,
        failure_counts: input.failure_counts,
    }
}

fn encode_summary(s: strategy_equip::ClanSummary) -> JsClanSummary {
    JsClanSummary {
        leader: encode_leader(s.leader),
        level: s.level,
        members: s.members,
        capacity: s.capacity,
        available: s.available,
        levels: s.levels.to_vec(),
        roles: s
            .roles
            .into_iter()
            .map(|(key, count)| JsRoleKeyCount { key, count })
            .collect(),
        ready: JsRoleTriplet {
            tank: s.ready.tank,
            healer: s.ready.healer,
            buffer: s.ready.buffer,
        },
        capable: JsRoleTriplet {
            tank: s.capable.tank,
            healer: s.capable.healer,
            buffer: s.capable.buffer,
        },
        wallet: s.wallet,
        maintenance: s.maintenance,
        income: s.income,
        hall_id: s.hall_id,
        failures: s.failures,
        roster: s
            .roster
            .into_iter()
            .map(|r| JsRosterEntry {
                id: r.id,
                class_id: r.class_id,
                level_band: r.level_band,
                equipped: r
                    .equipped
                    .into_iter()
                    .map(|(self_id, slot)| JsEquippedPair { self_id, slot })
                    .collect(),
                plan_target_self_id: r.plan_target_self_id,
            })
            .collect(),
    }
}

#[napi]
pub fn clan_strategy_policy_summary(input: JsSummaryInput) -> JsClanSummary {
    let core_in = decode_summary_input(input);
    encode_summary(strategy_equip::summary(&core_in))
}

#[napi(object)]
pub struct JsEquipmentTargetCandidateInput {
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub role: String,
    pub plan_status: String,
    pub plan_strategy: String,
    pub cost_raw: f64,
    pub effort_raw: f64,
    pub source_id: Option<String>,
    pub raid: bool,
    pub already_equipped: bool,
}

#[napi(object)]
pub struct JsEquipmentUpgradeTarget {
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub role: String,
    pub route: String,
    pub cost: f64,
    pub effort: f64,
    pub source_id: Option<String>,
    pub raid: bool,
}

#[napi(object)]
pub struct JsOpenHallInput {
    pub hall_id: f64,
    pub grade: f64,
    pub town: String,
    pub price: f64,
    pub tie_break: f64,
}

#[napi(object)]
pub struct JsSnapshotInput {
    pub summary_input: JsSummaryInput,
    pub bot_level: f64,
    pub advance_adena_cost: f64,
    pub equip_candidates: Vec<JsEquipmentTargetCandidateInput>,
    pub open_halls: Vec<JsOpenHallInput>,
    pub member_towns: Vec<String>,
    pub preferred_hall_id: f64,
    pub has_active_strategy: bool,
    pub active_target_adena: Option<f64>,
}

#[napi(object)]
pub struct JsStrategyTarget {
    pub level: Option<f64>,
    pub upgrades: Option<Vec<JsEquipmentUpgradeTarget>>,
    pub source_id: Option<String>,
    pub roles: Option<Vec<String>>,
    pub members: Option<f64>,
    pub adena: Option<f64>,
    pub hall_id: Option<f64>,
}

#[napi(object)]
pub struct JsStrategyCandidate {
    pub id: String,
    pub objective: String,
    pub target: JsStrategyTarget,
    pub benefit: String,
    pub cost: f64,
    pub label: String,
}

#[napi(object)]
pub struct JsSnapshotOutput {
    pub state: JsClanSummary,
    pub candidates: Vec<JsStrategyCandidate>,
    pub key: String,
    pub leader_key: String,
    pub wallet_rounded: f64,
}

fn encode_upgrade(u: EquipmentUpgradeTarget) -> JsEquipmentUpgradeTarget {
    JsEquipmentUpgradeTarget {
        member_id: u.member_id,
        item_id: u.item_id,
        slot: u.slot,
        role: u.role,
        route: u.route,
        cost: u.cost,
        effort: u.effort,
        source_id: u.source_id,
        raid: u.raid,
    }
}

fn encode_target(t: StrategyTarget) -> JsStrategyTarget {
    match t {
        StrategyTarget::AdvanceClan { level } => JsStrategyTarget {
            level: Some(level),
            upgrades: None,
            source_id: None,
            roles: None,
            members: None,
            adena: None,
            hall_id: None,
        },
        StrategyTarget::EquipRoster { upgrades } => JsStrategyTarget {
            level: None,
            upgrades: Some(upgrades.into_iter().map(encode_upgrade).collect()),
            source_id: None,
            roles: None,
            members: None,
            adena: None,
            hall_id: None,
        },
        StrategyTarget::RaidPreparation {
            upgrades,
            source_id,
        } => JsStrategyTarget {
            level: None,
            upgrades: Some(upgrades.into_iter().map(encode_upgrade).collect()),
            source_id,
            roles: None,
            members: None,
            adena: None,
            hall_id: None,
        },
        StrategyTarget::Recruit { roles, members } => JsStrategyTarget {
            level: None,
            upgrades: None,
            source_id: None,
            roles: Some(roles),
            members: Some(members),
            adena: None,
            hall_id: None,
        },
        StrategyTarget::Treasury { adena } => JsStrategyTarget {
            level: None,
            upgrades: None,
            source_id: None,
            roles: None,
            members: None,
            adena: Some(adena),
            hall_id: None,
        },
        StrategyTarget::ClanHall { hall_id, adena } => JsStrategyTarget {
            level: None,
            upgrades: None,
            source_id: None,
            roles: None,
            members: None,
            adena: Some(adena),
            hall_id: Some(hall_id),
        },
        StrategyTarget::Maintain => JsStrategyTarget {
            level: None,
            upgrades: None,
            source_id: None,
            roles: None,
            members: None,
            adena: None,
            hall_id: None,
        },
    }
}

#[napi]
pub fn clan_strategy_policy_snapshot(input: JsSnapshotInput) -> JsSnapshotOutput {
    let out = strategy_equip::snapshot(&SnapshotInput {
        summary_input: decode_summary_input(input.summary_input),
        bot_level: input.bot_level,
        advance_adena_cost: input.advance_adena_cost,
        equip_candidates: input
            .equip_candidates
            .into_iter()
            .map(|c| EquipmentTargetCandidateInput {
                member_id: c.member_id,
                item_id: c.item_id,
                slot: c.slot,
                role: c.role,
                plan_status: c.plan_status,
                plan_strategy: c.plan_strategy,
                cost_raw: c.cost_raw,
                effort_raw: c.effort_raw,
                source_id: c.source_id,
                raid: c.raid,
                already_equipped: c.already_equipped,
            })
            .collect(),
        open_halls: input
            .open_halls
            .into_iter()
            .map(|h| OpenHallInput {
                hall_id: h.hall_id,
                grade: h.grade,
                town: h.town,
                price: h.price,
                tie_break: h.tie_break,
            })
            .collect(),
        member_towns: input.member_towns,
        preferred_hall_id: input.preferred_hall_id,
        has_active_strategy: input.has_active_strategy,
        active_target_adena: input.active_target_adena,
    });
    JsSnapshotOutput {
        state: encode_summary(out.state),
        candidates: out
            .candidates
            .into_iter()
            .map(|c| JsStrategyCandidate {
                id: c.id,
                objective: c.objective,
                target: encode_target(c.target),
                benefit: c.benefit,
                cost: c.cost,
                label: c.label,
            })
            .collect(),
        key: out.key,
        leader_key: out.leader_key,
        wallet_rounded: out.wallet_rounded,
    }
}

#[napi(object)]
pub struct JsProgressUpgradeCheck {
    pub member_present: bool,
    pub equipped: bool,
}

#[napi(object)]
pub struct JsProgressInput {
    pub objective: String,
    pub summary_input: JsSummaryInput,
    pub bot_level: f64,
    pub target_level: Option<f64>,
    pub target_adena: f64,
    pub target_members: f64,
    pub target_roles: Vec<String>,
    pub target_hall_id: f64,
    pub target_source_id: Option<String>,
    pub upgrades: Vec<JsProgressUpgradeCheck>,
    pub contributed: f64,
    pub scaled_adena_req: f64,
    pub goal_is_alliance_trial: bool,
    pub goal_progress: f64,
    pub goal_required: f64,
    pub blocked_spot_ids: Vec<String>,
    pub open_hall_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsProgressOutput {
    pub progress: f64,
    pub required: f64,
    pub unit: String,
    pub percent: u32,
    pub status: String,
}

#[napi]
pub fn clan_strategy_policy_progress(input: JsProgressInput) -> JsProgressOutput {
    let res = strategy_equip::progress(&ProgressInput {
        objective: input.objective,
        summary_input: decode_summary_input(input.summary_input),
        bot_level: input.bot_level,
        target_level: input.target_level,
        target_adena: input.target_adena,
        target_members: input.target_members,
        target_roles: input.target_roles,
        target_hall_id: input.target_hall_id,
        target_source_id: input.target_source_id,
        upgrades: input
            .upgrades
            .into_iter()
            .map(|u| ProgressUpgradeCheck {
                member_present: u.member_present,
                equipped: u.equipped,
            })
            .collect(),
        contributed: input.contributed,
        scaled_adena_req: input.scaled_adena_req,
        goal_is_alliance_trial: input.goal_is_alliance_trial,
        goal_progress: input.goal_progress,
        goal_required: input.goal_required,
        blocked_spot_ids: input.blocked_spot_ids,
        open_hall_ids: input.open_hall_ids,
    });
    JsProgressOutput {
        progress: res.progress,
        required: res.required,
        unit: res.unit,
        percent: res.percent,
        status: res.status,
    }
}

#[napi(object)]
pub struct JsShouldReviewInput {
    pub has_strategy: bool,
    pub strategy_leader_key: Option<String>,
    pub snap_leader_key: Option<String>,
    pub status_status: Option<String>,
    pub retry_at: f64,
    pub last_decision_failed: bool,
    pub strategy_status: Option<String>,
    pub execution_blocked_at: f64,
    pub selected_at: f64,
    pub progress_at: f64,
    pub last_stall_review_at: f64,
    pub timestamp: f64,
    pub strategy_retry_ms: f64,
    pub strategy_stall_ms: f64,
    pub strategy_min_hold_ms: f64,
}

#[napi]
pub fn clan_strategy_policy_should_review(input: JsShouldReviewInput) -> bool {
    strategy_equip::should_review(&ShouldReviewInput {
        has_strategy: input.has_strategy,
        strategy_leader_key: input.strategy_leader_key,
        snap_leader_key: input.snap_leader_key,
        status_status: input.status_status,
        retry_at: input.retry_at,
        last_decision_failed: input.last_decision_failed,
        strategy_status: input.strategy_status,
        execution_blocked_at: input.execution_blocked_at,
        selected_at: input.selected_at,
        progress_at: input.progress_at,
        last_stall_review_at: input.last_stall_review_at,
        timestamp: input.timestamp,
        strategy_retry_ms: input.strategy_retry_ms,
        strategy_stall_ms: input.strategy_stall_ms,
        strategy_min_hold_ms: input.strategy_min_hold_ms,
    })
}

#[napi(object)]
pub struct JsFallbackCandidateInput {
    pub id: String,
    pub objective: String,
}

#[napi]
pub fn clan_strategy_policy_fallback_index(
    leader_drive: String,
    traits: JsLeaderTraitsInput,
    candidates: Vec<JsFallbackCandidateInput>,
) -> Option<u32> {
    let arr = [
        traits.sociability.unwrap_or(f64::NAN),
        traits.commitment.unwrap_or(f64::NAN),
        traits.caution.unwrap_or(f64::NAN),
        traits.ambition.unwrap_or(f64::NAN),
        traits.assertiveness.unwrap_or(f64::NAN),
        traits.empathy.unwrap_or(f64::NAN),
        traits.resilience.unwrap_or(f64::NAN),
    ];
    let cands: Vec<FallbackCandidate> = candidates
        .into_iter()
        .map(|c| FallbackCandidate {
            id: c.id,
            objective: c.objective,
        })
        .collect();
    strategy_equip::fallback_index(&leader_drive, arr, &cands).map(|i| i as u32)
}

#[napi]
pub fn clan_strategy_policy_spending_allowed(
    strategic_management_enabled: bool,
    mode: Option<String>,
    version: Option<f64>,
    status: Option<String>,
    objective: Option<String>,
    kind: String,
) -> bool {
    strategy_equip::spending_allowed(
        strategic_management_enabled,
        mode.as_deref(),
        version,
        status.as_deref(),
        objective.as_deref(),
        &kind,
    )
}

#[napi(object)]
pub struct JsSelectionUpgradeCandidate {
    pub member_id: f64,
    pub target_item_id: f64,
    pub member_found: bool,
    pub plan_is_acquisition: bool,
    pub plan_target_self_id: f64,
    pub plan_spot_id: Option<String>,
    pub plan_spot_is_null: bool,
    pub already_equipped: bool,
}

#[napi(object)]
pub struct JsSelectionDecision {
    pub use_original: bool,
    pub selected_member_id: Option<f64>,
}

#[napi]
pub fn clan_strategy_policy_selection(
    strategic_management_enabled: bool,
    mode: Option<String>,
    version: Option<f64>,
    objective: Option<String>,
    target_source_id: Option<String>,
    target_source_is_null: bool,
    candidates: Vec<JsSelectionUpgradeCandidate>,
) -> JsSelectionDecision {
    let cands: Vec<SelectionUpgradeCandidate> = candidates
        .into_iter()
        .map(|c| SelectionUpgradeCandidate {
            member_id: c.member_id,
            target_item_id: c.target_item_id,
            member_found: c.member_found,
            plan_is_acquisition: c.plan_is_acquisition,
            plan_target_self_id: c.plan_target_self_id,
            plan_spot_id: c.plan_spot_id,
            plan_spot_is_null: c.plan_spot_is_null,
            already_equipped: c.already_equipped,
        })
        .collect();
    let d = strategy_equip::selection_decision(
        strategic_management_enabled,
        mode.as_deref(),
        version,
        objective.as_deref(),
        target_source_id.as_deref(),
        target_source_is_null,
        &cands,
    );
    JsSelectionDecision {
        use_original: d.use_original,
        selected_member_id: d.selected_member_id,
    }
}
