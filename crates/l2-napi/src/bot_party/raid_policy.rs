//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_party_core::raid_policy`.

use l2_bot_party_core::raid_policy::{
    self, ArmorSlotIn, AttackIn, AvailableIn, BossSkillIn, EquipCheckIn, FighterDefenseIn,
    GuardOffenseIn, LocIn, PoolSource, PullAdmissionMemberIn, QuoteBudgetIn, RaidMemberMeta,
    RaidRole, ShotPlanIn, SupplyVerdictIn,
};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Raid Supply Policy N-API types & exports
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsQuoteBudgetIn {
    pub has_purchase: bool,
    pub npc: f64,
    pub npc_price: f64,
    pub line_prices: Vec<f64>,
    pub cost: f64,
    pub has_cost: bool,
    pub landed: f64,
    pub has_landed: bool,
    pub trip_field: f64,
    pub has_trip_field: bool,
    pub amount: f64,
    pub arg_trip: Option<f64>,
}

#[napi(object)]
pub struct JsQuoteBudgetOut {
    pub price_cap: f64,
    pub cash_needed: f64,
}

#[napi(object)]
pub struct JsSupplyPlanRowOut {
    pub target: f64,
    pub missing: f64,
    pub needs_quote: bool,
}

#[napi(object)]
pub struct JsSupplyFinalizeIn {
    pub has_purchase: bool,
    pub units: f64,
    pub npc: f64,
    pub npc_price: f64,
    pub line_prices: Vec<f64>,
    pub cost: f64,
    pub has_cost: bool,
    pub landed: f64,
    pub has_landed: bool,
    pub trip_field: f64,
    pub has_trip_field: bool,
    pub missing: f64,
    pub cash: f64,
}

#[napi(object)]
pub struct JsSupplyRowOut {
    pub available: f64,
    pub price: f64,
    pub cost: f64,
    pub reserve_cost: f64,
    pub cash: f64,
}

#[napi]
pub fn bot_raid_supply_active_expiry(has_id: bool, expires_at: f64, now: f64) -> bool {
    raid_policy::active_expiry(has_id, expires_at, now)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_raid_supply_held_active(
    has_id: bool,
    is_clan_owner: bool,
    value_clan_id: f64,
    state_clan_id: f64,
    goal_key_matches: bool,
    generation_matches: bool,
    member_in_roster: bool,
    expires_at: f64,
    now: f64,
) -> bool {
    raid_policy::held_active(
        has_id,
        is_clan_owner,
        value_clan_id,
        state_clan_id,
        goal_key_matches,
        generation_matches,
        member_in_roster,
        expires_at,
        now,
    )
}

#[napi]
pub fn bot_raid_supply_wait_for_siege(
    expires_at: f64,
    activity: String,
    hp: f64,
) -> Option<f64> {
    raid_policy::wait_for_siege_next_resolve(expires_at, &activity, hp)
}

#[napi]
pub fn bot_raid_supply_non_negative_cost(value: f64) -> f64 {
    raid_policy::non_negative_cost(value)
}

#[napi]
pub fn bot_raid_supply_quote_budget(input: JsQuoteBudgetIn) -> JsQuoteBudgetOut {
    let out = raid_policy::quote_budget(&QuoteBudgetIn {
        has_purchase: input.has_purchase,
        npc: input.npc,
        npc_price: input.npc_price,
        line_prices: &input.line_prices,
        cost: input.cost,
        has_cost: input.has_cost,
        landed: input.landed,
        has_landed: input.has_landed,
        trip_field: input.trip_field,
        has_trip_field: input.has_trip_field,
        amount: input.amount,
        arg_trip: input.arg_trip,
    });
    JsQuoteBudgetOut {
        price_cap: out.price_cap,
        cash_needed: out.cash_needed,
    }
}

#[napi]
pub fn bot_raid_supply_plan_row(
    required: f64,
    stock: f64,
    beginner_amount: f64,
) -> JsSupplyPlanRowOut {
    let out = raid_policy::supply_plan_row(required, stock, beginner_amount);
    JsSupplyPlanRowOut {
        target: out.target,
        missing: out.missing,
        needs_quote: out.needs_quote,
    }
}

#[napi]
pub fn bot_raid_supply_finalize_row(input: JsSupplyFinalizeIn) -> JsSupplyRowOut {
    let (available, price, cost, reserve_cost, cash) = raid_policy::supply_finalize_row(
        input.has_purchase,
        input.units,
        input.npc,
        input.npc_price,
        &input.line_prices,
        input.cost,
        input.has_cost,
        input.landed,
        input.has_landed,
        input.trip_field,
        input.has_trip_field,
        input.missing,
        input.cash,
    );
    JsSupplyRowOut {
        available,
        price,
        cost,
        reserve_cost,
        cash,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_raid_supply_purchase_budget(
    prep_matches: bool,
    item_matches: bool,
    target: f64,
    held_amount: f64,
    price_cap: f64,
    budget: f64,
    clan_credit: f64,
    operating_reserve: f64,
) -> f64 {
    raid_policy::purchase_budget(
        prep_matches,
        item_matches,
        target,
        held_amount,
        price_cap,
        budget,
        clan_credit,
        operating_reserve,
    )
}

// ---------------------------------------------------------------------------
// Raid Combat Assessment N-API types & exports
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsLocIn {
    pub has_xy: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub has_z: bool,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsLocOut {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsAttackIn {
    pub cycle: f64,
    pub p_accur: f64,
    pub target_evasion: f64,
    pub modifier: f64,
    pub p_critical: f64,
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    pub p_atk: f64,
    pub target_p_def: f64,
    pub charged: bool,
}

#[napi(object)]
pub struct JsAttackOut {
    pub rate: f64,
    pub dps: f64,
}

#[napi(object)]
pub struct JsArmorSlotIn {
    pub slot: i32,
    pub is_shield: bool,
    pub is_chain: bool,
}

#[napi(object)]
pub struct JsEquipCheckIn {
    pub has_weapon: bool,
    pub armor_count: f64,
    pub is_tank: bool,
    pub tank_armor_slots: Vec<JsArmorSlotIn>,
}

#[napi(object)]
pub struct JsGuardOffenseIn {
    pub max_hp: f64,
    pub count: f64,
    pub respawn_seconds: f64,
    pub has_profile: bool,
    pub total_weighted_dps: f64,
}

#[napi(object)]
pub struct JsDamageEstimateOut {
    pub gross_dps: f64,
    pub regen: f64,
    pub add_seconds: f64,
    pub seconds: f64,
    pub complete: bool,
}

#[napi(object)]
pub struct JsBossSkillIn {
    pub is_spell: bool,
    pub power: f64,
    pub reuse_ms: f64,
    pub hit_time_ms: f64,
    pub is_area: bool,
}

#[napi(object)]
pub struct JsFighterDefenseIn {
    pub p_def: f64,
    pub m_def: f64,
    pub max_hp: f64,
    pub is_core: bool,
    pub is_tank: bool,
}

#[napi(object)]
pub struct JsShotPlanIn {
    pub id: f64,
    pub self_id: Option<f64>,
    pub stock: f64,
    pub per_action: f64,
    pub reserve_rate: f64,
}

#[napi(object)]
pub struct JsShotPlanOut {
    pub id: f64,
    pub self_id: Option<f64>,
    pub stock: f64,
    pub required: f64,
    pub per_action: f64,
}

#[napi(object)]
pub struct JsAssessShotPlansOut {
    pub shot_plans: Vec<JsShotPlanOut>,
    pub shot_reserve_failed: bool,
}

#[napi(object)]
pub struct JsAssessPreSupplyIn {
    pub gross_dps: f64,
    pub regen: f64,
    pub seconds: f64,
    pub add_seconds: f64,
    pub max_fight_seconds: f64,
    pub boss_p_atk: f64,
    pub boss_m_atk: f64,
    pub boss_incoming: f64,
    pub add_incoming: f64,
    pub fighters: Vec<JsFighterDefenseIn>,
    pub skills: Vec<JsBossSkillIn>,
}

#[napi(object)]
pub struct JsPreSupplyOut {
    pub early_return: bool,
    pub reasons: Vec<String>,
    pub unchecked: Vec<String>,
    pub include_seconds: bool,
    pub seconds: f64,
    pub gross_dps: f64,
    pub regen: f64,
    pub tank_required_hp: f64,
    pub healing_required: f64,
}

#[napi(object)]
pub struct JsSupplyVerdictIn {
    pub available: f64,
    pub missing: f64,
    pub cash: f64,
    pub reserve_cost_or_cost: f64,
}

#[napi(object)]
pub struct JsAssessFinalizeOut {
    pub ready: bool,
    pub reason: String,
    pub reasons: Vec<String>,
}

#[napi]
pub fn bot_raid_assess_staging_location(locs: Vec<JsLocIn>) -> JsLocOut {
    let core: Vec<LocIn> = locs
        .into_iter()
        .map(|l| LocIn {
            has_xy: l.has_xy,
            loc_x: l.loc_x,
            loc_y: l.loc_y,
            has_z: l.has_z,
            loc_z: l.loc_z,
        })
        .collect();
    let out = raid_policy::staging_location(&core);
    JsLocOut {
        loc_x: out.loc_x,
        loc_y: out.loc_y,
        loc_z: out.loc_z,
    }
}

#[napi]
pub fn bot_raid_assess_attack(input: JsAttackIn) -> JsAttackOut {
    let out = raid_policy::attack(&AttackIn {
        cycle: input.cycle,
        p_accur: input.p_accur,
        target_evasion: input.target_evasion,
        modifier: input.modifier,
        p_critical: input.p_critical,
        crit_damage_mul: input.crit_damage_mul,
        crit_damage_add: input.crit_damage_add,
        p_atk: input.p_atk,
        target_p_def: input.target_p_def,
        charged: input.charged,
    });
    JsAttackOut {
        rate: out.rate,
        dps: out.dps,
    }
}

fn map_armor_slots(slots: Vec<JsArmorSlotIn>) -> Vec<ArmorSlotIn> {
    slots
        .into_iter()
        .map(|s| ArmorSlotIn {
            slot: s.slot,
            is_shield: s.is_shield,
            is_chain: s.is_chain,
        })
        .collect()
}

#[napi]
pub fn bot_raid_assess_tank_armor(slots: Vec<JsArmorSlotIn>) -> Vec<String> {
    let core = map_armor_slots(slots);
    raid_policy::tank_armor_missing(&core)
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[napi]
pub fn bot_raid_assess_equipment_failures(entries: Vec<JsEquipCheckIn>) -> Vec<String> {
    let core: Vec<EquipCheckIn> = entries
        .into_iter()
        .map(|e| EquipCheckIn {
            has_weapon: e.has_weapon,
            armor_count: e.armor_count,
            is_tank: e.is_tank,
            tank_armor_slots: map_armor_slots(e.tank_armor_slots),
        })
        .collect();
    raid_policy::equipment_failures(&core)
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[napi]
pub fn bot_raid_assess_damage_estimate_eval(
    boss_max_hp: f64,
    regen: f64,
    is_grand_boss: bool,
    total_boss_weighted_dps: f64,
    guards: Vec<JsGuardOffenseIn>,
) -> JsDamageEstimateOut {
    let core_guards: Vec<GuardOffenseIn> = guards
        .into_iter()
        .map(|g| GuardOffenseIn {
            max_hp: g.max_hp,
            count: g.count,
            respawn_seconds: g.respawn_seconds,
            has_profile: g.has_profile,
            total_weighted_dps: g.total_weighted_dps,
        })
        .collect();
    let out = raid_policy::damage_estimate_eval(
        boss_max_hp,
        regen,
        is_grand_boss,
        total_boss_weighted_dps,
        &core_guards,
    );
    JsDamageEstimateOut {
        gross_dps: out.gross_dps,
        regen: out.regen,
        add_seconds: out.add_seconds,
        seconds: out.seconds,
        complete: out.complete,
    }
}

#[napi]
pub fn bot_raid_assess_horizon_fits(
    gross_dps: f64,
    regen: f64,
    seconds: f64,
    horizon: f64,
) -> bool {
    raid_policy::horizon_fits(gross_dps, regen, seconds, horizon)
}

#[napi]
pub fn bot_raid_assess_pre_supply(input: JsAssessPreSupplyIn) -> JsPreSupplyOut {
    let fighters: Vec<FighterDefenseIn> = input
        .fighters
        .into_iter()
        .map(|f| FighterDefenseIn {
            p_def: f.p_def,
            m_def: f.m_def,
            max_hp: f.max_hp,
            is_core: f.is_core,
            is_tank: f.is_tank,
        })
        .collect();
    let skills: Vec<BossSkillIn> = input
        .skills
        .into_iter()
        .map(|s| BossSkillIn {
            is_spell: s.is_spell,
            power: s.power,
            reuse_ms: s.reuse_ms,
            hit_time_ms: s.hit_time_ms,
            is_area: s.is_area,
        })
        .collect();
    let out = raid_policy::assess_pre_supply(
        input.gross_dps,
        input.regen,
        input.seconds,
        input.add_seconds,
        input.max_fight_seconds,
        input.boss_p_atk,
        input.boss_m_atk,
        input.boss_incoming,
        input.add_incoming,
        &fighters,
        &skills,
    );
    JsPreSupplyOut {
        early_return: out.early_return,
        reasons: out.reasons.into_iter().map(str::to_string).collect(),
        unchecked: out.unchecked.into_iter().map(str::to_string).collect(),
        include_seconds: out.include_seconds,
        seconds: out.seconds,
        gross_dps: out.gross_dps,
        regen: out.regen,
        tank_required_hp: out.tank_required_hp,
        healing_required: out.healing_required,
    }
}

#[napi]
pub fn bot_raid_assess_shot_plans(
    seconds: f64,
    reserve: f64,
    fund_supplies: bool,
    shot_plans: Vec<JsShotPlanIn>,
) -> JsAssessShotPlansOut {
    let shots: Vec<ShotPlanIn> = shot_plans
        .into_iter()
        .map(|s| ShotPlanIn {
            id: s.id,
            self_id: s.self_id,
            stock: s.stock,
            per_action: s.per_action,
            reserve_rate: s.reserve_rate,
        })
        .collect();
    let (plans, shot_reserve_failed) =
        raid_policy::assess_shot_plans(seconds, reserve, fund_supplies, &shots);
    JsAssessShotPlansOut {
        shot_plans: plans
            .into_iter()
            .map(|p| JsShotPlanOut {
                id: p.id,
                self_id: p.self_id,
                stock: p.stock,
                required: p.required,
                per_action: p.per_action,
            })
            .collect(),
        shot_reserve_failed,
    }
}

#[napi]
pub fn bot_raid_assess_finalize(
    prior_reasons: Vec<String>,
    healing: f64,
    healing_required: f64,
    supplies: Option<Vec<JsSupplyVerdictIn>>,
) -> JsAssessFinalizeOut {
    let core_supplies: Option<Vec<SupplyVerdictIn>> = supplies.map(|rows| {
        rows.into_iter()
            .map(|r| SupplyVerdictIn {
                available: r.available,
                missing: r.missing,
                cash: r.cash,
                reserve_cost_or_cost: r.reserve_cost_or_cost,
            })
            .collect()
    });
    let out = raid_policy::assess_finalize(
        &prior_reasons,
        healing,
        healing_required,
        core_supplies.as_deref(),
    );
    JsAssessFinalizeOut {
        ready: out.ready,
        reason: out.reason,
        reasons: out.reasons,
    }
}

// ---------------------------------------------------------------------------
// Opportunistic Raid Policy N-API types & exports
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsAvailableIn {
    pub has_account_name: bool,
    pub phase: String,
    pub level: f64,
    pub class_id: i32,
    pub activity: String,
    pub has_party: bool,
    pub hp: f64,
    pub has_siege: bool,
    pub has_held: bool,
    pub held_matches_prep: bool,
    pub criminal: bool,
    pub has_blocker: bool,
    pub strategy: String,
    pub party_request_priority: String,
    pub wait_until: f64,
    pub timestamp: f64,
}

#[napi(object)]
pub struct JsRaidMemberMetaIn {
    pub id: f64,
    pub level: f64,
    pub role: Option<String>,
    pub has_aggression: bool,
    pub clan_id: f64,
    pub buff_mask4: u32,
}

#[napi(object)]
pub struct JsDeferredMemberIn {
    pub present: bool,
    pub id: f64,
    pub level: f64,
    pub role: Option<String>,
    pub has_aggression: bool,
    pub clan_id: f64,
    pub buff_mask4: u32,
}

#[napi(object)]
pub struct JsCompositionOut {
    pub ready: bool,
    pub tanks: u32,
    pub healers: u32,
    pub damage: u32,
    pub reason: String,
}

#[napi(object)]
pub struct JsPoolPickOut {
    pub source: u32,
    pub index: u32,
}

#[napi(object)]
pub struct JsPullAdmissionMemberIn {
    pub meta: JsRaidMemberMetaIn,
    pub is_criminal: bool,
    pub level_allowed: bool,
    pub kit_matches: bool,
    pub shot_matches_and_stocked: bool,
}

fn map_member_meta(m: JsRaidMemberMetaIn) -> RaidMemberMeta {
    RaidMemberMeta {
        id: m.id,
        level: m.level,
        role: m.role.as_deref().and_then(RaidRole::parse),
        has_aggression: m.has_aggression,
        clan_id: m.clan_id,
        buff_mask4: (m.buff_mask4 & 0x0f) as u8,
    }
}

fn map_pool_picks(picks: Vec<(PoolSource, usize)>) -> Vec<JsPoolPickOut> {
    picks
        .into_iter()
        .map(|(src, idx)| JsPoolPickOut {
            source: match src {
                PoolSource::Kept => 0,
                PoolSource::Tank => 1,
                PoolSource::Healer => 2,
                PoolSource::Damage => 3,
            },
            index: idx as u32,
        })
        .collect()
}

#[napi]
pub fn bot_raid_policy_level_allowed(level: f64, boss_level: f64, max_allowed_level: f64) -> bool {
    raid_policy::level_allowed(level, boss_level, max_allowed_level)
}

#[napi]
pub fn bot_raid_policy_is_criminal(
    has_pk_profile: bool,
    strategy: String,
    karma: f64,
    pk: f64,
) -> bool {
    raid_policy::is_criminal(has_pk_profile, &strategy, karma, pk)
}

#[napi]
pub fn bot_raid_policy_role(
    is_music_fighter: bool,
    inferred_role: String,
    has_healing_skill: bool,
) -> Option<String> {
    raid_policy::raid_role(is_music_fighter, &inferred_role, has_healing_skill)
        .map(|r| r.as_str().to_string())
}

#[napi]
pub fn bot_raid_policy_candidate_power(
    is_damage: bool,
    effective_level: f64,
    state_level: f64,
    p_atk: f64,
    cycle: f64,
) -> f64 {
    raid_policy::candidate_power(is_damage, effective_level, state_level, p_atk, cycle)
}

#[napi]
pub fn bot_raid_policy_is_available(input: JsAvailableIn) -> bool {
    raid_policy::is_available(&AvailableIn {
        has_account_name: input.has_account_name,
        phase: &input.phase,
        level: input.level,
        class_id: input.class_id,
        activity: &input.activity,
        has_party: input.has_party,
        hp: input.hp,
        has_siege: input.has_siege,
        has_held: input.has_held,
        held_matches_prep: input.held_matches_prep,
        criminal: input.criminal,
        has_blocker: input.has_blocker,
        strategy: &input.strategy,
        party_request_priority: &input.party_request_priority,
        wait_until: input.wait_until,
        timestamp: input.timestamp,
    })
}

#[napi]
pub fn bot_raid_policy_compat_ok(
    ready: bool,
    disposition: String,
    diplomatic_enemy: bool,
    clan_diplomatic_enemy: bool,
    hostility: f64,
) -> bool {
    raid_policy::compat_ok(
        ready,
        &disposition,
        diplomatic_enemy,
        clan_diplomatic_enemy,
        hostility,
    )
}

#[napi]
pub fn bot_raid_policy_has_raid_buffs(members: Vec<JsRaidMemberMetaIn>) -> bool {
    let core: Vec<RaidMemberMeta> = members.into_iter().map(map_member_meta).collect();
    raid_policy::has_raid_buffs(&core)
}

#[napi]
pub fn bot_raid_policy_has_universal_raid_buffs(members: Vec<JsRaidMemberMetaIn>) -> bool {
    let core: Vec<RaidMemberMeta> = members.into_iter().map(map_member_meta).collect();
    raid_policy::has_universal_raid_buffs(&core)
}

#[napi]
pub fn bot_raid_policy_shortlist_healers(
    pool: Vec<JsRaidMemberMetaIn>,
    kept: Vec<JsRaidMemberMetaIn>,
    limit: u32,
) -> Vec<u32> {
    let core_pool: Vec<RaidMemberMeta> = pool.into_iter().map(map_member_meta).collect();
    let core_kept: Vec<RaidMemberMeta> = kept.into_iter().map(map_member_meta).collect();
    raid_policy::shortlist_healers(&core_pool, &core_kept, limit as usize)
        .into_iter()
        .map(|i| i as u32)
        .collect()
}

#[napi]
pub fn bot_raid_policy_composition(members: Vec<JsRaidMemberMetaIn>) -> JsCompositionOut {
    let core: Vec<RaidMemberMeta> = members.into_iter().map(map_member_meta).collect();
    let out = raid_policy::composition(&core);
    JsCompositionOut {
        ready: out.ready,
        tanks: out.tanks,
        healers: out.healers,
        damage: out.damage,
        reason: out.reason.to_string(),
    }
}

#[napi]
pub fn bot_raid_policy_select_replacements(
    kept: Vec<JsRaidMemberMetaIn>,
    tanks: Vec<JsRaidMemberMetaIn>,
    healers: Vec<JsRaidMemberMetaIn>,
    damage: Vec<JsRaidMemberMetaIn>,
    exclude_keys: Vec<String>,
) -> Option<Vec<JsPoolPickOut>> {
    let c_kept: Vec<RaidMemberMeta> = kept.into_iter().map(map_member_meta).collect();
    let c_tanks: Vec<RaidMemberMeta> = tanks.into_iter().map(map_member_meta).collect();
    let c_healers: Vec<RaidMemberMeta> = healers.into_iter().map(map_member_meta).collect();
    let c_damage: Vec<RaidMemberMeta> = damage.into_iter().map(map_member_meta).collect();
    raid_policy::select_replacements(&c_kept, &c_tanks, &c_healers, &c_damage, &exclude_keys)
        .map(map_pool_picks)
}

#[napi]
pub fn bot_raid_policy_repair_deferred(
    members: Vec<JsDeferredMemberIn>,
    healers: Vec<JsRaidMemberMetaIn>,
    damage: Vec<JsRaidMemberMetaIn>,
    exclude_keys: Vec<String>,
) -> Option<Vec<JsPoolPickOut>> {
    let c_members: Vec<Option<RaidMemberMeta>> = members
        .into_iter()
        .map(|m| {
            if m.present {
                Some(RaidMemberMeta {
                    id: m.id,
                    level: m.level,
                    role: m.role.as_deref().and_then(RaidRole::parse),
                    has_aggression: m.has_aggression,
                    clan_id: m.clan_id,
                    buff_mask4: (m.buff_mask4 & 0x0f) as u8,
                })
            } else {
                None
            }
        })
        .collect();
    let c_healers: Vec<RaidMemberMeta> = healers.into_iter().map(map_member_meta).collect();
    let c_damage: Vec<RaidMemberMeta> = damage.into_iter().map(map_member_meta).collect();
    raid_policy::repair_deferred_roster(&c_members, &c_healers, &c_damage, &exclude_keys)
        .map(map_pool_picks)
}

#[napi]
pub fn bot_raid_policy_level_shortlist(levels: Vec<f64>, limit: u32) -> Vec<u32> {
    raid_policy::level_shortlist(&levels, limit as usize)
        .into_iter()
        .map(|i| i as u32)
        .collect()
}

#[napi]
pub fn bot_raid_policy_rank_indices(ids: Vec<f64>, scores: Vec<f64>) -> Vec<u32> {
    raid_policy::rank_indices_desc_score_asc_id(&ids, &scores)
        .into_iter()
        .map(|i| i as u32)
        .collect()
}

#[napi]
pub fn bot_raid_policy_pull_admission(members: Vec<JsPullAdmissionMemberIn>) -> Option<String> {
    let core: Vec<PullAdmissionMemberIn> = members
        .into_iter()
        .map(|m| PullAdmissionMemberIn {
            meta: map_member_meta(m.meta),
            is_criminal: m.is_criminal,
            level_allowed: m.level_allowed,
            kit_matches: m.kit_matches,
            shot_matches_and_stocked: m.shot_matches_and_stocked,
        })
        .collect();
    raid_policy::pull_admission(&core).map(str::to_string)
}
