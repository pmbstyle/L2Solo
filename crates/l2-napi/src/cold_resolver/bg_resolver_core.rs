//! Thin, `worker_threads`-safe Node-API bindings for `l2_cold_resolver_core::bg_resolver_core`.
//! All exported functions are coarse-grained domain kernels prefixed `cold_res_bg_*` (JS: `coldResBg*`).

use l2_bot_travel_core::spot_index_ground::buff_useful as travel_buff_useful;
use l2_cold_resolver_core::bg_resolver_core::{
    self, BuffActorInput, BuffSkillInput, ChooseMusicInput, DeathRecoveryInput, EffectSnapshot,
    MusicSkillInput, MusicTargetInput, SoloPreGateInput, SoloRoundFinalizeInput,
    SoloRoundPlanInput, SpotEntryShareInput, TravelInput,
};
use napi_derive::napi;

#[napi(object)]
pub struct JsBgEffectSnapshot {
    pub key: String,
    pub id: u32,
    pub level: f64,
    pub effect_type: String,
    pub toggle: bool,
    pub dispellable: bool,
    pub expires_at: Option<f64>,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub reg_hp: f64,
    pub run_spd_add: f64,
    pub p_atk_mul: f64,
    pub p_def_mul: f64,
    pub p_atk_spd_mul: f64,
    pub cast_spd_mul: f64,
    pub m_atk_mul: f64,
}

impl From<JsBgEffectSnapshot> for EffectSnapshot {
    fn from(v: JsBgEffectSnapshot) -> Self {
        Self {
            key: v.key,
            id: v.id,
            level: v.level,
            effect_type: v.effect_type,
            toggle: v.toggle,
            dispellable: v.dispellable,
            expires_at: v.expires_at,
            stack_family: v.stack_family,
            stack_order: v.stack_order,
            reg_hp: v.reg_hp,
            run_spd_add: v.run_spd_add,
            p_atk_mul: v.p_atk_mul,
            p_def_mul: v.p_def_mul,
            p_atk_spd_mul: v.p_atk_spd_mul,
            cast_spd_mul: v.cast_spd_mul,
            m_atk_mul: v.m_atk_mul,
        }
    }
}

// ============================================================================
// 1. Travel
// ============================================================================

#[napi(object)]
pub struct JsBgTravelIn {
    pub bot_name: String,
    pub from_x: f64,
    pub from_y: f64,
    pub from_z: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub to_z: f64,
    pub started_at: f64,
    pub arrival_at: f64,
    pub timestamp: f64,
    pub town_name: Option<String>,
    pub region_name: Option<String>,
    pub current_region: Option<String>,
    pub via_town: Option<String>,
    pub station_id: Option<String>,
    pub reason: Option<String>,
    pub method: Option<String>,
    pub arrival_activity: Option<String>,
    pub arrival_event: Option<String>,
    pub has_travel_spot_id: bool,
    pub clear_market_return: bool,
}

#[napi(object)]
pub struct JsBgTravelOut {
    pub activity: String,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub arrived: bool,
    pub progress: f64,
    pub use_travel_spot_id: bool,
    pub clear_travel: bool,
    pub clear_market_return: bool,
    pub next_resolve_at: f64,
    pub current_region: Option<String>,
    pub event_type: Option<String>,
    pub event_summary: Option<String>,
    pub event_weight: Option<f64>,
    pub meta_town_name: Option<String>,
    pub meta_station_id: Option<String>,
    pub meta_reason: Option<String>,
    pub debug_town_name: Option<String>,
    pub debug_arrival_activity: String,
}

#[napi]
pub fn cold_res_bg_resolve_travel(input: JsBgTravelIn) -> JsBgTravelOut {
    let out = bg_resolver_core::resolve_travel(&TravelInput {
        bot_name: input.bot_name,
        from_x: input.from_x,
        from_y: input.from_y,
        from_z: input.from_z,
        to_x: input.to_x,
        to_y: input.to_y,
        to_z: input.to_z,
        started_at: input.started_at,
        arrival_at: input.arrival_at,
        timestamp: input.timestamp,
        town_name: input.town_name,
        region_name: input.region_name,
        current_region: input.current_region,
        via_town: input.via_town,
        station_id: input.station_id,
        reason: input.reason,
        method: input.method,
        arrival_activity: input.arrival_activity,
        arrival_event: input.arrival_event,
        has_travel_spot_id: input.has_travel_spot_id,
        clear_market_return: input.clear_market_return,
    });
    JsBgTravelOut {
        activity: out.activity,
        loc_x: out.loc_x,
        loc_y: out.loc_y,
        loc_z: out.loc_z,
        arrived: out.arrived,
        progress: out.progress,
        use_travel_spot_id: out.use_travel_spot_id,
        clear_travel: out.clear_travel,
        clear_market_return: out.clear_market_return,
        next_resolve_at: out.next_resolve_at,
        current_region: out.current_region,
        event_type: out.event_type,
        event_summary: out.event_summary,
        event_weight: out.event_weight,
        meta_town_name: out.meta_town_name,
        meta_station_id: out.meta_station_id,
        meta_reason: out.meta_reason,
        debug_town_name: out.debug_town_name,
        debug_arrival_activity: out.debug_arrival_activity,
    }
}

// ============================================================================
// 2. Death recovery
// ============================================================================

#[napi(object)]
pub struct JsBgDeathRecoveryIn {
    pub bot_name: String,
    pub current_region: Option<String>,
    pub pvp_recover_until: f64,
    pub timestamp: f64,
    pub died_at: f64,
    pub max_hp: f64,
    pub max_mp: f64,
    pub mp: f64,
}

#[napi(object)]
pub struct JsBgDeathRecoveryOut {
    pub pvp_pending: bool,
    pub next_resolve_at: f64,
    pub done_at: f64,
    pub respawn_delay_ms: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub start_at: f64,
    pub clear_pvp: bool,
    pub event_summary: String,
}

#[napi]
pub fn cold_res_bg_resolve_death_recovery(input: JsBgDeathRecoveryIn) -> JsBgDeathRecoveryOut {
    let out = bg_resolver_core::resolve_death_recovery(&DeathRecoveryInput {
        bot_name: input.bot_name,
        current_region: input.current_region,
        pvp_recover_until: input.pvp_recover_until,
        timestamp: input.timestamp,
        died_at: input.died_at,
        max_hp: input.max_hp,
        max_mp: input.max_mp,
        mp: input.mp,
    });
    JsBgDeathRecoveryOut {
        pvp_pending: out.pvp_pending,
        next_resolve_at: out.next_resolve_at,
        done_at: out.done_at,
        respawn_delay_ms: out.respawn_delay_ms,
        hp: out.hp,
        max_hp: out.max_hp,
        mp: out.mp,
        max_mp: out.max_mp,
        start_at: out.start_at,
        clear_pvp: out.clear_pvp,
        event_summary: out.event_summary,
    }
}

// ============================================================================
// 3. Solo pre-round gate & round plan / finalize
// ============================================================================

#[napi(object)]
pub struct JsBgSoloPreGateIn {
    pub bot_name: String,
    pub activity: String,
    pub hp: f64,
    pub karma_blocks_town: bool,
    pub raid_supply_expires_at: Option<f64>,
    pub has_supply_errand: bool,
    pub supply_errand_expires_at: f64,
    pub supply_errand_native_meeting: bool,
    pub has_market_return: bool,
    pub current_region: Option<String>,
    pub home_region: Option<String>,
    pub has_spot: bool,
    pub timestamp: f64,
}

#[napi(object)]
pub struct JsBgSoloPreGateOut {
    pub action: String,
    pub patch_activity: Option<String>,
    pub clear_travel: bool,
    pub clear_supply_errand: bool,
    pub last_reason: Option<String>,
    pub use_spot_on_recovery: bool,
    pub region_out: Option<String>,
    pub event_type: Option<String>,
    pub event_summary: Option<String>,
    pub event_weight: Option<f64>,
    pub event_wait: Option<String>,
    pub next_resolve_at: f64,
    pub debug_reason: Option<String>,
    pub debug_activity: Option<String>,
    pub include_fights_wins: bool,
}

#[napi]
pub fn cold_res_bg_solo_pre_gate(input: JsBgSoloPreGateIn) -> Option<JsBgSoloPreGateOut> {
    let out = bg_resolver_core::solo_pre_gate(&SoloPreGateInput {
        bot_name: input.bot_name,
        activity: input.activity,
        hp: input.hp,
        karma_blocks_town: input.karma_blocks_town,
        raid_supply_expires_at: input.raid_supply_expires_at,
        has_supply_errand: input.has_supply_errand,
        supply_errand_expires_at: input.supply_errand_expires_at,
        supply_errand_native_meeting: input.supply_errand_native_meeting,
        has_market_return: input.has_market_return,
        current_region: input.current_region,
        home_region: input.home_region,
        has_spot: input.has_spot,
        timestamp: input.timestamp,
    })?;
    Some(JsBgSoloPreGateOut {
        action: out.action,
        patch_activity: out.patch_activity,
        clear_travel: out.clear_travel,
        clear_supply_errand: out.clear_supply_errand,
        last_reason: out.last_reason,
        use_spot_on_recovery: out.use_spot_on_recovery,
        region_out: out.region_out,
        event_type: out.event_type,
        event_summary: out.event_summary,
        event_weight: out.event_weight,
        event_wait: out.event_wait,
        next_resolve_at: out.next_resolve_at,
        debug_reason: out.debug_reason,
        debug_activity: out.debug_activity,
        include_fights_wins: out.include_fights_wins,
    })
}

#[napi(object)]
pub struct JsBgSpotEntryShareIn {
    pub count: f64,
    pub production: Option<f64>,
    pub share: Option<f64>,
}

#[napi(object)]
pub struct JsBgSoloRoundPlanIn {
    pub spot_density: f64,
    pub spawn_area: Option<f64>,
    pub raid_boss: bool,
    pub entries: Vec<JsBgSpotEntryShareIn>,
    pub has_shares: bool,
    pub run_spd: f64,
    pub attack_reach: f64,
    pub elapsed_ms: f64,
    pub spot_hunters: f64,
    pub has_share_spot_match: bool,
    pub prev_carry: f64,
    pub timestamp: f64,
}

#[napi(object)]
pub struct JsBgSoloRoundPlanOut {
    pub round_start: f64,
    pub density: f64,
    pub walk_ms: f64,
    pub fights: f64,
    pub share: Option<f64>,
    pub share_mobs: f64,
    pub action_budget: f64,
}

#[napi]
pub fn cold_res_bg_solo_round_plan(input: JsBgSoloRoundPlanIn) -> JsBgSoloRoundPlanOut {
    let entries = input
        .entries
        .into_iter()
        .map(|e| SpotEntryShareInput {
            count: e.count,
            production: e.production,
            share: e.share,
        })
        .collect();
    let out = bg_resolver_core::solo_round_plan(&SoloRoundPlanInput {
        spot_density: input.spot_density,
        spawn_area: input.spawn_area,
        raid_boss: input.raid_boss,
        entries,
        has_shares: input.has_shares,
        run_spd: input.run_spd,
        attack_reach: input.attack_reach,
        elapsed_ms: input.elapsed_ms,
        spot_hunters: input.spot_hunters,
        has_share_spot_match: input.has_share_spot_match,
        prev_carry: input.prev_carry,
        timestamp: input.timestamp,
    });
    JsBgSoloRoundPlanOut {
        round_start: out.round_start,
        density: out.density,
        walk_ms: out.walk_ms,
        fights: out.fights,
        share: out.share,
        share_mobs: out.share_mobs,
        action_budget: out.action_budget,
    }
}

#[napi(object)]
pub struct JsBgSoloRoundFinalizeIn {
    pub bot_name: String,
    pub spot_name: String,
    pub no_prey: bool,
    pub unhuntable: bool,
    pub share: Option<f64>,
    pub share_mobs: f64,
    pub mobs_killed: f64,
    pub wins: f64,
    pub died: bool,
    pub done_at: f64,
    pub rest_until: Option<f64>,
    pub rng_roll: f64,
}

#[napi(object)]
pub struct JsBgSoloRoundFinalizeOut {
    pub carry_out: Option<f64>,
    pub empty_ground_action: i32,
    pub next_resolve_at: f64,
    pub hunt_event_summary: Option<String>,
    pub hunt_event_weight: Option<f64>,
}

#[napi]
pub fn cold_res_bg_solo_round_finalize(
    input: JsBgSoloRoundFinalizeIn,
) -> JsBgSoloRoundFinalizeOut {
    let out = bg_resolver_core::solo_round_finalize(&SoloRoundFinalizeInput {
        bot_name: input.bot_name,
        spot_name: input.spot_name,
        no_prey: input.no_prey,
        unhuntable: input.unhuntable,
        share: input.share,
        share_mobs: input.share_mobs,
        mobs_killed: input.mobs_killed,
        wins: input.wins,
        died: input.died,
        done_at: input.done_at,
        rest_until: input.rest_until,
        rng_roll: input.rng_roll,
    });
    JsBgSoloRoundFinalizeOut {
        carry_out: out.carry_out,
        empty_ground_action: out.empty_ground_action,
        next_resolve_at: out.next_resolve_at,
        hunt_event_summary: out.hunt_event_summary,
        hunt_event_weight: out.hunt_event_weight,
    }
}

// ============================================================================
// 4. Buff planning, held check, stack replacement
// ============================================================================

#[napi(object)]
pub struct JsBgBuffActorIn {
    pub id: f64,
    pub dead: bool,
    pub clan_id: f64,
    pub weapon_mask: u32,
    pub class_id: f64,
    pub role: String,
    pub is_party_caster_support: bool,
    pub is_caster: bool,
    pub has_shield: bool,
    pub weapon_kind: String,
    pub effects: Vec<JsBgEffectSnapshot>,
}

#[napi(object)]
pub struct JsBgBuffSkillIn {
    pub provider_idx: u32,
    pub skill_idx: u32,
    pub self_id: u32,
    pub level: f64,
    pub mp: f64,
    pub buff_time: f64,
    pub duration_ms: Option<f64>,
    pub effect: String,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub target: String,
    pub is_dance: bool,
    pub skill_type: String,
    pub has_condition: bool,
    pub weapons_allowed: u32,
    pub passive: bool,
    pub effect_type: String,
    pub cooldown_until: f64,
}

#[napi(object)]
pub struct JsBgPlannedBuffAction {
    pub provider_idx: u32,
    pub skill_idx: u32,
    pub recipient_indices: Vec<u32>,
}

fn to_buff_actor(a: JsBgBuffActorIn) -> BuffActorInput {
    BuffActorInput {
        id: a.id,
        dead: a.dead,
        clan_id: a.clan_id,
        weapon_mask: a.weapon_mask,
        class_id: a.class_id,
        role: a.role,
        is_party_caster_support: a.is_party_caster_support,
        is_caster: a.is_caster,
        has_shield: a.has_shield,
        weapon_kind: a.weapon_kind,
        effects: a.effects.into_iter().map(Into::into).collect(),
    }
}

fn to_buff_skill(sk: JsBgBuffSkillIn) -> BuffSkillInput {
    BuffSkillInput {
        provider_idx: sk.provider_idx,
        skill_idx: sk.skill_idx,
        self_id: sk.self_id,
        level: sk.level,
        mp: sk.mp,
        buff_time: sk.buff_time,
        duration_ms: sk.duration_ms,
        effect: sk.effect,
        stack_family: sk.stack_family,
        stack_order: sk.stack_order,
        target: sk.target,
        is_dance: sk.is_dance,
        skill_type: sk.skill_type,
        has_condition: sk.has_condition,
        weapons_allowed: sk.weapons_allowed,
        passive: sk.passive,
        effect_type: sk.effect_type,
        cooldown_until: sk.cooldown_until,
    }
}

#[napi]
pub fn cold_res_bg_plan_buffs(
    actors: Vec<JsBgBuffActorIn>,
    skills: Vec<JsBgBuffSkillIn>,
    timestamp: f64,
    self_buffs: bool,
) -> Vec<JsBgPlannedBuffAction> {
    let actors_in: Vec<BuffActorInput> = actors.into_iter().map(to_buff_actor).collect();
    let skills_in: Vec<BuffSkillInput> = skills.into_iter().map(to_buff_skill).collect();
    bg_resolver_core::plan_buffs(&actors_in, &skills_in, timestamp, self_buffs, travel_buff_useful)
        .into_iter()
        .map(|p| JsBgPlannedBuffAction {
            provider_idx: p.provider_idx,
            skill_idx: p.skill_idx,
            recipient_indices: p.recipient_indices,
        })
        .collect()
}

#[napi]
pub fn cold_res_bg_buff_due_any(
    actor: JsBgBuffActorIn,
    skills: Vec<JsBgBuffSkillIn>,
    mp: f64,
    timestamp: f64,
) -> bool {
    let actor_in = to_buff_actor(actor);
    let skills_in: Vec<BuffSkillInput> = skills.into_iter().map(to_buff_skill).collect();
    bg_resolver_core::buff_due_any(&actor_in, &skills_in, mp, timestamp, travel_buff_useful)
}

#[napi(object)]
pub struct JsBgReplaceBuffOut {
    pub accepted: bool,
    pub kept_indices: Vec<u32>,
}

#[napi]
pub fn cold_res_bg_replace_cold_buff(
    effects: Vec<JsBgEffectSnapshot>,
    next_effect: JsBgEffectSnapshot,
    at: f64,
) -> JsBgReplaceBuffOut {
    let effects_in: Vec<EffectSnapshot> = effects.into_iter().map(Into::into).collect();
    let next_in: EffectSnapshot = next_effect.into();
    let out = bg_resolver_core::replace_cold_buff(&effects_in, &next_in, at);
    JsBgReplaceBuffOut {
        accepted: out.accepted,
        kept_indices: out.kept_indices,
    }
}

// ============================================================================
// 5. Music selection
// ============================================================================

#[napi(object)]
pub struct JsBgMusicSkillIn {
    pub self_id: u32,
    pub cost: f64,
    pub duration_ms: f64,
    pub radius: f64,
    pub effect: String,
    pub p_atk_mul: f64,
    pub p_atk_spd_mul: f64,
    pub p_crit_rate_mul: f64,
    pub p_crit_damage_mul: f64,
}

#[napi(object)]
pub struct JsBgMusicTargetIn {
    pub hp: f64,
    pub loc_x: Option<f64>,
    pub loc_y: Option<f64>,
    pub is_caster: bool,
    pub is_mage: bool,
    pub effects: Vec<JsBgEffectSnapshot>,
}

#[napi(object)]
pub struct JsBgChooseMusicIn {
    pub provider_mp: f64,
    pub provider_loc_x: Option<f64>,
    pub provider_loc_y: Option<f64>,
    pub provider_critical: f64,
    pub provider_rest_ms_per_mp: f64,
    pub skills: Vec<JsBgMusicSkillIn>,
    pub targets: Vec<JsBgMusicTargetIn>,
    pub timestamp: f64,
    pub solo: bool,
    pub hunt: bool,
    pub mob_undead: bool,
}

#[napi(object)]
pub struct JsBgChooseMusicOut {
    pub skill_idx: u32,
    pub cost: f64,
    pub affected_indices: Vec<u32>,
}

#[napi]
pub fn cold_res_bg_choose_music(input: JsBgChooseMusicIn) -> Option<JsBgChooseMusicOut> {
    let out = bg_resolver_core::choose_music(&ChooseMusicInput {
        provider_mp: input.provider_mp,
        provider_loc_x: input.provider_loc_x,
        provider_loc_y: input.provider_loc_y,
        provider_critical: input.provider_critical,
        provider_rest_ms_per_mp: input.provider_rest_ms_per_mp,
        skills: input
            .skills
            .into_iter()
            .map(|s| MusicSkillInput {
                self_id: s.self_id,
                cost: s.cost,
                duration_ms: s.duration_ms,
                radius: s.radius,
                effect: s.effect,
                p_atk_mul: s.p_atk_mul,
                p_atk_spd_mul: s.p_atk_spd_mul,
                p_crit_rate_mul: s.p_crit_rate_mul,
                p_crit_damage_mul: s.p_crit_damage_mul,
            })
            .collect(),
        targets: input
            .targets
            .into_iter()
            .map(|t| MusicTargetInput {
                hp: t.hp,
                loc_x: t.loc_x,
                loc_y: t.loc_y,
                is_caster: t.is_caster,
                is_mage: t.is_mage,
                effects: t.effects.into_iter().map(Into::into).collect(),
            })
            .collect(),
        timestamp: input.timestamp,
        solo: input.solo,
        hunt: input.hunt,
        mob_undead: input.mob_undead,
    })?;
    Some(JsBgChooseMusicOut {
        skill_idx: out.skill_idx,
        cost: out.cost,
        affected_indices: out.affected_indices,
    })
}
