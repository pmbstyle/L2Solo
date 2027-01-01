//! Movement handlers (move, stop, validate position).

use super::*;
use l2_c4_protocol::game_responses::{
    encode_console_text, encode_skill_duration_bar, ConsoleParam,
};

const CONSOLE_FALL_DAMAGE: i32 = 296;
const CONSOLE_DROWN_DAMAGE: i32 = 297;
const BREATH_GAUGE_COLOR: i32 = 2;

/// Synchronizes a player's C4 water-zone submersion state and `SetupGauge`
/// breath bar (`0x6d`, color `2`). Entering water computes breath duration once
/// from `compute_drowning_params(max_hp, breath_mul, breath_add)`; leaving or
/// dying clears the timers and sends gauge `0`.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_water_state(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    x: i32,
    y: i32,
    z: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, was_in_water, breath_mul, breath_add)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld && s.pending_appear.is_none())
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            Some((
                actor.char_id,
                s.in_water,
                actor.combat.breath_mul,
                actor.combat.breath_add,
            ))
        })
    else {
        return;
    };
    let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
        return;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        if was_in_water {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
            }
            let pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        return;
    }

    let submerged = l2_world_data::zones::point_in_water_zones(&world_data.water_zones, x, y, z)
        || state.geodata.is_in_static_water(x, y, z);
    if submerged && !was_in_water {
        let params = l2_world_data::zones::compute_drowning_params(
            f64::from(snap.max_hp),
            breath_mul,
            breath_add,
        );
        let duration_u64 = params.duration_ms.max(0) as u64;
        let duration_i32 = duration_u64.min(i32::MAX as u64) as i32;
        let deadline = now_ms.saturating_add(duration_u64);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.in_water = true;
            session.drown_at_ms = Some(deadline);
            session.next_drown_tick_ms = Some(deadline);
        }
        let pkt = encode_skill_duration_bar(duration_i32, BREATH_GAUGE_COLOR, duration_i32);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    } else if !submerged && was_in_water {
        clear_water_state(state, conn_id, outbound);
    }
}

/// Clears underwater drowning timers and dismisses the C4 breath gauge (`0x6d`).
pub(super) fn clear_water_state(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let was_in_water = state.sessions.get(&conn_id).is_some_and(|s| s.in_water);
    if !was_in_water {
        return;
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.in_water = false;
        session.drown_at_ms = None;
        session.next_drown_tick_ms = None;
    }
    let pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Applies due 1 Hz drowning damage ticks to submerged `InWorld` players whose
/// breath gauge has expired. Drowning bypasses CP, emits `StatusUpdate` and
/// `ConsoleText` 297, and triggers player death if HP reaches 0.
pub(super) fn tick_drowning(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let due: Vec<(u64, i64, f64, f64)> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, s)| {
            if s.phase != ConnPhase::InWorld || s.pending_appear.is_some() || !s.in_water {
                return None;
            }
            if !s.next_drown_tick_ms.is_some_and(|t| t <= now_ms) {
                return None;
            }
            let actor = s.actor.as_ref()?;
            Some((
                conn_id,
                actor.char_id,
                actor.combat.breath_mul,
                actor.combat.breath_add,
            ))
        })
        .collect();

    for (conn_id, char_id, breath_mul, breath_add) in due {
        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
            }
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
            }
            let pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            continue;
        }

        let params = l2_world_data::zones::compute_drowning_params(
            f64::from(snap.max_hp),
            breath_mul,
            breath_add,
        );
        let allow_hp = state
            .sessions
            .get(&conn_id)
            .is_none_or(|s| l2_hot_combat_core::can_change_hp(&super::effects::player_impairments(s, now_ms)));
        let new_hp = if allow_hp {
            (f64::from(snap.hp) - params.tick_damage_raw).max(0.0) as f32
        } else {
            snap.hp
        };
        if allow_hp {
            let _ = state.hot_world.set_vitals(
                entity_id,
                new_hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
            );
            let status_pkt = build_vitals_status_update(
                char_id as i32,
                f64::from(new_hp),
                f64::from(snap.max_hp),
                f64::from(snap.mp),
                f64::from(snap.max_mp),
                f64::from(snap.cp),
                f64::from(snap.max_cp),
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);

            let console_dmg = params.console_damage.clamp(1, i64::from(i32::MAX)) as i32;
            let msg_pkt = encode_console_text(
                CONSOLE_DROWN_DAMAGE,
                &[ConsoleParam::Int {
                    kind: 1,
                    value: console_dmg,
                }],
            );
            queue_send(&mut state.sessions, conn_id, &msg_pkt, outbound);
        }

        if new_hp <= 0.0 {
            apply_lethal_env_damage(
                world_data, store, state, conn_id, char_id, entity_id, snap.flags, now_ms, true,
                outbound,
            );
        } else {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.next_drown_tick_ms = Some(now_ms.saturating_add(params.tick_ms.max(1) as u64));
            }
            if (snap.hp - new_hp).abs() > f32::EPSILON {
                super::items::refresh_player_conditional_stats_after_hp_change(
                    world_data,
                    store,
                    state,
                    conn_id,
                    super::items::HpRefreshChange {
                        old_hp: f64::from(snap.hp),
                        new_hp: f64::from(new_hp),
                        send_status_update: false,
                    },
                    outbound,
                );
            }
        }
    }
}

/// Applies active C4 swamp speed multiplier and Mother Tree regen bonuses to
/// a player's computed `EffectStatModifiers` so stat refreshes never drop them.
#[inline]
pub(super) fn apply_env_zone_mods(
    mods: &mut l2_hot_combat_core::EffectStatModifiers,
    swamp_move_mul: f64,
    mother_tree_regen: Option<(f64, f64)>,
) {
    if swamp_move_mul.is_finite() && (0.05..1.0).contains(&swamp_move_mul) {
        mods.run_spd_mul *= swamp_move_mul;
    }
    if let Some((hp_add, mp_add)) = mother_tree_regen {
        if hp_add.is_finite() && hp_add > 0.0 {
            mods.reg_hp_add += hp_add;
        }
        if mp_add.is_finite() && mp_add > 0.0 {
            mods.reg_mp_add += mp_add;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_lethal_env_damage(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    entity_id: u32,
    snap_flags: u32,
    now_ms: u64,
    clear_breath_gauge: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    apply_lethal_non_combat_death(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        entity_id,
        entity_id,
        snap_flags,
        now_ms,
        clear_breath_gauge,
        outbound,
    );
}

/// Completes a non-melee lethal player death (environmental zone, drowning, or
/// fatal DoT) with arena/olympiad hooks, killer attribution, and full session cleanup.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_lethal_non_combat_death(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    entity_id: u32,
    killer_id: u32,
    snap_flags: u32,
    now_ms: u64,
    clear_breath_gauge: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = state
        .hot_world
        .set_flags(entity_id, snap_flags & !(FLAG_ALIVE | FLAG_COMBAT));
    let _ = state.hot_world.stop_movement(entity_id);
    super::arena::on_player_death(state, entity_id, killer_id);
    super::olympiad::on_player_death(state, entity_id, killer_id);
    let _ = super::death::on_player_died(
        world_data, store, state, conn_id, entity_id, killer_id, now_ms, outbound,
    );
    let mut had_effects = false;
    let mut had_water = false;
    state.npc_world.saved_positions.remove(&entity_id);
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        had_water = session.in_water || clear_breath_gauge;
        session.in_water = false;
        session.drown_at_ms = None;
        session.next_drown_tick_ms = None;
        session.pending_resurrect = None;
        session.elemental_seeds.clear();
        let had_env_mods = (session.env_swamp_move_mul - 1.0).abs() > 1e-6
            || session.env_mother_tree.is_some();
        session.env_swamp_move_mul = 1.0;
        session.env_mother_tree = None;
        session.env_damage_next_ms.clear();
        session.env_poison_next_ms.clear();
        session.env_instant_skill_next_ms.clear();
        session.player_approach = None;
        session.combat.reset();
        let (changed, preserved) =
            super::effects::clear_effects_on_death(&mut session.effects, now_ms);
        if changed {
            session.next_effect_expiry_ms = if preserved {
                super::effects::next_expiry_ms(&session.effects)
            } else {
                None
            };
            session.pending_death_effect_recompute = true;
            had_effects = true;
        } else if had_env_mods {
            session.pending_death_effect_recompute = true;
        }
    }
    let remaining_effects: Vec<super::effects::ActiveEffect> = if had_effects {
        state
            .sessions
            .get(&conn_id)
            .map(|s| s.effects.clone())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    if had_water {
        let gauge_pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
        queue_send(&mut state.sessions, conn_id, &gauge_pkt, outbound);
    }
    if had_effects {
        let abn = super::effects::build_abnormal_status_update_packet(&remaining_effects, now_ms);
        let sb = super::effects::build_short_buff_status_update_packet(&remaining_effects, now_ms);
        queue_send(&mut state.sessions, conn_id, &abn, outbound);
        queue_send(&mut state.sessions, conn_id, &sb, outbound);
        super::party::broadcast_party_spelled_for_char(state, char_id, now_ms, outbound);
    }
    super::skill_requirements::clear_charges(state, conn_id, outbound);
    let die_pkt = encode_die(entity_id as i32, false, false, false, false);
    broadcast_to_player_and_viewers(state, conn_id, &die_pkt, outbound);
    super::summon::unsummon_for_owner_with_store(state, char_id, Some(store), outbound);
}

/// Synchronizes a player's active C4 environmental zones (swamp, Mother Tree,
/// damage, poison/effect) after login, movement, stop, validate, or teleport.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_environmental_zones(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    x: i32,
    y: i32,
    z: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if world_data.env_zones.total_len() == 0 && world_data.special_zones.instant_skill.is_empty() {
        return;
    }
    let Some((entity_id, race, prev_swamp, prev_mt)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld && s.pending_appear.is_none())
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            Some((
                actor.char_id as u32,
                actor.race,
                s.env_swamp_move_mul,
                s.env_mother_tree,
            ))
        })
    else {
        return;
    };
    let alive = state
        .hot_world
        .get_entity(entity_id)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !alive {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.env_swamp_move_mul = 1.0;
            session.env_mother_tree = None;
            session.env_damage_next_ms.clear();
            session.env_poison_next_ms.clear();
            session.env_instant_skill_next_ms.clear();
        }
        return;
    }

    let fx = f64::from(x);
    let fy = f64::from(y);
    let fz = f64::from(z);
    let new_swamp = world_data.env_zones.swamp_move_mul_at(fx, fy, fz);
    let new_mt = world_data
        .env_zones
        .mother_tree_at(fx, fy, fz, race)
        .map(|mt| (mt.id, mt.hp_regen_bonus, mt.mp_regen_bonus, mt.leave_msg_id, mt.enter_msg_id));
    let active_dmg: Vec<(u32, u64)> = world_data
        .env_zones
        .active_damage_zones_at(fx, fy, fz)
        .map(|d| (d.id, d.initial_delay_ms))
        .collect();
    let active_poison: Vec<(u32, u64)> = world_data
        .env_zones
        .active_poison_zones_at(fx, fy, fz)
        .map(|p| (p.id, p.initial_delay_ms))
        .collect();
    let active_instant: Vec<(u32, u64)> = world_data
        .special_zones
        .active_instant_skill_zones_at(fx, fy, fz)
        .map(|z| (z.id, z.initial_delay_ms))
        .collect();

    let mut need_refresh = false;
    let mut sys_msgs: Vec<i32> = Vec::new();
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if (prev_swamp - new_swamp).abs() > 1e-6 {
            session.env_swamp_move_mul = new_swamp;
            need_refresh = true;
        }
        let next_mt_state = new_mt.map(|(id, hp, mp, leave, _)| (id, hp, mp, leave));
        if prev_mt.map(|t| t.0) != next_mt_state.map(|t| t.0) {
            if let Some((_, _, _, leave_msg)) = prev_mt
                && leave_msg > 0
            {
                sys_msgs.push(leave_msg);
            }
            if let Some((_, _, _, _, enter_msg)) = new_mt
                && enter_msg > 0
            {
                sys_msgs.push(enter_msg);
            }
            session.env_mother_tree = next_mt_state;
            need_refresh = true;
        }
        session
            .env_damage_next_ms
            .retain(|zid, _| active_dmg.iter().any(|&(id, _)| id == *zid));
        for (zid, delay_ms) in active_dmg {
            session
                .env_damage_next_ms
                .entry(zid)
                .or_insert_with(|| now_ms.saturating_add(delay_ms));
        }
        session
            .env_poison_next_ms
            .retain(|zid, _| active_poison.iter().any(|&(id, _)| id == *zid));
        for (zid, delay_ms) in active_poison {
            session
                .env_poison_next_ms
                .entry(zid)
                .or_insert_with(|| now_ms.saturating_add(delay_ms));
        }
        session
            .env_instant_skill_next_ms
            .retain(|zid, _| active_instant.iter().any(|&(id, _)| id == *zid));
        for (zid, delay_ms) in active_instant {
            session
                .env_instant_skill_next_ms
                .entry(zid)
                .or_insert_with(|| now_ms.saturating_add(delay_ms));
        }
    }

    for msg_id in sys_msgs {
        let pkt = encode_console_text(msg_id, &[]);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
    if need_refresh {
        super::effects::refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
    }
}

/// Applies due C4 environmental damage-zone and poison/effect-zone ticks.
pub(super) fn tick_environmental_zones(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if world_data.env_zones.damage.is_empty()
        && world_data.env_zones.poison.is_empty()
        && world_data.special_zones.instant_skill.is_empty()
    {
        return;
    }
    let due_damage: Vec<(u64, i64, u32)> = state
        .sessions
        .iter()
        .flat_map(|(&conn_id, s)| {
            let char_id = s
                .actor
                .as_ref()
                .filter(|_| s.phase == ConnPhase::InWorld && s.pending_appear.is_none())
                .map(|a| a.char_id);
            s.env_damage_next_ms
                .iter()
                .filter_map(move |(&zid, &due)| {
                    (due <= now_ms).then_some(char_id.map(|cid| (conn_id, cid, zid)))?
                })
        })
        .collect();
    for (conn_id, char_id, zid) in due_damage {
        let Some(zone) = world_data.env_zones.damage.iter().find(|z| z.id == zid) else {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.env_damage_next_ms.remove(&zid);
            }
            continue;
        };
        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0
            || !zone.default_enabled
            || !zone
                .shape
                .contains(f64::from(snap.x), f64::from(snap.y), f64::from(snap.z))
        {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.env_damage_next_ms.remove(&zid);
            }
            continue;
        }
        let (allow_hp, allow_mp, area_mul, area_diff) = state
            .sessions
            .get(&conn_id)
            .map(|s| {
                let imp = super::effects::player_impairments(s, now_ms);
                let (mul, diff) = super::effects::player_area_damage_modifiers(s, now_ms);
                (
                    l2_hot_combat_core::can_change_hp(&imp),
                    l2_hot_combat_core::can_change_mp(&imp),
                    mul,
                    diff,
                )
            })
            .unwrap_or((true, true, 1.0, 0.0));
        let zone_hp_dmg = l2_hot_combat_core::apply_area_damage_mod(
            zone.dmg_hp_per_sec,
            area_mul,
            area_diff,
        );
        let new_hp = if allow_hp {
            (f64::from(snap.hp) - zone_hp_dmg).max(0.0) as f32
        } else {
            snap.hp
        };
        let new_mp = if allow_mp {
            (f64::from(snap.mp) - zone.dmg_mp_per_sec).max(0.0) as f32
        } else {
            snap.mp
        };
        if (new_hp - snap.hp).abs() > f32::EPSILON || (new_mp - snap.mp).abs() > f32::EPSILON {
            let _ = state.hot_world.set_vitals(
                entity_id,
                new_hp,
                snap.max_hp,
                new_mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
            );
            let status_pkt = build_vitals_status_update(
                char_id as i32,
                f64::from(new_hp),
                f64::from(snap.max_hp),
                f64::from(new_mp),
                f64::from(snap.max_mp),
                f64::from(snap.cp),
                f64::from(snap.max_cp),
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
        }
        if new_hp <= 0.0 {
            apply_lethal_env_damage(
                world_data, store, state, conn_id, char_id, entity_id, snap.flags, now_ms, false,
                outbound,
            );
        } else {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.env_damage_next_ms
                    .insert(zid, now_ms.saturating_add(zone.reuse_ms.max(100)));
            }
            if (snap.hp - new_hp).abs() > f32::EPSILON {
                super::items::refresh_player_conditional_stats_after_hp_change(
                    world_data,
                    store,
                    state,
                    conn_id,
                    super::items::HpRefreshChange {
                        old_hp: f64::from(snap.hp),
                        new_hp: f64::from(new_hp),
                        send_status_update: false,
                    },
                    outbound,
                );
            }
        }
    }

    let due_poison: Vec<(u64, i64, u32)> = state
        .sessions
        .iter()
        .flat_map(|(&conn_id, s)| {
            let char_id = s
                .actor
                .as_ref()
                .filter(|_| s.phase == ConnPhase::InWorld && s.pending_appear.is_none())
                .map(|a| a.char_id);
            s.env_poison_next_ms
                .iter()
                .filter_map(move |(&zid, &due)| {
                    (due <= now_ms).then_some(char_id.map(|cid| (conn_id, cid, zid)))?
                })
        })
        .collect();
    for (conn_id, char_id, zid) in due_poison {
        let Some(zone) = world_data.env_zones.poison.iter().find(|z| z.id == zid) else {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.env_poison_next_ms.remove(&zid);
            }
            continue;
        };
        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0
            || !zone.default_enabled
            || !zone
                .shape
                .contains(f64::from(snap.x), f64::from(snap.y), f64::from(snap.z))
        {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.env_poison_next_ms.remove(&zid);
            }
            continue;
        }
        let landed = zone.chance_pct >= 100
            || (zone.chance_pct > 0 && state.npc_world.rng.next_f64() * 100.0 < f64::from(zone.chance_pct));
        let mut applied = false;
        let next_seq = &mut state.npc_world.next_effect_seq;
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.env_poison_next_ms
                .insert(zid, now_ms.saturating_add(zone.reuse_ms.max(100)));
            if landed {
                let primary_skill = l2_world_data::zones::PoisonZoneExtraSkill {
                    skill_id: zone.skill_id,
                    skill_level: zone.skill_level,
                    duration_ms: zone.duration_ms,
                    tick_ms: zone.tick_ms,
                    dmg_per_tick: zone.dmg_per_tick,
                    p_atk_spd_mul: zone.p_atk_spd_mul,
                    p_def_mul: None,
                    abnormal: zone.abnormal.clone(),
                };
                for skill in std::iter::once(&primary_skill).chain(zone.extra_skills.iter()) {
                    let mut stats = Vec::new();
                    if let Some(mul) = skill.p_atk_spd_mul {
                        stats.push(("pAtkSpdMul".to_string(), mul));
                    }
                    if let Some(mul) = skill.p_def_mul {
                        stats.push(("pDefMul".to_string(), mul));
                    }
                    let dot = (skill.tick_ms > 0 && skill.dmg_per_tick > 0.0).then(|| {
                        super::effects::PeriodicTick {
                            interval_ms: skill.tick_ms,
                            remaining: (skill.duration_ms / skill.tick_ms).max(1) as u32,
                            amount: skill.dmg_per_tick,
                            next_at_ms: now_ms.saturating_add(skill.tick_ms),
                        }
                    });
                    let (def_name, def_power, def_buff, def_spell, def_dist) = world_data
                        .skill_def(skill.skill_id)
                        .map(|d| {
                            let power = d
                                .resolve_level_def(skill.skill_level)
                                .map_or(0.0, |lv| lv.power);
                            (
                                d.name.as_str(),
                                power,
                                f64::from(d.buff),
                                d.spell,
                                f64::from(d.distance),
                            )
                        })
                        .unwrap_or((
                            zone_skill_fallback_name(skill.skill_id),
                            0.0,
                            skill.duration_ms as f64,
                            true,
                            0.0,
                        ));
                    let semantic = l2_skills_core::skill_rules::resolve_rule(
                        skill.skill_id as i32,
                        skill.skill_level,
                        def_name,
                        def_power,
                        def_buff,
                        def_spell,
                        def_dist,
                    );
                    // Area skills 4145/4146/4150/4698 have no explicit entry in
                    // skill_rules_data.rs, so infer() defaults them to "buff".
                    // Classify known hazard/stat-reduction zone skills as Debuff,
                    // otherwise derive EffectKind from semantic.effect_type.
                    let kind = if matches!(
                        skill.skill_id,
                        4070 | 4145 | 4146 | 4148 | 4150 | 4624 | 4698
                    ) || skill.dmg_per_tick > 0.0
                        || skill.p_atk_spd_mul.is_some_and(|m| m < 1.0)
                        || skill.p_def_mul.is_some_and(|m| m < 1.0)
                    {
                        l2_hot_combat_core::EffectKind::Debuff
                    } else {
                        match semantic.effect_type.as_deref() {
                            Some("buff") => l2_hot_combat_core::EffectKind::Buff,
                            Some("item_passive") => l2_hot_combat_core::EffectKind::ItemPassive,
                            _ => l2_hot_combat_core::EffectKind::Debuff,
                        }
                    };
                    let key = skill
                        .abnormal
                        .as_deref()
                        .or(semantic.effect.as_deref())
                        .unwrap_or(if kind == l2_hot_combat_core::EffectKind::Buff {
                            "area_buff"
                        } else {
                            "area_debuff"
                        })
                        .to_string();
                    let category = if semantic.effect.is_some() {
                        let raw = semantic
                            .effect_trait
                            .as_deref()
                            .unwrap_or(semantic.trait_name.as_str());
                        if !raw.is_empty() && raw != "none" {
                            raw.to_string()
                        } else {
                            key.clone()
                        }
                    } else {
                        key.clone()
                    };
                    let stack_family = semantic.stack_family.clone();
                    let stats_refs: Vec<(&str, f64)> =
                        stats.iter().map(|(k, v)| (k.as_str(), *v)).collect();
                    let stack_order = l2_hot_combat_core::effects::resolve_effect_stack_order(
                        semantic.stack_order,
                        stack_family.as_deref(),
                        &stats_refs,
                        skill.skill_level,
                    );
                    let incoming = super::effects::ActiveEffect {
                        key,
                        id: skill.skill_id,
                        level: skill.skill_level,
                        name: def_name.to_string(),
                        kind,
                        category,
                        stack_family,
                        stack_order,
                        dispellable: true,
                        toggle: false,
                        stats,
                        conditional_stats: Vec::new(),
                        bool_stats: Vec::new(),
                        dot,
                        hot: None,
                        mana_dot: None,
                        mana_hot: None,
                        source_id: 0,
                        source_playable: false,
                        expires_at_ms: Some(now_ms.saturating_add(skill.duration_ms)),
                        sequence: 0,
                    };
                    if super::effects::apply_to_store(&mut s.effects, next_seq, incoming, now_ms)
                        .is_some()
                    {
                        s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
                        applied = true;
                    }
                }
            }
        }
        if applied {
            super::effects::refresh_player_after_effect_change(
                world_data, store, state, conn_id, now_ms, true, outbound,
            );
        }
    }

    let due_instant: Vec<(u64, i64, u32)> = state
        .sessions
        .iter()
        .flat_map(|(&conn_id, s)| {
            let char_id = s
                .actor
                .as_ref()
                .filter(|_| s.phase == ConnPhase::InWorld && s.pending_appear.is_none())
                .map(|a| a.char_id);
            s.env_instant_skill_next_ms
                .iter()
                .filter_map(move |(&zid, &due)| {
                    (due <= now_ms).then_some(char_id.map(|cid| (conn_id, cid, zid)))?
                })
        })
        .collect();
    for (conn_id, char_id, zid) in due_instant {
        let Some(zone) = world_data
            .special_zones
            .instant_skill
            .iter()
            .find(|z| z.id == zid)
        else {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.env_instant_skill_next_ms.remove(&zid);
            }
            continue;
        };
        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0
            || !zone.default_enabled
            || !zone
                .shape
                .contains(f64::from(snap.x), f64::from(snap.y), f64::from(snap.z))
        {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.env_instant_skill_next_ms.remove(&zid);
            }
            continue;
        }
        let landed = zone.skill_prob >= 100
            || (zone.skill_prob > 0
                && state.npc_world.rng.next_f64() * 100.0 < f64::from(zone.skill_prob));
        let mut dispelled = false;
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.env_instant_skill_next_ms
                .insert(zid, now_ms.saturating_add(zone.unit_tick_ms.max(100)));
            if landed && !zone.dispel_skill_ids.is_empty() {
                let before = s.effects.len();
                s.effects
                    .retain(|e| !zone.dispel_skill_ids.contains(&e.id));
                if s.effects.len() != before {
                    s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
                    dispelled = true;
                }
            }
        }
        if dispelled {
            super::effects::refresh_player_after_effect_change(
                world_data, store, state, conn_id, now_ms, true, outbound,
            );
        }
    }
}

fn zone_skill_fallback_name(skill_id: u32) -> &'static str {
    match skill_id {
        4070 => "Decrease Atk. Spd.",
        4145 => "Decrease P. Atk.",
        4146 => "Decrease P. Def.",
        4148 => "Poison",
        4150 => "Lava Burn",
        4559 => "Big Head",
        4624 => "Decrease HP Regen",
        _ => "Area Effect",
    }
}

#[inline]
fn is_flying_mount(session: &ConnSession) -> bool {
    session.mount_npc_id == l2_siege_core::rules::WYVERN_NPC_ID
}

pub(super) fn start_player_move_to(
    state: &mut WorldState,
    conn_id: u64,
    dst_x: i32,
    dst_y: i32,
    dst_z: i32,
    water_zones: &[l2_world_data::zones::WaterZone],
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, run_speed, walk_speed, walking, prev_head, neighbors)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            s.actor.as_ref().map(|a| {
                (
                    a.char_id,
                    a.run_speed,
                    a.walk_speed,
                    s.walking,
                    a.head,
                    s.known_actors.iter().copied().collect::<Vec<_>>(),
                )
            })
        })
    else {
        return false;
    };

    let entity_id = char_id as u32;
    let Some(snap) = state.hot_world.get_entity(entity_id) else {
        return false;
    };
    if (snap.flags & FLAG_ALIVE) == 0
        || super::olympiad::is_in_olympiad_prep(state, char_id)
        || super::olympiad::is_spectator(state, char_id)
    {
        return false;
    }
    let cur_x = f64_to_i32(f64::from(snap.x));
    let cur_y = f64_to_i32(f64::from(snap.y));
    let cur_z = f64_to_i32(f64::from(snap.z));
    let actor_size = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.size)
        .unwrap_or(0.0);
    let is_flying = state.sessions.get(&conn_id).is_some_and(is_flying_mount);
    // Skip synchronous `.l2j` region loads when flying or when distance exceeds
    // the geodata destination-check cap (`resolve_player_move_destination` ignores geo there).
    let move_dist = (f64::from(dst_x) - f64::from(cur_x)).hypot(f64::from(dst_y) - f64::from(cur_y));
    let within_geo_cap = !is_flying
        && move_dist.is_finite()
        && move_dist <= l2_world_data::movement::PLAYER_MOVE_GEO_MAX_DISTANCE;
    let has_geo_from = within_geo_cap && state.geodata.has_region_for(cur_x, cur_y);
    let has_geo_to = within_geo_cap && state.geodata.has_region_for(dst_x, dst_y);
    let start_cell_z = if has_geo_from {
        state.geodata.floor_z(cur_x, cur_y, cur_z).unwrap_or(cur_z)
    } else {
        cur_z
    };
    let end_cell_z = if has_geo_to {
        state.geodata.floor_z(dst_x, dst_y, dst_z).unwrap_or(dst_z)
    } else {
        dst_z
    };
    // Reject moves whose destination lies inside an in-memory virtual obstacle
    // (zero disk I/O, even for long moves or water) or, on land within the
    // geodata cap, on a closed cell (nswe == 0) or cliff-mismatched Z layer.
    // Flying Wyverns bypass terrain stand-point, wall-clamping, and cliff checks.
    // Water-zone destinations bypass only the 128-unit floor Z-delta check
    // (C4 water volumes routinely exceed 128 units depth) while still
    // rejecting closed wall cells (`nswe == 0`) and virtual obstacles; dry-land
    // destinations always enforce the 128-unit Z-delta even if `session.in_water`.
    let water_surface_height = |x: i32, y: i32, z: i32| -> Option<f64> {
        water_zones
            .iter()
            .filter(|zone| l2_world_data::zones::water_zone_contains(zone, x, y, z))
            .map(|zone| f64::from(zone.max_z))
            .reduce(f64::max)
    };
    let start_water_surface = if is_flying {
        None
    } else {
        water_surface_height(cur_x, cur_y, cur_z)
    };
    let end_water_surface = if is_flying {
        None
    } else {
        water_surface_height(dst_x, dst_y, dst_z)
    };
    let start_in_water_zone = start_water_surface.is_some();
    let in_water_zone = end_water_surface.is_some();
    let both_in_water = start_in_water_zone && in_water_zone;
    let swim_surface_height = match (start_water_surface, end_water_surface) {
        (Some(start_sh), Some(end_sh)) => Some(start_sh.max(end_sh)),
        _ => None,
    };
    let max_z_diff = if in_water_zone { u32::MAX } else { 128 };
    if !is_flying
        && (state.geodata.is_in_virtual_obstacle(dst_x, dst_y)
            || (within_geo_cap
                && !state
                    .geodata
                    .is_walkable_stand_point_with_z_diff(dst_x, dst_y, dst_z, max_z_diff)))
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }
    let (can_walk_straight, clamped_end) = if has_geo_from && has_geo_to {
        if both_in_water {
            state.geodata.walk_straight_floating_end(
                (cur_x, cur_y, cur_z),
                (dst_x, dst_y, dst_z),
                swim_surface_height,
            )
        } else {
            state
                .geodata
                .walk_straight_end((cur_x, cur_y, start_cell_z), (dst_x, dst_y, end_cell_z))
        }
    } else {
        (true, (dst_x, dst_y, dst_z))
    };
    let (mut dst_x, mut dst_y, mut dst_z) = l2_world_data::movement::resolve_player_move_destination(
        &l2_world_data::movement::PlayerMoveDestInput {
            from_x: cur_x,
            from_y: cur_y,
            from_z: cur_z,
            to_x: dst_x,
            to_y: dst_y,
            dst_z: f64::from(dst_z),
            // Only apply collision-height offset when geodata is loaded to snap back to floor_z;
            // without `.l2j` regions or while swimming, adding `actor.size` floats actors upward.
            size: if has_geo_from && has_geo_to && !both_in_water {
                actor_size
            } else {
                0.0
            },
            has_geo_from,
            has_geo_to,
            start_cell_z,
            end_cell_z,
            can_walk_straight,
            flying: is_flying,
            state_water: false,
            in_water: both_in_water,
            boat: false,
            boat_id: 0,
        },
    );
    // Clamp movement (dry-land/coastal `walk_straight_end` and underwater
    // `walk_straight_floating_end`) across solid geodata walls, closed doors, and
    // cliffs to the last valid cell.
    if has_geo_from && has_geo_to && !can_walk_straight {
        let (sx, sy, sz) = clamped_end;
        let step_dist = (f64::from(sx) - f64::from(cur_x)).hypot(f64::from(sy) - f64::from(cur_y));
        if step_dist < 16.0 || state.geodata.is_in_virtual_obstacle(sx, sy) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return false;
        }
        dst_x = sx;
        dst_y = sy;
        dst_z = sz;
    } else if !is_flying
        && !within_geo_cap
        && move_dist.is_finite()
        && move_dist > 0.0
        && state.geodata.has_region_for(cur_x, cur_y)
    {
        // Cap long moves (>9900u) to the geodata probe distance and trace along the
        // ray so a distant click cannot bypass solid walls/cliffs on loaded terrain.
        let scale = l2_world_data::movement::PLAYER_MOVE_GEO_MAX_DISTANCE / move_dist;
        let probe_x =
            cur_x.saturating_add(f64_to_i32((f64::from(dst_x) - f64::from(cur_x)) * scale));
        let probe_y =
            cur_y.saturating_add(f64_to_i32((f64::from(dst_y) - f64::from(cur_y)) * scale));
        let probe_z =
            cur_z.saturating_add(f64_to_i32((f64::from(dst_z) - f64::from(cur_z)) * scale));
        let probe_water_surface = water_surface_height(probe_x, probe_y, probe_z);
        let scz = state.geodata.floor_z(cur_x, cur_y, cur_z).unwrap_or(cur_z);
        let pcz = state.geodata.floor_z(probe_x, probe_y, cur_z).unwrap_or(cur_z);
        let (reached, (sx, sy, sz)) = if start_in_water_zone && probe_water_surface.is_some() {
            state.geodata.walk_straight_floating_end(
                (cur_x, cur_y, cur_z),
                (probe_x, probe_y, probe_z),
                probe_water_surface,
            )
        } else {
            state.geodata.walk_straight_end((cur_x, cur_y, scz), (probe_x, probe_y, pcz))
        };
        if !reached {
            let step_dist =
                (f64::from(sx) - f64::from(cur_x)).hypot(f64::from(sy) - f64::from(cur_y));
            if step_dist < 16.0 || state.geodata.is_in_virtual_obstacle(sx, sy) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return false;
            }
            dst_x = sx;
            dst_y = sy;
            dst_z = sz;
        } else if state.geodata.is_in_virtual_obstacle(probe_x, probe_y) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return false;
        } else if let Some(sh) = probe_water_surface.filter(|_| start_in_water_zone) {
            dst_x = probe_x;
            dst_y = probe_y;
            dst_z = probe_z.min(f64_to_i32(sh));
        } else {
            dst_x = probe_x;
            dst_y = probe_y;
            dst_z = pcz;
        }
    }

    let new_head = compute_l2_heading(
        f64::from(dst_x) - f64::from(cur_x),
        f64::from(dst_y) - f64::from(cur_y),
        prev_head,
    );
    if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
        actor.head = new_head;
    }
    cancel_player_attack_and_approach(state, conn_id);

    let _ = state.hot_world.set_destination(
        entity_id,
        dst_x as f32,
        dst_y as f32,
        dst_z as f32,
        if walking { walk_speed } else { run_speed } as f32,
    );

    let move_pkt = encode_move_to_location(
        char_id as i32,
        dst_x,
        dst_y,
        dst_z,
        cur_x,
        cur_y,
        cur_z,
    );
    queue_send(&mut state.sessions, conn_id, &move_pkt, outbound);
    for other_id in neighbors {
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            queue_send(&mut state.sessions, other_conn, &move_pkt, outbound);
        }
    }
    true
}

impl GameRuntime {
    pub(super) fn on_move_to_location(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        // Fake Death blocks movement (EffectRestrictions.canMove).
        if super::toggle_skills::reject_fake_dead_action(state, conn_id, outbound) {
            return;
        }
        let now_ms = state.wall_clock.now_ms();
        let Some((char_id, is_blocked)) = ({
            let Some(s) = state
                .sessions
                .get_mut(&conn_id)
                .filter(|s| s.phase == ConnPhase::InWorld)
            else {
                return;
            };
            if s.pending_appear.is_some() || s.teleport_pending_until_ms > now_ms {
                return;
            }
            s.teleport_pending_until_ms = 0;
            s.actor.as_ref().map(|a| {
                let blocked = s.combat.active_cast.is_some()
                    || s.combat.swing_end_ms > now_ms
                    || a.seated
                    || a.private_store_type != 0;
                (a.char_id, blocked)
            })
        }) else {
            return;
        };

        // Land movement is blocked while aboard a scheduled boat; use 0x42/0x43/0x5c/0x5d.
        if state.sim.vehicles.boat_id_for_char(char_id) != 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // C4 Weight Penalty Lv4 (skill 4270 immobile): movement is rejected
        // with ActionFailed, matching EffectRestrictions.canMove.
        if super::stat_sources::weight_penalty_blocks_move_for(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if !coords_within_world_bounds(dst_x, dst_y, dst_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        if (snap.flags & FLAG_ALIVE) == 0 || super::olympiad::is_spectator(state, char_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // C4 control/root/immobile disables locomotion; a rooted character is
        // refused a move request instead of walking out of the root.
        let impairments = state
            .sessions
            .get(&conn_id)
            .map(|s| super::effects::player_impairments(s, now_ms))
            .unwrap_or_default();
        if !l2_hot_combat_core::can_move(&impairments) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if is_blocked {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.combat.repeat_target_id = None;
                session.combat.queued_skill = None;
                session.combat.queued_move = Some((dst_x, dst_y, dst_z));
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));
        if start_player_move_to(
            state,
            conn_id,
            dst_x,
            dst_y,
            dst_z,
            &self.world_data.water_zones,
            outbound,
        ) {
            super::fishing::cancel_fishing(
                state,
                conn_id,
                "Fishing cancelled because you moved.",
                outbound,
            );
        }
        sync_water_state(
            &self.world_data,
            state,
            conn_id,
            cur_x,
            cur_y,
            cur_z,
            now_ms,
            outbound,
        );
        sync_environmental_zones(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            cur_x,
            cur_y,
            cur_z,
            now_ms,
            outbound,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_stop_move(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, neighbors)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (a.char_id, s.known_actors.iter().copied().collect::<Vec<_>>()))
            })
        else {
            return;
        };

        if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if super::vehicles::stop_move_in_vehicle_at_current(
            state,
            conn_id,
            char_id,
            head,
            outbound,
        ) {
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        if (snap.flags & FLAG_ALIVE) == 0 || super::olympiad::is_spectator(state, char_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let now_ms = state.wall_clock.now_ms();
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if session.pending_appear.is_some() || session.teleport_pending_until_ms > now_ms {
                return;
            }
            session.teleport_pending_until_ms = 0;
        }
        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));

        let _ = state.hot_world.stop_movement(entity_id);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.pickup_approach = None;
        }

        let (within_tol, _) = l2_world_data::movement::stop_move_tolerance_check(
            (cur_x, cur_y, cur_z),
            (loc_x, loc_y, loc_z),
        );

        let (stop_x, stop_y, stop_z, stop_head) = if within_tol {
            let _ = state
                .hot_world
                .set_position(entity_id, loc_x as f32, loc_y as f32, loc_z as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.head = head;
            }
            (loc_x, loc_y, loc_z, head)
        } else {
            let cur_head = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.head))
                .unwrap_or(head);
            (cur_x, cur_y, cur_z, cur_head)
        };

        if !super::olympiad::is_spectating(state, char_id)
            && !super::olympiad::is_in_active_olympiad_match(state, char_id)
            && state.last_committed_pos.get(&char_id).copied() != Some((stop_x, stop_y, stop_z))
        {
            if let Ok(mut st) = self.store.lock() {
                let _ = st.record_location(char_id, stop_x, stop_y, stop_z, stop_head, true);
            }
            state
                .last_committed_pos
                .insert(char_id, (stop_x, stop_y, stop_z));
        }

        let stop_pkt = encode_stop_move(char_id as i32, stop_x, stop_y, stop_z, stop_head);
        queue_send(&mut state.sessions, conn_id, &stop_pkt, outbound);
        for other_id in neighbors {
            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                queue_send(&mut state.sessions, other_conn, &stop_pkt, outbound);
            }
        }
        refresh_all_aoi(
            state,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            outbound,
        );
        sync_water_state(
            &self.world_data,
            state,
            conn_id,
            stop_x,
            stop_y,
            stop_z,
            now_ms,
            outbound,
        );
        sync_environmental_zones(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            stop_x,
            stop_y,
            stop_z,
            now_ms,
            outbound,
        );
        if let Some((clan_id, hp_r, mp_r, cp_r)) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map(|a| (a.clan_id, a.hp_regen_per_s, a.mp_regen_per_s, a.cp_regen_per_s))
        {
            super::clan_hall::sync_actor_clan_hall_regen_from_cache(
                state,
                char_id,
                clan_id,
                hp_r,
                mp_r,
                cp_r,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_validate_position(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        vehicle_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, current_head)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.head)))
        else {
            return;
        };

        // Olympiad spectators stay pinned at their stadium viewpoint without
        // mutating position or persisting stadium coordinates into SQLite.
        if super::olympiad::is_spectator(state, char_id) {
            return;
        }

        if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if super::vehicles::validate_position_in_vehicle(
            state,
            conn_id,
            char_id,
            current_head,
            outbound,
        ) {
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));
        let now_ms = state.wall_clock.now_ms();

        // C4 `ValidatePosition.consume` pre-checks: teleport pending, immobile
        // (dead/seated/private store/Fake Death/root/disable/immobile effect and
        // the player Weight Penalty Lv4 `immobile` effect) and the fall cooldown.
        // `teleport_pending_until_ms` suppresses stale pre-teleport packets until
        // `Appeared` (`0x30`) arrives or the 1 s TTL expires; Wyvern mounts set
        // `flying = true`.
        let (
            teleport_pending,
            dead,
            fake_dead,
            effects_can_move,
            seated,
            private_store,
            falling_until_ms,
            is_flying,
        ) = match state.sessions.get_mut(&conn_id) {
            Some(session) => {
                let teleport_pending = if session.pending_appear.is_some()
                    || session.teleport_pending_until_ms > now_ms
                {
                    true
                } else {
                    session.teleport_pending_until_ms = 0;
                    false
                };
                let actor = session.actor.as_ref();
                (
                    teleport_pending,
                    (snap.flags & FLAG_ALIVE) == 0,
                    super::toggle_skills::is_fake_dead(session),
                    l2_hot_combat_core::can_move(&super::effects::player_impairments(
                        session, now_ms,
                    )),
                    actor.is_some_and(|a| a.seated),
                    actor.is_some_and(|a| a.private_store_type != 0),
                    session.falling_until_ms,
                    is_flying_mount(session),
                )
            }
            None => return,
        };
        let gates = l2_world_data::movement::ValidatePositionGates {
            teleport_pending,
            dead,
            fake_dead,
            effects_can_move,
            seated,
            private_store,
            weight_penalty_immobile:
                super::stat_sources::weight_penalty_blocks_move_for(state, conn_id),
            falling_until_ms,
            flying: is_flying,
        };
        match l2_world_data::movement::validate_position_decision(
            &gates,
            (cur_x, cur_y, cur_z),
            (loc_x, loc_y, loc_z),
            now_ms,
        ) {
            l2_world_data::movement::ValidatePositionDecision::Accept => {}
            l2_world_data::movement::ValidatePositionDecision::IgnoreTeleportPending
            | l2_world_data::movement::ValidatePositionDecision::FallingCooldown => return,
            l2_world_data::movement::ValidatePositionDecision::Immobile { send_stop } => {
                if !send_stop {
                    // Within 16 XY / 64 Z: a passive acknowledgement, not a new
                    // action; JS sends nothing (no ActionFailed).
                    return;
                }
                // `EffectRestrictions.stopMovement`: stop server movement and
                // broadcast StopMove at the authoritative position. An immobile
                // report never updates the position.
                let _ = state.hot_world.stop_movement(entity_id);
                let stop_pkt =
                    encode_stop_move(char_id as i32, cur_x, cur_y, cur_z, current_head);
                broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
                return;
            }
        }

        let (within_tol, _) = l2_world_data::movement::stop_move_tolerance_check(
            (cur_x, cur_y, cur_z),
            (loc_x, loc_y, loc_z),
        );

        let (has_geodata, target_z) = if within_tol {
            let has_geodata = state.geodata.has_region_for(loc_x, loc_y);
            let in_water_zone = l2_world_data::zones::point_in_water_zones(
                &self.world_data.water_zones,
                loc_x,
                loc_y,
                loc_z,
            );
            let state_water = state.sessions.get(&conn_id).is_some_and(|s| s.in_water);
            let can_check = l2_world_data::movement::can_check_underground(
                is_flying,
                state_water,
                false,
                vehicle_id,
                has_geodata,
                in_water_zone,
            );
            let snapped_z = if can_check {
                if let Some(floor_z) = state.geodata.floor_z(loc_x, loc_y, loc_z) {
                    match l2_world_data::movement::underground_snap(
                        true,
                        cur_z,
                        loc_z,
                        floor_z,
                        effects_can_move,
                    ) {
                        l2_world_data::movement::UndergroundSnapOutcome::Blocked { .. } => {
                            let _ = state.hot_world.stop_movement(entity_id);
                            let stop_pkt = encode_stop_move(
                                char_id as i32,
                                cur_x,
                                cur_y,
                                cur_z,
                                current_head,
                            );
                            broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
                            return;
                        }
                        l2_world_data::movement::UndergroundSnapOutcome::Snapped {
                            corrected_z,
                        } => corrected_z,
                        l2_world_data::movement::UndergroundSnapOutcome::NotApplicable
                        | l2_world_data::movement::UndergroundSnapOutcome::NoSnap => loc_z,
                    }
                } else {
                    loc_z
                }
            } else {
                loc_z
            };
            (has_geodata, snapped_z)
        } else {
            (false, loc_z)
        };

        let (reply_x, reply_y, reply_z) = if within_tol {
            let _ = state
                .hot_world
                .set_position(entity_id, loc_x as f32, loc_y as f32, target_z as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.head = head;
            }
            let moved_far = match state.last_committed_pos.get(&char_id).copied() {
                Some((px, py, pz)) => {
                    l2_world_data::movement::dist_sq_3d((px, py, pz), (loc_x, loc_y, target_z))
                        >= DURABLE_MOVE_STEP_SQ
                }
                None => true,
            };
            if moved_far
                && !super::olympiad::is_spectating(state, char_id)
                && !super::olympiad::is_in_active_olympiad_match(state, char_id)
            {
                if let Ok(mut st) = self.store.lock() {
                    let _ = st.record_location(char_id, loc_x, loc_y, target_z, head, false);
                }
            }
            (loc_x, loc_y, target_z)
        } else {
            (cur_x, cur_y, cur_z)
        };

        if within_tol {
            let fall_params = state.sessions.get(&conn_id).and_then(|s| {
                let a = s.actor.as_ref()?;
                let (area_mul, area_diff) = super::effects::player_area_damage_modifiers(s, now_ms);
                let allow_hp =
                    l2_hot_combat_core::can_change_hp(&super::effects::player_impairments(s, now_ms));
                Some((
                    a.combat.fall_add,
                    a.combat.fall_mul,
                    area_mul,
                    area_diff,
                    allow_hp,
                    s.falling_until_ms,
                ))
            });
            if let (Some((fall_add, fall_mul, area_mul, area_diff, allow_hp, falling_until_ms)), Some(cur_snap)) =
                (fall_params, state.hot_world.get_entity(entity_id))
            {
                match l2_world_data::movement::evaluate_fall_with_area_damage(
                    &l2_world_data::movement::FallInput {
                        previous_z: cur_z,
                        next_z: reply_z,
                        max_hp: f64::from(cur_snap.max_hp),
                        current_hp: f64::from(cur_snap.hp),
                        fall_add,
                        fall_mul,
                        has_geodata,
                        dead: (cur_snap.flags & FLAG_ALIVE) == 0,
                        flying: is_flying,
                        falling_until_ms,
                        now_ms,
                    },
                    area_mul,
                    area_diff,
                ) {
                    l2_world_data::movement::FallOutcome::Fall {
                        damage,
                        hp_after,
                        system_message_296,
                        cooldown_until_ms,
                    } => {
                        if let Some(session) = state.sessions.get_mut(&conn_id) {
                            session.falling_until_ms = cooldown_until_ms;
                        }
                        if !allow_hp {
                            // `p_block_getdamage` (`block_hp`) prevents fall HP loss and hit notice.
                        } else {
                            let new_hp = hp_after.max(0.0) as f32;
                            if (new_hp - cur_snap.hp).abs() > f32::EPSILON {
                                let _ = state.hot_world.set_vitals(
                                    entity_id,
                                    new_hp,
                                    cur_snap.max_hp,
                                    cur_snap.mp,
                                    cur_snap.max_mp,
                                    cur_snap.cp,
                                    cur_snap.max_cp,
                                );
                                let status_pkt = build_vitals_status_update(
                                    char_id as i32,
                                    f64::from(new_hp),
                                    f64::from(cur_snap.max_hp),
                                    f64::from(cur_snap.mp),
                                    f64::from(cur_snap.max_mp),
                                    f64::from(cur_snap.cp),
                                    f64::from(cur_snap.max_cp),
                                );
                                queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
                                super::items::refresh_player_conditional_stats_after_hp_change(
                                    &self.world_data,
                                    &self.store,
                                    state,
                                    conn_id,
                                    super::items::HpRefreshChange {
                                        old_hp: f64::from(cur_snap.hp),
                                        new_hp: f64::from(new_hp),
                                        send_status_update: false,
                                    },
                                    outbound,
                                );
                            }
                            if system_message_296 {
                                let msg_pkt = encode_console_text(
                                    CONSOLE_FALL_DAMAGE,
                                    &[ConsoleParam::Int {
                                        kind: 1,
                                        value: damage.clamp(0, i64::from(i32::MAX)) as i32,
                                    }],
                                );
                                queue_send(&mut state.sessions, conn_id, &msg_pkt, outbound);
                            }
                        }
                    }
                    l2_world_data::movement::FallOutcome::Inactive
                    | l2_world_data::movement::FallOutcome::Cooldown => {}
                }
            }
        }

        // C4 clients report their position periodically during a run.
        // Echoing accepted coordinates makes the client correct a position
        // it has already moved past by the time the packet arrives.
        if (reply_x, reply_y, reply_z) != (loc_x, loc_y, loc_z) {
            let pkt = encode_validate_location(char_id as i32, reply_x, reply_y, reply_z, head);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        sync_water_state(
            &self.world_data,
            state,
            conn_id,
            reply_x,
            reply_y,
            reply_z,
            now_ms,
            outbound,
        );
        sync_environmental_zones(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            reply_x,
            reply_y,
            reply_z,
            now_ms,
            outbound,
        );
        if let Some((clan_id, hp_r, mp_r, cp_r)) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map(|a| (a.clan_id, a.hp_regen_per_s, a.mp_regen_per_s, a.cp_regen_per_s))
        {
            super::clan_hall::sync_actor_clan_hall_regen_from_cache(
                state,
                char_id,
                clan_id,
                hp_r,
                mp_r,
                cp_r,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_to_location_wires_geodata_floor_wall_block_and_actor_size() {
        let mut geo = geodata::NativeGeodata::new(std::path::PathBuf::new());
        let (idx, bytes) = geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        geo.register_test_region(20, 18, idx, bytes).unwrap();
        // Clear line on y=400 stays walkable; line through wall at (300, 100) is blocked.
        assert!(geo.has_region_for(100, 100));
        assert_eq!(geo.floor_z(100, 100, -180), Some(-200));
        assert!(!geo.can_walk_straight((100, 100, -200), (500, 100, -200)));
        assert!(geo.can_walk_straight((100, 400, -200), (500, 400, -200)));
        // Blocked straight line leaves `to_z = dst_z + size` (-177) unchanged;
        // clear straight line snaps destination Z to geodata floor `end_cell_z` (-200).
        let blocked = l2_world_data::movement::resolve_player_move_destination(
            &l2_world_data::movement::PlayerMoveDestInput {
                from_x: 100,
                from_y: 100,
                from_z: -200,
                to_x: 500,
                to_y: 100,
                dst_z: -200.0,
                size: 23.0,
                has_geo_from: true,
                has_geo_to: true,
                start_cell_z: -200,
                end_cell_z: -200,
                can_walk_straight: false,
                flying: false,
                state_water: false,
                in_water: false,
                boat: false,
                boat_id: 0,
            },
        );
        assert_eq!(blocked, (500, 100, -177));
        let clear = l2_world_data::movement::resolve_player_move_destination(
            &l2_world_data::movement::PlayerMoveDestInput {
                from_x: 100,
                from_y: 400,
                from_z: -200,
                to_x: 500,
                to_y: 400,
                dst_z: -200.0,
                size: 23.0,
                has_geo_from: true,
                has_geo_to: true,
                start_cell_z: -200,
                end_cell_z: -200,
                can_walk_straight: true,
                flying: false,
                state_water: false,
                in_water: false,
                boat: false,
                boat_id: 0,
            },
        );
        assert_eq!(clear, (500, 400, -200));
    }

    #[test]
    fn start_player_move_to_rejects_obelisk_and_cliff_z_with_positive_control() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = super::super::tests::TempDirGuard::new("move_stand_point");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "HeadlessMover".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 80.0,
                max_hp: 80.0,
                mp: 30.0,
                max_mp: 30.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: -84_600,
                loc_y: 244_300,
                loc_z: -3_730,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let char_id = ch.id;
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let conn_id = 7u64;
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.actor = Some(view);
        state.sessions.insert(conn_id, sess);
        state.char_to_conn.insert(char_id, conn_id);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: -84_600.0,
            y: 244_300.0,
            z: -3_730.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        let opcode_of = |cmds: &[OutboundCmd]| -> Vec<u8> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(_, frame) => unframe_body(frame).ok().and_then(|b| b.first().copied()),
                    _ => None,
                })
                .collect()
        };

        // 1. Move straight into Talking Island Center Obelisk (17_25) -> ActionFailed (0x25), no MoveToLocation (0x01).
        let mut out_obs = Vec::new();
        let accepted_obs = start_player_move_to(
            &mut state,
            conn_id,
            -84_260,
            242_980,
            -3_730,
            &[],
            &mut out_obs,
        );
        let ops_obs = opcode_of(&out_obs);
        assert!(!accepted_obs);
        assert!(ops_obs.contains(&0x25), "expected ActionFailed for obelisk move, got {ops_obs:?}");
        assert!(!ops_obs.contains(&0x01), "must not emit MoveToLocation into obelisk");

        // 2. Positive control: open TI plaza move succeeds with MoveToLocation (0x01).
        let mut out_ok = Vec::new();
        let accepted_ok = start_player_move_to(
            &mut state,
            conn_id,
            -84_500,
            244_300,
            -3_730,
            &[],
            &mut out_ok,
        );
        let ops_ok = opcode_of(&out_ok);
        assert!(accepted_ok);
        assert!(ops_ok.contains(&0x01) && !ops_ok.contains(&0x25), "expected MoveToLocation for open TI plaza, got {ops_ok:?}");

        // 3. Loaded flat region (20, 18) at z = -200: cliff-mismatched dst_z = +200 rejected; z = -200 allowed.
        let (idx, bytes) = geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 900, 900);
        state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
        let _ = state.hot_world.set_position(char_id as u32, 100.0, 100.0, -200.0);

        let mut out_cliff = Vec::new();
        let accepted_cliff = start_player_move_to(&mut state, conn_id, 200, 100, 200, &[], &mut out_cliff);
        let ops_cliff = opcode_of(&out_cliff);
        assert!(!accepted_cliff);
        assert!(ops_cliff.contains(&0x25) && !ops_cliff.contains(&0x01), "expected ActionFailed for cliff Z mismatch, got {ops_cliff:?}");

        let mut out_flat = Vec::new();
        let accepted_flat = start_player_move_to(&mut state, conn_id, 200, 100, -200, &[], &mut out_flat);
        let ops_flat = opcode_of(&out_flat);
        assert!(accepted_flat);
        assert!(ops_flat.contains(&0x01) && !ops_flat.contains(&0x25), "expected MoveToLocation on valid loaded floor, got {ops_flat:?}");

        // 4. Deep-water positive control + closed-wall negative control:
        //    Inside a WaterZone, seabed Z = -200 vs surface click dst_z = +400 (>128)
        //    must succeed on an open cell, while a complex block cell with nswe == 0
        //    at (600, 600) inside the same WaterZone must still be rejected.
        {
            let mut idx_w = vec![0i32; 256 * 256];
            let fz = (-200i16).to_le_bytes();
            let mut bytes_w = vec![0u8, fz[0], fz[1]];
            let wall_off = bytes_w.len() as i32;
            bytes_w.push(1u8); // complex block
            let raw_closed = (((-200i16) << 1) as u16) & 0xfff0; // exact z = -200, nswe = 0
            for _ in 0..64 {
                bytes_w.extend_from_slice(&raw_closed.to_le_bytes());
            }
            let bx = (600i32.rem_euclid(32768) >> 7) as usize;
            let by = (600i32.rem_euclid(32768) >> 7) as usize;
            idx_w[(bx << 8) + by] = wall_off;
            state.geodata.register_test_region(20, 18, idx_w, bytes_w).unwrap();
        }
        let deep_water = [l2_world_data::zones::WaterZone {
            id: 1,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 0,
            max_x: 1000,
            min_y: 0,
            max_y: 1000,
            min_z: -500,
            max_z: 600,
        }];
        let mut out_water = Vec::new();
        let accepted_water = start_player_move_to(
            &mut state,
            conn_id,
            200,
            100,
            400,
            &deep_water,
            &mut out_water,
        );
        let ops_water = opcode_of(&out_water);
        assert!(accepted_water);
        assert!(ops_water.contains(&0x01) && !ops_water.contains(&0x25), "deep water move must not be blocked, got {ops_water:?}");

        let mut out_water_wall = Vec::new();
        let accepted_water_wall = start_player_move_to(
            &mut state,
            conn_id,
            600,
            600,
            -200,
            &deep_water,
            &mut out_water_wall,
        );
        let ops_water_wall = opcode_of(&out_water_wall);
        assert!(!accepted_water_wall, "closed nswe==0 cell inside WaterZone must be rejected");
        assert!(ops_water_wall.contains(&0x25) && !ops_water_wall.contains(&0x01), "expected ActionFailed for closed water wall, got {ops_water_wall:?}");

        // Dry-land cliff destination is rejected even when session.in_water is true.
        state.sessions.get_mut(&conn_id).unwrap().in_water = true;
        let mut out_swim = Vec::new();
        let accepted_swim = start_player_move_to(&mut state, conn_id, 200, 100, 400, &[], &mut out_swim);
        let ops_swim = opcode_of(&out_swim);
        assert!(!accepted_swim, "dry-land cliff move must be rejected even if session.in_water");
        assert!(ops_swim.contains(&0x25) && !ops_swim.contains(&0x01), "expected ActionFailed for dry-land cliff while swimming, got {ops_swim:?}");
        state.sessions.get_mut(&conn_id).unwrap().in_water = false;

        // 5. Long move (>9900 units) into Talking Island obelisk is still rejected with zero disk load.
        let _ = state.hot_world.set_position(char_id as u32, -84_260.0, 260_000.0, -3_730.0);
        let mut out_far = Vec::new();
        let accepted_far = start_player_move_to(
            &mut state,
            conn_id,
            -84_260,
            242_980,
            -3_730,
            &[],
            &mut out_far,
        );
        let ops_far = opcode_of(&out_far);
        assert!(!accepted_far);
        assert!(ops_far.contains(&0x25) && !ops_far.contains(&0x01), "long obelisk move must be rejected, got {ops_far:?}");

        // 6. Wall-traversal clamping on dry land: moving across wall block at (300, 100) clamps before x=300;
        //    clear path on y=400 reaches x=500.
        let (idx_wall, bytes_wall) = geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        state.geodata.register_test_region(20, 18, idx_wall, bytes_wall).unwrap();
        let _ = state.hot_world.set_position(char_id as u32, 100.0, 100.0, -200.0);
        let mut out_wall = Vec::new();
        let accepted_wall = start_player_move_to(&mut state, conn_id, 500, 100, -200, &[], &mut out_wall);
        let move_wall_dest = out_wall.iter().find_map(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return None };
            let body = l2_c4_protocol::unframe_body(frame).ok()?;
            (body.first() == Some(&0x01) && body.len() >= 17).then(|| {
                i32::from_le_bytes([body[5], body[6], body[7], body[8]])
            })
        });
        assert!(accepted_wall, "approach up to wall clamps cleanly");
        assert!(
            move_wall_dest.is_some_and(|to_x| to_x > 100 && to_x < 256),
            "move across wall block must clamp before block x=256, got {move_wall_dest:?}"
        );
        let _ = state.hot_world.set_position(char_id as u32, 100.0, 400.0, -200.0);
        let mut out_clear = Vec::new();
        let accepted_clear = start_player_move_to(&mut state, conn_id, 500, 400, -200, &[], &mut out_clear);
        let move_clear_dest = out_clear.iter().find_map(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return None };
            let body = l2_c4_protocol::unframe_body(frame).ok()?;
            (body.first() == Some(&0x01) && body.len() >= 17).then(|| {
                i32::from_le_bytes([body[5], body[6], body[7], body[8]])
            })
        });
        assert!(accepted_clear);
        assert_eq!(move_clear_dest, Some(500), "open positive control must reach full x=500");

        // 7. Long move (>9900u) across loaded wall block still clamps before block x=256.
        let _ = state.hot_world.set_position(char_id as u32, 100.0, 100.0, -200.0);
        let mut out_long_wall = Vec::new();
        let accepted_long_wall =
            start_player_move_to(&mut state, conn_id, 12_000, 100, -200, &[], &mut out_long_wall);
        let move_long_dest = out_long_wall.iter().find_map(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return None };
            let body = l2_c4_protocol::unframe_body(frame).ok()?;
            (body.first() == Some(&0x01) && body.len() >= 17).then(|| {
                i32::from_le_bytes([body[5], body[6], body[7], body[8]])
            })
        });
        assert!(accepted_long_wall, "long move across wall must clamp cleanly");
        assert!(
            move_long_dest.is_some_and(|to_x| to_x > 100 && to_x < 256),
            "long move across wall must clamp before x=256, got {move_long_dest:?}"
        );

        // 8. Dry-land-to-water move across solid wall block clamps before x=256.
        let coastal_water = [l2_world_data::zones::WaterZone {
            id: 2,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 400,
            max_x: 1000,
            min_y: 0,
            max_y: 1000,
            min_z: -500,
            max_z: 600,
        }];
        let _ = state.hot_world.set_position(char_id as u32, 100.0, 100.0, -200.0);
        let mut out_coast = Vec::new();
        let accepted_coast = start_player_move_to(
            &mut state,
            conn_id,
            500,
            100,
            -200,
            &coastal_water,
            &mut out_coast,
        );
        let move_coast_dest = out_coast.iter().find_map(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return None };
            let body = l2_c4_protocol::unframe_body(frame).ok()?;
            (body.first() == Some(&0x01) && body.len() >= 17).then(|| {
                i32::from_le_bytes([body[5], body[6], body[7], body[8]])
            })
        });
        assert!(accepted_coast, "dry-land-to-water move across wall must clamp cleanly");
        assert!(
            move_coast_dest.is_some_and(|to_x| to_x > 100 && to_x < 256),
            "dry-land-to-water move across wall must clamp before x=256, got {move_coast_dest:?}"
        );

        // 9. Long move (>9900u) whose 9900u probe lands inside Talking Island obelisk
        //    must stop outside the obstacle rather than entering it.
        let (idx_flat_ti, bytes_flat_ti) =
            geodata::NativeGeodata::test_region_with_wall_block(-3730, -3730, -90_000, 230_000);
        state
            .geodata
            .register_test_region(17, 25, idx_flat_ti, bytes_flat_ti)
            .unwrap();
        assert!(
            state.geodata.is_in_virtual_obstacle(-84_260, 242_980)
                && !state.geodata.is_in_virtual_obstacle(-84_260, 242_980 - 5_000),
            "positive/negative control on obelisk geometry"
        );
        let _ = state
            .hot_world
            .set_position(char_id as u32, -84_260.0, 242_980.0 + 9_900.0, -3_730.0);
        let mut out_probe_obs = Vec::new();
        let accepted_probe_obs = start_player_move_to(
            &mut state,
            conn_id,
            -84_260,
            242_980 - 5_000,
            -3_730,
            &[],
            &mut out_probe_obs,
        );
        let dest_probe_obs = out_probe_obs.iter().find_map(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return None };
            let body = l2_c4_protocol::unframe_body(frame).ok()?;
            (body.first() == Some(&0x01) && body.len() >= 17).then(|| {
                (
                    i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
                    i32::from_le_bytes([body[9], body[10], body[11], body[12]]),
                )
            })
        });
        assert!(
            accepted_probe_obs,
            "long move toward obelisk clamps cleanly outside virtual obstacle"
        );
        assert!(
            dest_probe_obs.is_some_and(|(x, y)| {
                y > 243_187
                    && y < 242_980 + 9_900
                    && !state.geodata.is_in_virtual_obstacle(x, y)
            }),
            "long move must clamp outside obelisk boundary, got {dest_probe_obs:?}"
        );
    }

    #[test]
    fn start_player_move_to_swimming_enforces_climb_wall_surface_and_door_barriers() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = super::super::tests::TempDirGuard::new("move_swim_guard");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_sw1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_sw1".to_string(),
                name: "HeadlessSwim1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 80.0,
                max_hp: 80.0,
                mp: 30.0,
                max_mp: 30.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: 64,
                loc_y: 40,
                loc_z: -200,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let char_id = ch.id;
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let conn_id = 78u64;
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_sw1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.actor = Some(view);
        state.sessions.insert(conn_id, sess);
        state.char_to_conn.insert(char_id, conn_id);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: 64.0,
            y: 40.0,
            z: -200.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        // Region (20, 18) layout (block index = (bx << 8) + by):
        // - default blocks: flat z = -200
        // - block (1, 0) [x=128..255, y=0..127]: flat z = -168 (+32u climb)
        // - block (1, 1) [x=128..255, y=128..255]: flat z = -167 (+33u climb)
        // - block (1, 2) [x=128..255, y=256..383]: complex closed wall (nswe = 0, z = -200)
        // - block (0, 3) [x=0..127, y=384..511]: flat z = -120
        // - block (1, 3) [x=128..255, y=384..511]: flat z = -50 (above surface -100)
        // - block (0, 4) [x=0..127, y=512..639]: flat z = -400 (deep seabed)
        // - block (1, 4) [x=128..255, y=512..639]: flat z = -360 (+40u shelf below mid-water -120)
        // - block (0, 5) [x=0..127, y=640..767]: flat z = -400 (deep seabed)
        // - block (1, 5) [x=128..255, y=640..767]: complex closed wall (nswe = 0, z = -400)
        let mut idx = vec![0i32; 256 * 256];
        let mut bytes = vec![0u8];
        bytes.extend_from_slice(&(-200i16).to_le_bytes());
        let off_32 = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-168i16).to_le_bytes());
        let off_33 = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-167i16).to_le_bytes());
        let off_closed = bytes.len() as i32;
        bytes.push(1u8);
        let raw_closed = (((-200i16) << 1) as u16) & 0xfff0;
        for _ in 0..64 {
            bytes.extend_from_slice(&raw_closed.to_le_bytes());
        }
        let off_120 = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-120i16).to_le_bytes());
        let off_50 = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-50i16).to_le_bytes());
        let off_400 = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-400i16).to_le_bytes());
        let off_360 = bytes.len() as i32;
        bytes.push(0u8);
        bytes.extend_from_slice(&(-360i16).to_le_bytes());
        let off_closed_400 = bytes.len() as i32;
        bytes.push(1u8);
        let raw_closed_400 = (((-400i16) << 1) as u16) & 0xfff0;
        for _ in 0..64 {
            bytes.extend_from_slice(&raw_closed_400.to_le_bytes());
        }
        idx[1 << 8] = off_32;
        idx[(1 << 8) + 1] = off_33;
        idx[(1 << 8) + 2] = off_closed;
        idx[3] = off_120;
        idx[(1 << 8) + 3] = off_50;
        idx[4] = off_400;
        idx[(1 << 8) + 4] = off_360;
        idx[5] = off_400;
        idx[(1 << 8) + 5] = off_closed_400;
        state.geodata.register_test_region(20, 18, idx, bytes).unwrap();

        let water = [l2_world_data::zones::WaterZone {
            id: 77,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 0,
            max_x: 1000,
            min_y: 0,
            max_y: 1000,
            min_z: -500,
            max_z: -100,
        }];
        let move_dest = |cmds: &[OutboundCmd]| -> Option<(i32, i32, i32)> {
            cmds.iter().find_map(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return None };
                let body = unframe_body(frame).ok()?;
                (body.first() == Some(&0x01) && body.len() >= 17).then(|| {
                    (
                        i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
                        i32::from_le_bytes([body[9], body[10], body[11], body[12]]),
                        i32::from_le_bytes([body[13], body[14], body[15], body[16]]),
                    )
                })
            })
        };
        let has_action_failed = |cmds: &[OutboundCmd]| -> bool {
            cmds.iter().any(|cmd| {
                matches!(cmd, OutboundCmd::Send(_, frame)
                    if unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x25))
            })
        };

        // 1. Positive control: +32u seabed climb succeeds underwater.
        let mut out = Vec::new();
        assert!(start_player_move_to(&mut state, conn_id, 160, 40, -168, &water, &mut out));
        assert_eq!(move_dest(&out), Some((160, 40, -168)));

        // 2. Negative control: +33u seabed climb clamps before x=128.
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 160.0, -200.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 160, 160, -167, &water, &mut out));
        assert!(
            move_dest(&out).is_some_and(|(x, _, z)| x > 64 && x < 128 && z <= -100),
            "+33u underwater climb must clamp before x=128, got {:?}",
            move_dest(&out)
        );

        // 3. Underwater closed wall block (nswe == 0) clamps before x=128.
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 300.0, -200.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 300, 300, -200, &water, &mut out));
        assert!(
            move_dest(&out).is_some_and(|(x, _, z)| x > 64 && x < 128 && z <= -100),
            "underwater closed wall must clamp before x=128, got {:?}",
            move_dest(&out)
        );

        // 4. Water-surface clamping: seabed rises to -50 above surface -100 from -120 (+20u clamped).
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 420.0, -120.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 160, 420, -100, &water, &mut out));
        assert_eq!(move_dest(&out), Some((160, 420, -100)));

        // 5. Mid-water swim depth preserved (not snapped down to seabed -200 or shifted by actor.size).
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 40.0, -150.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 100, 40, -120, &water, &mut out));
        assert_eq!(move_dest(&out), Some((100, 40, -120)));

        // 6. Mid-water swim (-120 over seabed -400) clears a +40u underwater shelf (-360).
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 560.0, -120.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 160, 560, -120, &water, &mut out));
        assert_eq!(move_dest(&out), Some((160, 560, -120)));

        // 7. Mid-water swim (-120 over seabed -400) hitting a closed wall clamps without plunging.
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 680.0, -120.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 300, 680, -120, &water, &mut out));
        assert!(
            move_dest(&out).is_some_and(|(x, _, z)| x > 64 && x < 128 && z == -120),
            "mid-water wall clamp must preserve z=-120 instead of plunging to -400, got {:?}",
            move_dest(&out)
        );

        // 8. Closed dynamic door underwater blocks swim; opening door permits swim.
        state.geodata.hydrate_garden_of_eva_barriers(
            vec![[100.0, 780.0, -500.0, 102.0, 900.0, 0.0]],
            true,
        );
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 840.0, -200.0);
        out.clear();
        assert!(!start_player_move_to(&mut state, conn_id, 200, 840, -200, &water, &mut out));
        assert!(has_action_failed(&out), "closed underwater door must emit ActionFailed");
        state.geodata.set_garden_closed(false);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 200, 840, -200, &water, &mut out));
        assert_eq!(move_dest(&out), Some((200, 840, -200)));

        // 9. Long-move (>9900u) swimming branch: open swim stays underwater at mid-water Z,
        //    wall clamp preserves mid-water Z without plunging, and water-to-land exit
        //    (probe_water_surface.is_none()) snaps cleanly onto the dry floor.
        let wide_water = [l2_world_data::zones::WaterZone {
            id: 78,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 0,
            max_x: 15_000,
            min_y: 0,
            max_y: 1_000,
            min_z: -500,
            max_z: -100,
        }];
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 40.0, -120.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 12_064, 40, -120, &wide_water, &mut out));
        assert_eq!(
            move_dest(&out),
            Some((9_964, 40, -120)),
            "long open swim must cap at 9900u probe and preserve mid-water z=-120"
        );

        let _ = state.hot_world.set_position(char_id as u32, 64.0, 680.0, -120.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 12_064, 680, -120, &wide_water, &mut out));
        assert!(
            move_dest(&out).is_some_and(|(x, _, z)| x > 64 && x < 128 && z == -120),
            "long swim hitting wall must clamp before x=128 without plunging to -400, got {:?}",
            move_dest(&out)
        );

        let shore_water = [l2_world_data::zones::WaterZone {
            id: 79,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 0,
            max_x: 5_000,
            min_y: 0,
            max_y: 1_000,
            min_z: -500,
            max_z: -100,
        }];
        let _ = state.hot_world.set_position(char_id as u32, 64.0, 40.0, -120.0);
        out.clear();
        assert!(start_player_move_to(&mut state, conn_id, 12_064, 40, -120, &shore_water, &mut out));
        assert_eq!(
            move_dest(&out),
            Some((9_964, 40, -200)),
            "long water-to-land exit must trace dry walk and land on floor z=-200"
        );
    }

    #[test]
    fn environmental_zones_sync_and_tick_cover_all_four_types_and_guards() {
        let mut world_data = LoadedWorldData::minimal_builtin();
        let sq = |min_x, max_x, min_y, max_y| {
            vec![
                l2_world_data::zones::ZonePoint { x: min_x, y: min_y },
                l2_world_data::zones::ZonePoint { x: max_x, y: min_y },
                l2_world_data::zones::ZonePoint { x: max_x, y: max_y },
                l2_world_data::zones::ZonePoint { x: min_x, y: max_y },
            ]
        };
        world_data.env_zones = l2_world_data::zones::EnvironmentalZones {
            damage: vec![l2_world_data::zones::DamageZoneDef {
                id: 1,
                name: "test_dmg".to_string(),
                shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                dmg_hp_per_sec: 18.0,
                dmg_mp_per_sec: 0.0,
                initial_delay_ms: 10,
                reuse_ms: 5000,
                default_enabled: true,
            }],
            poison: vec![
                l2_world_data::zones::PoisonZoneDef {
                    id: 1,
                    name: "test_poison_on".to_string(),
                    shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(200, 300, 0, 100)),
                    skill_id: 4148,
                    skill_level: 4,
                    chance_pct: 100,
                    initial_delay_ms: 10,
                    reuse_ms: 5000,
                    default_enabled: true,
                    duration_ms: 6000,
                    tick_ms: 3000,
                    dmg_per_tick: 31.0,
                    p_atk_spd_mul: None,
                    abnormal: Some("poison".to_string()),
                    extra_skills: Vec::new(),
                },
                l2_world_data::zones::PoisonZoneDef {
                    id: 2,
                    name: "test_poison_off".to_string(),
                    shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(200, 300, 0, 100)),
                    skill_id: 4148,
                    skill_level: 9,
                    chance_pct: 100,
                    initial_delay_ms: 10,
                    reuse_ms: 5000,
                    default_enabled: false,
                    duration_ms: 6000,
                    tick_ms: 3000,
                    dmg_per_tick: 49.0,
                    p_atk_spd_mul: None,
                    abnormal: Some("poison".to_string()),
                    extra_skills: Vec::new(),
                },
            ],
            swamp: vec![l2_world_data::zones::SwampZoneDef {
                id: 1,
                name: "test_swamp".to_string(),
                shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(400, 500, 0, 100)),
                move_bonus: 0.5,
                default_enabled: true,
            }],
            mother_tree: vec![l2_world_data::zones::MotherTreeZoneDef {
                id: 1,
                name: "test_mt".to_string(),
                shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(600, 700, 0, 100)),
                affected_race: Some(1),
                hp_regen_bonus: 2.0,
                mp_regen_bonus: 1.0,
                enter_msg_id: 114,
                leave_msg_id: 115,
            }],
        };

        let world_data = Arc::new(world_data);
        let temp = super::super::tests::TempDirGuard::new("env_zones");
        let (mut raw_store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        raw_store.set_world_data(Arc::clone(&world_data));
        raw_store.ensure_account("headless_env", "test").unwrap();
        let ch = raw_store
            .create_character(NewCharacterSpec {
                username: "headless_env".to_string(),
                name: "HeadlessEnvE".to_string(),
                class_id: 18,
                race: 1,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 40.0,
                max_cp: 40.0,
                loc_x: 50,
                loc_y: 50,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let elf_id = ch.id;
        let (_, mut view) = build_user_info_and_view(&ch, &world_data, 0);
        let store = Arc::new(Mutex::new(raw_store));

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_env".to_string());
        sess.selected_char_id = Some(elf_id);
        sess.actor = Some(view.clone());
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(elf_id, 1);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: elf_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            cp: 40.0,
            max_cp: 40.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: 50.0,
            y: 50.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        let mut out = Vec::new();
        // 1. Damage zone bypasses CP and reduces HP.
        sync_environmental_zones(&world_data, &store, &mut state, 1, 50, 50, 0, start_ms, &mut out);
        tick_environmental_zones(&world_data, &store, &mut state, start_ms + 15, &mut out);
        let snap_after_dmg = state.hot_world.get_entity(elf_id as u32).unwrap();
        assert!((snap_after_dmg.hp - 82.0).abs() < 1e-3, "expected 100->82 HP, got {}", snap_after_dmg.hp);
        assert!((snap_after_dmg.cp - 40.0).abs() < 1e-3, "damage zone must bypass CP");

        // 2. Poison zone applies enabled 4148-4 (with poison abnormal & DoT) and ignores disabled 4148-9.
        let _ = state.hot_world.set_position(elf_id as u32, 250.0, 50.0, 0.0);
        sync_environmental_zones(&world_data, &store, &mut state, 1, 250, 50, 0, start_ms + 20, &mut out);
        tick_environmental_zones(&world_data, &store, &mut state, start_ms + 40, &mut out);
        let effs = &state.sessions[&1].effects;
        assert_eq!(effs.len(), 1, "disabled poison zone must not apply");
        assert_eq!(effs[0].id, 4148);
        assert_eq!(effs[0].level, 4);
        assert_eq!(effs[0].key, "poison");
        assert_eq!(effs[0].dot.as_ref().map(|d| (d.amount, d.remaining)), Some((31.0, 2)));
        assert!(effs[0].sequence >= 1, "apply_to_store must pre-increment effect sequence from 0");
        let first_seq = effs[0].sequence;

        // 2b. Re-apply at reuseMs (before 6000ms expiry) refreshes expiry & advances sequence.
        let t_refresh = start_ms + 5040;
        tick_environmental_zones(&world_data, &store, &mut state, t_refresh, &mut out);
        let effs_r = &state.sessions[&1].effects;
        assert_eq!(effs_r.len(), 1);
        assert_eq!(effs_r[0].expires_at_ms, Some(t_refresh + 6000));
        assert!(effs_r[0].sequence > first_seq, "refresh must allocate strictly higher sequence");

        // 2c. Weaker existing poison (lv 2) is displaced by zone 4148-4 (no duplicate poison DoT);
        //     stronger existing poison (lv 9) blocks zone 4148-4.
        let make_poison = |id, lvl, seq| super::effects::ActiveEffect {
            key: "poison".to_string(),
            id,
            level: lvl,
            name: "Poison".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "poison".to_string(),
            stack_family: None,
            stack_order: f64::from(lvl),
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: Some(super::effects::PeriodicTick {
                interval_ms: 3000,
                remaining: 3,
                amount: 10.0,
                next_at_ms: t_refresh + 8000,
            }),
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(t_refresh + 20_000),
            sequence: seq,
        };
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects = vec![make_poison(1168, 2, 100)];
            s.env_poison_next_ms.insert(1, t_refresh + 5000);
        }
        tick_environmental_zones(&world_data, &store, &mut state, t_refresh + 5000, &mut out);
        assert_eq!(state.sessions[&1].effects.len(), 1);
        assert_eq!(state.sessions[&1].effects[0].id, 4148, "weaker poison must be displaced");
        assert_eq!(state.sessions[&1].effects[0].level, 4);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects = vec![make_poison(4148, 9, 105)];
            s.env_poison_next_ms.insert(1, t_refresh + 10_000);
        }
        tick_environmental_zones(&world_data, &store, &mut state, t_refresh + 10_000, &mut out);
        assert_eq!(state.sessions[&1].effects.len(), 1);
        assert_eq!(state.sessions[&1].effects[0].level, 9, "stronger poison must block weaker zone poison");

        // 2d. Unified 20-slot pool: 20 buffs + zone poison debuff evicts oldest buff (total == 20).
        let mut twenty_buffs: Vec<super::effects::ActiveEffect> = (1u32..=20)
            .map(|i| super::effects::ActiveEffect {
                key: format!("buff_{i}"),
                id: 5000 + i,
                level: 1,
                name: format!("Buff{i}"),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: format!("buff_{i}"),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 0,
                source_playable: false,
                expires_at_ms: Some(t_refresh + 60_000),
                sequence: 200 + u64::from(i),
            })
            .collect();
        state.npc_world.next_effect_seq = 220;
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects = std::mem::take(&mut twenty_buffs);
            s.env_poison_next_ms.insert(1, t_refresh + 15_000);
        }
        tick_environmental_zones(&world_data, &store, &mut state, t_refresh + 15_000, &mut out);
        let pool = &state.sessions[&1].effects;
        assert_eq!(pool.len(), 20, "C4 20-slot pool must evict oldest buff on poison zone debuff");
        assert!(!pool.iter().any(|e| e.id == 5001), "oldest buff (seq 201) must be evicted");
        assert!(pool.iter().any(|e| e.id == 4148 && e.sequence == 221), "poison debuff must receive seq 221");

        // 2e. In-place revival (revive_connected_player) re-syncs environmental zones immediately.
        let prev_flags = state.hot_world.get_entity(elf_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(elf_id as u32, prev_flags & !FLAG_ALIVE);
        let _ = state.hot_world.set_position(elf_id as u32, 50.0, 50.0, 0.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.env_damage_next_ms.clear();
            s.env_poison_next_ms.clear();
            s.env_swamp_move_mul = 1.0;
            s.env_mother_tree = None;
        }
        super::skills::revive_connected_player_for_test(&world_data, &store, &mut state, elf_id as u32, 0.0, &mut out);
        assert!(
            state.sessions[&1].env_damage_next_ms.contains_key(&1),
            "revive inside damage zone must re-arm env_damage_next_ms"
        );
        // Reset cleanly before swamp/MT/lethal checks.
        let _ = state.hot_world.set_vitals(elf_id as u32, 100.0, 100.0, 50.0, 50.0, 40.0, 40.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects.clear();
            s.env_damage_next_ms.clear();
            s.env_poison_next_ms.clear();
        }

        // 3. Swamp zone halves speed multiplier and restores on exit.
        let _ = state.hot_world.set_position(elf_id as u32, 450.0, 50.0, 0.0);
        sync_environmental_zones(&world_data, &store, &mut state, 1, 450, 50, 0, start_ms + 50, &mut out);
        assert_eq!(state.sessions[&1].env_swamp_move_mul, 0.5);
        let _ = state.hot_world.set_position(elf_id as u32, 900.0, 50.0, 0.0);
        sync_environmental_zones(&world_data, &store, &mut state, 1, 900, 50, 0, start_ms + 60, &mut out);
        assert_eq!(state.sessions[&1].env_swamp_move_mul, 1.0);

        // 4. Mother Tree applies to Elf (race 1) with enter 114 / exit 115 AND boosts hp_regen/mp_regen, not Human (race 0).
        let _ = state.hot_world.set_position(elf_id as u32, 900.0, 50.0, 0.0);
        super::effects::refresh_player_after_effect_change(&world_data, &store, &mut state, 1, start_ms + 65, true, &mut out);
        let regen_out = state.sessions[&1].actor.as_ref().map(|a| (a.hp_regen_per_s, a.mp_regen_per_s)).unwrap();
        let _ = state.hot_world.set_position(elf_id as u32, 650.0, 50.0, 0.0);
        let mut elf_mt_out = Vec::new();
        sync_environmental_zones(&world_data, &store, &mut state, 1, 650, 50, 0, start_ms + 70, &mut elf_mt_out);
        assert_eq!(state.sessions[&1].env_mother_tree, Some((1, 2.0, 1.0, 115)));
        let regen_in = state.sessions[&1].actor.as_ref().map(|a| (a.hp_regen_per_s, a.mp_regen_per_s)).unwrap();
        assert!((regen_in.0 - regen_out.0 - 2.0 / 3.0).abs() < 1e-4, "expected hp_regen +{:.4}, got {regen_out:?} -> {regen_in:?}", 2.0 / 3.0);
        assert!((regen_in.1 - regen_out.1 - 1.0 / 3.0).abs() < 1e-4, "expected mp_regen +{:.4}, got {regen_out:?} -> {regen_in:?}", 1.0 / 3.0);
        let _ = state.hot_world.set_vitals(elf_id as u32, 50.0, 100.0, 20.0, 50.0, 40.0, 40.0);
        let _ = state.hot_world.step_vitals(3.0, false);
        let after_in = state.hot_world.get_entity(elf_id as u32).unwrap();
        let gain_in = (f64::from(after_in.hp) - 50.0, f64::from(after_in.mp) - 20.0);
        assert!((gain_in.0 - regen_in.0 * 3.0 * 1.1).abs() < 0.05, "hot_world HP regen mismatch: got {gain_in:?}, expected {}", regen_in.0 * 3.0 * 1.1);
        assert!((gain_in.1 - regen_in.1 * 3.0 * 1.1).abs() < 0.05, "hot_world MP regen mismatch: got {gain_in:?}, expected {}", regen_in.1 * 3.0 * 1.1);
        let _ = state.hot_world.set_vitals(elf_id as u32, 100.0, 100.0, 50.0, 50.0, 40.0, 40.0);
        assert!(elf_mt_out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if unframe_body(f).ok().is_some_and(|b| b.len() >= 5 && b[0] == 0x64 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 114))));
        let mut elf_exit_out = Vec::new();
        sync_environmental_zones(&world_data, &store, &mut state, 1, 900, 50, 0, start_ms + 80, &mut elf_exit_out);
        assert!(state.sessions[&1].env_mother_tree.is_none());
        let regen_after = state.sessions[&1].actor.as_ref().map(|a| (a.hp_regen_per_s, a.mp_regen_per_s)).unwrap();
        assert!((regen_after.0 - regen_out.0).abs() < 1e-4, "hp_regen must restore on exit");
        assert!((regen_after.1 - regen_out.1).abs() < 1e-4, "mp_regen must restore on exit");
        assert!(elf_exit_out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if unframe_body(f).ok().is_some_and(|b| b.len() >= 5 && b[0] == 0x64 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 115))));
        view.race = 0;
        state.sessions.get_mut(&1).unwrap().actor = Some(view);
        sync_environmental_zones(&world_data, &store, &mut state, 1, 650, 50, 0, start_ms + 90, &mut out);
        assert!(state.sessions[&1].env_mother_tree.is_none());

        // 5. Lethal damage zone tick kills player and clears env timers/state.
        let _ = state.hot_world.set_vitals(elf_id as u32, 10.0, 100.0, 50.0, 50.0, 40.0, 40.0);
        let _ = state.hot_world.set_position(elf_id as u32, 50.0, 50.0, 0.0);
        sync_environmental_zones(&world_data, &store, &mut state, 1, 50, 50, 0, start_ms + 100, &mut out);
        let mut die_out = Vec::new();
        tick_environmental_zones(&world_data, &store, &mut state, start_ms + 120, &mut die_out);
        let dead_snap = state.hot_world.get_entity(elf_id as u32).unwrap();
        assert_eq!(dead_snap.flags & FLAG_ALIVE, 0);
        assert!(state.sessions[&1].env_damage_next_ms.is_empty());
        assert!(state.sessions[&1].env_poison_next_ms.is_empty());
        assert!(die_out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x06)))));

        // 6. Skill 4070 resolves via skill_rules to stack_family=pAtkSpdDown and category=debuff,
        //    so it never double-stacks with Wind Shackle (1206).
        let mut wd2 = LoadedWorldData::minimal_builtin();
        wd2.env_zones.poison.push(l2_world_data::zones::PoisonZoneDef {
            id: 99,
            name: "test_spore_4070".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(800, 900, 0, 100)),
            skill_id: 4070,
            skill_level: 1,
            chance_pct: 100,
            initial_delay_ms: 10,
            reuse_ms: 6000,
            default_enabled: true,
            duration_ms: 120_000,
            tick_ms: 0,
            dmg_per_tick: 0.0,
            p_atk_spd_mul: Some(0.77),
            abnormal: None,
            extra_skills: Vec::new(),
        });
        let wd2 = Arc::new(wd2);
        let prev_flags = state.hot_world.get_entity(elf_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(elf_id as u32, prev_flags | FLAG_ALIVE);
        let _ = state.hot_world.set_vitals(elf_id as u32, 100.0, 100.0, 50.0, 50.0, 40.0, 40.0);
        let _ = state.hot_world.set_position(elf_id as u32, 850.0, 50.0, 0.0);
        let ws_existing = super::effects::ActiveEffect {
            key: "decrease_atk_spd".to_string(),
            id: 1206,
            level: 1,
            name: "Wind Shackle".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "debuff".to_string(),
            stack_family: Some("pAtkSpdDown".to_string()),
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![("pAtkSpdMul".to_string(), 0.83)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(start_ms + 200_000),
            sequence: 500,
        };
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects = vec![ws_existing];
            s.env_poison_next_ms.clear();
            s.env_damage_next_ms.clear();
        }
        sync_environmental_zones(&wd2, &store, &mut state, 1, 850, 50, 0, start_ms + 200, &mut out);
        tick_environmental_zones(&wd2, &store, &mut state, start_ms + 220, &mut out);
        let effs_4070 = &state.sessions[&1].effects;
        assert_eq!(effs_4070.len(), 1, "4070 must not stack alongside Wind Shackle 1206 (pAtkSpdDown)");
        assert_eq!(effs_4070[0].id, 4070);
        assert_eq!(effs_4070[0].stack_family.as_deref(), Some("pAtkSpdDown"));
        assert_eq!(effs_4070[0].category, "debuff");
        assert_eq!(effs_4070[0].key, "decrease_atk_spd");

        // 7. Dying inside Mother Tree with zero dispellable effects still marks pending_death_effect_recompute.
        let mut wd_mt = LoadedWorldData::minimal_builtin();
        wd_mt.env_zones.damage.push(l2_world_data::zones::DamageZoneDef {
            id: 77,
            name: "test_lethal".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
            dmg_hp_per_sec: 500.0,
            dmg_mp_per_sec: 0.0,
            initial_delay_ms: 0,
            reuse_ms: 1000,
            default_enabled: true,
        });
        let wd_mt = Arc::new(wd_mt);
        let _ = state.hot_world.set_position(elf_id as u32, 50.0, 50.0, 0.0);
        let _ = state.hot_world.set_vitals(elf_id as u32, 10.0, 100.0, 50.0, 50.0, 40.0, 40.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects.clear();
            s.pending_death_effect_recompute = false;
            s.env_mother_tree = Some((1, 2.0, 1.0, 115));
            s.env_damage_next_ms.insert(77, start_ms + 300);
        }
        tick_environmental_zones(&wd_mt, &store, &mut state, start_ms + 300, &mut out);
        assert!(state.sessions[&1].env_mother_tree.is_none());
        assert!(
            state.sessions[&1].pending_death_effect_recompute,
            "lethal env damage inside Mother Tree with no effects must set pending_death_effect_recompute"
        );

        // 8. Hot Springs spa_11 (4559:1) applies as EffectKind::Buff with non-Poison name.
        let mut wd_spa = LoadedWorldData::minimal_builtin();
        wd_spa.env_zones.poison.push(l2_world_data::zones::PoisonZoneDef {
            id: 101,
            name: "spa_11".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(1000, 1100, 0, 100)),
            skill_id: 4559,
            skill_level: 1,
            chance_pct: 100,
            initial_delay_ms: 0,
            reuse_ms: 9000,
            default_enabled: true,
            duration_ms: 600_000,
            tick_ms: 0,
            dmg_per_tick: 0.0,
            p_atk_spd_mul: None,
            abnormal: Some("big_head".to_string()),
            extra_skills: Vec::new(),
        });
        let wd_spa = Arc::new(wd_spa);
        let prev_flags = state.hot_world.get_entity(elf_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(elf_id as u32, prev_flags | FLAG_ALIVE);
        let _ = state.hot_world.set_vitals(elf_id as u32, 100.0, 100.0, 50.0, 50.0, 40.0, 40.0);
        let _ = state.hot_world.set_position(elf_id as u32, 1050.0, 50.0, 0.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects.clear();
            s.env_poison_next_ms.clear();
            s.env_damage_next_ms.clear();
        }
        sync_environmental_zones(&wd_spa, &store, &mut state, 1, 1050, 50, 0, start_ms + 400, &mut out);
        tick_environmental_zones(&wd_spa, &store, &mut state, start_ms + 410, &mut out);
        let spa_effs = &state.sessions[&1].effects;
        assert_eq!(spa_effs.len(), 1);
        assert_eq!(spa_effs[0].id, 4559);
        assert_eq!(spa_effs[0].kind, l2_hot_combat_core::EffectKind::Buff);
        assert_ne!(spa_effs[0].name, "Poison");
        assert_eq!(spa_effs[0].name, "Big Head");
        assert_eq!(spa_effs[0].key, "big_head");

        // 9. Serial poison zone (godad_swamp_pc1) applies both 4148:7 poison and 4146:3 pd_down.
        let mut wd_sw = LoadedWorldData::minimal_builtin();
        wd_sw.env_zones.poison.push(l2_world_data::zones::PoisonZoneDef {
            id: 102,
            name: "godad_swamp_pc1".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(1200, 1300, 0, 100)),
            skill_id: 4148,
            skill_level: 7,
            chance_pct: 100,
            initial_delay_ms: 0,
            reuse_ms: 9000,
            default_enabled: true,
            duration_ms: 5000,
            tick_ms: 5000,
            dmg_per_tick: 48.0,
            p_atk_spd_mul: None,
            abnormal: Some("poison".to_string()),
            extra_skills: vec![l2_world_data::zones::PoisonZoneExtraSkill {
                skill_id: 4146,
                skill_level: 3,
                duration_ms: 5000,
                tick_ms: 0,
                dmg_per_tick: 0.0,
                p_atk_spd_mul: None,
                p_def_mul: Some(0.77),
                abnormal: Some("pd_down".to_string()),
            }],
        });
        let wd_sw = Arc::new(wd_sw);
        let _ = state.hot_world.set_position(elf_id as u32, 1250.0, 50.0, 0.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects.clear();
            s.env_poison_next_ms.clear();
            s.env_damage_next_ms.clear();
        }
        sync_environmental_zones(&wd_sw, &store, &mut state, 1, 1250, 50, 0, start_ms + 500, &mut out);
        tick_environmental_zones(&wd_sw, &store, &mut state, start_ms + 510, &mut out);
        let sw_effs = &state.sessions[&1].effects;
        assert_eq!(sw_effs.len(), 2, "serial poison zone must apply both 4148:7 and 4146:3");
        let e_poison = sw_effs.iter().find(|e| e.id == 4148).expect("4148:7 poison");
        assert_eq!(e_poison.kind, l2_hot_combat_core::EffectKind::Debuff);
        assert_eq!(e_poison.level, 7);
        assert_eq!(e_poison.key, "poison");
        assert_eq!(e_poison.dot.as_ref().map(|d| (d.amount, d.remaining)), Some((48.0, 1)));
        let e_pd = sw_effs.iter().find(|e| e.id == 4146).expect("4146:3 pd_down");
        assert_eq!(e_pd.kind, l2_hot_combat_core::EffectKind::Debuff);
        assert_eq!(e_pd.level, 3);
        assert_eq!(e_pd.key, "pd_down");
        assert_eq!(e_pd.stats, vec![("pDefMul".to_string(), 0.77)]);
        assert_eq!(e_pd.name, "Decrease P. Def.");

        // 10. Instant-skill dispel zone (spa_12): dispels matching Hot Springs diseases (4552/4554),
        // preserves unrelated buffs/diseases (4559, 4551), and respects disabled/0%-chance guards.
        let mk_eff = |id: u32, key: &str, kind: l2_hot_combat_core::EffectKind, seq: u64| {
            super::effects::ActiveEffect {
                key: key.to_string(),
                id,
                level: 1,
                name: key.to_string(),
                kind,
                category: key.to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 0,
                source_playable: false,
                expires_at_ms: Some(start_ms + 60_000),
                sequence: seq,
            }
        };
        let mut wd_inst = LoadedWorldData::minimal_builtin();
        wd_inst.special_zones.instant_skill.push(l2_world_data::zones::InstantSkillZoneDef {
            id: 1,
            name: "spa_12_test".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(1400, 1500, 0, 100)),
            skill_id: 4557,
            skill_prob: 100,
            unit_tick_ms: 9_000,
            initial_delay_ms: 1_000,
            default_enabled: true,
            dispel_skill_ids: vec![4552, 4554],
        });
        wd_inst.special_zones.instant_skill.push(l2_world_data::zones::InstantSkillZoneDef {
            id: 2,
            name: "spa_disabled_test".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(1600, 1700, 0, 100)),
            skill_id: 4556,
            skill_prob: 100,
            unit_tick_ms: 9_000,
            initial_delay_ms: 1_000,
            default_enabled: false,
            dispel_skill_ids: vec![4551, 4554],
        });
        wd_inst.special_zones.instant_skill.push(l2_world_data::zones::InstantSkillZoneDef {
            id: 3,
            name: "spa_zero_prob_test".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(-100, 100, sq(1800, 1900, 0, 100)),
            skill_id: 4556,
            skill_prob: 0,
            unit_tick_ms: 9_000,
            initial_delay_ms: 1_000,
            default_enabled: true,
            dispel_skill_ids: vec![4551, 4554],
        });
        let wd_inst = Arc::new(wd_inst);
        let _ = state.hot_world.set_position(elf_id as u32, 1650.0, 50.0, 0.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.effects = vec![
                mk_eff(4551, "spa_a", l2_hot_combat_core::EffectKind::Debuff, 1),
                mk_eff(4552, "spa_b", l2_hot_combat_core::EffectKind::Debuff, 2),
                mk_eff(4554, "spa_d", l2_hot_combat_core::EffectKind::Debuff, 3),
                mk_eff(4559, "big_head", l2_hot_combat_core::EffectKind::Buff, 4),
            ];
            s.env_instant_skill_next_ms.clear();
            s.env_poison_next_ms.clear();
            s.env_damage_next_ms.clear();
        }
        // Negative control: disabled zone never arms or dispels.
        sync_environmental_zones(&wd_inst, &store, &mut state, 1, 1650, 50, 0, start_ms + 600, &mut out);
        tick_environmental_zones(&wd_inst, &store, &mut state, start_ms + 2_000, &mut out);
        assert_eq!(state.sessions[&1].effects.len(), 4);
        assert!(state.sessions[&1].env_instant_skill_next_ms.is_empty());
        // Negative control: 0%-chance zone arms timer and re-arms unit_tick_ms, never dispels.
        let _ = state.hot_world.set_position(elf_id as u32, 1850.0, 50.0, 0.0);
        sync_environmental_zones(&wd_inst, &store, &mut state, 1, 1850, 50, 0, start_ms + 1_000, &mut out);
        tick_environmental_zones(&wd_inst, &store, &mut state, start_ms + 2_000, &mut out);
        assert_eq!(state.sessions[&1].effects.len(), 4, "0%-chance zone must never dispel");
        assert_eq!(state.sessions[&1].env_instant_skill_next_ms.get(&3), Some(&(start_ms + 11_000)));
        // Positive control: active spa_12 dispels 4552 and 4554 after initial_delay_ms, re-arms unit_tick_ms, keeps 4551 & 4559.
        let _ = state.hot_world.set_position(elf_id as u32, 1450.0, 50.0, 0.0);
        sync_environmental_zones(&wd_inst, &store, &mut state, 1, 1450, 50, 0, start_ms + 2_000, &mut out);
        tick_environmental_zones(&wd_inst, &store, &mut state, start_ms + 2_500, &mut out);
        assert_eq!(state.sessions[&1].effects.len(), 4, "must wait for initial_delay_ms=1000");
        tick_environmental_zones(&wd_inst, &store, &mut state, start_ms + 3_000, &mut out);
        let remaining_ids: Vec<u32> = state.sessions[&1].effects.iter().map(|e| e.id).collect();
        assert_eq!(remaining_ids, vec![4551, 4559]);
        assert_eq!(state.sessions[&1].env_instant_skill_next_ms.get(&1), Some(&(start_ms + 12_000)));
        // Zone exit clears pending instant-skill timer.
        let _ = state.hot_world.set_position(elf_id as u32, 3000.0, 50.0, 0.0);
        sync_environmental_zones(&wd_inst, &store, &mut state, 1, 3000, 50, 0, start_ms + 3_500, &mut out);
        assert!(state.sessions[&1].env_instant_skill_next_ms.is_empty());
    }

    #[test]
    fn env_damage_zone_applies_area_damage_and_block_getdamage() {
        let sq = |min_x, max_x, min_y, max_y| {
            vec![
                l2_world_data::zones::ZonePoint { x: min_x, y: min_y },
                l2_world_data::zones::ZonePoint { x: max_x, y: min_y },
                l2_world_data::zones::ZonePoint { x: max_x, y: max_y },
                l2_world_data::zones::ZonePoint { x: min_x, y: max_y },
            ]
        };
        let mut wd = LoadedWorldData::minimal_builtin();
        wd.env_zones.damage.push(l2_world_data::zones::DamageZoneDef {
            id: 77,
            name: "lava_test".to_string(),
            default_enabled: true,
            shape: l2_world_data::zones::PolygonZone::new(-200, 200, sq(0, 200, 0, 200)),
            dmg_hp_per_sec: 100.0,
            dmg_mp_per_sec: 20.0,
            initial_delay_ms: 0,
            reuse_ms: 1000,
        });
        let wd = Arc::new(wd);
        let temp = super::super::tests::TempDirGuard::new("env_area_block");
        let (mut raw_store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        raw_store.set_world_data(Arc::clone(&wd));
        raw_store.ensure_account("headless_blk", "test").unwrap();
        let ch = raw_store
            .create_character(NewCharacterSpec {
                username: "headless_blk".to_string(),
                name: "HeadlessBlkA".to_string(),
                class_id: 18,
                race: 1,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: 50,
                loc_y: 50,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let pid = ch.id as u32;
        let (_, view) = build_user_info_and_view(&ch, &wd, 0);
        let store = Arc::new(Mutex::new(raw_store));
        let mut hot_world =
            l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: pid,
            flags: FLAG_ALIVE,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 50.0,
            y: 50.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let wall_clock = WallClock::new();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: super::super::npc_world::NpcWorld::new(1),
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(1000),
            wall_clock,
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: 1000,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.actor = Some(view);
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(ch.id, 1);
        let mk_eff = |id: u32, key: &str, stats: Vec<(&str, f64)>, bool_stats: Vec<(&str, bool)>| {
            super::super::effects::ActiveEffect {
                key: key.to_string(),
                id,
                level: 1,
                name: key.to_string(),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: stats.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                conditional_stats: Vec::new(),
                bool_stats: bool_stats.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 0,
                source_playable: false,
                expires_at_ms: Some(1_000_000),
                sequence: u64::from(id),
            }
        };
        let mut out = Vec::new();
        // 1. Positive control: Iron Body (areaDamageMul 0.6) + Dance of Protection (areaDamageDiff -30) -> 100*0.6 - 30 = 30 HP dmg.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects = vec![
                mk_eff(295, "iron_body", vec![("areaDamageMul", 0.6)], vec![]),
                mk_eff(311, "dance_of_protection", vec![("areaDamageDiff", -30.0)], vec![]),
            ];
            s.env_damage_next_ms.insert(77, 1000);
        }
        tick_environmental_zones(&wd, &store, &mut state, 1000, &mut out);
        let s1 = state.hot_world.get_entity(pid).unwrap();
        assert_eq!(s1.hp, 470.0, "area damage must apply mul before diff (100 * 0.6 - 30 = 30)");
        assert_eq!(s1.mp, 180.0, "unblocked MP drain must apply");

        // 2. blockHp blocks zone HP damage while MP drain still applies.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects = vec![mk_eff(9001, "block_hp", vec![], vec![("blockHp", true)])];
            s.env_damage_next_ms.insert(77, 2000);
        }
        tick_environmental_zones(&wd, &store, &mut state, 2000, &mut out);
        let s2 = state.hot_world.get_entity(pid).unwrap();
        assert_eq!(s2.hp, 470.0, "blockHp must block env zone HP damage");
        assert_eq!(s2.mp, 160.0, "blockHp must not block env zone MP drain");

        // 3. blockMp blocks zone MP drain while HP damage still applies.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects = vec![mk_eff(9002, "block_mp", vec![], vec![("blockMp", true)])];
            s.env_damage_next_ms.insert(77, 3000);
        }
        tick_environmental_zones(&wd, &store, &mut state, 3000, &mut out);
        let s3 = state.hot_world.get_entity(pid).unwrap();
        assert_eq!(s3.hp, 370.0, "blockMp must not block env zone HP damage");
        assert_eq!(s3.mp, 160.0, "blockMp must block env zone MP drain");

        // 4. Drowning gated by blockHp.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.in_water = true;
            s.next_drown_tick_ms = Some(4000);
            s.effects = vec![mk_eff(9001, "block_hp", vec![], vec![("blockHp", true)])];
        }
        tick_drowning(&wd, &store, &mut state, 4000, &mut out);
        assert_eq!(state.hot_world.get_entity(pid).unwrap().hp, 370.0, "blockHp must block drowning damage");
    }

    #[test]
    fn water_zone_shoreline_boundary_and_overlap_no_false_drown() {
        let wd = Arc::new(LoadedWorldData::minimal_builtin());
        let temp = super::super::tests::TempDirGuard::new("water_shoreline_exact");
        let (mut raw_store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        raw_store.set_world_data(Arc::clone(&wd));
        raw_store.ensure_account("headless_wtr", "test").unwrap();
        let ch = raw_store
            .create_character(NewCharacterSpec {
                username: "headless_wtr".to_string(),
                name: "HeadlessWtrA".to_string(),
                class_id: 18,
                race: 1,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: -200,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let pid = ch.id as u32;
        let (_, view) = build_user_info_and_view(&ch, &wd, 0);
        let mut hot_world =
            l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: pid,
            flags: FLAG_ALIVE,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: -200.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: super::super::npc_world::NpcWorld::new(1),
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(1000),
            wall_clock: WallClock::new(),
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: 1000,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.actor = Some(view);
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(ch.id, 1);

        // Flat geodata region (20, 18) with block (1, 1) (x in [128..255], y in [128..255])
        // carrying two layers (-200 and -450) to verify overlapping water zones never bridge Z gaps.
        let mut index = vec![0i32; 65_536];
        let zb = (-200i16).to_le_bytes();
        let mut bytes = vec![0u8, zb[0], zb[1]];
        let ml_off = bytes.len() as i32;
        bytes.push(2u8);
        for _ in 0..64 {
            bytes.push(2u8);
            bytes.extend_from_slice(&(((((-200i16) / 8) as u16) << 4) | 0x0f).to_le_bytes());
            bytes.extend_from_slice(&(((((-450i16) / 8) as u16) << 4) | 0x0f).to_le_bytes());
        }
        index[(1 << 8) + 1] = ml_off;
        state.geodata.register_test_region(20, 18, index, bytes).unwrap();
        let cuboid = l2_world_data::zones::WaterZone {
            id: 1,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 100,
            max_x: 200,
            min_y: 100,
            max_y: 200,
            min_z: -250,
            max_z: -100,
        };
        let npoly = l2_world_data::zones::WaterZone {
            id: 2,
            shape: l2_world_data::zones::WaterZoneShape::NPoly,
            min_x: 300,
            max_x: 400,
            min_y: 100,
            max_y: 200,
            min_z: -250,
            max_z: -100,
        };
        let overlap_low = l2_world_data::zones::WaterZone {
            id: 3,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 130,
            max_x: 160,
            min_y: 130,
            max_y: 160,
            min_z: -500,
            max_z: -400,
        };
        let stamped = state.geodata.stamp_water_zone_static_fields(&[cuboid, npoly, overlap_low]);
        assert!(stamped > 0);
        let mut out = Vec::new();
        for (x, y, z, want) in [
            (150, 150, -200, true),
            (200, 150, -200, true),
            (201, 150, -200, false),
            (216, 150, -200, false),
            (99, 150, -200, false),
            (399, 150, -200, true),
            (400, 150, -200, false),
            (416, 150, -200, false),
            // Overlapping zones keep both intervals without bridging [-400, -250].
            (140, 140, -450, true),
            (140, 140, -150, true),
            (140, 140, -300, false),
        ] {
            let _ = state.hot_world.set_position(pid, x as f32, y as f32, z as f32);
            sync_water_state(&wd, &mut state, 1, x, y, z, 1_000, &mut out);
            assert_eq!(
                state.sessions[&1].in_water, want,
                "water state mismatch at ({x}, {y}, {z})"
            );
        }
    }
}
