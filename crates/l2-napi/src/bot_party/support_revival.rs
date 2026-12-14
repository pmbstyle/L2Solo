//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::support_revival`.

use l2_bot_party_core::support_revival::{
    self as core, EncounterContextFlags, EncounterContextSeenAt, ResurrectSkillCandidate,
    RevivalProviderCandidate, RevivalTargetCandidate, SoloSelfHealCandidate, SupportActionKey,
    SupportEffectEntry, SupportSkillMeta,
};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. SoloSelfHeal (`bot_solo_self_heal_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsSoloSelfHealPace {
    pub dealt_per_ms: f64,
    pub taken_per_ms: f64,
}

#[napi(object)]
pub struct JsSoloSelfHealCandidate {
    pub limit: Option<f64>,
    pub amount: f64,
    pub mp: f64,
    pub cast_ms: f64,
    pub can_use: bool,
    pub ready_in_ms: f64,
}

#[napi(object)]
pub struct JsSoloSelfHealBetweenPick {
    pub index: u32,
    pub wait_ms: f64,
}

fn to_core_heal_candidates(items: &[JsSoloSelfHealCandidate]) -> Vec<SoloSelfHealCandidate> {
    items
        .iter()
        .map(|c| SoloSelfHealCandidate {
            limit: c.limit,
            amount: c.amount,
            mp: c.mp,
            cast_ms: c.cast_ms,
            can_use: c.can_use,
            ready_in_ms: c.ready_in_ms,
        })
        .collect()
}

#[napi]
pub fn bot_solo_self_heal_is_self_heal(
    skill_type: Option<String>,
    semantic_target: Option<String>,
    target_kind: Option<String>,
    periodic: bool,
) -> bool {
    core::solo_self_heal_is_self_heal(
        skill_type.as_deref(),
        semantic_target.as_deref(),
        target_kind.as_deref(),
        periodic,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_solo_self_heal_amount(
    skill_type: Option<String>,
    max_hp: f64,
    power: f64,
    received_multiplier: f64,
    periodic: bool,
    hot_heal: f64,
    hot_count: f64,
) -> f64 {
    core::solo_self_heal_amount(
        skill_type.as_deref(),
        max_hp,
        power,
        received_multiplier,
        periodic,
        hot_heal,
        hot_count,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_solo_self_heal_pace(
    start_at: f64,
    start_hp: f64,
    start_mob_hp: f64,
    start_healed: f64,
    at: f64,
    hp: f64,
    mob_hp: f64,
) -> JsSoloSelfHealPace {
    let out = core::solo_self_heal_pace(
        start_at,
        start_hp,
        start_mob_hp,
        start_healed,
        at,
        hp,
        mob_hp,
    );
    JsSoloSelfHealPace {
        dealt_per_ms: out.dealt_per_ms,
        taken_per_ms: out.taken_per_ms,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_solo_self_heal_pick_in_fight(
    hp: f64,
    max_hp: f64,
    mp: f64,
    mob_hp: f64,
    dealt_per_ms: f64,
    taken_per_ms: f64,
    cast_blocked: bool,
    candidates: Vec<JsSoloSelfHealCandidate>,
) -> Option<u32> {
    let cands = to_core_heal_candidates(&candidates);
    core::solo_self_heal_pick_in_fight(
        hp,
        max_hp,
        mp,
        mob_hp,
        dealt_per_ms,
        taken_per_ms,
        cast_blocked,
        &cands,
    )
    .map(|i| i as u32)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_solo_self_heal_pick_between_fights(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    sitting_hp_per_ms: f64,
    rest_ms_per_mp: f64,
    mp_line_ratio: f64,
    sits_for_mana: bool,
    wait: bool,
    cast_blocked: bool,
    candidates: Vec<JsSoloSelfHealCandidate>,
) -> Option<JsSoloSelfHealBetweenPick> {
    let cands = to_core_heal_candidates(&candidates);
    core::solo_self_heal_pick_between_fights(
        hp,
        max_hp,
        mp,
        max_mp,
        sitting_hp_per_ms,
        rest_ms_per_mp,
        mp_line_ratio,
        sits_for_mana,
        wait,
        cast_blocked,
        &cands,
    )
    .map(|p| JsSoloSelfHealBetweenPick {
        index: p.index as u32,
        wait_ms: p.wait_ms,
    })
}

// ---------------------------------------------------------------------------
// 2. PartyRevivalService (`bot_party_revival_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPartyRevivalConstants {
    pub timeout_ms: f64,
    pub approach_distance: f64,
    pub approach_stall_ms: f64,
    pub approach_retry_ms: f64,
    pub attempt_wait_grace_ms: f64,
    pub revive_animation_ms: f64,
    pub death_frustration_window_ms: f64,
    pub death_warning_count: u32,
    pub scroll_skill_id: i32,
    pub player_scroll_ids: Vec<i32>,
}

#[napi(object)]
pub struct JsNoteDeathResult {
    pub deaths: Vec<f64>,
    pub count: u32,
    pub warning: bool,
}

#[napi(object)]
pub struct JsResurrectSkillCandidate {
    pub can_use: bool,
    pub consumed_mp: f64,
    pub power: f64,
}

#[napi(object)]
pub struct JsPreserveCastResult {
    pub keep: bool,
    pub casting: bool,
    pub cast_finished_at: Option<f64>,
}

#[napi(object)]
pub struct JsAttemptProgressResult {
    pub stalled: bool,
    pub last_progress_at: f64,
    pub pos_x: f64,
    pub pos_y: f64,
    pub pos_z: f64,
}

#[napi(object)]
pub struct JsRevivalTargetCandidate {
    pub is_leader: bool,
    pub actor_id: f64,
}

#[napi(object)]
pub struct JsRevivalProviderCandidate {
    pub has_skill: bool,
    pub ready_to_cast: bool,
    pub is_healer: bool,
    pub distance: f64,
    pub actor_id: f64,
}

#[napi(object)]
pub struct JsRevivalProviderPick {
    pub index: u32,
    pub is_skill: bool,
}

#[napi(object)]
pub struct JsTownRespawnEval {
    pub respawn: bool,
    pub pause_started_at: Option<f64>,
    pub paused_ms: f64,
}

#[napi]
pub fn bot_party_revival_constants() -> JsPartyRevivalConstants {
    let c = core::party_revival_constants();
    JsPartyRevivalConstants {
        timeout_ms: c.timeout_ms,
        approach_distance: c.approach_distance,
        approach_stall_ms: c.approach_stall_ms,
        approach_retry_ms: c.approach_retry_ms,
        attempt_wait_grace_ms: c.attempt_wait_grace_ms,
        revive_animation_ms: c.revive_animation_ms,
        death_frustration_window_ms: c.death_frustration_window_ms,
        death_warning_count: c.death_warning_count,
        scroll_skill_id: c.scroll_skill_id,
        player_scroll_ids: c.player_scroll_ids,
    }
}

#[napi]
pub fn bot_party_revival_distance_3d(
    ax: f64,
    ay: f64,
    az: f64,
    bx: f64,
    by: f64,
    bz: f64,
) -> f64 {
    core::party_revival_distance_3d(ax, ay, az, bx, by, bz)
}

#[napi]
pub fn bot_party_revival_within_approach(
    px: f64,
    py: f64,
    pz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
) -> bool {
    core::party_revival_within_approach(px, py, pz, tx, ty, tz)
}

#[napi]
pub fn bot_party_revival_in_cast_range(
    px: f64,
    py: f64,
    tx: f64,
    ty: f64,
    distance: f64,
) -> bool {
    core::party_revival_in_cast_range(px, py, tx, ty, distance)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_party_revival_failure_still_valid(
    now: f64,
    until: f64,
    same_actors: bool,
    same_death_started_at: bool,
    px: f64,
    py: f64,
    pz: f64,
    fx: f64,
    fy: f64,
    fz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
    tox: f64,
    toy: f64,
    toz: f64,
) -> bool {
    core::party_revival_failure_still_valid(
        now,
        until,
        same_actors,
        same_death_started_at,
        px,
        py,
        pz,
        fx,
        fy,
        fz,
        tx,
        ty,
        tz,
        tox,
        toy,
        toz,
    )
}

#[napi]
pub fn bot_party_revival_note_companion_death(
    same_leader: bool,
    prev_deaths: Vec<f64>,
    now: f64,
) -> JsNoteDeathResult {
    let out = core::party_revival_note_companion_death(same_leader, &prev_deaths, now);
    JsNoteDeathResult {
        deaths: out.deaths,
        count: out.count,
        warning: out.warning,
    }
}

#[napi]
pub fn bot_party_revival_is_resurrection_skill(
    passive: bool,
    skill_type: Option<String>,
    target_kind: Option<String>,
) -> bool {
    core::party_revival_is_resurrection_skill(
        passive,
        skill_type.as_deref(),
        target_kind.as_deref(),
    )
}

#[napi]
pub fn bot_party_revival_is_scroll_item(item_id: i32, amount: f64) -> bool {
    core::party_revival_is_scroll_item(item_id, amount)
}

#[napi]
pub fn bot_party_revival_pick_resurrection_skill(
    actor_mp: f64,
    skills: Vec<JsResurrectSkillCandidate>,
) -> Option<u32> {
    let cands: Vec<ResurrectSkillCandidate> = skills
        .into_iter()
        .map(|s| ResurrectSkillCandidate {
            can_use: s.can_use,
            consumed_mp: s.consumed_mp,
            power: s.power,
        })
        .collect();
    core::party_revival_pick_resurrection_skill(actor_mp, &cands).map(|i| i as u32)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_party_revival_combat_resurrection_allowed(
    clan_command_active: bool,
    has_hot_bg_party: bool,
    party_companion: bool,
    raid_phase: Option<String>,
    tank_alive: bool,
    any_living_has_threats: bool,
    bg_party_hot: bool,
    bg_raid_failed: bool,
    bg_is_raid_objective: bool,
) -> bool {
    core::party_revival_combat_resurrection_allowed(
        clan_command_active,
        has_hot_bg_party,
        party_companion,
        raid_phase.as_deref(),
        tank_alive,
        any_living_has_threats,
        bg_party_hot,
        bg_raid_failed,
        bg_is_raid_objective,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_party_revival_safe_combat_provider(
    role: String,
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    consumed_mp: f64,
    under_direct_npc_attack: bool,
    any_living_low_hp: bool,
) -> bool {
    core::party_revival_safe_combat_provider(
        &role,
        hp,
        max_hp,
        mp,
        max_mp,
        consumed_mp,
        under_direct_npc_attack,
        any_living_low_hp,
    )
}

#[napi]
pub fn bot_party_revival_eval_preserve_cast(
    casting_resurrection: bool,
    attempt_casting: bool,
    cast_finished_at: Option<f64>,
    now: f64,
) -> JsPreserveCastResult {
    let out = core::party_revival_eval_preserve_cast(
        casting_resurrection,
        attempt_casting,
        cast_finished_at,
        now,
    );
    JsPreserveCastResult {
        keep: out.keep,
        casting: out.casting,
        cast_finished_at: out.cast_finished_at,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_party_revival_eval_attempt_progress(
    started_at: f64,
    last_progress_at: Option<f64>,
    cur_x: f64,
    cur_y: f64,
    cur_z: f64,
    prev_x: Option<f64>,
    prev_y: Option<f64>,
    prev_z: Option<f64>,
    attempt_casting: bool,
    rejected_path: bool,
    now: f64,
) -> JsAttemptProgressResult {
    let out = core::party_revival_eval_attempt_progress(
        started_at,
        last_progress_at,
        cur_x,
        cur_y,
        cur_z,
        prev_x,
        prev_y,
        prev_z,
        attempt_casting,
        rejected_path,
        now,
    );
    JsAttemptProgressResult {
        stalled: out.stalled,
        last_progress_at: out.last_progress_at,
        pos_x: out.pos_x,
        pos_y: out.pos_y,
        pos_z: out.pos_z,
    }
}

#[napi]
pub fn bot_party_revival_pick_target(
    candidates: Vec<JsRevivalTargetCandidate>,
) -> Option<u32> {
    let cands: Vec<RevivalTargetCandidate> = candidates
        .into_iter()
        .map(|c| RevivalTargetCandidate {
            is_leader: c.is_leader,
            actor_id: c.actor_id,
        })
        .collect();
    core::party_revival_pick_target(&cands).map(|i| i as u32)
}

#[napi]
pub fn bot_party_revival_pick_provider(
    providers: Vec<JsRevivalProviderCandidate>,
    allow_scroll_fallback: bool,
) -> Option<JsRevivalProviderPick> {
    let cands: Vec<RevivalProviderCandidate> = providers
        .into_iter()
        .map(|p| RevivalProviderCandidate {
            has_skill: p.has_skill,
            ready_to_cast: p.ready_to_cast,
            is_healer: p.is_healer,
            distance: p.distance,
            actor_id: p.actor_id,
        })
        .collect();
    core::party_revival_pick_provider(&cands, allow_scroll_fallback).map(|p| {
        JsRevivalProviderPick {
            index: p.index as u32,
            is_skill: p.is_skill,
        }
    })
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_party_revival_eval_town_respawn(
    in_combat_hold: bool,
    combat_pause_started_at: Option<f64>,
    combat_paused_ms: f64,
    death_timer_start: Option<f64>,
    has_living: bool,
    single_living_cannot_resurrect: bool,
    attempt_grace_active: bool,
    now: f64,
) -> JsTownRespawnEval {
    let out = core::party_revival_eval_town_respawn(
        in_combat_hold,
        combat_pause_started_at,
        combat_paused_ms,
        death_timer_start,
        has_living,
        single_living_cannot_resurrect,
        attempt_grace_active,
        now,
    );
    JsTownRespawnEval {
        respawn: out.respawn,
        pause_started_at: out.pause_started_at,
        paused_ms: out.paused_ms,
    }
}

// ---------------------------------------------------------------------------
// 3. BotSupportPlanner (`bot_support_plan_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsSupportPlanConstants {
    pub refresh_threshold_ms: f64,
    pub cast_reservation_ms: f64,
    pub pending_support_cast_timeout_ms: f64,
    pub min_support_mp_ratio: f64,
    pub encounter_context_cache_ms: f64,
    pub encounter_context_hold_ms: f64,
    pub party_action_cache_ms: f64,
}

#[napi(object)]
pub struct JsEncounterContextFlags {
    pub undead: bool,
    pub poison: bool,
    pub mental: bool,
    pub bleed: bool,
    pub stun: bool,
    pub fire: bool,
    pub water: bool,
    pub wind: bool,
    pub earth: bool,
    pub elemental: bool,
}

#[napi(object)]
pub struct JsEncounterContextSeenAt {
    pub undead: Option<f64>,
    pub poison: Option<f64>,
    pub mental: Option<f64>,
    pub bleed: Option<f64>,
    pub stun: Option<f64>,
    pub fire: Option<f64>,
    pub water: Option<f64>,
    pub wind: Option<f64>,
    pub earth: Option<f64>,
    pub elemental: Option<f64>,
}

#[napi(object)]
pub struct JsEncounterContextResult {
    pub context: JsEncounterContextFlags,
    pub seen_at: JsEncounterContextSeenAt,
}

#[napi(object)]
pub struct JsSupportEffectEntry {
    pub id: f64,
    pub key: String,
    pub category: Option<String>,
    pub effect_type: String,
    pub stack_family: Option<String>,
    pub stack_order: f64,
    pub level: f64,
    pub toggle: bool,
    pub expires_at: f64,
    pub stat_keys: Vec<String>,
}

#[napi(object)]
pub struct JsSupportBuffCapacity {
    pub allowed: i32,
    pub used: i32,
}

#[napi(object)]
pub struct JsSupportSkillMeta {
    pub self_id: f64,
    pub level: f64,
    pub duration_ms: f64,
    pub effect: Option<String>,
    pub stack_family: Option<String>,
    pub stack_order: f64,
    pub is_dance: bool,
    pub stat_keys: Vec<String>,
}

#[napi(object)]
pub struct JsSupportActionKey {
    pub is_party_target: bool,
    pub is_party_music: bool,
    pub puller: bool,
    pub leader: bool,
    pub skill_level: f64,
    pub provider_is_healer: bool,
    pub provider_mp: f64,
    pub provider_order: f64,
}

fn to_core_effects(items: Vec<JsSupportEffectEntry>) -> Vec<SupportEffectEntry> {
    items
        .into_iter()
        .map(|e| SupportEffectEntry {
            id: e.id,
            key: e.key,
            category: e.category,
            effect_type: e.effect_type,
            stack_family: e.stack_family,
            stack_order: e.stack_order,
            level: e.level,
            toggle: e.toggle,
            expires_at: e.expires_at,
            stat_keys: e.stat_keys,
        })
        .collect()
}

fn to_core_action_key(k: &JsSupportActionKey) -> SupportActionKey {
    SupportActionKey {
        is_party_target: k.is_party_target,
        is_party_music: k.is_party_music,
        puller: k.puller,
        leader: k.leader,
        skill_level: k.skill_level,
        provider_is_healer: k.provider_is_healer,
        provider_mp: k.provider_mp,
        provider_order: k.provider_order,
    }
}

#[napi]
pub fn bot_support_plan_constants() -> JsSupportPlanConstants {
    let c = core::support_plan_constants();
    JsSupportPlanConstants {
        refresh_threshold_ms: c.refresh_threshold_ms,
        cast_reservation_ms: c.cast_reservation_ms,
        pending_support_cast_timeout_ms: c.pending_support_cast_timeout_ms,
        min_support_mp_ratio: c.min_support_mp_ratio,
        encounter_context_cache_ms: c.encounter_context_cache_ms,
        encounter_context_hold_ms: c.encounter_context_hold_ms,
        party_action_cache_ms: c.party_action_cache_ms,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_support_plan_is_support_skill(
    passive: bool,
    skill_type: Option<String>,
    consumed_hp: f64,
    effect_type: Option<String>,
    effect: Option<String>,
    semantic_target: Option<String>,
    excluded_effects: Vec<String>,
) -> bool {
    core::support_plan_is_support_skill(
        passive,
        skill_type.as_deref(),
        consumed_hp,
        effect_type.as_deref(),
        effect.as_deref(),
        semantic_target.as_deref(),
        &excluded_effects,
    )
}

#[napi]
pub fn bot_support_plan_party_aura_radius(
    semantic_target: Option<String>,
    target_kind: Option<String>,
    radius: f64,
) -> Option<f64> {
    core::support_plan_party_aura_radius(
        semantic_target.as_deref(),
        target_kind.as_deref(),
        radius,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_support_plan_party_aura_can_reach(
    semantic_target: Option<String>,
    target_kind: Option<String>,
    radius: f64,
    px: Option<f64>,
    py: Option<f64>,
    tx: Option<f64>,
    ty: Option<f64>,
) -> bool {
    core::support_plan_party_aura_can_reach(
        semantic_target.as_deref(),
        target_kind.as_deref(),
        radius,
        px,
        py,
        tx,
        ty,
    )
}

#[napi]
pub fn bot_support_plan_in_caster_aura_range(
    radius: f64,
    px: Option<f64>,
    py: Option<f64>,
    tx: Option<f64>,
    ty: Option<f64>,
) -> bool {
    core::support_plan_in_caster_aura_range(radius, px, py, tx, ty)
}

#[napi]
pub fn bot_support_plan_eval_encounter_context(
    any_npc_undead: bool,
    any_member_pvp_defense: bool,
    npc_names_lower: String,
    skill_tokens_lower: String,
    prev_seen_at: Option<JsEncounterContextSeenAt>,
    now: f64,
) -> JsEncounterContextResult {
    let prev = prev_seen_at.map(|s| EncounterContextSeenAt {
        undead: s.undead,
        poison: s.poison,
        mental: s.mental,
        bleed: s.bleed,
        stun: s.stun,
        fire: s.fire,
        water: s.water,
        wind: s.wind,
        earth: s.earth,
        elemental: s.elemental,
    });
    let out = core::support_plan_eval_encounter_context(
        any_npc_undead,
        any_member_pvp_defense,
        &npc_names_lower,
        &skill_tokens_lower,
        prev,
        now,
    );
    JsEncounterContextResult {
        context: JsEncounterContextFlags {
            undead: out.context.undead,
            poison: out.context.poison,
            mental: out.context.mental,
            bleed: out.context.bleed,
            stun: out.context.stun,
            fire: out.context.fire,
            water: out.context.water,
            wind: out.context.wind,
            earth: out.context.earth,
            elemental: out.context.elemental,
        },
        seen_at: JsEncounterContextSeenAt {
            undead: out.seen_at.undead,
            poison: out.seen_at.poison,
            mental: out.seen_at.mental,
            bleed: out.seen_at.bleed,
            stun: out.seen_at.stun,
            fire: out.seen_at.fire,
            water: out.seen_at.water,
            wind: out.seen_at.wind,
            earth: out.seen_at.earth,
            elemental: out.seen_at.elemental,
        },
    }
}

#[napi]
pub fn bot_support_plan_situational_useful(
    effect: Option<String>,
    ctx: JsEncounterContextFlags,
) -> bool {
    let flags = EncounterContextFlags {
        undead: ctx.undead,
        poison: ctx.poison,
        mental: ctx.mental,
        bleed: ctx.bleed,
        stun: ctx.stun,
        fire: ctx.fire,
        water: ctx.water,
        wind: ctx.wind,
        earth: ctx.earth,
        elemental: ctx.elemental,
    };
    core::support_plan_situational_useful(effect.as_deref(), &flags)
}

#[napi]
pub fn bot_support_plan_needs_role_check(effect: Option<String>) -> bool {
    core::support_plan_needs_role_check(effect.as_deref())
}

#[napi]
pub fn bot_support_plan_individual_role_allowed(
    effect: Option<String>,
    role: String,
) -> bool {
    core::support_plan_individual_role_allowed(effect.as_deref(), &role)
}

#[napi]
pub fn bot_support_plan_is_party_music(is_dance: bool, effect: Option<String>) -> bool {
    core::support_plan_is_party_music(is_dance, effect.as_deref())
}

#[napi]
pub fn bot_support_plan_refresh_threshold_ms(duration_ms: f64) -> f64 {
    core::support_plan_refresh_threshold_ms(duration_ms)
}

#[napi]
pub fn bot_support_plan_buff_capacity(
    effects: Vec<JsSupportEffectEntry>,
) -> JsSupportBuffCapacity {
    let effs = to_core_effects(effects);
    let cap = core::support_plan_buff_capacity(&effs);
    JsSupportBuffCapacity {
        allowed: cap.allowed,
        used: cap.used,
    }
}

#[napi]
pub fn bot_support_plan_has_buff_capacity(
    skill_effect: Option<String>,
    skill_effect_type: Option<String>,
    skill_toggle: bool,
    skill_stack_family: Option<String>,
    effects: Vec<JsSupportEffectEntry>,
) -> bool {
    let effs = to_core_effects(effects);
    core::support_plan_has_buff_capacity(
        skill_effect.as_deref(),
        skill_effect_type.as_deref(),
        skill_toggle,
        skill_stack_family.as_deref(),
        &effs,
    )
}

#[napi]
pub fn bot_support_plan_needs_skill(
    skill: JsSupportSkillMeta,
    effects: Vec<JsSupportEffectEntry>,
    now: f64,
) -> bool {
    let meta = SupportSkillMeta {
        self_id: skill.self_id,
        level: skill.level,
        duration_ms: skill.duration_ms,
        effect: skill.effect,
        stack_family: skill.stack_family,
        stack_order: skill.stack_order,
        is_dance: skill.is_dance,
        stat_keys: skill.stat_keys,
    };
    let effs = to_core_effects(effects);
    core::support_plan_needs_skill(&meta, &effs, now)
}

#[napi]
pub fn bot_support_plan_support_key(stat_keys: Vec<String>, effect: Option<String>) -> String {
    core::support_plan_support_key(&stat_keys, effect.as_deref())
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_support_plan_can_start_cast(
    can_cast: bool,
    can_use_skill: bool,
    mp: f64,
    max_mp: f64,
    silenced: bool,
    towards: bool,
    hits: bool,
    casts: bool,
    allow_attack_interrupt: bool,
) -> bool {
    core::support_plan_can_start_cast(
        can_cast,
        can_use_skill,
        mp,
        max_mp,
        silenced,
        towards,
        hits,
        casts,
        allow_attack_interrupt,
    )
}

#[napi]
pub fn bot_support_plan_eval_reservation(hit_time: f64, now: f64) -> f64 {
    core::support_plan_eval_reservation(hit_time, now)
}

#[napi]
pub fn bot_support_plan_action_compare(
    a: JsSupportActionKey,
    b: JsSupportActionKey,
    party_music_last: bool,
) -> i32 {
    core::support_plan_action_compare(&to_core_action_key(&a), &to_core_action_key(&b), party_music_last)
}

#[napi]
pub fn bot_support_plan_pick_best_action(
    actions: Vec<JsSupportActionKey>,
    party_music_last: bool,
) -> Option<u32> {
    let keys: Vec<SupportActionKey> = actions.iter().map(to_core_action_key).collect();
    core::support_plan_pick_best_action(&keys, party_music_last).map(|i| i as u32)
}
