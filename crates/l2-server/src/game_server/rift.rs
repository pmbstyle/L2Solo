#![forbid(unsafe_code)]
//! C4 Dimensional Rift runtime (`rift.passage_access`).
//!
//! All six brackets (Recruit..Hero), party size/level/Dimensional Fragment (`7079`)
//! entry guards, room selection/rotation, strict 1x `change-room` invariant,
//! Anakazel boss room chance, and expiration/exit rules delegate directly to
//! `l2_siege_core::rift`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_speak, encode_teleport_to_location,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_HOSTILE, FLAG_NPC};
use crate::data_loader::{LoadedWorldData, NpcTemplate};
use l2_siege_core::rift::{
    is_dimension_keeper_npc, is_rift_npc, is_rift_post_npc, validate_rift_entry,
    validate_rift_passage, RiftBracket, RiftChangeRoomError, RiftEntryError, RiftEntryInput,
    RiftRoomMove,
    RiftRoomState, RiftTickOutcome, DIMENSION_FRAGMENT_ID, RIFT_MIN_PARTY_SIZE, RIFT_OUTPOST,
};

use crate::persistence::WorldStore;

use super::*;

/// System-channel chat type for party notifications.
const CHAT_SYSTEM: i32 = 10;
/// Throttled Rift timer sweep interval (1 Hz).
const RIFT_TICK_INTERVAL_MS: i64 = 1_000;
/// Maximum 3D interaction range for Rift Post and Dimension Keeper NPCs.
const NPC_INTERACT_RANGE_3D: f64 = 250.0;

/// Runtime Dimensional Rift state stored on `WorldSim`.
/// Dynamic NPC handles spawned inside one active Dimensional Rift room.
#[derive(Default)]
pub(super) struct RiftRoomNpcs {
    pub post_npc_id: Option<u32>,
    pub mob_ids: Vec<u32>,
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
    let head = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.head))
        .unwrap_or(0);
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
    let tp_pkt = encode_teleport_to_location(player_id as i32, dest.0, dest.1, dest.2, head);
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
    let mut ids = npcs.mob_ids;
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
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let npc_id = state.npc_world.allocate_id();
    let max_hp = tmpl.effective_max_hp() as f32;
    let flags = if hostile {
        FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE
    } else {
        FLAG_ALIVE | FLAG_NPC
    };
    let now_u64 = state.wall_clock.now_ms();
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
        aggro_radius: if hostile { if tmpl.raid_boss { 220.0 } else { 120.0 } } else { 0.0 },
        aggro_eligible_at_ms: now_u64,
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
    }
}

fn spawn_rift_room_contents(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    party_id: u64,
    bracket: RiftBracket,
    dest: (i32, i32, i32),
    in_boss_room: bool,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    despawn_room_npcs(state, party_id, outbound);

    let post_id = bracket.post_npc_id();
    let post_tmpl = world_data
        .npc_templates
        .get(&post_id)
        .cloned()
        .unwrap_or_else(|| {
            Arc::new(synthetic_npc_template(
                post_id,
                &format!("Rift Post {}", bracket.label()),
                "",
                "Npc",
            ))
        });
    let post_npc_id = spawn_dynamic_rift_npc(
        state,
        post_tmpl,
        dest.0 + 60,
        dest.1,
        dest.2,
        0,
        false,
        aoi_radius,
        show_monster_level,
        outbound,
    );

    let (min_lvl, max_lvl) = bracket.level_range();
    let mut mob_ids = Vec::new();
    if in_boss_room {
        let boss_id = bracket.boss_npc_id();
        let boss_tmpl = world_data
            .npc_templates
            .get(&boss_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut t = synthetic_npc_template(
                    boss_id,
                    "Anakazel",
                    "Rift Boss",
                    "RaidBoss",
                );
                t.level = max_lvl;
                t.hostile = true;
                t.raid_boss = true;
                t.max_hp = 12_000.0 + f64::from(bracket.index()) * 8_000.0;
                t.p_atk = 180.0 + f64::from(bracket.index()) * 140.0;
                t.p_def = 140.0 + f64::from(bracket.index()) * 70.0;
                t.m_def = 120.0 + f64::from(bracket.index()) * 60.0;
                t.corpse_time_ms = 5_000;
                Arc::new(t)
            });
        if let Some(id) = spawn_dynamic_rift_npc(
            state,
            boss_tmpl,
            dest.0 - 120,
            dest.1 + 80,
            dest.2,
            0,
            true,
            aoi_radius,
            show_monster_level,
            outbound,
        ) {
            mob_ids.push(id);
        }
    } else {
        let wave_offsets = [(-90, 0), (140, 210), (-140, 220), (0, -240)];
        // Real C4 Catacomb/Purgatory monster templates so wire display IDs exist in client npcgrp.dat.
        let wave_id = match bracket {
            RiftBracket::Recruit => 1141,   // Catacomb Serpent (Lv 28)
            RiftBracket::Soldier => 1148,   // Catacomb Liviona (Lv 44)
            RiftBracket::Officer => 1152,   // Purgatory Wisp (Lv 53)
            RiftBracket::Captain => 1156,   // Purgatory Shadow (Lv 61)
            RiftBracket::Commander => 1159, // Purgatory Gargoyle (Lv 68)
            RiftBracket::Hero => 1160,      // Purgatory Liviona (Lv 71)
        };
        let mob_tmpl = world_data
            .npc_templates
            .get(&wave_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut t = synthetic_npc_template(
                    wave_id,
                    &format!("Rift Invader {}", bracket.label()),
                    "",
                    "Monster",
                );
                t.display_id = Some(wave_id);
                t.level = min_lvl;
                t.hostile = true;
                t.max_hp = 260.0 + f64::from(bracket.index()) * 350.0;
                t.p_atk = 28.0 + f64::from(bracket.index()) * 32.0;
                t.p_def = 85.0 + f64::from(bracket.index()) * 45.0;
                t.m_def = 75.0 + f64::from(bracket.index()) * 40.0;
                t.corpse_time_ms = 3_000;
                Arc::new(t)
            });
        for (dx, dy) in wave_offsets {
            if let Some(id) = spawn_dynamic_rift_npc(
                state,
                Arc::clone(&mob_tmpl),
                dest.0 + dx,
                dest.1 + dy,
                dest.2,
                0,
                true,
                aoi_radius,
                show_monster_level,
                outbound,
            ) {
                mob_ids.push(id);
            }
        }
    }

    state
        .sim
        .rift
        .room_npcs
        .insert(party_id, RiftRoomNpcs { post_npc_id, mob_ids });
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
/// `talk` does not refer to that room's spawned bracket Rift Post NPC.
fn active_room_matches_talk_npc(state: &WorldState, char_id: i64, talk: &ActiveNpcTalk) -> bool {
    let Some((party_id, _)) = state.sim.parties.group_for_char(char_id) else {
        return true;
    };
    let Some(room) = state.sim.rift.room_for_party(party_id) else {
        return true;
    };
    if room.bracket.post_npc_id() != talk.self_id {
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
            let (level, held) = load_level_and_fragments(&runtime.store, char_id);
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
                conn_id,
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
            if !is_rift_post_npc(talk.self_id)
                || !active_room_matches_talk_npc(state, char_id, &talk)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            match try_change_rift_room(
                &runtime.world_data,
                state,
                conn_id,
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
            if !is_rift_post_npc(talk.self_id)
                || !active_room_matches_talk_npc(state, char_id, &talk)
            {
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

fn load_level_and_fragments(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> (i32, i64) {
    let Ok(st) = store.lock() else {
        return (0, 0);
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return (0, 0);
    };
    let held: i64 = ch
        .items
        .iter()
        .filter(|it| it.self_id == DIMENSION_FRAGMENT_ID && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add);
    (ch.level, held)
}

#[allow(clippy::too_many_arguments)]
fn try_enter_rift(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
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
    let mut all_alive = true;
    for &mid in &members {
        // Every party member must be online in-world, alive, non-busy, and near the Rift Post.
        let Some(&mconn) = state.char_to_conn.get(&mid) else {
            return Err("All party members must be online to enter the Dimensional Rift.".to_string());
        };
        let Some((lvl, busy)) = state
            .sessions
            .get(&mconn)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                Some((actor.level, session_is_busy(s, actor, now_wall_ms)))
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
        member_levels.push(lvl);
    }

    let (_, fragments_held) = load_level_and_fragments(store, char_id);
    let required = validate_rift_entry(RiftEntryInput {
        bracket,
        is_in_party,
        is_leader,
        already_in_rift,
        member_levels: &member_levels,
        all_alive,
        fragments_held,
    })
    .map_err(|err| err.message().to_string())?;

    // Atomic IMMEDIATE tx debit of Dimensional Fragments (7079); split-stack safe.
    let debit_result = {
        let mut st = store
            .lock()
            .map_err(|_| "Storage unavailable while debiting Fragments of Dimension.".to_string())?;
        st.exchange_items(char_id, &[(DIMENSION_FRAGMENT_ID, required)], &[])
    };
    if debit_result.is_err() {
        return Err("Insufficient Fragments of Dimension.".to_string());
    }
    super::items::refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        conn_id,
        false,
        false,
        true,
        outbound,
    );

    let room_rng = state.npc_world.rng.next_f64();
    let mut room = RiftRoomState::new_entry(bracket, party_id, now_ms, room_rng);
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
            "Entered the {} Dimensional Rift (Room {}). Consumed {required} Fragments of Dimension.",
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
    _conn_id: u64,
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
    let (bracket, mv) = {
        let Some(room) = state.sim.rift.rooms.get_mut(&party_id) else {
            return Err(RiftChangeRoomError::NotInRift.message());
        };
        let mv = room
            .try_change_room(now_ms, room_rng, boss_rng)
            .map_err(|err| err.message())?;
        (room.bracket, mv)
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
    if disbanded || remaining_members.len() < RIFT_MIN_PARTY_SIZE {
        let mut all_to_exit = remaining_members.to_vec();
        all_to_exit.push(removed_char_id);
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

/// Called from `session.rs::despawn_session_actor` to ensure the disconnecting
/// session's Rift flag is cleared cleanly.
pub(super) fn on_session_removed(state: &mut WorldState, conn_id: u64) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.in_rift = false;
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
        let (bracket, outcome) = match state.sim.rift.rooms.get_mut(&party_id) {
            Some(room) => (room.bracket, room.tick_timer(now_ms, room_rng, boss_rng)),
            None => continue,
        };
        match outcome {
            RiftTickOutcome::Unchanged => {}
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
            "{} Rift (Lv {min}-{max}) — Cost: {} Fragments of Dimension.<br>",
            bracket.label(),
            bracket.fragment_cost()
        ));
        html.push_str(&format!(
            "<a action=\"bypass -h rift enter {}\">Enter {} Rift</a><br>",
            bracket.slug(),
            bracket.label()
        ));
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
        store.set_world_data(world_data.clone());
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

        // 2. Runtime negative controls: missing fragments, non-leader entry, wrong bracket level, member too far.
        {
            let mut state = runtime.state.lock().unwrap();
            assert!(try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                c1,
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

        give_fragments(&runtime, leader_id, 10);
        give_fragments(&runtime, leader_id, 10); // 20 total
        give_fragments(&runtime, member_id, 20);
        {
            let mut state = runtime.state.lock().unwrap();
            // Non-leader gets NotPartyLeader even when another member is far away.
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0 + 500.0, npc_pos.1, npc_pos.2);
            let nl_err = try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                c2,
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
            assert_eq!(fragment_count(&runtime, member_id), 20);

            assert!(try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                c1,
                leader_id,
                RiftBracket::Hero,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .is_err(), "wrong bracket level must be rejected");
            assert_eq!(fragment_count(&runtime, leader_id), 20);

            let _ = state.hot_world.set_position(member_id as u32, npc_pos.0 + 500.0, npc_pos.1, npc_pos.2);
            let res = try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                c1,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            assert!(res.is_err());
            assert_eq!(fragment_count(&runtime, leader_id), 20);
            let _ = state.hot_world.set_position(member_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
        }

        // 3. Valid entry debits 18 fragments atomically via IMMEDIATE tx (including split stacks).
        {
            let mut st = runtime.store.lock().unwrap();
            // Add a second distinct stack row by manually splitting/adding with raw SQL.
            let ch = st.character_by_id(leader_id).unwrap();
            let first = ch.items.iter().find(|i| i.self_id == DIMENSION_FRAGMENT_ID).unwrap().id;
            st.record_item_amount(leader_id, first, 10, true).unwrap();
            drop(st);
            let st_conn = rusqlite::Connection::open(dir.join("world.sqlite")).unwrap();
            st_conn
                .execute(
                    "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) VALUES (?1, ?2, 'Fragment of Dimension', 10, 0, 0, 0)",
                    rusqlite::params![leader_id, i64::from(DIMENSION_FRAGMENT_ID)],
                )
                .unwrap();
        }
        {
            let mut state = runtime.state.lock().unwrap();
            state.sessions.get_mut(&c1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8488,
                object_id: 88_001,
                name: "Rift Post Recruit".to_string(),
                title: String::new(),
            });
            out.clear();
            let room = try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                c1,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .expect("valid entry must succeed across split stacks");
            assert_eq!(room.bracket, RiftBracket::Recruit);
            assert!(state.sessions[&c1].in_rift);
            assert!(state.sessions[&c2].in_rift);
            assert!(
                state.sessions[&c1].active_npc_talk.is_none(),
                "Rift entry teleport must clear stale active_npc_talk"
            );
            assert!(
                out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(cid, f) if *cid == c1 && l2_c4_protocol::framing::unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x1b))),
                "Rift entry debit must emit ItemsList(0x1b) to party leader"
            );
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
        assert_eq!(fragment_count(&runtime, leader_id), 2, "split-stack debit leaves exactly 2");

        // 4. Wrong post object_id (outpost 8488) & wrong bracket (Hero 8493) reject change-room/exit;
        //    real in-room Rift Post rejects non-leader exit.
        {
            let mut state = runtime.state.lock().unwrap();
            let room_post_oid = state.sim.rift.room_npcs[&party_id].post_npc_id.expect("in-room post spawned");
            let room_post_snap = state.hot_world.get_entity(room_post_oid).expect("in-room post entity");
            spawn_rift_npc(&runtime.world_data, &mut state, 88_004, 8493, npc_pos.0, npc_pos.1, npc_pos.2);
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            for (oid, sid, label) in [
                (88_001, 8488, "outpost Recruit post (wrong object_id)"),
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
                self_id: 8488,
                object_id: room_post_oid,
                name: "Rift Post Recruit".to_string(),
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
            assert!(try_change_rift_room(&runtime.world_data, &mut state, c1, leader_id, 2_000, DEFAULT_AOI_RADIUS, false, &mut out).is_ok());
            assert!(try_change_rift_room(&runtime.world_data, &mut state, c1, leader_id, 3_000, DEFAULT_AOI_RADIUS, false, &mut out).is_err());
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
        give_fragments(&runtime, leader_id, 20);
        {
            let mut state = runtime.state.lock().unwrap();
            let _ = state.hot_world.set_position(leader_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            let _ = state.hot_world.set_position(member_id as u32, npc_pos.0, npc_pos.1, npc_pos.2);
            try_enter_rift(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                c1,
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

        // 8. Party shrinking below 2 via on_party_member_removed exits remaining member cleanly.
        give_fragments(&runtime, leader_id, 20);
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
                c1,
                leader_id,
                RiftBracket::Recruit,
                Some(npc_pos),
                200_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .unwrap();
            on_party_member_removed(&mut state, party_id, member_id, &[leader_id], false, &mut out);
            assert!(!state.sim.rift.is_party_in_rift(party_id));
            assert!(!state.sessions[&c1].in_rift);
            assert!(!state.sessions[&c2].in_rift);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rift_wave_spawns_use_real_c4_npc_templates() {
        let (dir, runtime, _, _, _) = setup_rift_runtime("wave_tmpl");
        let expected = [
            (RiftBracket::Recruit, 1141u32),
            (RiftBracket::Soldier, 1148u32),
            (RiftBracket::Officer, 1152u32),
            (RiftBracket::Captain, 1156u32),
            (RiftBracket::Commander, 1159u32),
            (RiftBracket::Hero, 1160u32),
        ];
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        for (idx, (bracket, tid)) in expected.into_iter().enumerate() {
            let tmpl = runtime
                .world_data
                .npc_templates
                .get(&tid)
                .unwrap_or_else(|| panic!("missing real C4 template {tid} for {bracket:?}"));
            assert_eq!(tmpl.disp_self_id(), 1_000_000 + tid as i32);
            let pid = 500 + idx as u64;
            spawn_rift_room_contents(
                &runtime.world_data,
                &mut state,
                pid,
                bracket,
                (-114_000, -181_000, -6_750),
                false,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            let mobs = &state.sim.rift.room_npcs[&pid].mob_ids;
            assert_eq!(mobs.len(), 4);
            for &oid in mobs {
                let npc = &state.npc_world.npcs[&oid];
                assert_eq!(npc.template.self_id, tid);
                assert_eq!(npc.template.disp_self_id(), 1_000_000 + tid as i32);
            }
            despawn_room_npcs(&mut state, pid, &mut out);
        }
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
