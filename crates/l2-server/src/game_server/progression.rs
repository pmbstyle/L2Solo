//! Player progression: monster-kill EXP/SP rewards and the shared
//! level-up/refresh packet helpers.
//!
//! Mirrors the pre-cutover `NpcDied` -> `ExperienceReward` / `LevelUp` path
//! for the native server: `MobExperience` level-gap factor, solo share
//! rounding, `ProgressionRates` preset x rate, `expMul` effect multiplier
//! (including the Expertise grade penalty), `ProgressionCap` cap/award/level
//! resolution (Lean-verified integer core), durable persistence, and the
//! `ConsoleText`/`SocialAction`/`UserInfo`/`SkillsList`/`StatusUpdate`
//! refresh sequence.

use l2_c4_protocol::game_responses::{
    encode_add_shortcut, encode_console_text, encode_social_action, encode_status_update,
    ConsoleParam,
};
use l2_c4_protocol::social_responses::encode_skills_list;
use l2_cold_world_core::karma::karma_lost_for_experience;
use l2_cold_world_core::rewards::{
    c4_scale_kill_reward, calc_strong_type_kill_rewards, kill_base_rewards, progression_preset_multiplier,
    OverhitInput,
};
use l2_cold_world_core::rng::js_round;
use l2_hot_combat_core::distance_2d;
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
use l2_progression_verified::resolve_exp_progression;

use super::aoi::broadcast_to_player_and_viewers;
use super::*;
use crate::persistence::NewSkillSpec;

/// C4 `EXPAND_INVENTORY` skill id (1372) used for `UserInfo` inventory limit.
const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;
/// `ConsoleText` caption ids (`ConsoleText.js`).
const CONSOLE_EARNED_EXP_AND_SP: i32 = 95;
const CONSOLE_LEVEL_UP: i32 = 96;
/// `SocialAction` id for the level-up animation.
const SOCIAL_ACTION_LEVEL_UP: i32 = 15;
/// Kill EXP/SP reward radius around the corpse (`NpcDied.PARTY_REWARD_RADIUS`).
const KILL_REWARD_RADIUS: f64 = 2500.0;

pub(super) fn is_pending_appear(state: &WorldState, conn_id: u64) -> bool {
    state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.pending_appear.is_some())
}

pub(super) fn mark_pending_skills_list(state: &mut WorldState, conn_id: u64) {
    if let Some(pending) = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_appear.as_mut())
    {
        pending.needs_skills_list = true;
    }
}

pub(super) fn mark_pending_shortcut_refresh(state: &mut WorldState, conn_id: u64) {
    if let Some(pending) = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_appear.as_mut())
    {
        pending.needs_shortcut_refresh = true;
    }
}

pub(super) fn mark_pending_ex_storage_max_count(state: &mut WorldState, conn_id: u64) {
    if let Some(pending) = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_appear.as_mut())
    {
        pending.needs_ex_storage_max_count = true;
    }
}

pub(super) fn mark_pending_status_update(
    state: &mut WorldState,
    conn_id: u64,
    include_exp_and_load: bool,
) {
    if let Some(pending) = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_appear.as_mut())
    {
        pending.needs_status_update =
            Some(pending.needs_status_update.unwrap_or(false) || include_exp_and_load);
    }
}

pub(super) fn mark_pending_summon_effect_refresh(state: &mut WorldState, conn_id: u64) {
    if let Some(pending) = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_appear.as_mut())
    {
        pending.needs_summon_effect_refresh = true;
    }
}

/// Takes the overhit context recorded by the killing hit for `npc_id` when it
/// belongs to `attacker_id`; a mismatch (or no context) yields an ordinary hit.
/// Consuming at the very start of the kill-reward path guarantees a stale
/// context can never leak to a later killer.
pub(super) fn take_overhit_input(
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
) -> OverhitInput {
    match state.npc_world.overhit_context.remove(&npc_id) {
        Some((context_attacker, input)) if context_attacker == attacker_id => input,
        _ => OverhitInput::none(),
    }
}

/// Actor `expMul` effect multiplier (Expertise grade penalty and EXP buffs),
/// shared by monster-kill and quest EXP awards.
pub(super) fn actor_exp_mul(
    world_data: &LoadedWorldData,
    state: &WorldState,
    conn_id: u64,
    ch: &crate::persistence::CharacterRecord,
    now_ms: u64,
) -> f64 {
    let Some(session) = state.sessions.get(&conn_id) else {
        return 1.0;
    };
    let seated = session.actor.as_ref().is_some_and(|actor| actor.seated);
    let moving = state
        .hot_world
        .get_entity(ch.id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
    let base_mods = super::effects::compute_modifiers(&session.effects, now_ms);
    let effects = session.effects.clone();
    let walking = session.walking;
    super::stat_sources::resolve_stat_additions_with_effects(
        world_data,
        ch,
        &base_mods,
        &effects,
        now_ms,
        seated,
        walking,
        moving,
    )
    .additions
    .mods
    .exp_mul
}

/// Sends `CharInfo` to viewers and `RelationChanged` to known actors after the
/// actor's karma changed (death karma wash or karma-on-EXP gain).
pub(super) fn broadcast_karma_change(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = super::items::refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        conn_id,
        false,
        true,
        false,
        outbound,
    );
    super::death::broadcast_relation_changed_to_neighbors(store, state, conn_id, outbound);
}

/// `ExperienceReward` karma wash on accepted EXP: a chaotic character washes
/// karma using the Chronicle 4 level-scaled karma-per-EXP factor
/// (`floor((accepted_exp / table[level]) / 15.0)`, capped by karma held),
/// persists it, and refreshes `CharInfo`/`RelationChanged`. Returns the new
/// karma when any was washed.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_karma_wash_after_exp_gain(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    ch_before: &crate::persistence::CharacterRecord,
    level: i32,
    accepted_exp: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<i32> {
    let lost = karma_lost_for_experience(ch_before.karma, accepted_exp, level);
    if lost <= 0 {
        return None;
    }
    let new_karma = ch_before.karma.saturating_sub(lost).max(0);
    {
        let mut st = store.lock().ok()?;
        st.update_character_pvp_pk_karma(ch_before.id, ch_before.pvp, ch_before.pk, new_karma)
            .ok()?;
    }
    broadcast_karma_change(world_data, store, state, conn_id, outbound);
    Some(new_karma)
}

/// Non-level-up EXP change refresh: reloads the actor record, overlays live
/// vitals, sends `UserInfo`, and emits a full `StatusUpdate` (parity superset
/// of the JS `UserInfo`).
pub(super) fn send_exp_change_actor_refresh(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(mut ch_after) = load_actor_record_for_refresh(store, state, conn_id, char_id) else {
        return;
    };
    if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
        ch_after.hp = f64::from(snap.hp);
        ch_after.max_hp = f64::from(snap.max_hp);
        ch_after.mp = f64::from(snap.mp);
        ch_after.max_mp = f64::from(snap.max_mp);
        ch_after.cp = f64::from(snap.cp);
        ch_after.max_cp = f64::from(snap.max_cp);
    }
    let Some((user_info_pkt, view, max_hp, max_mp, max_cp)) =
        build_actor_user_info_with_effects(state, conn_id, world_data, &ch_after, now_ms)
    else {
        return;
    };
    let pending_appear = is_pending_appear(state, conn_id);
    if !pending_appear {
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
    }
    let (ch_hp_regen, ch_mp_regen) = super::clan_hall::scaled_regen_with_clan_hall(
        world_data,
        store,
        state,
        ch_after.id,
        view.clan_id,
        view.hp_regen_per_s,
        view.mp_regen_per_s,
    );
    let (ch_hp_regen, ch_mp_regen) = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::gate_regen_by_block_flags(s, now_ms, ch_hp_regen, ch_mp_regen))
        .unwrap_or((ch_hp_regen, ch_mp_regen));
    let _ = state.hot_world.set_regen(
        ch_after.id as u32,
        ch_hp_regen as f32,
        ch_mp_regen as f32,
        view.cp_regen_per_s as f32,
    );
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.actor = Some(view.clone());
    }
    if pending_appear {
        mark_pending_status_update(state, conn_id, true);
    } else {
        send_full_status_update(
            state,
            conn_id,
            &ch_after,
            &view,
            ch_after.hp,
            max_hp,
            ch_after.mp,
            max_mp,
            ch_after.cp,
            max_cp,
            true,
            outbound,
        );
    }
}

/// Shared JS `LevelUp` sequence used by monster-kill and quest level-ups:
/// awards class/level skills, recomputes stats and fills vitals, persists them,
/// then emits `SocialAction(15)`, `ConsoleText 96`, `UserInfo`, `SkillsList`,
/// shortcut refresh, `ExStorageMaxCount`, and a full `StatusUpdate`.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_level_up_sequence(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    class_id: i32,
    new_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let auto_learn = state.sim.config.general.auto_learn_skills;
    let auto_cm = state.sim.config.general.auto_class_master;
    let skills = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        if auto_learn {
            award_skills_for_class_and_level(&mut st, world_data, char_id, class_id, new_level)
        } else {
            st.skills_for_character(char_id)
        }
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.known_skills.clear();
        for &(self_id, level, passive) in &skills {
            session.known_skills.insert(self_id, (level, passive));
        }
    }
    let Some(ch_after) = load_actor_record_for_refresh(store, state, conn_id, char_id) else {
        return false;
    };
    let Some((ch_after, view, user_info_pkt, max_hp, max_mp, max_cp)) =
        refresh_actor_after_progression_change(world_data, store, state, conn_id, ch_after, outbound)
    else {
        return false;
    };
    let pending_appear = is_pending_appear(state, conn_id);
    if !pending_appear {
        let social = encode_social_action(char_id as i32, SOCIAL_ACTION_LEVEL_UP);
        broadcast_to_player_and_viewers(state, conn_id, &social, outbound);
    }
    let level_up_pkt = encode_console_text(CONSOLE_LEVEL_UP, &[]);
    queue_send(&mut state.sessions, conn_id, &level_up_pkt, outbound);
    if pending_appear {
        mark_pending_skills_list(state, conn_id);
        mark_pending_shortcut_refresh(state, conn_id);
        mark_pending_ex_storage_max_count(state, conn_id);
        mark_pending_status_update(state, conn_id, true);
    } else {
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
        if let Ok(st) = store.lock() {
            send_skills_and_shortcut_refresh(&st, state, conn_id, char_id, &skills, outbound);
        }
        super::private_store::send_ex_storage_max_count(state, conn_id, outbound);
        send_full_status_update(
            state,
            conn_id,
            &ch_after,
            &view,
            max_hp,
            max_hp,
            max_mp,
            max_mp,
            max_cp,
            max_cp,
            true,
            outbound,
        );
    }
    if auto_cm
        && !super::admin::eligible_auto_class_targets(world_data, class_id, new_level).is_empty()
    {
        super::admin::send_auto_class_master_dialog(world_data, state, conn_id, outbound);
    }
    true
}

/// Returns the owner's kill-EXP multiplier after applying any living servitor's
/// C4 EXP penalty (`servitor.exp_penalty`). SP is never penalized.
pub(super) fn servitor_exp_factor(state: &WorldState, char_id: i64) -> f64 {
    let Some(summon_id) = state.npc_world.active_summon_for_owner(char_id) else {
        return 1.0;
    };
    let Some(summon) = state.npc_world.summons.get(&summon_id) else {
        return 1.0;
    };
    if summon.is_pet {
        return 1.0;
    }
    let alive = state
        .hot_world
        .get_entity(summon_id)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !alive {
        return 1.0;
    }
    let penalty_pct = l2_c4_rules_core::servitor_exp_penalty_pct(summon.summon_skill_id);
    1.0 - f64::from(penalty_pct) / 100.0
}

/// Distributes `pet.damage_share` awards to all persistent pets that damaged `npc_id`
/// and returns `(remaining_exp_base, remaining_sp_base)` for the player/party.
#[allow(clippy::too_many_arguments)]
pub(super) fn award_pet_damage_shares(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    npc_max_hp: f64,
    npc_level: i32,
    adjusted_exp: f64,
    base_sp: f64,
    exp_rate: f64,
    sp_rate: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> (f64, f64) {
    let Some(dmg_map) = state.npc_world.npc_pet_damage.remove(&npc_id) else {
        return (adjusted_exp, base_sp);
    };
    if dmg_map.is_empty() {
        return (adjusted_exp, base_sp);
    }
    let npc_pos = state
        .hot_world
        .get_entity(npc_id)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
    let mut pet_ids: Vec<u32> = dmg_map.keys().copied().collect();
    pet_ids.sort_unstable();
    let mut active_ids = Vec::with_capacity(pet_ids.len());
    let mut entries = Vec::with_capacity(pet_ids.len());
    for pet_id in pet_ids {
        let dmg = dmg_map.get(&pet_id).copied().unwrap_or(0.0);
        let Some((pet_self_id, pet_level, dead)) = state
            .npc_world
            .summons
            .get(&pet_id)
            .filter(|s| s.is_pet)
            .and_then(|s| {
                let npc = state.npc_world.npcs.get(&pet_id)?;
                Some((npc.template.self_id, s.pet_level, s.pet_dead || npc.dead))
            })
        else {
            continue;
        };
        if dead {
            continue;
        }
        let dist_3d = match (npc_pos, state.hot_world.get_entity(pet_id)) {
            (Some((nx, ny, nz)), Some(ps)) => {
                let dx = f64::from(ps.x) - nx;
                let dy = f64::from(ps.y) - ny;
                let dz = f64::from(ps.z) - nz;
                (dx * dx + dy * dy + dz * dz).sqrt()
            }
            _ => f64::INFINITY,
        };
        // Enforce Chronicle 4 strict 3D radius (1500.0) while leaving `PET_DAMAGE_SHARE_MAX_DISTANCE`
        // (2500.0) untouched for legacy DEC-7 `pet.damage_share` blocking conformance vectors.
        let effective_distance = if dist_3d <= l2_c4_rules_core::pet_rules::PET_EXP_SHARE_RADIUS_3D {
            dist_3d
        } else {
            f64::INFINITY
        };
        active_ids.push(pet_id);
        entries.push(l2_c4_rules_core::pet_rules::PetDamageShareEntry {
            npc_id: i64::from(pet_self_id),
            pet_level: i64::from(pet_level),
            damage: dmg,
            recorded_hp: Some(npc_max_hp),
            distance: effective_distance,
        });
    }
    if entries.is_empty() {
        return (adjusted_exp, base_sp);
    }
    let outcome = l2_c4_rules_core::pet_rules::compute_pet_damage_shares(
        npc_max_hp,
        i64::from(npc_level),
        adjusted_exp,
        base_sp,
        &entries,
    );
    for (pet_id, award) in active_ids.into_iter().zip(outcome.awards.iter()) {
        if award.awarded && (award.exp_base > 0.0 || award.sp_base > 0.0) {
            super::summon::award_pet_exp_sp(
                world_data,
                store,
                state,
                pet_id,
                award.exp_base,
                award.sp_base,
                exp_rate,
                sp_rate,
                1.0,
                now_ms,
                outbound,
            );
        }
    }
    (outcome.party_exp_base, outcome.party_sp_base)
}

/// Applies owner/pet EXP/SP splitting (`pet.owner_share` + `pet.level_penalty`)
/// for a player with an active living pet, or servitor EXP penalty otherwise.
/// Returns `(owner_exp_base, owner_sp_base)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_owner_pet_share_for_member(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    member_char: i64,
    npc_id: u32,
    npc_level: i32,
    member_exp_base: f64,
    member_sp_base: f64,
    pet_damage: f64,
    avg_member_damage: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_mul: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> (f64, f64) {
    let npc_pos = state
        .hot_world
        .get_entity(npc_id)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
    let pet_info = state
        .npc_world
        .active_summon_for_owner(member_char)
        .and_then(|summon_id| {
            let s = state.npc_world.summons.get(&summon_id)?;
            if !s.is_pet || s.pet_dead {
                return None;
            }
            let snap = state.hot_world.get_entity(summon_id)?;
            if (snap.flags & FLAG_ALIVE) == 0 {
                return None;
            }
            if let Some((nx, ny, nz)) = npc_pos {
                let dx = f64::from(snap.x) - nx;
                let dy = f64::from(snap.y) - ny;
                let dz = f64::from(snap.z) - nz;
                if (dx * dx + dy * dy + dz * dz).sqrt()
                    > l2_c4_rules_core::pet_rules::PET_EXP_SHARE_RADIUS_3D
                {
                    return None;
                }
            }
            let npc = state.npc_world.npcs.get(&summon_id)?;
            Some((summon_id, npc.template.self_id, s.pet_level))
        });
    let Some((pet_id, pet_self_id, pet_level)) = pet_info else {
        return (
            member_exp_base * servitor_exp_factor(state, member_char),
            member_sp_base,
        );
    };
    let (exp_type_pct, _owner_share_pct, _pet_share_pct) =
        l2_c4_rules_core::pet_rules::pet_owner_share_pct(
            i64::from(pet_self_id),
            i64::from(pet_level),
        );
    let (owner_share, pet_share) = l2_c4_rules_core::pet_rules::pet_party_owner_share(
        exp_type_pct.map(|p| p as f64),
        pet_damage,
        avg_member_damage,
    );
    let split = if exp_type_pct.is_some() {
        l2_c4_rules_core::pet_rules::pet_owner_split_with_pet_share(
            member_exp_base,
            member_sp_base,
            pet_share,
            0.0,
            exp_rate,
            sp_rate,
            exp_mul,
        )
    } else {
        l2_c4_rules_core::pet_rules::pet_owner_split(
            l2_c4_rules_core::pet_rules::PetOwnerSplitInput {
                exp: member_exp_base,
                sp: member_sp_base,
                pet_present: true,
                owner_share,
                servitor_penalty: 0.0,
                exp_rate,
                sp_rate,
                exp_mul,
            },
        )
    };
    if split.pet_exp_base > 0.0 || split.pet_sp_base > 0.0 {
        let penalty = l2_c4_rules_core::pet_rules::pet_owner_share_level_penalty(
            i64::from(pet_level),
            i64::from(npc_level),
        );
        if penalty > 0.0 {
            super::summon::award_pet_exp_sp(
                world_data,
                store,
                state,
                pet_id,
                split.pet_exp_base * penalty,
                split.pet_sp_base * penalty,
                exp_rate,
                sp_rate,
                exp_mul,
                now_ms,
                outbound,
            );
        }
    }
    (split.owner_exp_base, split.owner_sp_base)
}

/// Grants single-player monster-kill EXP/SP and emits the progression packets.
///
/// Mirrors the pre-cutover JS chain for one eligible player killer:
/// NPC template EXP/SP -> `MobExperience.rewards` gap factor ->
/// `OverhitReward.consume` overhit bonus on the gap-adjusted EXP -> solo share
/// rounding -> `ProgressionRates` preset x rate -> actor `expMul` ->
/// `ProgressionCap` cap/award/level -> persistence -> karma wash on accepted
/// EXP -> packets. Emits `SystemMessage 361` for an eligible overhit,
/// `ConsoleText` 95, then on level-up `SocialAction(15)`, `ConsoleText` 96,
/// `UserInfo`, `SkillsList`, `ExStorageMaxCount`; always ends with a full
/// player `StatusUpdate` (or `UserInfo` + `StatusUpdate` on a non-level kill).
#[allow(clippy::too_many_arguments)]
pub(super) fn grant_kill_experience(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    // Always consume the overhit context recorded by the killing hit, even for
    // an ineligible attacker, so a stale context can never leak to a later kill.
    let overhit = take_overhit_input(state, attacker_id, npc_id);
    let Some(&conn_id) = state.char_to_conn.get(&i64::from(attacker_id)) else {
        return;
    };
    let Some(attacker_snap) = state.hot_world.get_entity(attacker_id) else {
        return;
    };
    if (attacker_snap.flags & FLAG_ALIVE) == 0 {
        return;
    }
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return;
    };
    if !npc.template.is_attackable() {
        return;
    }
    // C4 acquired reward: NPC data stores the level-squared EXP coefficient
    // (Formulas.calcAcquiredExp = level^2 * rewards.exp); SP is the raw reward.
    let npc_level = npc.template.level;
    // `Npc.fetchAcquiredExp` / `fetchRewardSp` multiply the template reward by
    // the permanent Strong Type `maxHpMul` before `MobExperience.rewards`
    // applies the level-gap factor (`Npc.js` b7df731ac lines 683-697).
    let strong_type_max_hp_mul = npc.template.strong_type_max_hp_mul;
    let (base_exp, base_sp) = calc_strong_type_kill_rewards(
        npc_level,
        npc.template.exp,
        npc.template.sp,
        strong_type_max_hp_mul,
    );
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return;
    };
    if distance_2d(
        f64::from(attacker_snap.x),
        f64::from(attacker_snap.y),
        f64::from(npc_snap.x),
        f64::from(npc_snap.y),
    ) > KILL_REWARD_RADIUS
    {
        return;
    }
    let Some(actor) = state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref()) else {
        return;
    };
    let char_id = actor.char_id;
    let killer_level = actor.level.max(1);
    let seated = actor.seated;
    let Some(ch_before) = load_actor_record_for_refresh(store, state, conn_id, char_id) else {
        return;
    };
    let exp_mul = {
        let (base_mods, effects, walking, moving) = state
            .sessions
            .get(&conn_id)
            .map(|s| {
                let moving = state
                    .hot_world
                    .get_entity(char_id as u32)
                    .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
                (
                    super::effects::compute_modifiers(&s.effects, now_ms),
                    s.effects.clone(),
                    s.walking,
                    moving,
                )
            })
            .unwrap_or_default();
        super::stat_sources::resolve_stat_additions_with_effects(
            world_data,
            &ch_before,
            &base_mods,
            &effects,
            now_ms,
            seated,
            walking,
            moving,
        )
        .additions
        .mods
        .exp_mul
    };

    let general = &state.sim.config.general;
    let preset = progression_preset_multiplier(&general.progression_preset);
    let exp_rate = preset * general.exp_rate;
    let sp_rate = preset * general.sp_rate;
    let (adjusted_exp, gap_sp, overhit_outcome) = kill_base_rewards(
        base_exp,
        base_sp,
        f64::from(killer_level),
        f64::from(npc_level),
        overhit,
    );
    let (rem_exp, rem_sp) = award_pet_damage_shares(
        world_data,
        store,
        state,
        npc_id,
        f64::from(npc_snap.max_hp),
        npc_level,
        adjusted_exp,
        gap_sp,
        exp_rate,
        sp_rate,
        now_ms,
        outbound,
    );
    let (share_exp, share_sp) = apply_owner_pet_share_for_member(
        world_data,
        store,
        state,
        char_id,
        npc_id,
        npc_level,
        js_round(rem_exp.max(0.0)),
        js_round(rem_sp.max(0.0)),
        0.0,
        0.0,
        exp_rate,
        sp_rate,
        exp_mul,
        now_ms,
        outbound,
    );
    let (granted_exp, granted_sp) =
        c4_scale_kill_reward(share_exp, share_sp, exp_rate, sp_rate, exp_mul);
    let thresholds = &world_data.static_world.experience().levels;
    let cap = state.sim.config.effective_max_level().max(1);
    let progression = resolve_exp_progression(
        ch_before.exp.max(0) as u64,
        granted_exp.max(0) as u64,
        ch_before.level.max(1) as u32,
        cap,
        thresholds,
    );
    // Never downgrade an over-cap character on a kill award: preserve its level
    // and existing EXP while clamping only the newly accepted EXP.
    let total_exp = ch_before
        .exp
        .max(0)
        .max(i64::try_from(progression.total_exp).unwrap_or(i64::MAX));
    let total_sp = ch_before.sp.saturating_add(granted_sp);
    let new_level = ch_before
        .level
        .max(i32::try_from(progression.level).unwrap_or(ch_before.level));
    let level_up = new_level > ch_before.level;
    let persisted_level = new_level;
    {
        let Ok(mut st) = store.lock() else {
            return;
        };
        if st
            .record_experience(char_id, persisted_level, total_exp, total_sp, true)
            .is_err()
        {
            return;
        }
    }

    let accepted_exp = total_exp.saturating_sub(ch_before.exp.max(0));
    if overhit_outcome.eligible {
        let overhit_pkt = encode_console_text(super::death::SYSTEM_MESSAGE_OVERHIT, &[]);
        queue_send(&mut state.sessions, conn_id, &overhit_pkt, outbound);
    }
    let earned_pkt = encode_console_text(
        CONSOLE_EARNED_EXP_AND_SP,
        &[
            ConsoleParam::Int {
                kind: 1,
                value: bounded_i64_to_i32(accepted_exp),
            },
            ConsoleParam::Int {
                kind: 1,
                value: bounded_i64_to_i32(granted_sp),
            },
        ],
    );
    queue_send(&mut state.sessions, conn_id, &earned_pkt, outbound);
    let _ = apply_karma_wash_after_exp_gain(
        world_data,
        store,
        state,
        conn_id,
        &ch_before,
        persisted_level,
        accepted_exp,
        outbound,
    );

    if level_up {
        let _ = apply_level_up_sequence(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            ch_before.class_id,
            persisted_level,
            outbound,
        );
        return;
    }

    // Non-level-up kill: JS sends ConsoleText 95 then UserInfo; the native client
    // additionally receives a full StatusUpdate (parity superset).
    let Some(mut ch_after) = load_actor_record_for_refresh(store, state, conn_id, char_id) else {
        return;
    };
    if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
        ch_after.hp = f64::from(snap.hp);
        ch_after.max_hp = f64::from(snap.max_hp);
        ch_after.mp = f64::from(snap.mp);
        ch_after.max_mp = f64::from(snap.max_mp);
        ch_after.cp = f64::from(snap.cp);
        ch_after.max_cp = f64::from(snap.max_cp);
    }
    let Some((user_info_pkt, view, max_hp, max_mp, max_cp)) =
        build_actor_user_info_with_effects(state, conn_id, world_data, &ch_after, now_ms)
    else {
        return;
    };
    let pending_appear = is_pending_appear(state, conn_id);
    if !pending_appear {
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
    }
    let (ch_hp_regen, ch_mp_regen) = super::clan_hall::scaled_regen_with_clan_hall(
        world_data,
        store,
        state,
        ch_after.id,
        view.clan_id,
        view.hp_regen_per_s,
        view.mp_regen_per_s,
    );
    let (ch_hp_regen, ch_mp_regen) = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::gate_regen_by_block_flags(s, now_ms, ch_hp_regen, ch_mp_regen))
        .unwrap_or((ch_hp_regen, ch_mp_regen));
    let _ = state.hot_world.set_regen(
        ch_after.id as u32,
        ch_hp_regen as f32,
        ch_mp_regen as f32,
        view.cp_regen_per_s as f32,
    );
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.actor = Some(view.clone());
    }
    if pending_appear {
        mark_pending_status_update(state, conn_id, true);
    } else {
        send_full_status_update(
            state,
            conn_id,
            &ch_after,
            &view,
            ch_after.hp,
            max_hp,
            ch_after.mp,
            max_mp,
            ch_after.cp,
            max_cp,
            true,
            outbound,
        );
    }
}

/// Mirrors `Skillset.awardSkills` (non-downgrading upsert from `world_data.skill_trees`).
pub(super) fn award_skills_for_class_and_level(
    store: &mut WorldStore,
    world_data: &LoadedWorldData,
    character_id: i64,
    class_id: i32,
    level: i32,
) -> Vec<(i32, i32, bool)> {
    let owned = store.skills_for_character(character_id);
    let Ok(class_u32) = u32::try_from(class_id) else {
        return owned;
    };
    let Some(tree) = world_data.skill_trees.get(&class_u32) else {
        return owned;
    };

    let mut owned_map: HashMap<i32, i32> = HashMap::with_capacity(owned.len());
    for &(id, lv, _) in &owned {
        owned_map.insert(id, lv);
    }

    let mut to_upsert = Vec::new();
    for entry in tree {
        let Some(requested) = l2_skills_core::lifecycle::select_tree_skill_by(
            &entry.levels,
            level,
            |lv| lv.p_level,
        ) else {
            continue;
        };
        // Never grant item-gated multi-level skills (e.g. Expand Dwarven Craft 1368) for free.
        if l2_skills_core::lifecycle::skill_learn_item_override(entry.self_id, requested.level)
            .is_some()
        {
            continue;
        }
        let Some(def) = world_data.skill_def(entry.self_id) else {
            continue;
        };
        let Some(resolved_level) = def.resolve_level(requested.level) else {
            continue;
        };
        let stored_level = owned_map.get(&(entry.self_id as i32)).copied().unwrap_or(0);
        if !l2_skills_core::lifecycle::should_upsert_skill_level(stored_level, resolved_level) {
            continue;
        }
        to_upsert.push(NewSkillSpec {
            self_id: entry.self_id,
            name: if entry.name.is_empty() {
                def.name.clone()
            } else {
                entry.name.clone()
            },
            passive: def.passive,
            level: resolved_level,
        });
    }

    if !to_upsert.is_empty() {
        let _ = store.upsert_skills(character_id, &to_upsert);
    }
    store.skills_for_character(character_id)
}

pub(super) fn send_skill_shortcut_refresh_pkts(
    state: &mut WorldState,
    conn_id: u64,
    skills: &[(i32, i32, bool)],
    shortcuts: &[NewShortcutSpec],
    outbound: &mut Vec<OutboundCmd>,
) {
    for sc in shortcuts {
        if sc.kind != 2 {
            continue;
        }
        if let Some(&(_, lv, passive)) = skills.iter().find(|&&(id, _, _)| id == sc.id) {
            if !passive {
                let sc_pkt = encode_add_shortcut(sc.kind, sc.slot, sc.id, lv, sc.unknown);
                queue_send(&mut state.sessions, conn_id, &sc_pkt, outbound);
            }
        }
    }
}

pub(super) fn send_skills_and_shortcut_refresh(
    store: &WorldStore,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    skills: &[(i32, i32, bool)],
    outbound: &mut Vec<OutboundCmd>,
) {
    if is_pending_appear(state, conn_id) {
        mark_pending_skills_list(state, conn_id);
        mark_pending_shortcut_refresh(state, conn_id);
        return;
    }
    let mut flat = Vec::with_capacity(skills.len() * 3);
    for &(self_id, lv, passive) in skills {
        flat.extend_from_slice(&[i32::from(passive), lv, self_id]);
    }
    let sl_pkt = encode_skills_list(&flat);
    queue_send(&mut state.sessions, conn_id, &sl_pkt, outbound);

    let shortcuts = store.shortcuts_for_character(char_id);
    send_skill_shortcut_refresh_pkts(state, conn_id, skills, &shortcuts, outbound);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn send_full_status_update(
    state: &mut WorldState,
    conn_id: u64,
    ch: &crate::persistence::CharacterRecord,
    view: &PlayerActorView,
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    cp: f64,
    max_cp: f64,
    include_exp_and_load: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if is_pending_appear(state, conn_id) {
        mark_pending_status_update(state, conn_id, include_exp_and_load);
        return;
    }
    let d = |v: f64| v.round();
    let pkt = if include_exp_and_load {
        let attr_ids = [
            0x01, 0x02, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12, 0x13, 0x14, 0x15,
            0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x21, 0x22,
        ];
        let attr_vals = [
            f64::from(ch.level),
            f64::from(bounded_i64_to_i32(ch.exp)),
            d(hp),
            d(max_hp),
            d(mp),
            d(max_mp),
            f64::from(bounded_i64_to_i32(ch.sp)),
            d(view.cur_load),
            d(view.max_load),
            d(view.combat.p_atk),
            f64::from(view.combat.atk_spd),
            d(view.combat.p_def),
            d(view.combat.evasion),
            d(view.combat.accur),
            d(view.combat.crit_rate),
            d(view.combat.m_atk),
            f64::from(view.combat.cast_spd),
            d(view.combat.m_def),
            f64::from(ch.pvp),
            f64::from(ch.karma),
            d(cp),
            d(max_cp),
        ];
        encode_status_update(ch.id as i32, &attr_ids, &attr_vals)
    } else {
        let attr_ids = [
            0x01, 0x09, 0x0a, 0x0b, 0x0c, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19,
        ];
        let attr_vals = [
            f64::from(ch.level),
            d(hp),
            d(max_hp),
            d(mp),
            d(max_mp),
            d(view.combat.p_atk),
            f64::from(view.combat.atk_spd),
            d(view.combat.p_def),
            d(view.combat.evasion),
            d(view.combat.accur),
            d(view.combat.crit_rate),
            d(view.combat.m_atk),
            f64::from(view.combat.cast_spd),
            d(view.combat.m_def),
        ];
        encode_status_update(ch.id as i32, &attr_ids, &attr_vals)
    };
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Loads `char_id` from `WorldStore` and overlays the live position/heading
/// from the session and `hot_world` so refresh packets match the actor's
/// current place in the world.
pub(super) fn load_actor_record_for_refresh(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
    char_id: i64,
) -> Option<crate::persistence::CharacterRecord> {
    let mut ch = store.lock().ok()?.character_by_id(char_id)?;
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    ch.head = actor.head;
    if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
        ch.loc_x = f64_to_i32(f64::from(snap.x));
        ch.loc_y = f64_to_i32(f64::from(snap.y));
        ch.loc_z = f64_to_i32(f64::from(snap.z));
    }
    Some(ch)
}

/// Builds `UserInfo` with the current session's active effect modifiers and
/// abnormal mask, matching `refresh_player_after_effect_change`.
pub(super) fn build_actor_user_info_with_effects(
    state: &WorldState,
    conn_id: u64,
    world_data: &LoadedWorldData,
    ch: &crate::persistence::CharacterRecord,
    now_ms: u64,
) -> Option<(Vec<u8>, PlayerActorView, f64, f64, f64)> {
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    let expand_inv_level = crate::warehouse_limits::effective_expand_inventory_level(
        session
            .known_skills
            .get(&EXPAND_INVENTORY_SKILL_ID)
            .map_or(0, |&(lv, _)| lv),
        session
            .known_skills
            .get(&crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID)
            .map_or(0, |&(lv, _)| lv),
    );
    let mut mods = super::effects::compute_modifiers(&session.effects, now_ms);
    super::movement::apply_env_zone_mods(
        &mut mods,
        session.env_swamp_move_mul,
        session.env_mother_tree.map(|(_, hp, mp, _)| (hp, mp)),
    );
    let abnormal_mask = super::effects::compute_abnormal_mask(&session.effects, now_ms);
    let pvp_flag = super::pvp::session_pvp_flag_wire(session, now_ms);
    let moving = state
        .hot_world
        .get_entity(actor.char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
    let effects = session.effects.clone();
    let siege_relation = state
        .hot_world
        .get_entity(actor.char_id as u32)
        .map(|snap| {
            super::siege::relation_bits(
                state,
                ch.clan_id,
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
                None,
            )
        })
        .unwrap_or(0);
    let (is_noble, is_hero) = super::olympiad::actor_noble_hero_flags(state, ch.id);
    let cubics = super::summon::active_cubic_ids(state, conn_id);
    let ctx = PlayerStatContext {
        expand_inventory_level: expand_inv_level,
        use_computed_stats: true,
        private_store_type: actor.private_store_type,
        seated: actor.seated,
        walking: actor.walking,
        moving,
        mods: &mods,
        abnormal_mask,
        effects: &effects,
        now_ms,
        pvp_flag,
        siege_relation,
        is_noble,
        is_hero,
        is_night: state.npc_world.last_is_night,
        mount_npc_id: state.sessions.get(&conn_id).map_or(0, |s| s.mount_npc_id),
        cubics: &cubics,
    };
    let (mut ui_pkt, view, max_hp, max_mp, max_cp) =
        super::packets::build_user_info_and_view_with_context(ch, world_data, &ctx);
    let boat_id = state.sim.vehicles.boat_id_for_char(ch.id);
    if boat_id != 0 {
        super::vehicles::patch_entity_boat_id(&mut ui_pkt, boat_id);
    }
    Some((ui_pkt, view, max_hp, max_mp, max_cp))
}

/// Refreshes an actor after a level/class progression change: computes effective
/// max HP/MP/CP with the active effects, fills vitals (`fillupVitals`), persists
/// them, updates `hot_world` caps, and rebuilds `UserInfo`/`PlayerActorView`
/// with the same effect modifiers and abnormal mask.
pub(super) fn refresh_actor_after_progression_change(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    mut ch: crate::persistence::CharacterRecord,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<(
    crate::persistence::CharacterRecord,
    PlayerActorView,
    Vec<u8>,
    f64,
    f64,
    f64,
)> {
    let now_ms = state.wall_clock.now_ms();
    let char_id = ch.id;
    let (_, _, max_hp, max_mp, max_cp) =
        build_actor_user_info_with_effects(state, conn_id, world_data, &ch, now_ms)?;

    let epoch_now_ms = state.epoch_now_ms();
    if let Ok(mut st) = store.lock() {
        let _ = st.record_vitals(char_id, max_hp, max_hp, max_mp, max_mp, max_cp, true);
        if let Ok(rows) = st.refresh_recommendations(&[char_id], epoch_now_ms)
            && let Some(&(_, eval_score, rec_remain)) = rows.first()
        {
            ch.eval_score = eval_score;
            ch.rec_remain = rec_remain;
        }
    }
    ch.hp = max_hp;
    ch.max_hp = max_hp;
    ch.mp = max_mp;
    ch.max_mp = max_mp;
    ch.cp = max_cp;
    // Keep `ch.max_cp` at the class base value: `build_user_info_and_view_with_effects`
    // applies the max-CP effect modifiers to it.

    let entity_id = char_id as u32;
    if state.hot_world.get_entity(entity_id).is_some() {
        let _ = state.hot_world.set_vitals(
            entity_id,
            max_hp as f32,
            max_hp as f32,
            max_mp as f32,
            max_mp as f32,
            max_cp as f32,
            max_cp as f32,
        );
    }

    let (user_info_pkt, view, max_hp, max_mp, max_cp) =
        build_actor_user_info_with_effects(state, conn_id, world_data, &ch, now_ms)?;
    let (ch_hp_regen, ch_mp_regen) = super::clan_hall::scaled_regen_with_clan_hall(
        world_data,
        store,
        state,
        ch.id,
        view.clan_id,
        view.hp_regen_per_s,
        view.mp_regen_per_s,
    );
    let (ch_hp_regen, ch_mp_regen) = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::gate_regen_by_block_flags(s, now_ms, ch_hp_regen, ch_mp_regen))
        .unwrap_or((ch_hp_regen, ch_mp_regen));
    let _ = state.hot_world.set_regen(
        entity_id,
        ch_hp_regen as f32,
        ch_mp_regen as f32,
        view.cp_regen_per_s as f32,
    );
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.actor = Some(view.clone());
    }
    // Shared progression refresh (admin level/class changes and kill level-ups):
    // award_skills_for_class_and_level may have just taught Expertise, which can
    // clear an equipped-gear grade penalty, and level-ups change effective
    // CON/max load (Weight Penalty), so emit EtcStatusUpdate when either changes.
    if !is_pending_appear(state, conn_id) {
        super::sync_etc_status_flags(world_data, state, conn_id, &ch, view.weight_penalty, outbound);
    }
    Some((ch, view, user_info_pkt, max_hp, max_mp, max_cp))
}
