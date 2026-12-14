//! Thin, worker-safe Node-API bindings for `l2_bot_party_core::tactics_utility`.

use l2_bot_party_core::tactics_utility::{self as core, BuffActorInput, BuffCandidateInput, BuffEffectInput, BuffSkillRef, BuffUsefulInput, LootDemandInput, LootExistingRequest, PvpCombatStrengthInput, PvpEvaluateInput, SeedSpotInput, SeedStateInput};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. BotLootEtiquette
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsLootConstants {
    pub adena_id: i32,
    pub request_range: f64,
    pub request_ttl_ms: f64,
    pub request_cooldown_ms: f64,
    pub player_request_cooldown_ms: f64,
    pub ignore_penalty_range: f64,
    pub max_pending_requests: u32,
    pub min_demand_score: f64,
}

#[napi(object)]
pub struct JsLootItemInfo {
    pub self_id: i32,
    pub name: String,
    pub kind: String,
    pub price: f64,
    pub rank: String,
    pub p_atk: f64,
    pub m_atk: f64,
    pub stackable: bool,
    pub weapon: bool,
    pub armor: bool,
    pub material: bool,
    pub recipe: bool,
    pub shot: bool,
    pub potion: bool,
    pub scroll: bool,
    pub equipment: bool,
    pub consumable: bool,
}

#[napi(object)]
pub struct JsLootDemandInput {
    pub role: String,
    pub caster_role: bool,
    pub caster_weapon: bool,
    pub armor_kind: String,
    pub suitable_weapon: bool,
    pub is_fist_class: bool,
    pub uses_shield: bool,
    pub candidate_weapon_score: f64,
    pub current_weapon_score: f64,
    pub item_name: String,
    pub item_kind: String,
    pub price: f64,
    pub weapon: bool,
    pub armor: bool,
    pub shot: bool,
    pub potion: bool,
    pub scroll: bool,
}

#[napi(object)]
pub struct JsLootDemandOutput {
    pub score: f64,
    pub reasons: Vec<String>,
    pub reason: String,
}

#[napi(object)]
pub struct JsLootExistingRequest {
    pub bot_id: f64,
    pub self_id: i32,
    pub expires_at: f64,
    pub fulfilled: bool,
}

#[napi(object)]
pub struct JsLootMovedItem {
    pub self_id: i32,
    pub count: f64,
}

#[napi]
pub fn bot_loot_etiquette_constants() -> JsLootConstants {
    let c = core::loot_constants();
    JsLootConstants {
        adena_id: c.adena_id,
        request_range: c.request_range,
        request_ttl_ms: c.request_ttl_ms,
        request_cooldown_ms: c.request_cooldown_ms,
        player_request_cooldown_ms: c.player_request_cooldown_ms,
        ignore_penalty_range: c.ignore_penalty_range,
        max_pending_requests: c.max_pending_requests,
        min_demand_score: c.min_demand_score,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_loot_etiquette_item_info(
    self_id: i32,
    name: Option<String>,
    kind: Option<String>,
    price: f64,
    rank: Option<String>,
    p_atk: f64,
    m_atk: f64,
    stackable: bool,
    consumable: bool,
) -> JsLootItemInfo {
    let info = core::loot_build_item_info(
        self_id,
        name.as_deref(),
        kind.as_deref(),
        price,
        rank.as_deref(),
        p_atk,
        m_atk,
        stackable,
        consumable,
    );
    JsLootItemInfo {
        self_id: info.self_id,
        name: info.name,
        kind: info.kind,
        price: info.price,
        rank: info.rank,
        p_atk: info.p_atk,
        m_atk: info.m_atk,
        stackable: info.stackable,
        weapon: info.weapon,
        armor: info.armor,
        material: info.material,
        recipe: info.recipe,
        shot: info.shot,
        potion: info.potion,
        scroll: info.scroll,
        equipment: info.equipment,
        consumable: info.consumable,
    }
}

#[napi]
pub fn bot_loot_etiquette_is_notable(
    self_id: i32,
    kind: String,
    equipment: bool,
    price: f64,
    amount: f64,
) -> bool {
    core::loot_is_notable(self_id, &kind, equipment, price, amount)
}

#[napi]
pub fn bot_loot_etiquette_item_demand(input: JsLootDemandInput) -> JsLootDemandOutput {
    let out = core::loot_item_demand(&LootDemandInput {
        role: &input.role,
        caster_role: input.caster_role,
        caster_weapon: input.caster_weapon,
        armor_kind: &input.armor_kind,
        suitable_weapon: input.suitable_weapon,
        is_fist_class: input.is_fist_class,
        uses_shield: input.uses_shield,
        candidate_weapon_score: input.candidate_weapon_score,
        current_weapon_score: input.current_weapon_score,
        item_name: &input.item_name,
        item_kind: &input.item_kind,
        price: input.price,
        weapon: input.weapon,
        armor: input.armor,
        shot: input.shot,
        potion: input.potion,
        scroll: input.scroll,
    });
    JsLootDemandOutput {
        score: out.score,
        reasons: out.reasons,
        reason: out.reason,
    }
}

fn to_core_requests(requests: &[JsLootExistingRequest]) -> Vec<LootExistingRequest> {
    requests
        .iter()
        .map(|r| LootExistingRequest {
            bot_id: r.bot_id,
            self_id: r.self_id,
            expires_at: r.expires_at,
            fulfilled: r.fulfilled,
        })
        .collect()
}

#[napi]
pub fn bot_loot_etiquette_can_player_receive_request(
    requests: Vec<JsLootExistingRequest>,
    player_last_request_at: f64,
    now: f64,
) -> bool {
    let reqs = to_core_requests(&requests);
    core::loot_can_player_receive_request(&reqs, player_last_request_at, now)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_loot_etiquette_is_candidate_eligible(
    bot_id: f64,
    self_id: i32,
    bot_last_request_at: f64,
    now: f64,
    bx: f64,
    by: f64,
    bz: f64,
    nx: f64,
    ny: f64,
    nz: f64,
    requests: Vec<JsLootExistingRequest>,
) -> bool {
    let reqs = to_core_requests(&requests);
    core::loot_is_candidate_eligible(
        bot_id,
        self_id,
        bot_last_request_at,
        now,
        bx,
        by,
        bz,
        nx,
        ny,
        nz,
        &reqs,
    )
}

#[napi]
pub fn bot_loot_etiquette_pick_best_candidate(scores: Vec<f64>) -> Option<u32> {
    core::loot_pick_best_candidate(&scores).map(|idx| idx as u32)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_loot_etiquette_should_record_ignored_request(
    valid_actors: bool,
    same_follow_session: bool,
    party_companion: bool,
    bot_dead: bool,
    px: f64,
    py: f64,
    pz: f64,
    bx: f64,
    by: f64,
    bz: f64,
) -> bool {
    core::loot_should_record_ignored_request(
        valid_actors,
        same_follow_session,
        party_companion,
        bot_dead,
        px,
        py,
        pz,
        bx,
        by,
        bz,
    )
}

#[napi]
pub fn bot_loot_etiquette_match_trade_request(
    requests: Vec<JsLootExistingRequest>,
    bot_id: f64,
    moved_items: Vec<JsLootMovedItem>,
    now: f64,
) -> Option<u32> {
    let reqs = to_core_requests(&requests);
    let moved: Vec<(i32, f64)> = moved_items
        .into_iter()
        .map(|m| (m.self_id, m.count))
        .collect();
    core::loot_match_trade_request(&reqs, bot_id, &moved, now).map(|idx| idx as u32)
}

// ---------------------------------------------------------------------------
// 2. BotPvpRisk
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPvpEvaluateInput {
    pub hp_ratio: f64,
    pub mp_ratio: f64,
    pub allies: f64,
    pub role: String,
    pub targeted_by_threat: bool,
    pub willing: bool,
    pub verdict: String,
    pub aggression: f64,
}

#[napi(object)]
pub struct JsPvpEvaluateOutput {
    pub action: String,
    pub score: f64,
    pub reasons: Vec<String>,
}

#[napi(object)]
pub struct JsPvpCombatStrengthInput {
    pub level: f64,
    pub gear_value: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub resources: f64,
    pub offense: f64,
    pub speed: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub potion_stock: f64,
    pub summon_power: f64,
}

#[napi(object)]
pub struct JsPvpCombatStrengthOutput {
    pub level: f64,
    pub gear_value: f64,
    pub hp_ratio: f64,
    pub mp_ratio: f64,
    pub cp_ratio: f64,
    pub combat_factor: f64,
    pub supply_factor: f64,
    pub summon_power: f64,
    pub power: f64,
}

#[napi(object)]
pub struct JsPvpDefenseOutput {
    pub action: String,
    pub reasons: Vec<String>,
    pub base_retreat_chance: f64,
}

#[napi]
pub fn bot_pvp_risk_same_clan(a_clan_id: f64, b_clan_id: f64) -> bool {
    core::pvp_same_clan(a_clan_id, b_clan_id)
}

#[napi]
pub fn bot_pvp_risk_same_party(
    both_present: bool,
    same_leader: bool,
    a_companion: bool,
    b_companion: bool,
    a_party_id: Option<String>,
    b_party_id: Option<String>,
) -> bool {
    core::pvp_same_party(
        both_present,
        same_leader,
        a_companion,
        b_companion,
        a_party_id.as_deref(),
        b_party_id.as_deref(),
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pvp_risk_is_combat_ally(
    actors_valid: bool,
    same_actor: bool,
    other_id: f64,
    threat_id: f64,
    other_online: bool,
    other_dead: bool,
    same_clan_or_party: bool,
    other_target_id: f64,
) -> bool {
    core::pvp_is_combat_ally(
        actors_valid,
        same_actor,
        other_id,
        threat_id,
        other_online,
        other_dead,
        same_clan_or_party,
        other_target_id,
    )
}

#[napi]
pub fn bot_pvp_risk_evaluate(input: JsPvpEvaluateInput) -> JsPvpEvaluateOutput {
    let out = core::pvp_evaluate(&PvpEvaluateInput {
        hp_ratio: input.hp_ratio,
        mp_ratio: input.mp_ratio,
        allies: input.allies,
        role: &input.role,
        targeted_by_threat: input.targeted_by_threat,
        willing: input.willing,
        verdict: &input.verdict,
        aggression: input.aggression,
    });
    JsPvpEvaluateOutput {
        action: out.action,
        score: out.score,
        reasons: out.reasons,
    }
}

#[napi]
pub fn bot_pvp_risk_ratio(value: f64, max: f64, fallback: f64) -> f64 {
    core::pvp_ratio(value, max, fallback)
}

#[napi]
pub fn bot_pvp_risk_combat_strength(
    input: JsPvpCombatStrengthInput,
) -> JsPvpCombatStrengthOutput {
    let out = core::pvp_combat_strength(&PvpCombatStrengthInput {
        level: input.level,
        gear_value: input.gear_value,
        hp: input.hp,
        max_hp: input.max_hp,
        mp: input.mp,
        max_mp: input.max_mp,
        cp: input.cp,
        max_cp: input.max_cp,
        resources: input.resources,
        offense: input.offense,
        speed: input.speed,
        p_def: input.p_def,
        m_def: input.m_def,
        potion_stock: input.potion_stock,
        summon_power: input.summon_power,
    });
    JsPvpCombatStrengthOutput {
        level: out.level,
        gear_value: out.gear_value,
        hp_ratio: out.hp_ratio,
        mp_ratio: out.mp_ratio,
        cp_ratio: out.cp_ratio,
        combat_factor: out.combat_factor,
        supply_factor: out.supply_factor,
        summon_power: out.summon_power,
        power: out.power,
    }
}

#[napi]
pub fn bot_pvp_risk_defense_decision(
    fight: bool,
    caution: f64,
    resilience: f64,
) -> JsPvpDefenseOutput {
    let out = core::pvp_defense_decision(fight, caution, resilience);
    JsPvpDefenseOutput {
        action: out.action,
        reasons: out.reasons,
        base_retreat_chance: out.base_retreat_chance,
    }
}

// ---------------------------------------------------------------------------
// 3. PopulationSeedPlanner
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsStarterRegionCenter {
    pub loc_x: f64,
    pub loc_y: f64,
}

#[napi(object)]
pub struct JsStarterRegion {
    pub id: String,
    pub center: JsStarterRegionCenter,
    pub radius: f64,
}

#[napi(object)]
pub struct JsSeedStateInput {
    pub activity: Option<String>,
    pub account_name: String,
    pub level: f64,
    pub spot_id: String,
    pub population_wave: f64,
    pub starter_region: String,
}

#[napi(object)]
pub struct JsSeedSpotInput {
    pub orig_idx: u32,
    pub id: String,
    pub id_locale_rank: u32,
    pub min_level: f64,
    pub avg_level: f64,
    pub raid_boss: bool,
    pub loc_x: f64,
    pub loc_y: f64,
}

#[napi(object)]
pub struct JsNamedCount {
    pub name: String,
    pub count: u32,
}

#[napi(object)]
pub struct JsSeedSnapshotOutput {
    pub playing: u32,
    pub playing_population: u32,
    pub average_level: f64,
    pub population: u32,
    pub latest_wave: f64,
    pub latest_cohort_average_level: f64,
    pub population_by_starter_region: Vec<JsNamedCount>,
    pub has_regional_population: bool,
    pub spots: Vec<JsNamedCount>,
    pub has_population_seed: bool,
}

#[napi(object)]
pub struct JsSeedSlotRef {
    pub orig_idx: u32,
    pub starter_region: String,
}

#[napi(object)]
pub struct JsSeedPlanOutput {
    pub snapshot: JsSeedSnapshotOutput,
    pub max_population: f64,
    pub level_threshold: f64,
    pub wave: f64,
    pub target_population: f64,
    pub new_bots_needed: u32,
    pub regional_targets: Vec<JsNamedCount>,
    pub regional_missing: Vec<JsNamedCount>,
    pub eligible_indices: Vec<u32>,
    pub planned_slots: Vec<JsSeedSlotRef>,
    pub missing_slots: Vec<JsSeedSlotRef>,
}

fn to_core_states(states: Vec<JsSeedStateInput>) -> Vec<SeedStateInput> {
    states
        .into_iter()
        .map(|s| SeedStateInput {
            activity: s.activity,
            account_name: s.account_name,
            level: s.level,
            spot_id: s.spot_id,
            population_wave: s.population_wave,
            starter_region: s.starter_region,
        })
        .collect()
}

fn to_core_spots(spots: Vec<JsSeedSpotInput>) -> Vec<SeedSpotInput> {
    spots
        .into_iter()
        .map(|s| SeedSpotInput {
            orig_idx: s.orig_idx,
            id: s.id,
            id_locale_rank: s.id_locale_rank,
            min_level: s.min_level,
            avg_level: s.avg_level,
            raid_boss: s.raid_boss,
            loc_x: s.loc_x,
            loc_y: s.loc_y,
        })
        .collect()
}

fn map_named_counts(items: Vec<(String, u32)>) -> Vec<JsNamedCount> {
    items
        .into_iter()
        .map(|(name, count)| JsNamedCount { name, count })
        .collect()
}

fn map_snapshot_out(snap: core::SeedSnapshotOutput) -> JsSeedSnapshotOutput {
    JsSeedSnapshotOutput {
        playing: snap.playing,
        playing_population: snap.playing_population,
        average_level: snap.average_level,
        population: snap.population,
        latest_wave: snap.latest_wave,
        latest_cohort_average_level: snap.latest_cohort_average_level,
        population_by_starter_region: map_named_counts(snap.population_by_starter_region),
        has_regional_population: snap.has_regional_population,
        spots: map_named_counts(snap.spots),
        has_population_seed: snap.has_population_seed,
    }
}

fn map_slot_refs(items: Vec<core::SeedSlotRef>) -> Vec<JsSeedSlotRef> {
    items
        .into_iter()
        .map(|s| JsSeedSlotRef {
            orig_idx: s.orig_idx,
            starter_region: s.starter_region,
        })
        .collect()
}

#[napi]
pub fn bot_seed_plan_starter_regions() -> Vec<JsStarterRegion> {
    core::STARTER_REGIONS
        .iter()
        .map(|r| JsStarterRegion {
            id: r.id.to_string(),
            center: JsStarterRegionCenter {
                loc_x: r.loc_x,
                loc_y: r.loc_y,
            },
            radius: r.radius,
        })
        .collect()
}

#[napi]
pub fn bot_seed_plan_is_playing(activity: Option<String>) -> bool {
    core::seed_is_playing(activity.as_deref())
}

#[napi]
pub fn bot_seed_plan_wave_level_threshold(multiplier: f64) -> f64 {
    core::seed_wave_level_threshold(multiplier)
}

#[napi]
pub fn bot_seed_plan_next_wave(
    has_population_seed: bool,
    latest_wave: f64,
    latest_cohort_average_level: f64,
    level_threshold: f64,
) -> f64 {
    core::seed_next_wave(
        has_population_seed,
        latest_wave,
        latest_cohort_average_level,
        level_threshold,
    )
}

#[napi]
pub fn bot_seed_plan_batch_size(
    new_bots_needed: f64,
    missing_len: f64,
    configured_batch: f64,
) -> f64 {
    core::seed_batch_size(new_bots_needed, missing_len, configured_batch)
}

#[napi]
pub fn bot_seed_plan_snapshot(states: Vec<JsSeedStateInput>) -> JsSeedSnapshotOutput {
    let core_states = to_core_states(states);
    map_snapshot_out(core::seed_snapshot(&core_states))
}

#[napi]
pub fn bot_seed_plan_eligible_spots(profiles: Vec<JsSeedSpotInput>, max_mob_level: f64) -> Vec<u32> {
    let core_spots = to_core_spots(profiles);
    core::seed_eligible_spots(&core_spots, max_mob_level)
}

#[napi]
pub fn bot_seed_plan_starter_slots(
    spots: Vec<JsSeedSpotInput>,
    bots_per_race: f64,
    waves: f64,
    shares: Vec<f64>,
) -> Vec<JsSeedSlotRef> {
    let core_spots = to_core_spots(spots);
    map_slot_refs(core::seed_starter_slots(
        &core_spots,
        bots_per_race,
        waves,
        &shares,
    ))
}

#[napi]
pub fn bot_seed_plan_compute(
    profiles: Vec<JsSeedSpotInput>,
    states: Vec<JsSeedStateInput>,
    max_population: f64,
    bots_per_race: f64,
    progression_multiplier: f64,
    shares: Vec<f64>,
) -> JsSeedPlanOutput {
    let core_spots = to_core_spots(profiles);
    let core_states = to_core_states(states);
    let out = core::seed_plan(
        &core_spots,
        &core_states,
        max_population,
        bots_per_race,
        progression_multiplier,
        &shares,
    );
    JsSeedPlanOutput {
        snapshot: map_snapshot_out(out.snapshot),
        max_population: out.max_population,
        level_threshold: out.level_threshold,
        wave: out.wave,
        target_population: out.target_population,
        new_bots_needed: out.new_bots_needed,
        regional_targets: map_named_counts(out.regional_targets),
        regional_missing: map_named_counts(out.regional_missing),
        eligible_indices: out.eligible_indices,
        planned_slots: map_slot_refs(out.planned_slots),
        missing_slots: map_slot_refs(out.missing_slots),
    }
}

// ---------------------------------------------------------------------------
// 4. PartyBuffLoadout
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBuffPair {
    pub key: String,
    pub value: String,
}

#[napi(object)]
pub struct JsBuffPriority {
    pub key: String,
    pub priority: f64,
}

#[napi(object)]
pub struct JsBuffTables {
    pub aliases: Vec<JsBuffPair>,
    pub stack_families: Vec<JsBuffPair>,
    pub priorities: Vec<JsBuffPriority>,
    pub situational: Vec<JsBuffPair>,
}

#[napi(object)]
pub struct JsBuffUsefulInput {
    pub effect_raw: String,
    pub can_target_ok: bool,
    pub context_tags: Vec<String>,
    pub role: String,
    pub role_class_id: Option<i32>,
    pub uses_caster_weapon_combat: bool,
    pub has_equipped_weapon: bool,
    pub has_melee_weapon: bool,
    pub class_policy_might: Option<bool>,
    pub class_policy_key: Option<bool>,
}

#[napi(object)]
pub struct JsBuffEffectInput {
    pub key: String,
    pub stack_family: Option<String>,
    pub included_in_buff_count: bool,
    pub dispellable: bool,
    pub is_buff: bool,
    pub is_debuff: bool,
}

#[napi(object)]
pub struct JsBuffActorInput {
    pub in_party_actors: bool,
    pub effects: Vec<JsBuffEffectInput>,
}

#[napi(object)]
pub struct JsBuffSkillRef {
    pub is_aura: bool,
    pub effect_raw: String,
    pub stack_family: Option<String>,
    pub aura_actors: Vec<u32>,
}

#[napi(object)]
pub struct JsBuffCandidateInput {
    pub skill_idx: u32,
    pub group_idx: u32,
    pub is_aura: bool,
    pub effect_raw: String,
    pub stack_family: Option<String>,
    pub group_locale_rank: u32,
    pub stack_order: f64,
    pub level: f64,
    pub consumed_mp: f64,
    pub provider_id: f64,
    pub skill_self_id: f64,
    pub recipients: Vec<u32>,
    pub beneficiaries_count: u32,
}

#[napi(object)]
pub struct JsBuffChosenOutput {
    pub skill_idx: u32,
    pub group_idx: u32,
    pub key: String,
    pub group: String,
    pub priority: f64,
    pub efficiency: f64,
}

#[napi(object)]
pub struct JsBuffSelectedActor {
    pub actor_idx: u32,
    pub keys: Vec<String>,
}

#[napi(object)]
pub struct JsBuffBuildOutput {
    pub chosen: Vec<JsBuffChosenOutput>,
    pub selected: Vec<JsBuffSelectedActor>,
}

#[napi]
pub fn bot_party_buff_tables() -> JsBuffTables {
    JsBuffTables {
        aliases: core::BUFF_ALIASES
            .iter()
            .map(|&(k, v)| JsBuffPair {
                key: k.to_string(),
                value: v.to_string(),
            })
            .collect(),
        stack_families: core::BUFF_STACK_FAMILIES
            .iter()
            .map(|&(k, v)| JsBuffPair {
                key: k.to_string(),
                value: v.to_string(),
            })
            .collect(),
        priorities: core::BUFF_PRIORITIES
            .iter()
            .map(|&(k, p)| JsBuffPriority {
                key: k.to_string(),
                priority: p,
            })
            .collect(),
        situational: core::BUFF_SITUATIONAL
            .iter()
            .map(|&(k, v)| JsBuffPair {
                key: k.to_string(),
                value: v.to_string(),
            })
            .collect(),
    }
}

#[napi]
pub fn bot_party_buff_normalize(value: String) -> String {
    core::buff_normalize(&value)
}

#[napi]
pub fn bot_party_buff_family(key: String, stack_family: Option<String>) -> String {
    core::buff_family(&key, stack_family.as_deref())
}

#[napi]
pub fn bot_party_buff_raid_recovery_families(uses_caster_weapon_combat: bool) -> Vec<String> {
    core::buff_raid_recovery_families(uses_caster_weapon_combat)
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[napi]
pub fn bot_party_buff_can_target(effect: String, has_shield: Option<bool>) -> bool {
    core::buff_can_target(&effect, has_shield)
}

#[napi]
pub fn bot_party_buff_is_useful(input: JsBuffUsefulInput) -> bool {
    core::buff_is_useful(&BuffUsefulInput {
        effect_raw: &input.effect_raw,
        can_target_ok: input.can_target_ok,
        context_tags: &input.context_tags,
        role: &input.role,
        role_class_id: input.role_class_id,
        uses_caster_weapon_combat: input.uses_caster_weapon_combat,
        has_equipped_weapon: input.has_equipped_weapon,
        has_melee_weapon: input.has_melee_weapon,
        class_policy_might: input.class_policy_might,
        class_policy_key: input.class_policy_key,
    })
}

#[napi]
pub fn bot_party_buff_build(
    party_actor_count: u32,
    actors: Vec<JsBuffActorInput>,
    skills: Vec<JsBuffSkillRef>,
    candidates: Vec<JsBuffCandidateInput>,
    prefer_group_buffs: bool,
    buff_limit: u32,
    debuff_reserved_slots: u32,
) -> JsBuffBuildOutput {
    let core_actors: Vec<BuffActorInput> = actors
        .into_iter()
        .map(|a| BuffActorInput {
            in_party_actors: a.in_party_actors,
            effects: a
                .effects
                .into_iter()
                .map(|e| BuffEffectInput {
                    key: e.key,
                    stack_family: e.stack_family,
                    included_in_buff_count: e.included_in_buff_count,
                    dispellable: e.dispellable,
                    is_buff: e.is_buff,
                    is_debuff: e.is_debuff,
                })
                .collect(),
        })
        .collect();
    let core_skills: Vec<BuffSkillRef> = skills
        .into_iter()
        .map(|s| BuffSkillRef {
            is_aura: s.is_aura,
            effect_raw: s.effect_raw,
            stack_family: s.stack_family,
            aura_actors: s.aura_actors,
        })
        .collect();
    let core_cands: Vec<BuffCandidateInput> = candidates
        .into_iter()
        .map(|c| BuffCandidateInput {
            skill_idx: c.skill_idx,
            group_idx: c.group_idx,
            is_aura: c.is_aura,
            effect_raw: c.effect_raw,
            stack_family: c.stack_family,
            group_locale_rank: c.group_locale_rank,
            stack_order: c.stack_order,
            level: c.level,
            consumed_mp: c.consumed_mp,
            provider_id: c.provider_id,
            skill_self_id: c.skill_self_id,
            recipients: c.recipients,
            beneficiaries_count: c.beneficiaries_count,
        })
        .collect();

    let out = core::buff_build(
        party_actor_count as usize,
        &core_actors,
        &core_skills,
        &core_cands,
        prefer_group_buffs,
        buff_limit,
        debuff_reserved_slots,
    );

    JsBuffBuildOutput {
        chosen: out
            .chosen
            .into_iter()
            .map(|c| JsBuffChosenOutput {
                skill_idx: c.skill_idx,
                group_idx: c.group_idx,
                key: c.key,
                group: c.group,
                priority: c.priority,
                efficiency: c.efficiency,
            })
            .collect(),
        selected: out
            .selected
            .into_iter()
            .map(|(actor_idx, keys)| JsBuffSelectedActor { actor_idx, keys })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// 5. RestPolicy
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsRestLine {
    pub hp: f64,
    pub mp: f64,
}

#[napi(object)]
pub struct JsRestThresholds {
    pub solo: JsRestLine,
    pub party: JsRestLine,
    pub locked: JsRestLine,
    pub rested: JsRestLine,
}

#[napi]
pub fn bot_rest_policy_thresholds() -> JsRestThresholds {
    let t = core::rest_thresholds();
    JsRestThresholds {
        solo: JsRestLine {
            hp: t.solo.hp,
            mp: t.solo.mp,
        },
        party: JsRestLine {
            hp: t.party.hp,
            mp: t.party.mp,
        },
        locked: JsRestLine {
            hp: t.locked.hp,
            mp: t.locked.mp,
        },
        rested: JsRestLine {
            hp: t.rested.hp,
            mp: t.rested.mp,
        },
    }
}

#[napi]
pub fn bot_rest_policy_pet_rested(has_pet: bool, pet_healable: bool, pet_ratio: f64) -> bool {
    core::rest_pet_rested(has_pet, pet_healable, pet_ratio)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_rest_policy_below_lines(
    hp_ratio: f64,
    mp_ratio: f64,
    mana_rule: bool,
    party: bool,
    locked: bool,
    has_pet: bool,
    pet_healable: bool,
    pet_ratio: f64,
) -> bool {
    core::rest_below_lines(
        hp_ratio,
        mp_ratio,
        mana_rule,
        party,
        locked,
        has_pet,
        pet_healable,
        pet_ratio,
    )
}

#[napi]
pub fn bot_rest_policy_rested_line(caution: f64) -> JsRestLine {
    let line = core::rest_rested_line(caution);
    JsRestLine {
        hp: line.hp,
        mp: line.mp,
    }
}

#[napi]
pub fn bot_rest_policy_party_hunt_line(is_healer: bool) -> JsRestLine {
    let line = core::rest_party_hunt_line(is_healer);
    JsRestLine {
        hp: line.hp,
        mp: line.mp,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_rest_policy_rest_over(
    vitals_hp: f64,
    vitals_max_hp: f64,
    vitals_mp: f64,
    vitals_max_mp: f64,
    mana: bool,
    party: bool,
    whole: bool,
    caution: f64,
    line_hp: Option<f64>,
    line_mp: Option<f64>,
    has_pet: bool,
    pet_healable: bool,
    pet_ratio: f64,
) -> bool {
    core::rest_over(
        vitals_hp,
        vitals_max_hp,
        vitals_mp,
        vitals_max_mp,
        mana,
        party,
        whole,
        caution,
        line_hp,
        line_mp,
        has_pet,
        pet_healable,
        pet_ratio,
    )
}

#[napi]
pub fn bot_rest_policy_raid_ready(
    vitals_hp: f64,
    vitals_max_hp: f64,
    vitals_mp: f64,
    vitals_max_mp: f64,
    paid_hp: f64,
    paid_mp: f64,
    rests_for_mana_party: bool,
) -> bool {
    core::rest_raid_ready(
        vitals_hp,
        vitals_max_hp,
        vitals_mp,
        vitals_max_mp,
        paid_hp,
        paid_mp,
        rests_for_mana_party,
    )
}

#[napi]
pub fn bot_rest_policy_sits_to_rest(
    seated_hp: f64,
    seated_mp: f64,
    standing_hp: f64,
    standing_mp: f64,
    missing_hp: f64,
    missing_mp: f64,
    mana: bool,
) -> bool {
    core::rest_sits_to_rest(
        seated_hp,
        seated_mp,
        standing_hp,
        standing_mp,
        missing_hp,
        missing_mp,
        mana,
    )
}
