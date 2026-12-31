#![forbid(unsafe_code)]
//! C4 Dimensional Rift runtime (`rift.passage_access`).
//!
//! All six brackets (Recruit..Hero), party size/level/per-member Dimensional Fragment
//! (`7079`) entry guards, one-party-per-room allocation and lock, real C4 room
//! spawns (`data/Npcs/Spawns/c4_dimensional_rift.json`) with in-room Gatekeepers
//! (`12901..=12954`) and Anakazel (`10333..=10338`), strict 1x `change-room`
//! invariant, disconnect outpost return, and expiration/exit rules delegate to
//! `l2_siege_core::rift`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_speak, encode_teleport_to_location,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_HOSTILE, FLAG_NPC, FLAG_RAID_BOSS};
use crate::data_loader::{LoadedWorldData, NpcTemplate, NpcTerritoryBound};
use l2_siege_core::rift::{
    is_dimension_keeper_npc, is_rift_gatekeeper_npc, is_rift_npc, is_rift_post_npc,
    validate_rift_entry_party, validate_rift_passage, RiftBracket, RiftChangeRoomError,
    RiftEntryError, RiftEntryInput, RiftRoomMove, RiftRoomState, RiftTickOutcome,
    DIMENSION_FRAGMENT_ID, RIFT_MIN_PARTY_SIZE, RIFT_OUTPOST,
};

use crate::persistence::WorldStore;

use super::*;

/// System-channel chat type for party notifications.
const CHAT_SYSTEM: i32 = 10;
/// Throttled Rift timer sweep interval (1 Hz).
const RIFT_TICK_INTERVAL_MS: i64 = 1_000;
/// Maximum 3D interaction range for Rift Post and Dimension Keeper NPCs.
const NPC_INTERACT_RANGE_3D: f64 = 250.0;

/// One dynamic monster/boss/box spawn slot inside an active Dimensional Rift room.
/// Standard non-boss monsters carry timed respawns from `c4_dimensional_rift.json`
/// (`respawn_ms > 0`); Anakazel (`10333..=10338`) strictly has `respawn_ms = 0`.
pub(super) struct RiftMobSlot {
    pub npc_id: Option<u32>,
    pub template_id: u32,
    pub respawn_ms: i64,
    pub respawn_at_ms: Option<i64>,
    pub bounds: Vec<NpcTerritoryBound>,
    pub explicit_coord: Option<(i32, i32, i32, i32)>,
    pub room_fallback: (i32, i32, i32),
    pub aggro_radius: f32,
}

/// Dynamic NPC handles spawned inside one active Dimensional Rift room.
#[derive(Default)]
pub(super) struct RiftRoomNpcs {
    pub post_npc_id: Option<u32>,
    pub mob_slots: Vec<RiftMobSlot>,
}

impl RiftRoomNpcs {
    pub(super) fn all_mob_ids(&self) -> Vec<u32> {
        self.mob_slots.iter().filter_map(|s| s.npc_id).collect()
    }
}

#[derive(Default)]
pub(super) struct RiftState {
    pub rooms: BTreeMap<u64, RiftRoomState>,
    pub room_npcs: BTreeMap<u64, RiftRoomNpcs>,
    /// Parties flagged for deferred exit after a full wipe during `death::on_player_died`.
    pub pending_wipe_exits: Vec<u64>,
    pub show_monster_level: bool,
    pub next_tick_ms: i64,
}

impl RiftState {
    /// Returns the active Rift room for `party_id`, if any.
    pub(super) fn room_for_party(&self, party_id: u64) -> Option<&RiftRoomState> {
        self.rooms.get(&party_id)
    }

    /// Returns `true` when `party_id` is currently inside a Dimensional Rift.
    pub(super) fn is_party_in_rift(&self, party_id: u64) -> bool {
        self.rooms.contains_key(&party_id)
    }

    /// Bitmask of rooms (`0..=8`) currently locked by other parties in `bracket`.
    pub(super) fn occupied_mask_for_bracket(
        &self,
        bracket: RiftBracket,
        exclude_party_id: Option<u64>,
    ) -> u16 {
        let mut mask = 0u16;
        for (&pid, room) in &self.rooms {
            if Some(pid) == exclude_party_id || room.bracket != bracket {
                continue;
            }
            if room.room_index < 16 {
                mask |= 1u16 << room.room_index;
            }
        }
        mask
    }
}

fn send_rift_msg(
    state: &mut WorldState,
    conn_id: u64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        .unwrap_or(0);
    let pkt = encode_speak(char_id as i32, CHAT_SYSTEM, "Dimensional Rift", text);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn broadcast_party_rift_msg(
    state: &mut WorldState,
    members: &[i64],
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    for &member_char_id in members {
        if let Some(&conn_id) = state.char_to_conn.get(&member_char_id) {
            send_rift_msg(state, conn_id, text, outbound);
        }
    }
}

#[inline]
fn session_is_busy(session: &ConnSession, actor: &PlayerActorView, now_ms: u64) -> bool {
    session.combat.active_cast.is_some()
        || session.combat.swing_end_ms > now_ms
        || actor.seated
        || actor.private_store_type != 0
        || session.active_trade.is_some()
        || session.active_merchant_trade.is_some()
        || session.active_enchant_item.is_some()
}

fn dist_3d_sq(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> f64 {
    let dx = f64::from(ax) - f64::from(bx);
    let dy = f64::from(ay) - f64::from(by);
    let dz = f64::from(az) - f64::from(bz);
    dx * dx + dy * dy + dz * dz
}

fn is_npc_alive_and_near_3d(
    state: &WorldState,
    player_id: u32,
    npc_object_id: u32,
    npc_self_id: u32,
) -> Option<(f32, f32, f32)> {
    let psnap = state.hot_world.get_entity(player_id)?;
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let npc = state.npc_world.npcs.get(&npc_object_id)?;
    if npc.dead || npc.template.self_id != npc_self_id {
        return None;
    }
    let nsnap = state.hot_world.get_entity(npc_object_id)?;
    if (nsnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    if dist_3d_sq(psnap.x, psnap.y, psnap.z, nsnap.x, nsnap.y, nsnap.z)
        <= NPC_INTERACT_RANGE_3D * NPC_INTERACT_RANGE_3D
    {
        Some((nsnap.x, nsnap.y, nsnap.z))
    } else {
        None
    }
}

/// Moves one player entity without triggering `refresh_all_aoi` so callers can batch it.
fn move_member_entity(
    state: &mut WorldState,
    char_id: i64,
    dest: (i32, i32, i32),
    in_rift: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(&conn_id) = state.char_to_conn.get(&char_id) else {
        return false;
    };
    super::fishing::cancel_fishing(state, conn_id, "", outbound);
    let player_id = char_id as u32;
    let _ = state.hot_world.stop_movement(player_id);
    let _ = state
        .hot_world
        .set_position(player_id, dest.0 as f32, dest.1 as f32, dest.2 as f32);
    state
        .aoi_grid
        .upsert(player_id, f64::from(dest.0), f64::from(dest.1));
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.target_id = None;
        session.player_approach = None;
        session.skill_approach = None;
        session.pickup_approach = None;
        session.combat.reset();
        session.active_npc_talk = None;
        session.active_npc_shop = None;
        session.active_npc_sell_shop = None;
        session.active_warehouse = None;
        session.active_multisell = None;
        session.in_rift = in_rift;
    }
    let tp_now_ms = state.wall_clock.now_ms();
    super::teleport::mark_teleport_pending(state, conn_id, tp_now_ms);
    let tp_pkt = encode_teleport_to_location(player_id as i32, dest.0, dest.1, dest.2, false);
    broadcast_to_player_and_viewers(state, conn_id, &tp_pkt, outbound);
    true
}

fn teleport_member_to(
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    char_id: i64,
    dest: (i32, i32, i32),
    in_rift: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if move_member_entity(state, char_id, dest, in_rift, outbound) {
        refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    }
}

fn teleport_party_to(
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    members: &[i64],
    dest: (i32, i32, i32),
    in_rift: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut moved_any = false;
    for &char_id in members {
        if move_member_entity(state, char_id, dest, in_rift, outbound) {
            moved_any = true;
        }
    }
    if moved_any {
        refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    }
}

fn despawn_rift_npc_ids(
    state: &mut WorldState,
    npc_ids: &[u32],
    outbound: &mut Vec<OutboundCmd>,
) {
    for &npc_id in npc_ids {
        state.npc_world.remove_npc_runtime_state(npc_id);
        state.hot_world.remove_entity(npc_id);
        state.aoi_grid.remove(npc_id);
        let del_pkt = l2_c4_protocol::game_responses::encode_delete_ob(npc_id as i32);
        let npc_i32 = npc_id as i32;
        for (&cid, session) in state.sessions.iter_mut() {
            if session.target_id == Some(npc_i32) {
                session.target_id = None;
            }
            if session.combat.repeat_target_id == Some(npc_id) {
                session.combat.repeat_target_id = None;
            }
            if session.known_npcs.remove(&npc_id) {
                if let Some(framed) = session.frame_outbound(&del_pkt) {
                    outbound.push(OutboundCmd::Send(cid, framed));
                }
            }
        }
    }
}

fn despawn_room_npcs(
    state: &mut WorldState,
    party_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(npcs) = state.sim.rift.room_npcs.remove(&party_id) else {
        return;
    };
    let mut ids = npcs.all_mob_ids();
    if let Some(pid) = npcs.post_npc_id {
        ids.push(pid);
    }
    if !ids.is_empty() {
        despawn_rift_npc_ids(state, &ids, outbound);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_dynamic_rift_npc(
    state: &mut WorldState,
    tmpl: Arc<NpcTemplate>,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    hostile: bool,
    aggro_radius: f32,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let npc_id = state.npc_world.allocate_id();
    let max_hp = tmpl.effective_max_hp() as f32;
    let mut flags = FLAG_ALIVE | FLAG_NPC;
    if hostile {
        flags |= FLAG_HOSTILE;
    }
    if tmpl.raid_boss {
        flags |= FLAG_RAID_BOSS;
    }
    let aggro_eligible_at_ms = if tmpl.is_attackable() {
        let roll = u32::try_from(
            state.npc_world.rng.next_u64() % u64::from(npc_world::SPAWN_AGGRO_DELAY_BUCKETS),
        )
        .unwrap_or(0);
        state
            .npc_world
            .aggro_spawn_at_ms
            .max(state.wall_clock.now_ms())
            .saturating_add(npc_world::sample_spawn_aggro_delay_ms(roll))
    } else {
        0
    };
    let spec = EntitySpec {
        entity_id: npc_id,
        flags,
        hp: max_hp,
        max_hp,
        mp: tmpl.max_mp as f32,
        max_mp: tmpl.max_mp as f32,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: (tmpl.rev_hp / 3.0) as f32,
        mp_regen: (tmpl.rev_mp / 3.0) as f32,
        cp_regen: 0.0,
        x: x as f32,
        y: y as f32,
        z: z as f32,
        move_speed: tmpl.run_spd as f32,
        aggro_radius: if hostile { aggro_radius } else { 0.0 },
        aggro_eligible_at_ms,
        lod_tier: 0,
    };
    if state.hot_world.upsert_entity(spec).is_err() {
        return None;
    }
    state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
    state.npc_world.npcs.insert(
        npc_id,
        NpcInstance {
            id: npc_id,
            template: tmpl,
            blueprint: None,
            head,
            dead: false,
            state_run: false,
            show_summon_animation: false,
            state_attack: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: x,
            home_y: y,
            home_z: z,
        },
    );
    super::aoi::notify_npc_spawned_to_nearby(
        state,
        npc_id,
        f64::from(x),
        f64::from(y),
        aoi_radius,
        show_monster_level,
        outbound,
    );
    Some(npc_id)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn synthetic_npc_template(
    self_id: u32,
    name: &str,
    title: &str,
    kind: &str,
) -> NpcTemplate {
    NpcTemplate {
        self_id,
        display_id: None,
        kind: kind.to_string(),
        name: name.to_string(),
        title: title.to_string(),
        level: 70,
        hostile: false,
        raid_boss: false,
        base_str: 40,
        base_dex: 30,
        base_con: 43,
        base_int: 21,
        base_wit: 20,
        base_men: 10,
        p_atk: 688.863725587608,
        p_atk_rnd: 30.0,
        p_def: 295.91597408024,
        m_atk: 470.404627426724,
        m_def: 216.538467292763,
        accur: 4.75,
        evasion: 0.0,
        crit: 0.0,
        atk_spd: 253,
        cast_spd: 333,
        atk_radius: 40,
        walk_spd: 80,
        run_spd: 120,
        max_hp: 2444.46818899627,
        max_mp: 1345.8,
        rev_hp: 7.5,
        rev_mp: 2.7,
        corpse_time_ms: 7000,
        radius: 8.0,
        size: 25.0,
        weapon: 0,
        shield: 0,
        armor: 0,
        reuse_time: 0,
        exp: 0.1,
        sp: 10,
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: String::new(),
        undead: false,
        passive_damage_modifiers: Default::default(),
        passive_abnormal_mods: Default::default(),
    }
}

fn point_in_bounds(x: f64, y: f64, bounds: &[NpcTerritoryBound]) -> bool {
    let n = bounds.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let j = (i + n - 1) % n;
        let xi = f64::from(bounds[i].loc_x);
        let yi = f64::from(bounds[i].loc_y);
        let xj = f64::from(bounds[j].loc_x);
        let yj = f64::from(bounds[j].loc_y);
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
    }
    inside
}

fn sample_room_point(
    state: &mut WorldState,
    bounds: &[NpcTerritoryBound],
    fallback: (i32, i32, i32),
) -> (i32, i32, i32) {
    if bounds.len() < 3 {
        return fallback;
    }
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    let mut sum_x = 0i64;
    let mut sum_y = 0i64;
    for b in bounds {
        min_x = min_x.min(b.loc_x);
        max_x = max_x.max(b.loc_x);
        min_y = min_y.min(b.loc_y);
        max_y = max_y.max(b.loc_y);
        sum_x += i64::from(b.loc_x);
        sum_y += i64::from(b.loc_y);
    }
    let span_x = f64::from(max_x.saturating_sub(min_x).max(1));
    let span_y = f64::from(max_y.saturating_sub(min_y).max(1));
    for _ in 0..16 {
        let x = f64::from(min_x) + state.npc_world.rng.next_f64() * span_x;
        let y = f64::from(min_y) + state.npc_world.rng.next_f64() * span_y;
        if point_in_bounds(x, y, bounds) {
            return (x.round() as i32, y.round() as i32, fallback.2);
        }
    }
    let n = bounds.len() as i64;
    ((sum_x / n) as i32, (sum_y / n) as i32, fallback.2)
}

#[allow(clippy::too_many_arguments)]
fn spawn_rift_room_contents(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    party_id: u64,
    bracket: RiftBracket,
    room_index: usize,
    dest: (i32, i32, i32),
    in_boss_room: bool,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    despawn_room_npcs(state, party_id, outbound);

    let area_key = format!("rift:dimension_gap_{}{}", bracket.index(), room_index);
    let mut post_npc_id = None;
    let mut mob_slots = Vec::new();

    if let Some(area) = world_data
        .rift_room_spawns
        .iter()
        .find(|a| a.self_id == area_key)
    {
        for spawn_def in &area.spawns {
            let Some(tmpl) = world_data.npc_templates.get(&spawn_def.self_id).cloned() else {
                continue;
            };
            if is_rift_gatekeeper_npc(spawn_def.self_id) {
                let (gx, gy, gz, ghead) = spawn_def
                    .coords
                    .first()
                    .map(|c| (c.loc_x, c.loc_y, c.loc_z, c.head))
                    .unwrap_or((dest.0 + 60, dest.1, dest.2, 0));
                post_npc_id = spawn_dynamic_rift_npc(
                    state,
                    tmpl,
                    gx,
                    gy,
                    gz,
                    ghead,
                    false,
                    0.0,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
                continue;
            }
            let hostile = tmpl.hostile;
            let aggro_radius = if hostile {
                world_data
                    .npc_aggro_ranges
                    .get(&tmpl.self_id)
                    .copied()
                    .unwrap_or(npc_world::DEFAULT_HOSTILE_AGGRO_RANGE)
            } else {
                0.0
            };
            // Anakazel (10333..=10338) and any raid boss never respawn inside a Rift run.
            let is_boss = tmpl.raid_boss || (10333..=10338).contains(&tmpl.self_id);
            let respawn_ms = if is_boss {
                0
            } else {
                (spawn_def.respawn_sec.max(1) as i64).saturating_mul(1_000)
            };
            let count = spawn_def.total.max(1) as usize;
            for i in 0..count {
                let explicit_coord = spawn_def
                    .coords
                    .get(i)
                    .map(|c| (c.loc_x, c.loc_y, c.loc_z, c.head));
                let (mx, my, mz, mhead) = if let Some(c) = explicit_coord {
                    c
                } else {
                    let (sx, sy, sz) = sample_room_point(state, &area.bounds, dest);
                    (sx, sy, sz, 0)
                };
                if let Some(id) = spawn_dynamic_rift_npc(
                    state,
                    Arc::clone(&tmpl),
                    mx,
                    my,
                    mz,
                    mhead,
                    hostile,
                    aggro_radius,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                ) {
                    mob_slots.push(RiftMobSlot {
                        npc_id: Some(id),
                        template_id: tmpl.self_id,
                        respawn_ms,
                        respawn_at_ms: None,
                        bounds: if explicit_coord.is_none() {
                            area.bounds.clone()
                        } else {
                            Vec::new()
                        },
                        explicit_coord,
                        room_fallback: dest,
                        aggro_radius,
                    });
                }
            }
        }
    }

    // Minimal fallback only when a synthetic unit-test fixture lacks `c4_dimensional_rift.json`.
    if post_npc_id.is_none() {
        let gk_id = bracket.gatekeeper_npc_id(room_index);
        let gk_tmpl = world_data
            .npc_templates
            .get(&gk_id)
            .cloned()
            .unwrap_or_else(|| {
                Arc::new(synthetic_npc_template(gk_id, "Dimension Keeper", "", "Citizen"))
            });
        post_npc_id = spawn_dynamic_rift_npc(
            state,
            gk_tmpl,
            dest.0 + 60,
            dest.1,
            dest.2,
            0,
            false,
            0.0,
            aoi_radius,
            show_monster_level,
            outbound,
        );
    }
    if mob_slots.is_empty() && in_boss_room {
        let (_, max_lvl) = bracket.level_range();
        let boss_id = bracket.boss_npc_id();
        let boss_tmpl = world_data
            .npc_templates
            .get(&boss_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut t = synthetic_npc_template(boss_id, "Anakazel", "Rift Boss", "Boss");
                t.level = max_lvl;
                t.hostile = true;
                t.raid_boss = true;
                Arc::new(t)
            });
        let boss_hostile = boss_tmpl.hostile;
        let boss_aggro = if boss_hostile { 220.0 } else { 0.0 };
        if let Some(id) = spawn_dynamic_rift_npc(
            state,
            boss_tmpl,
            dest.0 - 120,
            dest.1 + 80,
            dest.2,
            0,
            boss_hostile,
            boss_aggro,
            aoi_radius,
            show_monster_level,
            outbound,
        ) {
            mob_slots.push(RiftMobSlot {
                npc_id: Some(id),
                template_id: boss_id,
                respawn_ms: 0,
                respawn_at_ms: None,
                bounds: Vec::new(),
                explicit_coord: Some((dest.0 - 120, dest.1 + 80, dest.2, 0)),
                room_fallback: dest,
                aggro_radius: boss_aggro,
            });
        }
    }

    state
        .sim
        .rift
        .room_npcs
        .insert(party_id, RiftRoomNpcs { post_npc_id, mob_slots });
}

fn tick_room_respawns(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    party_id: u64,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut due: Vec<(usize, Option<u32>, u32, Option<(i32, i32, i32, i32)>, Vec<NpcTerritoryBound>, (i32, i32, i32), f32)> =
        Vec::new();
    let Some(room_npcs) = state.sim.rift.room_npcs.get_mut(&party_id) else {
        return;
    };
    for (idx, slot) in room_npcs.mob_slots.iter_mut().enumerate() {
        if slot.respawn_ms <= 0 {
            continue;
        }
        let alive = slot.npc_id.is_some_and(|oid| {
            state.npc_world.npcs.get(&oid).is_some_and(|n| !n.dead)
                && state
                    .hot_world
                    .get_entity(oid)
                    .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
        });
        if alive {
            slot.respawn_at_ms = None;
            continue;
        }
        let deadline = match slot.respawn_at_ms {
            Some(at) => at,
            None => {
                let at = now_ms.saturating_add(slot.respawn_ms);
                slot.respawn_at_ms = Some(at);
                at
            }
        };
        if now_ms >= deadline {
            due.push((
                idx,
                slot.npc_id,
                slot.template_id,
                slot.explicit_coord,
                slot.bounds.clone(),
                slot.room_fallback,
                slot.aggro_radius,
            ));
        }
    }
    for (idx, old_oid, template_id, explicit_coord, bounds, fallback, aggro_radius) in due {
        if let Some(oid) = old_oid {
            despawn_rift_npc_ids(state, &[oid], outbound);
        }
        let Some(tmpl) = world_data.npc_templates.get(&template_id).cloned() else {
            if let Some(room_npcs) = state.sim.rift.room_npcs.get_mut(&party_id) {
                if let Some(slot) = room_npcs.mob_slots.get_mut(idx) {
                    slot.npc_id = None;
                    slot.respawn_at_ms = None;
                }
            }
            continue;
        };
        let (mx, my, mz, mhead) = if let Some(c) = explicit_coord {
            c
        } else {
            let (sx, sy, sz) = sample_room_point(state, &bounds, fallback);
            (sx, sy, sz, 0)
        };
        let spawned = spawn_dynamic_rift_npc(
            state,
            Arc::clone(&tmpl),
            mx,
            my,
            mz,
            mhead,
            tmpl.hostile,
            aggro_radius,
            aoi_radius,
            show_monster_level,
            outbound,
        );
        if let Some(room_npcs) = state.sim.rift.room_npcs.get_mut(&party_id) {
            if let Some(slot) = room_npcs.mob_slots.get_mut(idx) {
                slot.npc_id = spawned;
                slot.respawn_at_ms = None;
            }
        }
    }
}

/// Custom greeting for Rift Post (`8488..=8493`) and Dimension Keeper (`8494..=8507`) NPCs.
pub(super) fn on_npc_talk_rift(
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !is_rift_npc(npc_self_id) {
        return false;
    }
    let mut html = render_rift_html(state, conn_id, npc_self_id, None);
    if super::quests::handles_npc(npc_self_id) {
        let link = format!(
            r#"<br><a action="bypass -h html {npc_self_id}-quest">Quest</a>"#
        );
        if let Some(pos) = html.rfind("</body>") {
            html.insert_str(pos, &link);
        } else {
            html.push_str(&link);
        }
    }
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

/// Returns `false` when the character's party is inside an active Rift room and
/// `talk` does not refer to that room's spawned C4 Gatekeeper NPC (`12901..=12954`).
fn active_room_matches_talk_npc(state: &WorldState, char_id: i64, talk: &ActiveNpcTalk) -> bool {
    let Some((party_id, _)) = state.sim.parties.group_for_char(char_id) else {
        return true;
    };
    let Some(room) = state.sim.rift.room_for_party(party_id) else {
        return true;
    };
    if room.bracket.gatekeeper_npc_id(room.room_index) != talk.self_id {
        return false;
    }
    if let Some(post_oid) = state
        .sim
        .rift
        .room_npcs
        .get(&party_id)
        .and_then(|n| n.post_npc_id)
    {
        return talk.object_id == post_oid;
    }
    true
}

/// Bypass handler for `"rift"` (`rift enter [bracket] | change-room | exit | status | passage`).
pub(super) fn handle_bypass_rift(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_wall_ms = state.wall_clock.now_ms();
    let Some((player_id, char_id, talk, is_alive, is_busy)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let pid = actor.char_id as u32;
            let alive = state
                .hot_world
                .get_entity(pid)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
            let busy = session_is_busy(s, actor, now_wall_ms);
            Some((pid, actor.char_id, s.active_npc_talk.clone(), alive, busy))
        })
    else {
        return;
    };
    let Some(talk) = talk else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    if !is_rift_npc(talk.self_id) || !is_alive || is_busy {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(npc_pos) = is_npc_alive_and_near_3d(state, player_id, talk.object_id, talk.self_id)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let sub = parts.get(1).copied().unwrap_or("status");
    let aoi_radius = runtime.opts.aoi_radius;
    let show_monster_level = runtime.opts.show_monster_level;
    state.sim.rift.show_monster_level = show_monster_level;
    let now_ms = state.epoch_now_ms();

    let notice: Option<String> = match sub {
        "passage" => {
            if !is_dimension_keeper_npc(talk.self_id) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let (level, held) = match load_level_and_fragments(&runtime.store, char_id) {
                Ok(v) => v,
                Err(_msg) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            };
            match validate_rift_passage(level, held) {
                Ok(()) => {
                    teleport_member_to(
                        state,
                        aoi_radius,
                        show_monster_level,
                        char_id,
                        RIFT_OUTPOST,
                        false,
                        outbound,
                    );
                    send_rift_msg(
                        state,
                        conn_id,
                        "You step through to the Dimensional Rift outpost.",
                        outbound,
                    );
                    Some("Teleported to the Dimensional Rift outpost.".to_string())
                }
                Err(msg) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some(msg.to_string())
                }
            }
        }
        "enter" => {
            if !is_rift_post_npc(talk.self_id) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(npc_bracket) = RiftBracket::from_post_npc(talk.self_id) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            // Reject any spoofed bracket slug that does not match the opened Rift Post NPC.
            if let Some(slug) = parts.get(2) {
                if RiftBracket::from_slug(slug) != Some(npc_bracket) {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            }
            match try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                state,
                char_id,
                npc_bracket,
                Some(npc_pos),
                now_ms,
                aoi_radius,
                show_monster_level,
                outbound,
            ) {
                Ok(room) => Some(format!(
                    "Entered {} Rift (Room {}).",
                    room.bracket.label(),
                    room.room_index + 1
                )),
                Err(msg) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some(msg)
                }
            }
        }
        "change-room" => {
            if !is_rift_gatekeeper_npc(talk.self_id)
                || !active_room_matches_talk_npc(state, char_id, &talk)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            match try_change_rift_room(
                &runtime.world_data,
                state,
                char_id,
                now_ms,
                aoi_radius,
                show_monster_level,
                outbound,
            ) {
                Ok(mv) => {
                    if mv.is_boss_room {
                        Some("Moved to the Anakazel boss chamber!".to_string())
                    } else {
                        Some(format!("Moved to Room {}.", mv.room_index + 1))
                    }
                }
                Err(msg) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some(msg.to_string())
                }
            }
        }
        "exit" => {
            let in_active_rift = state
                .sim
                .parties
                .group_for_char(char_id)
                .is_some_and(|(pid, _)| state.sim.rift.is_party_in_rift(pid));
            let talk_ok = if in_active_rift {
                is_rift_gatekeeper_npc(talk.self_id)
                    && active_room_matches_talk_npc(state, char_id, &talk)
            } else {
                is_rift_post_npc(talk.self_id) || is_rift_gatekeeper_npc(talk.self_id)
            };
            if !talk_ok {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if let Some((party_id, leader)) = state
                .sim
                .parties
                .group_for_char(char_id)
                .map(|(pid, g)| (pid, g.roster.leader()))
            {
                if leader != char_id {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some("Only the party leader may exit the entire party from the Rift.".to_string())
                } else if exit_party_from_rift(
                    state,
                    party_id,
                    aoi_radius,
                    show_monster_level,
                    "Party exited the Dimensional Rift.",
                    outbound,
                ) {
                    Some("Exited the Dimensional Rift.".to_string())
                } else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some("Your party is not inside the Dimensional Rift.".to_string())
                }
            } else {
                let was_in_rift = state.sessions.get(&conn_id).is_some_and(|s| s.in_rift);
                if was_in_rift {
                    teleport_member_to(
                        state,
                        aoi_radius,
                        show_monster_level,
                        char_id,
                        RIFT_OUTPOST,
                        false,
                        outbound,
                    );
                    Some("Returned to the Dimensional Rift outpost.".to_string())
                } else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some("You are not inside the Dimensional Rift.".to_string())
                }
            }
        }
        "status" => None,
        _ => Some("Unknown Dimensional Rift command.".to_string()),
    };

    let html = render_rift_html(state, conn_id, talk.self_id, notice.as_deref());
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
}

fn load_level_and_fragments(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
) -> Result<(i32, i64), String> {
    let st = store
        .lock()
        .map_err(|_| "Storage unavailable while checking Fragments of Dimension.".to_string())?;
    let Some(res) = st
        .character_level_and_unequipped_item_sum(char_id, DIMENSION_FRAGMENT_ID)
        .map_err(|err| format!("Storage error while checking Fragments of Dimension: {err}"))?
    else {
        return Err("Character record not found.".to_string());
    };
    Ok(res)
}

#[allow(clippy::too_many_arguments)]
fn try_enter_rift(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    bracket: RiftBracket,
    npc_pos: Option<(f32, f32, f32)>,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<RiftRoomState, String> {
    let now_wall_ms = state.wall_clock.now_ms();
    let party_info = state
        .sim
        .parties
        .group_for_char(char_id)
        .map(|(pid, group)| (pid, group.roster.leader(), group.roster.members().to_vec()));
    let (is_in_party, party_id, is_leader, members) = match party_info {
        Some((pid, leader, members)) => (true, pid, leader == char_id, members),
        None => (false, 0, false, Vec::new()),
    };
    let already_in_rift = is_in_party && state.sim.rift.is_party_in_rift(party_id);

    // Report core party/leader/re-entry preconditions before per-member gathering checks.
    if !is_in_party {
        return Err(RiftEntryError::NotInParty.message().to_string());
    }
    if members.len() < RIFT_MIN_PARTY_SIZE {
        return Err(RiftEntryError::PartyTooSmall.message().to_string());
    }
    if !is_leader {
        return Err(RiftEntryError::NotPartyLeader.message().to_string());
    }
    if already_in_rift {
        return Err(RiftEntryError::AlreadyInRift.message().to_string());
    }

    let mut member_levels = Vec::with_capacity(members.len());
    let mut member_names = Vec::with_capacity(members.len());
    let mut member_conns = Vec::with_capacity(members.len());
    let mut member_fragments = Vec::with_capacity(members.len());
    let mut all_alive = true;
    for &mid in &members {
        // Every party member must be online in-world, alive, non-busy, and near the Rift Post.
        let Some(&mconn) = state.char_to_conn.get(&mid) else {
            return Err("All party members must be online to enter the Dimensional Rift.".to_string());
        };
        let Some((name, lvl, busy)) = state
            .sessions
            .get(&mconn)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                Some((actor.name.clone(), actor.level, session_is_busy(s, actor, now_wall_ms)))
            })
        else {
            return Err("All party members must be in-world to enter the Dimensional Rift.".to_string());
        };
        if busy {
            return Err("All party members must stop trading or casting before entering the Rift.".to_string());
        }
        let Some(msnap) = state.hot_world.get_entity(mid as u32) else {
            return Err("All party members must be present to enter the Dimensional Rift.".to_string());
        };
        if (msnap.flags & FLAG_ALIVE) == 0 {
            all_alive = false;
        }
        if let Some((nx, ny, nz)) = npc_pos {
            if dist_3d_sq(msnap.x, msnap.y, msnap.z, nx, ny, nz)
                > NPC_INTERACT_RANGE_3D * NPC_INTERACT_RANGE_3D
            {
                return Err("All party members must gather near the Rift Post to enter.".to_string());
            }
        }
        let (_, held) = load_level_and_fragments(store, mid)?;
        member_levels.push(lvl);
        member_names.push(name);
        member_conns.push(mconn);
        member_fragments.push(held);
    }

    let required = validate_rift_entry_party(
        RiftEntryInput {
            bracket,
            is_in_party,
            is_leader,
            already_in_rift,
            member_levels: &member_levels,
            all_alive,
            fragments_held: member_fragments.first().copied().unwrap_or(0),
        },
        &member_fragments,
    )
    .map_err(|err| match err {
        RiftEntryError::MemberInsufficientFragments {
            member_index,
            required,
            held,
        } => {
            let who = member_names
                .get(member_index)
                .map(String::as_str)
                .unwrap_or("A party member");
            format!("{who} does not have enough Fragments of Dimension ({required} required, {held} held).")
        }
        other => other.message().to_string(),
    })?;

    // Enforce one-party-per-room lock before debiting fragments.
    let occupied_mask = state.sim.rift.occupied_mask_for_bracket(bracket, None);
    let room_rng = state.npc_world.rng.next_f64();
    let Some(mut room) =
        RiftRoomState::new_entry_available(bracket, party_id, now_ms, room_rng, occupied_mask)
    else {
        return Err(RiftEntryError::AllRoomsOccupied.message().to_string());
    };

    // Atomic IMMEDIATE tx debit of Dimensional Fragments (7079) from EVERY party member.
    let debits: Vec<(i64, u32, i64)> = members
        .iter()
        .map(|&mid| (mid, DIMENSION_FRAGMENT_ID, required))
        .collect();
    let debit_result = {
        let mut st = store
            .lock()
            .map_err(|_| "Storage unavailable while debiting Fragments of Dimension.".to_string())?;
        st.debit_items_multi(&debits)
    };
    if let Err(err) = debit_result {
        if err.kind() == std::io::ErrorKind::InvalidInput
            && err.to_string().contains("insufficient")
        {
            return Err("Insufficient Fragments of Dimension.".to_string());
        }
        return Err(format!(
            "Storage error while debiting Fragments of Dimension: {err}"
        ));
    }
    for &mconn in &member_conns {
        super::items::refresh_actor_equipment_and_stats(
            world_data,
            store,
            state,
            mconn,
            false,
            false,
            true,
            outbound,
        );
    }

    let dur_ms = state.sim.config.rift.room_duration_seconds.max(1).saturating_mul(1_000);
    room.room_duration_ms = dur_ms;
    room.next_rotate_ms = now_ms.saturating_add(dur_ms);
    room.max_rotations = state.sim.config.rift.max_rotations.max(1);
    let dest = room.current_coords();
    state.sim.rift.rooms.insert(party_id, room.clone());

    teleport_party_to(state, aoi_radius, show_monster_level, &members, dest, true, outbound);
    spawn_rift_room_contents(
        world_data,
        state,
        party_id,
        bracket,
        room.room_index,
        dest,
        room.in_boss_room,
        aoi_radius,
        show_monster_level,
        outbound,
    );
    broadcast_party_rift_msg(
        state,
        &members,
        &format!(
            "Entered the {} Dimensional Rift (Room {}). Consumed {required} Fragments of Dimension per member.",
            bracket.label(),
            room.room_index + 1
        ),
        outbound,
    );
    Ok(room)
}

#[allow(clippy::too_many_arguments)]
fn try_change_rift_room(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    char_id: i64,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<RiftRoomMove, &'static str> {
    let Some((party_id, leader, members)) = state
        .sim
        .parties
        .group_for_char(char_id)
        .map(|(pid, g)| (pid, g.roster.leader(), g.roster.members().to_vec()))
    else {
        return Err(RiftChangeRoomError::NotInRift.message());
    };
    if leader != char_id {
        return Err(RiftChangeRoomError::NotPartyLeader.message());
    }
    let room_rng = state.npc_world.rng.next_f64();
    let boss_rng = state.npc_world.rng.next_f64();
    let Some(bracket) = state.sim.rift.rooms.get(&party_id).map(|r| r.bracket) else {
        return Err(RiftChangeRoomError::NotInRift.message());
    };
    let occupied_mask = state
        .sim
        .rift
        .occupied_mask_for_bracket(bracket, Some(party_id));
    let mv = {
        let Some(room) = state.sim.rift.rooms.get_mut(&party_id) else {
            return Err(RiftChangeRoomError::NotInRift.message());
        };
        room.try_change_room_available(now_ms, room_rng, boss_rng, occupied_mask)
            .map_err(|err| err.message())?
    };

    teleport_party_to(
        state,
        aoi_radius,
        show_monster_level,
        &members,
        mv.coords,
        true,
        outbound,
    );
    spawn_rift_room_contents(
        world_data,
        state,
        party_id,
        bracket,
        mv.room_index,
        mv.coords,
        mv.is_boss_room,
        aoi_radius,
        show_monster_level,
        outbound,
    );
    let msg = if mv.is_boss_room {
        "The rift shifts... you have entered Anakazel's chamber!"
    } else {
        "Your party has changed to a new Rift room."
    };
    broadcast_party_rift_msg(state, &members, msg, outbound);
    Ok(mv)
}

/// Exits a party from its active Dimensional Rift room and returns all members to the outpost.
pub(super) fn exit_party_from_rift(
    state: &mut WorldState,
    party_id: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    reason: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if state.sim.rift.rooms.remove(&party_id).is_none() {
        return false;
    }
    despawn_room_npcs(state, party_id, outbound);
    let members: Vec<i64> = state
        .sim
        .parties
        .members_of(party_id)
        .map(|m| m.to_vec())
        .unwrap_or_default();
    if !members.is_empty() {
        teleport_party_to(
            state,
            aoi_radius,
            show_monster_level,
            &members,
            RIFT_OUTPOST,
            false,
            outbound,
        );
        if !reason.is_empty() {
            broadcast_party_rift_msg(state, &members, reason, outbound);
        }
    }
    true
}

/// Called from `party.rs` when a member leaves or disconnects from a party.
pub(super) fn on_party_member_removed(
    state: &mut WorldState,
    party_id: u64,
    removed_char_id: i64,
    remaining_members: &[i64],
    disbanded: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sim.rift.is_party_in_rift(party_id) {
        return;
    }
    let aoi_radius = state.npc_world.aoi_radius;
    let show_monster_level = state.sim.rift.show_monster_level;
    let removed_still_in_rift = state
        .char_to_conn
        .get(&removed_char_id)
        .and_then(|cid| state.sessions.get(cid))
        .is_some_and(|s| s.in_rift);
    if disbanded || remaining_members.len() < RIFT_MIN_PARTY_SIZE {
        let mut all_to_exit = remaining_members.to_vec();
        if removed_still_in_rift {
            all_to_exit.push(removed_char_id);
        }
        state.sim.rift.rooms.remove(&party_id);
        despawn_room_npcs(state, party_id, outbound);
        teleport_party_to(
            state,
            aoi_radius,
            show_monster_level,
            &all_to_exit,
            RIFT_OUTPOST,
            false,
            outbound,
        );
        broadcast_party_rift_msg(
            state,
            remaining_members,
            "Your party dropped below 2 members and was returned from the Dimensional Rift.",
            outbound,
        );
    } else {
        if removed_still_in_rift {
            teleport_member_to(
                state,
                aoi_radius,
                show_monster_level,
                removed_char_id,
                RIFT_OUTPOST,
                false,
                outbound,
            );
        }
        // If the last living member left/disconnected while remaining members are dead,
        // schedule a deferred wipe exit so corpses are not stranded in the room.
        let any_alive = remaining_members.iter().any(|&mid| {
            state
                .hot_world
                .get_entity(mid as u32)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
        });
        if !any_alive && !state.sim.rift.pending_wipe_exits.contains(&party_id) {
            state.sim.rift.pending_wipe_exits.push(party_id);
        }
    }
}

/// Called from `death.rs` when a player dies. Defers the full-wipe exit to `tick_rift`
/// so the `Die` packet flow finishes cleanly before teleporting corpses to the outpost.
pub(super) fn on_player_died(state: &mut WorldState, char_id: i64) {
    let Some((party_id, members)) = state
        .sim
        .parties
        .group_for_char(char_id)
        .map(|(pid, g)| (pid, g.roster.members().to_vec()))
    else {
        return;
    };
    if !state.sim.rift.is_party_in_rift(party_id) {
        return;
    }
    let any_alive = members.iter().any(|&mid| {
        state
            .hot_world
            .get_entity(mid as u32)
            .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
    });
    if !any_alive && !state.sim.rift.pending_wipe_exits.contains(&party_id) {
        state.sim.rift.pending_wipe_exits.push(party_id);
    }
}

/// Called from `session.rs::despawn_session_actor` before the actor's final
/// location is persisted to SQLite. Clears `in_rift` and moves the disconnecting
/// player back to `RIFT_OUTPOST` so relogging never drops them inside a locked room.
pub(super) fn on_session_removed(state: &mut WorldState, conn_id: u64) {
    let return_char_id = state.sessions.get_mut(&conn_id).and_then(|session| {
        if session.in_rift {
            session.in_rift = false;
            if session.phase == ConnPhase::InWorld {
                return session.actor.as_ref().map(|a| a.char_id);
            }
        }
        None
    });
    if let Some(char_id) = return_char_id {
        let entity_id = char_id as u32;
        let _ = state.hot_world.stop_movement(entity_id);
        let _ = state.hot_world.set_position(
            entity_id,
            RIFT_OUTPOST.0 as f32,
            RIFT_OUTPOST.1 as f32,
            RIFT_OUTPOST.2 as f32,
        );
        state
            .aoi_grid
            .upsert(entity_id, f64::from(RIFT_OUTPOST.0), f64::from(RIFT_OUTPOST.1));
    }
}

/// Throttled 1 Hz timer sweep rotating/expiring active rooms and draining deferred wipe exits.
/// Zero cost when no parties are inside the Rift.
pub(super) fn tick_rift(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    state.sim.rift.show_monster_level = show_monster_level;
    if !state.sim.rift.pending_wipe_exits.is_empty() {
        let wipes = std::mem::take(&mut state.sim.rift.pending_wipe_exits);
        for party_id in wipes {
            if !state.sim.rift.is_party_in_rift(party_id) {
                continue;
            }
            let any_alive = state
                .sim
                .parties
                .members_of(party_id)
                .map(|m| {
                    m.iter().any(|&mid| {
                        state
                            .hot_world
                            .get_entity(mid as u32)
                            .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
                    })
                })
                .unwrap_or(false);
            if any_alive {
                continue;
            }
            exit_party_from_rift(
                state,
                party_id,
                aoi_radius,
                show_monster_level,
                "Your entire party fell in the Dimensional Rift and was returned to the outpost.",
                outbound,
            );
        }
    }
    if state.sim.rift.rooms.is_empty() {
        return;
    }
    if now_ms < state.sim.rift.next_tick_ms {
        return;
    }
    state.sim.rift.next_tick_ms = now_ms.saturating_add(RIFT_TICK_INTERVAL_MS);

    let party_ids: Vec<u64> = state.sim.rift.rooms.keys().copied().collect();
    for party_id in party_ids {
        let room_rng = state.npc_world.rng.next_f64();
        let boss_rng = state.npc_world.rng.next_f64();
        let Some(bracket) = state.sim.rift.rooms.get(&party_id).map(|r| r.bracket) else {
            continue;
        };
        let occupied_mask = state
            .sim
            .rift
            .occupied_mask_for_bracket(bracket, Some(party_id));
        let outcome = match state.sim.rift.rooms.get_mut(&party_id) {
            Some(room) => room.tick_timer_available(now_ms, room_rng, boss_rng, occupied_mask),
            None => continue,
        };
        match outcome {
            RiftTickOutcome::Unchanged => {
                tick_room_respawns(
                    world_data,
                    state,
                    party_id,
                    now_ms,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
            }
            RiftTickOutcome::Rotated(mv) => {
                let members: Vec<i64> = state
                    .sim
                    .parties
                    .members_of(party_id)
                    .map(|m| m.to_vec())
                    .unwrap_or_default();
                teleport_party_to(
                    state,
                    aoi_radius,
                    show_monster_level,
                    &members,
                    mv.coords,
                    true,
                    outbound,
                );
                spawn_rift_room_contents(
                    world_data,
                    state,
                    party_id,
                    bracket,
                    mv.room_index,
                    mv.coords,
                    mv.is_boss_room,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
                let msg = if mv.is_boss_room {
                    "The Rift shifts... Anakazel awaits in this chamber!"
                } else {
                    "Time expired in the current room. Rotating to a new Rift room."
                };
                broadcast_party_rift_msg(state, &members, msg, outbound);
            }
            RiftTickOutcome::Expired => {
                exit_party_from_rift(
                    state,
                    party_id,
                    aoi_radius,
                    show_monster_level,
                    "Your time in the Dimensional Rift has expired.",
                    outbound,
                );
            }
        }
    }
}

fn render_rift_html(
    state: &WorldState,
    conn_id: u64,
    npc_self_id: u32,
    notice: Option<&str>,
) -> String {
    let mut html = String::from("<html><body><font color=\"LEVEL\">Dimensional Rift</font><br>");
    if let Some(msg) = notice {
        html.push_str(&format!(
            "<font color=\"FFCC66\">{}</font><br><br>",
            npc_dialog::html_esc(msg)
        ));
    }
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        .unwrap_or(0);
    let active_room = state
        .sim
        .parties
        .group_for_char(char_id)
        .and_then(|(pid, _)| state.sim.rift.room_for_party(pid));

    if let Some(room) = active_room {
        let (min, max) = room.bracket.level_range();
        html.push_str(&format!(
            "Active Rift: {} (Lv {min}-{max}), Room {} {}<br>",
            room.bracket.label(),
            room.room_index + 1,
            if room.in_boss_room { "(Anakazel)" } else { "" }
        ));
        if !room.changed_room_once {
            html.push_str("<a action=\"bypass -h rift change-room\">Change room (once)</a><br>");
        }
        html.push_str("<a action=\"bypass -h rift exit\">Exit Dimensional Rift</a><br>");
    } else if let Some(bracket) = RiftBracket::from_post_npc(npc_self_id) {
        let (min, max) = bracket.level_range();
        html.push_str(&format!(
            "{} Rift (Lv {min}-{max}) - Cost: {} Fragments of Dimension per member.<br>",
            bracket.label(),
            bracket.fragment_cost()
        ));
        html.push_str(&format!(
            "<a action=\"bypass -h rift enter {}\">Enter {} Rift</a><br>",
            bracket.slug(),
            bracket.label()
        ));
    } else if is_rift_gatekeeper_npc(npc_self_id) {
        html.push_str("Dimension Gatekeeper: I can return you to the Rift waiting room.<br>");
        html.push_str("<a action=\"bypass -h rift exit\">Exit Dimensional Rift</a><br>");
    } else if is_dimension_keeper_npc(npc_self_id) {
        html.push_str(
            "Dimension Keeper: Level 20+ with at least 1 Fragment of Dimension required.<br>",
        );
        html.push_str(
            "<a action=\"bypass -h rift passage\">Enter the Dimensional Rift outpost</a><br>",
        );
    } else if is_rift_post_npc(npc_self_id) {
        html.push_str("Select a Rift Post bracket to enter.<br>");
    }
    html.push_str("</body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;
    use l2_siege_core::rift::RIFT_ROOM_DURATION_MS;

    fn spawn_rift_npc(
        world_data: &LoadedWorldData,
        state: &mut WorldState,
        obj_id: u32,
        self_id: u32,
        x: f32,
        y: f32,
        z: f32,
    ) {
        let tmpl = world_data
            .npc_templates
            .get(&self_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut t = (**world_data.npc_templates.values().next().unwrap()).clone();
                t.self_id = self_id;
                t.name = "Rift Post".to_string();
                Arc::new(t)
            });
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: obj_id,
                flags: FLAG_ALIVE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x,
                y,
                z,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.npcs.insert(
            obj_id,
            NpcInstance {
                id: obj_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: x as i32,
                home_y: y as i32,
                home_z: z as i32,
            },
        );
    }

    fn setup_rift_runtime(
        tag: &str,
    ) -> (std::path::PathBuf, GameRuntime, (u64, i64), (u64, i64), u64) {
        let dir = std::env::temp_dir().join(format!(
            "l2solo_rift_test_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("world.sqlite");
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&db).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless-account-rift1", "test").unwrap();
        store.ensure_account("headless-account-rift2", "test").unwrap();
        let leader = store
            .create_character(NewCharacterSpec {
                username: "headless-account-rift1".to_string(),
                name: "HeadlessRiftOne".to_string(),
                sex: 0,
                race: 0,
                class_id: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 30,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: RIFT_OUTPOST.0,
                loc_y: RIFT_OUTPOST.1,
                loc_z: RIFT_OUTPOST.2,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let member = store
            .create_character(NewCharacterSpec {
                username: "headless-account-rift2".to_string(),
                name: "HeadlessRiftTwo".to_string(),
                sex: 0,
                race: 0,
                class_id: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 30,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: RIFT_OUTPOST.0,
                loc_y: RIFT_OUTPOST.1,
                loc_z: RIFT_OUTPOST.2,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let store_arc = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut sessions = HashMap::new();
        let mut char_to_conn = HashMap::new();
        let mut sim = WorldSim::new(SimulationConfig::default(), start_ms);
        let party_id = sim.parties.insert_test_party(
            leader.id,
            0,
            &[(leader.id, &leader.name), (member.id, &member.name)],
        );
        for (conn_id, ch) in [(1u64, &leader), (2u64, &member)] {
            let (_, view) = build_user_info_and_view(ch, &world_data, 0);
            let mut s = ConnSession::new([0; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(ch.username.clone());
            s.actor = Some(view);
            s.party_id = Some(party_id);
            hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch.id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    hp_regen: 2.0,
                    mp_regen: 1.0,
                    cp_regen: 1.0,
                    x: RIFT_OUTPOST.0 as f32,
                    y: RIFT_OUTPOST.1 as f32,
                    z: RIFT_OUTPOST.2 as f32,
                    move_speed: 120.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            char_to_conn.insert(ch.id, conn_id);
            sessions.insert(conn_id, s);
        }
        let initial_world = WorldState {
            sim,
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(1),
            geodata: super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            ground_items: GroundItemWorld::new(),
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
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store: store_arc,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (dir, runtime, (1, leader.id), (2, member.id), party_id)
    }

    fn give_fragments(runtime: &GameRuntime, char_id: i64, amount: i64) {
        let mut st = runtime.store.lock().unwrap();
        st.add_item(
            char_id,
            AddItemSpec {
                self_id: DIMENSION_FRAGMENT_ID,
                name: "Fragment of Dimension".to_string(),
                amount,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )
        .unwrap();
    }

    fn fragment_count(runtime: &GameRuntime, char_id: i64) -> i64 {
        let st = runtime.store.lock().unwrap();
        st.character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == DIMENSION_FRAGMENT_ID)
            .map(|i| i.amount)
            .sum()
    }

    #[test]
    fn rift_entry_atomic_debit_change_room_once_timer_and_exit_contract() {
        let (dir, runtime, (c1, leader_id), (c2, member_id), party_id) =
            setup_rift_runtime("full_cycle");
        let mut out = Vec::new();
        let npc_pos = (RIFT_OUTPOST.0 as f32, RIFT_OUTPOST.1 as f32, RIFT_OUTPOST.2 as f32);

        {
            let mut state = runtime.state.lock().unwrap();
            spawn_rift_npc(&runtime.world_data, &mut state, 88_001, 8488, npc_pos.0, npc_pos.1, npc_pos.2);
            spawn_rift_npc(&runtime.world_data, &mut state, 88_002, 8562, npc_pos.0, npc_pos.1, npc_pos.2); // wrong NPC
        }

        // 1. Bypass guards: wrong NPC type, out of range, spoofed bracket slug all rejected.
        {
            let mut state = runtime.state.lock().unwrap();
            state.sessions.get_mut(&c1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8562,
                object_id: 88_002,
                name: "Wrong".to_string(),
                title: String::new(),
            });
            handle_bypass_rift(&runtime, &mut state, c1, &["rift", "enter", "recruit"], &mut out);
            assert!(!state.sim.rift.is_party_in_rift(party_id));

            state.sessions.get_mut(&c1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8488,
                object_id: 88_001,
                name: "Rift Post Recruit".to_string(),
                title: String::new(),
            });
            // Spoofed bracket slug rejected.
            handle_bypass_rift(&runtime, &mut state, c1, &["rift", "enter", "hero"], &mut out);
            assert!(!state.sim.rift.is_party_in_rift(party_id));
            // Out-of-range NPC rejected.
            let _ = state.hot_world.set_position(88_001, npc_pos.0 + 400.0, npc_pos.1, npc_pos.2);
            handle_bypass_rift(&runtime, &mut state, c1, &["rift", "enter", "recruit"], &mut out);
            assert!(!state.sim.rift.is_party_in_rift(party_id));
            let _ = state.hot_world.set_position(88_001, npc_pos.0, npc_pos.1, npc_pos.2);

            // Exit while party is NOT inside Rift emits ActionFailed(0x25).
            out.clear();
            handle_bypass_rift(&runtime, &mut state, c1, &["rift", "exit"], &mut out);
            assert!(
                out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(cid, f) if *cid == c1 && l2_c4_protocol::framing::unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x25))),
                "exit outside Rift must emit ActionFailed(0x25)"
            );

            // Dimension Keeper refuses change-room and exit with ActionFailed(0x25) and no HTML.
            spawn_rift_npc(&runtime.world_data, &mut state, 88_003, 8495, npc_pos.0, npc_pos.1, npc_pos.2);
            state.sessions.get_mut(&c1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8495,
                object_id: 88_003,
                name: "Dimension Keeper".to_string(),
                title: String::new(),
            });
            for sub in ["change-room", "exit"] {
                out.clear();
                handle_bypass_rift(&runtime, &mut state, c1, &["rift", sub], &mut out);
                let ops: Vec<u8> = out.iter().filter_map(|cmd| match cmd {
                    OutboundCmd::Send(cid, f) if *cid == c1 => {
                        l2_c4_protocol::framing::unframe_body(f).ok().and_then(|b| b.first().copied())
                    }
                    _ => None,
                }).collect();
                assert_eq!(ops, vec![0x25], "Dimension Keeper must refuse rift {sub} with only 0x25");
            }
        }

        // 2. Runtime negative controls: missing fragments, member short of fragments, non-leader entry, wrong bracket level, member too far.
        {
            let mut state = runtime.state.lock().unwrap();
            assert!(try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .is_err(), "missing fragments must block entry");
            assert!(!state.sim.rift.is_party_in_rift(party_id));
        }

        give_fragments(&runtime, leader_id, 25);
        give_fragments(&runtime, member_id, 20); // 1 short of 21 -> entire party entry must roll back!
        {
            let mut state = runtime.state.lock().unwrap();
            let err = try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .expect_err("short member fragments must reject entire party");
            assert!(err.contains("HeadlessRiftTwo") && err.contains("21"), "unexpected error: {err}");
            assert_eq!(fragment_count(&runtime, leader_id), 25, "leader must NOT be debited when member is short");
            assert_eq!(fragment_count(&runtime, member_id), 20);
        }
        give_fragments(&runtime, member_id, 5); // now 25 each
        {
            let mut state = runtime.state.lock().unwrap();
            // Non-leader gets NotPartyLeader even when another member is far away.
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0 + 500.0, npc_pos.1, npc_pos.2);
            let nl_err = try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                member_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .expect_err("non-leader entry must be rejected");
            assert_eq!(nl_err, RiftEntryError::NotPartyLeader.message());
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            assert_eq!(fragment_count(&runtime, member_id), 25);

            assert!(try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Hero,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .is_err(), "wrong bracket level must be rejected");
            assert_eq!(fragment_count(&runtime, leader_id), 25);

            let _ = state.hot_world.set_position(member_id as u32, npc_pos.0 + 500.0, npc_pos.1, npc_pos.2);
            let res = try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            assert!(res.is_err());
            assert_eq!(fragment_count(&runtime, leader_id), 25);
            let _ = state.hot_world.set_position(member_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
        }

        // 3. Valid entry debits 21 fragments from EVERY party member atomically (including split stacks on leader).
        {
            let mut st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(leader_id).unwrap();
            let first = ch.items.iter().find(|i| i.self_id == DIMENSION_FRAGMENT_ID).unwrap().id;
            st.record_item_amount(leader_id, first, 12, true).unwrap();
            drop(st);
            let st_conn = rusqlite::Connection::open(dir.join("world.sqlite")).unwrap();
            st_conn
                .execute(
                    "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) VALUES (?1, ?2, 'Fragment of Dimension', 13, 0, 0, 0)",
                    rusqlite::params![leader_id, i64::from(DIMENSION_FRAGMENT_ID)],
                )
                .unwrap();
        }
        let entered_gk_id: u32;
        {
            let mut state = runtime.state.lock().unwrap();
            state.sessions.get_mut(&c1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8488,
                object_id: 88_001,
                name: "Rift Post Recruit".to_string(),
                title: String::new(),
            });
            out.clear();
            let before_enter_ms = state.wall_clock.now_ms();
            let room = try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .expect("valid entry must succeed across split stacks");
            entered_gk_id = room.bracket.gatekeeper_npc_id(room.room_index);
            assert_eq!(room.bracket, RiftBracket::Recruit);
            assert!(state.sessions[&c1].in_rift);
            assert!(state.sessions[&c2].in_rift);
            for (cid, label) in [(c1, "leader"), (c2, "member")] {
                assert!(
                    state.sessions[&cid].teleport_pending_until_ms
                        >= before_enter_ms + super::super::teleport::TELEPORT_PENDING_TIMEOUT_MS,
                    "Rift entry teleport must arm teleport_pending_until_ms for {label}"
                );
            }
            assert!(
                state.sessions[&c1].active_npc_talk.is_none(),
                "Rift entry teleport must clear stale active_npc_talk"
            );
            for (cid, label) in [(c1, "leader"), (c2, "member")] {
                assert!(
                    out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(id, f) if *id == cid && l2_c4_protocol::framing::unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x1b))),
                    "Rift entry debit must emit ItemsList(0x1b) to {label}"
                );
            }
            // Following bypass with cleared active_npc_talk must emit ActionFailed(0x25).
            out.clear();
            handle_bypass_rift(&runtime, &mut state, c1, &["rift", "exit"], &mut out);
            let ops: Vec<u8> = out.iter().filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, f) if *cid == c1 => {
                    l2_c4_protocol::framing::unframe_body(f).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            }).collect();
            assert_eq!(ops, vec![0x25], "missing active_npc_talk must emit ActionFailed(0x25)");
        }
        assert_eq!(fragment_count(&runtime, leader_id), 4, "leader split-stack debit leaves exactly 4");
        assert_eq!(fragment_count(&runtime, member_id), 4, "member debit leaves exactly 4");

        // 4. Outpost Rift Post (8488), Hero post (8493), and wrong-room Gatekeeper reject change-room/exit;
        //    real in-room Gatekeeper (12901..=12908) rejects non-leader exit.
        {
            let mut state = runtime.state.lock().unwrap();
            let room_post_oid = state.sim.rift.room_npcs[&party_id].post_npc_id.expect("in-room gatekeeper spawned");
            assert_eq!(state.npc_world.npcs[&room_post_oid].template.self_id, entered_gk_id);
            let room_post_snap = state.hot_world.get_entity(room_post_oid).expect("in-room gatekeeper entity");
            spawn_rift_npc(&runtime.world_data, &mut state, 88_004, 8493, npc_pos.0, npc_pos.1, npc_pos.2);
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            for (oid, sid, label) in [
                (88_001, 8488, "outpost Recruit post"),
                (88_004, 8493, "Hero post (wrong bracket)"),
            ] {
                state.sessions.get_mut(&c1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                    self_id: sid,
                    object_id: oid,
                    name: label.to_string(),
                    title: String::new(),
                });
                for sub in ["change-room", "exit"] {
                    out.clear();
                    handle_bypass_rift(&runtime, &mut state, c1, &["rift", sub], &mut out);
                    let ops: Vec<u8> = out.iter().filter_map(|cmd| match cmd {
                        OutboundCmd::Send(cid, f) if *cid == c1 => {
                            l2_c4_protocol::framing::unframe_body(f).ok().and_then(|b| b.first().copied())
                        }
                        _ => None,
                    }).collect();
                    assert_eq!(ops, vec![0x25], "{label} must reject rift {sub} with only 0x25");
                    assert!(
                        state.sim.rift.is_party_in_rift(party_id),
                        "{label} must leave party inside Rift after rift {sub}"
                    );
                }
            }
            let _ = state.hot_world.set_position(leader_id as u32, room_post_snap.x, room_post_snap.y, room_post_snap.z);
            let _ = state.hot_world.set_position(member_id as u32, room_post_snap.x, room_post_snap.y, room_post_snap.z);
            state.sessions.get_mut(&c2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: entered_gk_id,
                object_id: room_post_oid,
                name: "Dimension Keeper".to_string(),
                title: String::new(),
            });
            out.clear();
            handle_bypass_rift(&runtime, &mut state, c2, &["rift", "exit"], &mut out);
            let nl_ops: Vec<u8> = out.iter().filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, f) if *cid == c2 => {
                    l2_c4_protocol::framing::unframe_body(f).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            }).collect();
            assert!(nl_ops.contains(&0x25) && nl_ops.contains(&0x0f), "non-leader exit must emit 0x25 and HTML, got {nl_ops:?}");
            assert!(
                state.sim.rift.is_party_in_rift(party_id),
                "non-leader must not exit the entire party"
            );
        }

        // 5. change-room succeeds once then is rejected.
        {
            let mut state = runtime.state.lock().unwrap();
            assert!(try_change_rift_room(&runtime.world_data, &mut state, leader_id, 2_000, DEFAULT_AOI_RADIUS, false, &mut out).is_ok());
            assert!(try_change_rift_room(&runtime.world_data, &mut state, leader_id, 3_000, DEFAULT_AOI_RADIUS, false, &mut out).is_err());
        }

        // 6. Timer rotates rooms and expires cleanly back to outpost.
        {
            let mut state = runtime.state.lock().unwrap();
            let mut now = 2_000i64;
            for _ in 0..=l2_siege_core::rift::RIFT_MAX_ROTATIONS {
                now += RIFT_ROOM_DURATION_MS + 1;
                state.sim.rift.next_tick_ms = 0;
                tick_rift(&runtime.world_data, &mut state, now, DEFAULT_AOI_RADIUS, false, &mut out);
            }
            assert!(!state.sim.rift.is_party_in_rift(party_id));
            assert!(!state.sessions[&c1].in_rift);
            assert!(!state.sessions[&c2].in_rift);
        }

        // 7. Full wipe defers exit until tick_rift (never teleports mid-death).
        give_fragments(&runtime, leader_id, 21);
        give_fragments(&runtime, member_id, 21);
        {
            let mut state = runtime.state.lock().unwrap();
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            let _ = state.hot_world.set_position(member_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                100_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .unwrap();
            let lsnap = state.hot_world.get_entity(leader_id as u32).unwrap();
            state.hot_world.set_flags(leader_id as u32, lsnap.flags & !FLAG_ALIVE);
            let msnap = state.hot_world.get_entity(member_id as u32).unwrap();
            state.hot_world.set_flags(member_id as u32, msnap.flags & !FLAG_ALIVE);
            on_player_died(&mut state, member_id);
            assert!(
                state.sim.rift.pending_wipe_exits.contains(&party_id),
                "wipe exit must be deferred until tick_rift"
            );
            // If a member revives before tick_rift runs, the deferred wipe exit must be skipped.
            let lsnap_rev = state.hot_world.get_entity(leader_id as u32).unwrap();
            state.hot_world.set_flags(leader_id as u32, lsnap_rev.flags | FLAG_ALIVE);
            tick_rift(&runtime.world_data, &mut state, 100_001, DEFAULT_AOI_RADIUS, false, &mut out);
            assert!(
                state.sim.rift.is_party_in_rift(party_id),
                "revived member must cancel deferred wipe exit"
            );
            // Kill again and drain -> exits cleanly.
            state.hot_world.set_flags(leader_id as u32, lsnap_rev.flags & !FLAG_ALIVE);
            on_player_died(&mut state, member_id);
            tick_rift(&runtime.world_data, &mut state, 100_002, DEFAULT_AOI_RADIUS, false, &mut out);
            assert!(!state.sim.rift.is_party_in_rift(party_id));
            assert!(!state.sessions[&c1].in_rift);
            assert!(!state.sessions[&c2].in_rift);
        }

        // 8. Party shrinking below 2 via on_party_member_removed exits remaining member cleanly;
        //    disconnecting mid-Rift persists RIFT_OUTPOST in SQLite.
        give_fragments(&runtime, leader_id, 21);
        give_fragments(&runtime, member_id, 21);
        {
            let mut state = runtime.state.lock().unwrap();
            let lsnap = state.hot_world.get_entity(leader_id as u32).unwrap();
            state.hot_world.set_flags(leader_id as u32, lsnap.flags | FLAG_ALIVE);
            let msnap = state.hot_world.get_entity(member_id as u32).unwrap();
            state.hot_world.set_flags(member_id as u32, msnap.flags | FLAG_ALIVE);
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            let _ = state.hot_world.set_position(member_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                200_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .unwrap();
            out.clear();
            super::super::session::despawn_session_actor(&mut state, &runtime.store, c2, &mut out);
            let member_tp_bytes = (member_id as i32).to_le_bytes();
            assert!(
                !out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(cid, f) if *cid == c2 && l2_c4_protocol::framing::unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x28) && b.get(1..5) == Some(&member_tp_bytes)))),
                "disconnecting member must not receive redundant self TeleportToLocation(0x28)"
            );
            assert!(!state.sim.rift.is_party_in_rift(party_id), "disconnect dropping party < 2 releases room lock");
            assert!(state.sim.rift.room_npcs.get(&party_id).is_none(), "room NPCs cleaned up on disconnect exit");
            assert!(!state.sessions[&c1].in_rift);
        }
        {
            let st = runtime.store.lock().unwrap();
            let saved = st.character_by_id(member_id).unwrap();
            assert_eq!(
                (saved.loc_x, saved.loc_y, saved.loc_z),
                RIFT_OUTPOST,
                "disconnecting mid-Rift must persist RIFT_OUTPOST"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rift_all_54_rooms_spawn_real_c4_templates_gatekeepers_and_anakazel() {
        let (dir, runtime, _, _, _) = setup_rift_runtime("wave_tmpl");
        assert_eq!(
            runtime.world_data.rift_room_spawns.len(),
            54,
            "all 54 Dimensional Rift rooms must load from c4_dimensional_rift.json"
        );
        let mut distinct_ids = std::collections::BTreeSet::new();
        let mut total_spawned = 0usize;
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        for &bracket in &RiftBracket::ALL {
            for room_index in 0..l2_siege_core::rift::RIFT_ROOMS_PER_BRACKET {
                let in_boss = room_index == l2_siege_core::rift::RIFT_BOSS_ROOM_INDEX;
                let dest = bracket.room_coords(room_index);
                let pid = 500 + (bracket.index() as u64) * 10 + room_index as u64;
                spawn_rift_room_contents(
                    &runtime.world_data,
                    &mut state,
                    pid,
                    bracket,
                    room_index,
                    dest,
                    in_boss,
                    DEFAULT_AOI_RADIUS,
                    false,
                    &mut out,
                );
                let room_npcs = &state.sim.rift.room_npcs[&pid];
                let gk_oid = room_npcs.post_npc_id.expect("in-room gatekeeper spawned");
                let gk_id = state.npc_world.npcs[&gk_oid].template.self_id;
                assert_eq!(gk_id, bracket.gatekeeper_npc_id(room_index));
                distinct_ids.insert(gk_id);
                let mob_ids = room_npcs.all_mob_ids();
                total_spawned += 1 + mob_ids.len();
                assert!(!mob_ids.is_empty(), "room {bracket:?}/{room_index} must spawn mobs or boss");
                for &oid in &mob_ids {
                    let npc = &state.npc_world.npcs[&oid];
                    distinct_ids.insert(npc.template.self_id);
                    let snap = state.hot_world.get_entity(oid).expect("spawned entity in hot_world");
                    assert_eq!(
                        (snap.flags & FLAG_HOSTILE) != 0,
                        npc.template.hostile,
                        "FLAG_HOSTILE must match template.hostile for {}",
                        npc.template.self_id
                    );
                    assert_eq!(
                        (snap.flags & FLAG_RAID_BOSS) != 0,
                        npc.template.raid_boss,
                        "FLAG_RAID_BOSS must match template.raid_boss for {}",
                        npc.template.self_id
                    );
                }
                if in_boss {
                    let boss_slot = room_npcs
                        .mob_slots
                        .iter()
                        .find(|s| s.template_id == bracket.boss_npc_id())
                        .unwrap_or_else(|| panic!("boss room {bracket:?} must spawn Anakazel {}", bracket.boss_npc_id()));
                    assert_eq!(boss_slot.respawn_ms, 0, "Anakazel must never respawn");
                }
                despawn_room_npcs(&mut state, pid, &mut out);
            }
        }
        assert_eq!(distinct_ids.len(), 210, "all 210 unique Dimensional Rift NPCs must spawn");
        assert_eq!(total_spawned, 516, "total spawned Rift NPCs across 54 rooms must match C4");
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rift_room_lock_keeps_two_parties_separate_and_blocks_ninth() {
        let (dir, runtime, _, _, _) = setup_rift_runtime("room_lock");
        let mut state = runtime.state.lock().unwrap();
        let full_mask = (1u16 << l2_siege_core::rift::RIFT_STANDARD_ROOMS) - 1;
        for idx in 0..l2_siege_core::rift::RIFT_STANDARD_ROOMS {
            let occ = state.sim.rift.occupied_mask_for_bracket(RiftBracket::Recruit, None);
            let room = RiftRoomState::new_entry_available(RiftBracket::Recruit, 100 + idx as u64, 1_000, 0.0, occ)
                .expect("free room must exist");
            state.sim.rift.rooms.insert(room.party_id, room);
        }
        assert_eq!(state.sim.rift.occupied_mask_for_bracket(RiftBracket::Recruit, None), full_mask);
        let occ9 = state.sim.rift.occupied_mask_for_bracket(RiftBracket::Recruit, None);
        assert!(RiftRoomState::new_entry_available(RiftBracket::Recruit, 999, 1_000, 0.0, occ9).is_none());
        // Different bracket remains free.
        let occ_sol = state.sim.rift.occupied_mask_for_bracket(RiftBracket::Soldier, None);
        assert!(RiftRoomState::new_entry_available(RiftBracket::Soldier, 999, 1_000, 0.0, occ_sol).is_some());
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rift_full_bracket_rejects_entry_change_room_and_skips_rotation() {
        let (dir, runtime, (c1, leader_id), (_c2, member_id), party_id) =
            setup_rift_runtime("full_bracket");
        let npc_pos = (RIFT_OUTPOST.0 as f32, RIFT_OUTPOST.1 as f32, RIFT_OUTPOST.2 as f32);
        give_fragments(&runtime, leader_id, 21);
        give_fragments(&runtime, member_id, 21);
        let mut out = Vec::new();
        let mut state = runtime.state.lock().unwrap();
        // Fill all 8 standard rooms first -> try_enter_rift rejects cleanly without debiting.
        for idx in 0..l2_siege_core::rift::RIFT_STANDARD_ROOMS {
            let room = RiftRoomState::new_entry_available(
                RiftBracket::Recruit,
                900 + idx as u64,
                1_000,
                0.0,
                state.sim.rift.occupied_mask_for_bracket(RiftBracket::Recruit, None),
            )
            .unwrap();
            state.sim.rift.rooms.insert(room.party_id, room);
        }
        let err = try_enter_rift(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            leader_id,
            RiftBracket::Recruit,
            Some(npc_pos),
            1_000,
            DEFAULT_AOI_RADIUS,
            false,
            &mut out,
        )
        .expect_err("9th party must be rejected when all 8 standard rooms are occupied");
        assert_eq!(err, RiftEntryError::AllRoomsOccupied.message());
        assert_eq!(fragment_count(&runtime, leader_id), 21);
        assert_eq!(fragment_count(&runtime, member_id), 21);

        // Put our party in room 0 while rooms 1..=8 (including Anakazel room 8) are occupied.
        state.sim.rift.rooms.clear();
        for room_idx in 1..l2_siege_core::rift::RIFT_ROOMS_PER_BRACKET {
            let mut r = RiftRoomState::new_entry(RiftBracket::Recruit, 900 + room_idx as u64, 1_000, 0.0);
            r.room_index = room_idx;
            r.in_boss_room = room_idx == l2_siege_core::rift::RIFT_BOSS_ROOM_INDEX;
            state.sim.rift.rooms.insert(r.party_id, r);
        }
        let entered = try_enter_rift(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            leader_id,
            RiftBracket::Recruit,
            Some(npc_pos),
            1_000,
            DEFAULT_AOI_RADIUS,
            false,
            &mut out,
        )
        .expect("room 0 is still free");
        assert_eq!(entered.room_index, 0);
        let initial_mob_ids = state.sim.rift.room_npcs[&party_id].all_mob_ids();
        let initial_gk = state.sim.rift.room_npcs[&party_id].post_npc_id;
        out.clear();
        let cr_err = try_change_rift_room(
            &runtime.world_data,
            &mut state,
            leader_id,
            2_000,
            DEFAULT_AOI_RADIUS,
            false,
            &mut out,
        )
        .expect_err("change-room must reject when no other room is free");
        assert_eq!(cr_err, RiftChangeRoomError::NoFreeRoomAvailable.message());
        assert!(!state.sim.rift.rooms[&party_id].changed_room_once);
        assert_eq!(state.sim.rift.room_npcs[&party_id].post_npc_id, initial_gk);
        assert_eq!(state.sim.rift.room_npcs[&party_id].all_mob_ids(), initial_mob_ids);
        assert!(out.is_empty(), "rejected full-bracket change-room must not teleport or respawn");

        // Timer expiry also leaves room 0 intact with zero respawn when no other room is free.
        state.sim.rift.next_tick_ms = 0;
        let due = 1_000 + RIFT_ROOM_DURATION_MS + 1;
        tick_rift(&runtime.world_data, &mut state, due, DEFAULT_AOI_RADIUS, false, &mut out);
        assert_eq!(state.sim.rift.rooms[&party_id].room_index, 0);
        assert_eq!(state.sim.rift.rooms[&party_id].rotation_count, 0);
        assert_eq!(state.sim.rift.room_npcs[&party_id].all_mob_ids(), initial_mob_ids);
        let _ = c1;
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rift_standard_mob_respawns_and_cancels_on_exit_while_anakazel_never_respawns() {
        let (dir, runtime, _, _, _) = setup_rift_runtime("respawn");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let std_pid = 701u64;
        let std_room = RiftRoomState::new_entry(RiftBracket::Recruit, std_pid, 1_000, 0.0);
        state.sim.rift.rooms.insert(std_pid, std_room.clone());
        spawn_rift_room_contents(
            &runtime.world_data,
            &mut state,
            std_pid,
            RiftBracket::Recruit,
            0,
            std_room.current_coords(),
            false,
            DEFAULT_AOI_RADIUS,
            false,
            &mut out,
        );
        let old_oid = state.sim.rift.room_npcs[&std_pid].mob_slots[0].npc_id.expect("mob spawned");
        let respawn_ms = state.sim.rift.room_npcs[&std_pid].mob_slots[0].respawn_ms;
        assert!((50_000..=150_000).contains(&respawn_ms), "expected real C4 respawn interval, got {respawn_ms}");

        // Mark standard mob dead; before interval elapses it must NOT respawn.
        state.npc_world.npcs.get_mut(&old_oid).unwrap().dead = true;
        let snap = state.hot_world.get_entity(old_oid).unwrap();
        state.hot_world.set_flags(old_oid, snap.flags & !FLAG_ALIVE);
        state.sim.rift.next_tick_ms = 0;
        tick_rift(&runtime.world_data, &mut state, 10_000, DEFAULT_AOI_RADIUS, false, &mut out);
        assert_eq!(state.sim.rift.room_npcs[&std_pid].mob_slots[0].npc_id, Some(old_oid));
        assert_eq!(state.sim.rift.room_npcs[&std_pid].mob_slots[0].respawn_at_ms, Some(10_000 + respawn_ms));

        // After interval elapses, fresh alive instance spawns in the same slot.
        state.sim.rift.next_tick_ms = 0;
        tick_rift(&runtime.world_data, &mut state, 10_000 + respawn_ms, DEFAULT_AOI_RADIUS, false, &mut out);
        let new_oid = state.sim.rift.room_npcs[&std_pid].mob_slots[0].npc_id.expect("mob respawned");
        assert_ne!(new_oid, old_oid);
        assert!(state.npc_world.npcs.get(&new_oid).is_some_and(|n| !n.dead));
        assert!(state.hot_world.get_entity(new_oid).is_some_and(|s| (s.flags & FLAG_ALIVE) != 0));

        // Kill again, then exit -> pending respawn must be canceled and never spawn into empty room.
        state.npc_world.npcs.get_mut(&new_oid).unwrap().dead = true;
        let nsnap = state.hot_world.get_entity(new_oid).unwrap();
        state.hot_world.set_flags(new_oid, nsnap.flags & !FLAG_ALIVE);
        state.sim.rift.next_tick_ms = 0;
        tick_rift(&runtime.world_data, &mut state, 20_000 + respawn_ms, DEFAULT_AOI_RADIUS, false, &mut out);
        assert!(state.sim.rift.room_npcs[&std_pid].mob_slots[0].respawn_at_ms.is_some());
        let npc_count_before_exit = state.npc_world.npcs.len();
        assert!(exit_party_from_rift(&mut state, std_pid, DEFAULT_AOI_RADIUS, false, "", &mut out));
        let npc_count_after_exit = state.npc_world.npcs.len();
        assert!(npc_count_after_exit < npc_count_before_exit);
        state.sim.rift.next_tick_ms = 0;
        tick_rift(&runtime.world_data, &mut state, 500_000 + respawn_ms, DEFAULT_AOI_RADIUS, false, &mut out);
        assert!(state.sim.rift.room_npcs.get(&std_pid).is_none());
        assert_eq!(state.npc_world.npcs.len(), npc_count_after_exit);

        // Anakazel (10333) killed inside boss room MUST NOT respawn even after 600s.
        let boss_pid = 702u64;
        let mut boss_room = RiftRoomState::new_entry(RiftBracket::Recruit, boss_pid, 1_000, 0.0);
        boss_room.room_index = l2_siege_core::rift::RIFT_BOSS_ROOM_INDEX;
        boss_room.in_boss_room = true;
        boss_room.next_rotate_ms = 10_000_000;
        state.sim.rift.rooms.insert(boss_pid, boss_room.clone());
        spawn_rift_room_contents(
            &runtime.world_data,
            &mut state,
            boss_pid,
            RiftBracket::Recruit,
            l2_siege_core::rift::RIFT_BOSS_ROOM_INDEX,
            boss_room.current_coords(),
            true,
            DEFAULT_AOI_RADIUS,
            false,
            &mut out,
        );
        let boss_oid = state.sim.rift.room_npcs[&boss_pid].mob_slots[0].npc_id.expect("Anakazel spawned");
        assert_eq!(state.sim.rift.room_npcs[&boss_pid].mob_slots[0].respawn_ms, 0);
        state.npc_world.npcs.get_mut(&boss_oid).unwrap().dead = true;
        let bsnap = state.hot_world.get_entity(boss_oid).unwrap();
        state.hot_world.set_flags(boss_oid, bsnap.flags & !FLAG_ALIVE);
        state.sim.rift.next_tick_ms = 0;
        tick_rift(&runtime.world_data, &mut state, 700_000, DEFAULT_AOI_RADIUS, false, &mut out);
        assert_eq!(state.sim.rift.room_npcs[&boss_pid].mob_slots[0].npc_id, Some(boss_oid));
        assert!(state.npc_world.npcs[&boss_oid].dead, "Anakazel must remain dead and never respawn");
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rift_three_player_disconnect_and_pet_data_fragment_exclusion() {
        let (dir, runtime, (c1, leader_id), (c2, member_id), _old_pid) =
            setup_rift_runtime("three_player");
        let npc_pos = (RIFT_OUTPOST.0 as f32, RIFT_OUTPOST.1 as f32, RIFT_OUTPOST.2 as f32);
        let third_id: i64;
        {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless-account-rift3", "test").unwrap();
            let third = st
                .create_character(NewCharacterSpec {
                    username: "headless-account-rift3".to_string(),
                    name: "HeadlessRiftTri".to_string(),
                    sex: 0,
                    race: 0,
                    class_id: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 30,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    loc_x: RIFT_OUTPOST.0,
                    loc_y: RIFT_OUTPOST.1,
                    loc_z: RIFT_OUTPOST.2,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            third_id = third.id;
            let (_, view) = build_user_info_and_view(&third, &runtime.world_data, 0);
            let mut state = runtime.state.lock().unwrap();
            state.sim.parties = super::party::PartyRegistry::default();
            let p3 = state.sim.parties.insert_test_party(
                leader_id,
                0,
                &[
                    (leader_id, "HeadlessRiftOne"),
                    (member_id, "HeadlessRiftTwo"),
                    (third_id, "HeadlessRiftTri"),
                ],
            );
            let mut s = ConnSession::new([0; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(third.username);
            s.actor = Some(view);
            s.party_id = Some(p3);
            state.sessions.get_mut(&c1).unwrap().party_id = Some(p3);
            state.sessions.get_mut(&c2).unwrap().party_id = Some(p3);
            state.hot_world
                .upsert_entity(EntitySpec {
                    entity_id: third_id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    hp_regen: 2.0,
                    mp_regen: 1.0,
                    cp_regen: 1.0,
                    x: npc_pos.0,
                    y: npc_pos.1,
                    z: npc_pos.2,
                    move_speed: 120.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            state.char_to_conn.insert(third_id, 3);
            state.sessions.insert(3, s);
        }

        // Insert a petData-tagged stack of 7079 -> load_level_and_fragments MUST ignore it.
        {
            let st_conn = rusqlite::Connection::open(dir.join("world.sqlite")).unwrap();
            st_conn
                .execute(
                    "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot, petData) VALUES (?1, ?2, 'Fragment of Dimension', 50, 0, 0, 0, '{}')",
                    rusqlite::params![leader_id, i64::from(DIMENSION_FRAGMENT_ID)],
                )
                .unwrap();
        }
        assert_eq!(load_level_and_fragments(&runtime.store, leader_id).unwrap(), (30, 0));

        give_fragments(&runtime, leader_id, 21);
        give_fragments(&runtime, member_id, 21);
        give_fragments(&runtime, third_id, 21);
        let mut out = Vec::new();
        {
            let mut state = runtime.state.lock().unwrap();
            let p3 = state.sim.parties.group_for_char(leader_id).unwrap().0;
            try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .unwrap();
            out.clear();
            super::super::session::despawn_session_actor(&mut state, &runtime.store, 3, &mut out);
            let third_tp_bytes = (third_id as i32).to_le_bytes();
            assert!(
                !out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(3, f) if l2_c4_protocol::framing::unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x28) && b.get(1..5) == Some(&third_tp_bytes)))),
                "disconnecting 3rd member must not receive redundant self TeleportToLocation(0x28)"
            );
            assert!(state.sim.rift.is_party_in_rift(p3), "remaining 2 members must stay inside Rift");
            assert!(state.sessions[&c1].in_rift);
            assert!(state.sessions[&c2].in_rift);
        }
        let st = runtime.store.lock().unwrap();
        let saved = st.character_by_id(third_id).unwrap();
        assert_eq!(
            (saved.loc_x, saved.loc_y, saved.loc_z),
            RIFT_OUTPOST,
            "disconnecting 3rd member must persist RIFT_OUTPOST"
        );
        drop(st);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
