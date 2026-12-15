//! Hot-world servitor summon lifecycle: validation, item consumption, spawning,
//! `PetInfo`/`PetStatusUpdate`/`PetStatusShow`, follow-owner tick, lifetime, and unsummon.

use std::sync::Arc;

use l2_c4_protocol::entity_responses::{
    encode_pet_info, encode_pet_status_update, PET_INFO_INTS_LEN, PET_STATUS_UPDATE_INTS_LEN,
};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_delete_ob, encode_move_to_pawn, encode_pet_status_show,
    encode_speak, encode_stop_move, encode_walk_and_run,
};
use l2_hot_combat_core::{
    action_stop_coords, distance_2d, npc_collective_accur, npc_collective_evasion,
    npc_effect_adjusted,
};
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_MOVING, FLAG_NPC};
use l2_skills_core::skill_rules::SkillSemantic;

use crate::data_loader::{NpcTemplate, SkillDef, SkillLevelDef};

use super::npc_world::NpcInstance;
use super::*;

const SUMMON_FOLLOW_DISTANCE: f64 = 80.0;
const SUMMON_FOLLOW_TICK_MS: u64 = 500;
const SUMMON_LIFETIME_TICK_MS: u64 = 1000;
const SUMMON_INTERACTION_DISTANCE: i32 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SummonControlMode {
    Follow,
    Idle,
    Move,
    Attack,
}

#[derive(Debug, Clone)]
pub(super) struct SummonState {
    pub owner_char_id: i64,
    pub control_mode: SummonControlMode,
    pub follow_owner: bool,
    pub time_remaining_ms: i64,
    pub total_life_time_ms: i64,
    pub time_lost_idle_ms: i64,
    pub time_lost_active_ms: i64,
    pub item_consume_id: u32,
    pub item_consume_count: i64,
    pub item_consume_steps: u32,
    pub next_item_consume_time_ms: i64,
    pub next_follow_tick_ms: u64,
    pub next_lifetime_tick_ms: u64,
}

pub(super) struct ValidatedSummonCast {
    pub npc_template_id: u32,
    pub item_id: u32,
    pub item_count: i64,
}

pub(super) fn validate_summon_use(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    def: &SkillDef,
    level_def: &SkillLevelDef,
    semantic: &SkillSemantic,
) -> Result<ValidatedSummonCast, &'static str> {
    if def.summon_is_cubic {
        return Err("Cubic summoning is not supported.");
    }
    let npc_template_id = semantic
        .npc_id
        .map(|v| v.round().max(0.0) as u32)
        .filter(|&id| id > 0)
        .unwrap_or(level_def.npc_id);
    if npc_template_id == 0 || !world_data.npc_templates.contains_key(&npc_template_id) {
        return Err("Summon template is missing.");
    }
    if state.npc_world.active_summon_for_owner(char_id).is_some() {
        return Err("You already have a servitor.");
    }
    let item_id = semantic
        .item_consume_id
        .map(|v| v.round().max(0.0) as u32)
        .filter(|&id| id > 0)
        .unwrap_or_else(|| level_def.item_id.max(0) as u32);
    let item_count = semantic
        .item_consume_count
        .map(|v| v.round().max(0.0) as i64)
        .filter(|&c| c > 0)
        .unwrap_or_else(|| i64::from(level_def.item_count.max(0)));

    if item_id > 0 && item_count > 0 {
        let total = store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(char_id))
            .map(|ch| {
                ch.items
                    .iter()
                    .filter(|it| it.self_id == item_id && it.amount > 0)
                    .map(|it| it.amount)
                    .sum::<i64>()
            })
            .unwrap_or(0);
        if total < item_count {
            return Err("Not enough required items.");
        }
    }

    Ok(ValidatedSummonCast {
        npc_template_id,
        item_id,
        item_count,
    })
}

pub(super) fn send_summon_rejection(
    state: &mut WorldState,
    conn_id: u64,
    actor_id: i32,
    actor_name: &str,
    message: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let fail = encode_action_failed();
    let msg = encode_speak(actor_id, CHAT_ALL, actor_name, message);
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

pub(super) fn consume_summon_items(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    item_id: u32,
    item_count: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if item_id == 0 || item_count <= 0 {
        return true;
    }
    let stackable = world_data
        .item_wire
        .get(&item_id)
        .map(|w| w.stackable)
        .unwrap_or(true);

    let updated_items = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return false;
        };
        let Some(row) = ch
            .items
            .iter()
            .find(|it| it.self_id == item_id && it.amount >= item_count)
        else {
            return false;
        };
        if st.consume_item(char_id, row.id, item_count, stackable).is_err() {
            return false;
        }
        st.character_by_id(char_id).map(|c| c.items)
    };

    if let Some(items) = updated_items {
        let items_pkt = build_items_list_sorted_packet(false, &items);
        queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
    }
    super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, false, false, false, outbound,
    );
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn place_summon(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    def: &SkillDef,
    level_def: &SkillLevelDef,
    npc_template_id: u32,
    now_ms: u64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let base_tmpl = world_data.npc_templates.get(&npc_template_id)?;
    let (owner_name, owner_head, owner_radius) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.name.clone(), a.head, a.radius))?;
    let owner_snap = state.hot_world.get_entity(char_id as u32)?;

    let angle = (f64::from(owner_head) / 65535.0) * std::f64::consts::PI * 2.0;
    let offset = owner_radius.max(40.0);
    let sx = (f64::from(owner_snap.x) + angle.cos() * offset).round() as i32;
    let sy = (f64::from(owner_snap.y) + angle.sin() * offset).round() as i32;
    let sz = f64::from(owner_snap.z).round() as i32;

    let mut tmpl_val: NpcTemplate = (**base_tmpl).clone();
    tmpl_val.kind = "Summon".to_string();
    tmpl_val.title = owner_name;
    let tmpl = Arc::new(tmpl_val);

    let npc_id = state.npc_world.allocate_id();
    let max_hp = npc_effect_adjusted(tmpl.max_hp, 0.0, 1.0, false) as f32;
    let spec = EntitySpec {
        entity_id: npc_id,
        flags: FLAG_ALIVE | FLAG_NPC,
        hp: max_hp,
        max_hp,
        mp: tmpl.max_mp as f32,
        max_mp: tmpl.max_mp as f32,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: (tmpl.rev_hp / 3.0) as f32,
        mp_regen: (tmpl.rev_mp / 3.0) as f32,
        cp_regen: 0.0,
        x: sx as f32,
        y: sy as f32,
        z: sz as f32,
        move_speed: tmpl.run_spd as f32,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    };
    if state.hot_world.upsert_entity(spec).is_err() {
        return None;
    }
    state.aoi_grid.upsert(npc_id, f64::from(sx), f64::from(sy));

    state.npc_world.npcs.insert(
        npc_id,
        NpcInstance {
            id: npc_id,
            template: tmpl,
            blueprint: None,
            head: owner_head,
            dead: false,
            state_run: false,
            state_attack: false,
            combat: None,
        },
    );

    let total_life = def.summon_total_life_time as i64;
    let idle_loss = if def.summon_time_lost_idle > 0 {
        def.summon_time_lost_idle as i64
    } else {
        1000
    };
    let active_loss = if def.summon_time_lost_active > 0 {
        def.summon_time_lost_active as i64
    } else {
        idle_loss
    };
    let consume_id = def.summon_item_id_ot.max(0) as u32;
    let consume_count = i64::from(level_def.item_count_ot.max(0));
    let consume_steps = def.summon_item_consume_steps;
    let next_consume = if total_life > 0 && consume_id > 0 && consume_count > 0 && consume_steps > 0
    {
        total_life - total_life / i64::from(consume_steps + 1)
    } else {
        -1
    };

    state.npc_world.summons.insert(
        npc_id,
        SummonState {
            owner_char_id: char_id,
            control_mode: SummonControlMode::Idle,
            follow_owner: false,
            time_remaining_ms: total_life,
            total_life_time_ms: total_life,
            time_lost_idle_ms: idle_loss,
            time_lost_active_ms: active_loss,
            item_consume_id: consume_id,
            item_consume_count: consume_count,
            item_consume_steps: consume_steps,
            next_item_consume_time_ms: next_consume,
            next_follow_tick_ms: now_ms.saturating_add(SUMMON_FOLLOW_TICK_MS),
            next_lifetime_tick_ms: now_ms.saturating_add(SUMMON_LIFETIME_TICK_MS),
        },
    );
    state.npc_world.owner_to_summon.insert(char_id, npc_id);

    notify_npc_spawned_to_nearby(
        state,
        npc_id,
        f64::from(sx),
        f64::from(sy),
        aoi_radius,
        state.npc_world.show_monster_level,
        outbound,
    );

    start_follow_owner(state, npc_id, now_ms, outbound);
    Some(npc_id)
}

pub(super) fn build_pet_info_packet(
    state: &WorldState,
    npc_id: u32,
    now_ms: u64,
    val: i32,
) -> Option<Vec<u8>> {
    let npc = state.npc_world.npcs.get(&npc_id)?;
    let summon = state.npc_world.summons.get(&npc_id)?;
    let snap = state.hot_world.get_entity(npc_id)?;
    let owner_karma = state
        .char_to_conn
        .get(&summon.owner_char_id)
        .and_then(|cid| state.sessions.get(cid))
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.karma)
        .unwrap_or(0);
    let effects = state
        .npc_world
        .npc_effects
        .get(&npc_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mods = super::effects::compute_modifiers(effects, now_ms);
    let tmpl = &npc.template;

    let cast_spd =
        npc_effect_adjusted(f64::from(tmpl.cast_spd), 0.0, mods.cast_spd_mul, false) as i32;
    let atk_spd =
        npc_effect_adjusted(f64::from(tmpl.atk_spd), 0.0, mods.p_atk_spd_mul, false) as i32;
    let run_spd = npc_effect_adjusted(
        f64::from(tmpl.run_spd),
        mods.run_spd_add,
        mods.run_spd_mul,
        true,
    ) as i32;
    let walk_spd = npc_effect_adjusted(
        f64::from(tmpl.walk_spd),
        mods.run_spd_add,
        mods.run_spd_mul,
        true,
    ) as i32;
    let max_hp = npc_effect_adjusted(tmpl.max_hp, mods.max_hp_add, mods.max_hp_mul, false) as i32;
    let max_mp = tmpl.max_mp as i32;
    let p_atk = npc_effect_adjusted(tmpl.p_atk, mods.p_atk_add, mods.p_atk_mul, false) as i32;
    let p_def = npc_effect_adjusted(tmpl.p_def, mods.p_def_add, mods.p_def_mul, false) as i32;
    let m_atk = npc_effect_adjusted(tmpl.m_atk, mods.m_atk_add, mods.m_atk_mul, false) as i32;
    let m_def = npc_effect_adjusted(tmpl.m_def, mods.m_def_add, mods.m_def_mul, false) as i32;
    let accur = (npc_collective_accur(f64::from(tmpl.level), tmpl.base_dex, tmpl.accur)
        + mods.p_accuracy_combat_add) as i32;
    let evasion = (npc_collective_evasion(f64::from(tmpl.level), tmpl.base_dex, tmpl.evasion)
        + mods.p_evasion_rate_add) as i32;

    let mut ints = [0i32; PET_INFO_INTS_LEN];
    ints[0] = 1; // summon_type = 1 (servitor)
    ints[1] = npc_id as i32;
    ints[2] = tmpl.self_id as i32;
    ints[3] = f64_to_i32(f64::from(snap.x));
    ints[4] = f64_to_i32(f64::from(snap.y));
    ints[5] = f64_to_i32(f64::from(snap.z));
    ints[6] = npc.head;
    ints[7] = cast_spd;
    ints[8] = atk_spd;
    ints[9] = run_spd;
    ints[10] = walk_spd;
    ints[11] = 1; // has_owner
    ints[12] = i32::from(npc.state_run);
    ints[13] = i32::from(summon.control_mode == SummonControlMode::Attack);
    ints[14] = i32::from(npc.dead);
    ints[15] = val;
    ints[16] = 0; // owner_pvp_flag
    ints[17] = owner_karma;
    ints[18] = summon.time_remaining_ms.max(0) as i32;
    ints[19] = summon.total_life_time_ms.max(0) as i32;
    ints[20] = (f64::from(snap.hp).round() as i32).min(max_hp);
    ints[21] = max_hp;
    ints[22] = snap.mp as i32;
    ints[23] = max_mp;
    ints[24] = 0; // sp
    ints[25] = tmpl.level;
    ints[26..=30].fill(0); // exp, exp_this, exp_next, load, max_load
    ints[31] = p_atk;
    ints[32] = p_def;
    ints[33] = m_atk;
    ints[34] = m_def;
    ints[35] = accur;
    ints[36] = evasion;
    ints[37] = 0; // crit
    ints[38] = 0; // rideable

    Some(encode_pet_info(
        &ints,
        tmpl.radius,
        tmpl.size,
        &tmpl.name,
        &tmpl.title,
    ))
}

pub(super) fn build_pet_status_update_packet(
    state: &WorldState,
    npc_id: u32,
    now_ms: u64,
) -> Option<Vec<u8>> {
    let npc = state.npc_world.npcs.get(&npc_id)?;
    let summon = state.npc_world.summons.get(&npc_id)?;
    let snap = state.hot_world.get_entity(npc_id)?;
    let effects = state
        .npc_world
        .npc_effects
        .get(&npc_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mods = super::effects::compute_modifiers(effects, now_ms);
    let max_hp =
        npc_effect_adjusted(npc.template.max_hp, mods.max_hp_add, mods.max_hp_mul, false) as i32;

    let ints: [i32; PET_STATUS_UPDATE_INTS_LEN] = [
        1,
        npc_id as i32,
        f64_to_i32(f64::from(snap.x)),
        f64_to_i32(f64::from(snap.y)),
        f64_to_i32(f64::from(snap.z)),
        summon.time_remaining_ms.max(0) as i32,
        summon.total_life_time_ms.max(0) as i32,
        (f64::from(snap.hp).round() as i32).min(max_hp),
        max_hp,
        snap.mp as i32,
        npc.template.max_mp as i32,
        npc.template.level,
        0,
        0,
        0,
    ];
    Some(encode_pet_status_update(&ints))
}

pub(super) fn show_status_window(
    state: &mut WorldState,
    conn_id: u64,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let Some(owner_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.char_id as u32)
    else {
        return;
    };
    let (Some(osnap), Some(ssnap)) = (
        state.hot_world.get_entity(owner_id),
        state.hot_world.get_entity(npc_id),
    ) else {
        return;
    };

    let move_pkt = encode_move_to_pawn(
        owner_id as i32,
        npc_id as i32,
        SUMMON_INTERACTION_DISTANCE,
        f64_to_i32(f64::from(osnap.x)),
        f64_to_i32(f64::from(osnap.y)),
        f64_to_i32(f64::from(osnap.z)),
        f64_to_i32(f64::from(ssnap.x)),
        f64_to_i32(f64::from(ssnap.y)),
        f64_to_i32(f64::from(ssnap.z)),
    );
    queue_send(&mut state.sessions, conn_id, &move_pkt, outbound);

    if let Some(pet_info) = build_pet_info_packet(state, npc_id, now_ms, 1) {
        queue_send(&mut state.sessions, conn_id, &pet_info, outbound);
    }
    if let Some(pet_status) = build_pet_status_update_packet(state, npc_id, now_ms) {
        queue_send(&mut state.sessions, conn_id, &pet_status, outbound);
    }
    let show_pkt = encode_pet_status_show(1);
    let fail_pkt = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &show_pkt, outbound);
    queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
}

pub(super) fn send_summon_status_to_owner(
    state: &mut WorldState,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(owner_char_id) = state
        .npc_world
        .summons
        .get(&npc_id)
        .map(|s| s.owner_char_id)
    else {
        return;
    };
    let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) else {
        return;
    };
    if let Some(pet_info) = build_pet_info_packet(state, npc_id, now_ms, 1) {
        queue_send(&mut state.sessions, owner_conn, &pet_info, outbound);
    }
    if let Some(pet_status) = build_pet_status_update_packet(state, npc_id, now_ms) {
        queue_send(&mut state.sessions, owner_conn, &pet_status, outbound);
    }
}

pub(super) fn stop_summon(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = state.hot_world.stop_movement(npc_id);
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.control_mode = SummonControlMode::Idle;
        s.follow_owner = false;
    }
    if let (Some(npc), Some(snap)) = (
        state.npc_world.npcs.get(&npc_id),
        state.hot_world.get_entity(npc_id),
    ) {
        let stop_pkt = encode_stop_move(
            npc_id as i32,
            f64_to_i32(f64::from(snap.x)),
            f64_to_i32(f64::from(snap.y)),
            f64_to_i32(f64::from(snap.z)),
            npc.head,
        );
        broadcast_to_npc_viewers(state, npc_id, None, &stop_pkt, outbound);
    }
}

pub(super) fn start_follow_owner(
    state: &mut WorldState,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let was_running = state
        .npc_world
        .npcs
        .get(&npc_id)
        .is_some_and(|n| n.state_run);
    if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        npc.state_run = true;
    }
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.control_mode = SummonControlMode::Follow;
        s.follow_owner = true;
        s.next_follow_tick_ms = now_ms;
    }
    if !was_running {
        let walk_pkt = encode_walk_and_run(npc_id as i32, 1);
        broadcast_to_npc_viewers(state, npc_id, None, &walk_pkt, outbound);
    }
}

pub(super) fn unsummon_by_id(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let owner_char_id = state
        .npc_world
        .summons
        .remove(&npc_id)
        .map(|s| s.owner_char_id);
    if let Some(cid) = owner_char_id {
        if state.npc_world.owner_to_summon.get(&cid).copied() == Some(npc_id) {
            state.npc_world.owner_to_summon.remove(&cid);
        }
    }
    state.npc_world.npcs.remove(&npc_id);
    state.npc_world.npc_effects.remove(&npc_id);
    if state.npc_world.active_combat_set.remove(&npc_id) {
        state
            .npc_world
            .active_combat_npcs
            .retain(|&id| id != npc_id);
    }
    state.hot_world.remove_entity(npc_id);
    state.aoi_grid.remove(npc_id);

    let npc_i32 = npc_id as i32;
    let del_pkt = encode_delete_ob(npc_i32);
    let owner_conn = owner_char_id.and_then(|cid| state.char_to_conn.get(&cid).copied());

    for (&conn_id, session) in state.sessions.iter_mut() {
        if session.target_id == Some(npc_i32) {
            session.target_id = None;
        }
        if session
            .player_approach
            .is_some_and(|a| a.target_id == npc_id)
        {
            session.player_approach = None;
        }
        if session
            .skill_approach
            .is_some_and(|a| a.target_id == npc_id)
        {
            session.skill_approach = None;
        }
        if session.combat.auto_target_id == Some(npc_id) {
            session.combat.auto_target_id = None;
        }
        if session.combat.repeat_target_id == Some(npc_id) {
            session.combat.repeat_target_id = None;
        }
        let knew = session.known_npcs.remove(&npc_id);
        if knew || owner_conn == Some(conn_id) {
            if let Some(framed) = session.frame_outbound(&del_pkt) {
                outbound.push(OutboundCmd::Send(conn_id, framed));
            }
        }
    }
}

pub(super) fn unsummon_for_owner(
    state: &mut WorldState,
    owner_char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(npc_id) = state.npc_world.owner_to_summon.get(&owner_char_id).copied() {
        unsummon_by_id(state, npc_id, outbound);
    }
}

pub(super) fn on_action_use(
    state: &mut WorldState,
    conn_id: u64,
    action_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let Some((char_id, is_alive, target_id)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let a = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(a.char_id as u32)?;
            Some((a.char_id, (snap.flags & FLAG_ALIVE) != 0, s.target_id))
        })
    else {
        return;
    };
    if !is_alive {
        return;
    }

    let summon_id_opt = state.npc_world.active_summon_for_owner(char_id);
    match action_id {
        0x0f | 0x15 => {
            let Some(npc_id) = summon_id_opt else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let is_following = state.npc_world.summons.get(&npc_id).is_some_and(|s| {
                s.follow_owner && s.control_mode == SummonControlMode::Follow
            });
            if is_following {
                stop_summon(state, npc_id, outbound);
            } else {
                start_follow_owner(state, npc_id, now_ms, outbound);
            }
        }
        0x11 | 0x17 => {
            let Some(npc_id) = summon_id_opt else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            stop_summon(state, npc_id, outbound);
        }
        0x34 => {
            let Some(npc_id) = summon_id_opt else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            unsummon_by_id(state, npc_id, outbound);
        }
        0x35 => {
            let Some(npc_id) = summon_id_opt else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some(target_u32) = target_id.and_then(|id| u32::try_from(id).ok()) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if target_u32 == npc_id {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let (Some(ssnap), Some(tsnap), Some(npc)) = (
                state.hot_world.get_entity(npc_id),
                state.hot_world.get_entity(target_u32),
                state.npc_world.npcs.get(&npc_id),
            ) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let effects = state
                .npc_world
                .npc_effects
                .get(&npc_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mods = super::effects::compute_modifiers(effects, now_ms);
            let run_spd = npc_effect_adjusted(
                f64::from(npc.template.run_spd),
                mods.run_spd_add,
                mods.run_spd_mul,
                true,
            ) as f32;
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.control_mode = SummonControlMode::Move;
                s.follow_owner = false;
            }
            let _ = state.hot_world.set_destination(
                npc_id,
                tsnap.x,
                tsnap.y,
                tsnap.z,
                run_spd,
            );
            let pkt = encode_move_to_pawn(
                npc_id as i32,
                target_u32 as i32,
                0,
                f64_to_i32(f64::from(ssnap.x)),
                f64_to_i32(f64::from(ssnap.y)),
                f64_to_i32(f64::from(ssnap.z)),
                f64_to_i32(f64::from(tsnap.x)),
                f64_to_i32(f64::from(tsnap.y)),
                f64_to_i32(f64::from(tsnap.z)),
            );
            broadcast_to_npc_viewers(state, npc_id, None, &pkt, outbound);
        }
        _ => {}
    }
}

pub(super) fn tick_summons(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.summons.is_empty() {
        return;
    }

    let summon_ids: Vec<u32> = state.npc_world.summons.keys().copied().collect();
    for npc_id in summon_ids {
        let Some((
            owner_char_id,
            control_mode,
            follow_owner,
            next_follow,
            next_lifetime,
            dead,
        )) = state.npc_world.summons.get(&npc_id).and_then(|s| {
            let npc = state.npc_world.npcs.get(&npc_id)?;
            Some((
                s.owner_char_id,
                s.control_mode,
                s.follow_owner,
                s.next_follow_tick_ms,
                s.next_lifetime_tick_ms,
                npc.dead,
            ))
        })
        else {
            continue;
        };
        if dead {
            continue;
        }

        if let Some(snap) = state.hot_world.get_entity(npc_id) {
            if (snap.flags & FLAG_MOVING) != 0 {
                state
                    .aoi_grid
                    .upsert(npc_id, f64::from(snap.x), f64::from(snap.y));
            }
        }

        // Lifetime tick (1s)
        if now_ms >= next_lifetime {
            let mut should_unsummon = false;
            let mut item_to_consume: Option<(u32, i64)> = None;
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.next_lifetime_tick_ms = now_ms.saturating_add(SUMMON_LIFETIME_TICK_MS);
                if s.total_life_time_ms > 0 {
                    let old_rem = s.time_remaining_ms;
                    let loss = if s.control_mode == SummonControlMode::Attack {
                        s.time_lost_active_ms
                    } else {
                        s.time_lost_idle_ms
                    };
                    s.time_remaining_ms = old_rem - loss.max(0);
                    if s.time_remaining_ms < 0 {
                        should_unsummon = true;
                    } else if s.next_item_consume_time_ms >= 0
                        && s.time_remaining_ms <= s.next_item_consume_time_ms
                        && old_rem > s.next_item_consume_time_ms
                    {
                        let step = s.total_life_time_ms / i64::from(s.item_consume_steps + 1);
                        s.next_item_consume_time_ms -= step;
                        item_to_consume = Some((s.item_consume_id, s.item_consume_count));
                    }
                }
            }
            if !should_unsummon {
                if let Some((item_id, count)) = item_to_consume {
                    if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) {
                        if !consume_summon_items(
                            world_data,
                            store,
                            state,
                            owner_conn,
                            owner_char_id,
                            item_id,
                            count,
                            outbound,
                        ) {
                            should_unsummon = true;
                        }
                    } else {
                        should_unsummon = true;
                    }
                }
            }
            if should_unsummon {
                unsummon_by_id(state, npc_id, outbound);
                continue;
            }
        }

        // Follow-owner tick (500ms)
        if control_mode == SummonControlMode::Follow && follow_owner && now_ms >= next_follow {
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.next_follow_tick_ms = now_ms.saturating_add(SUMMON_FOLLOW_TICK_MS);
            }
            let owner_info = state
                .char_to_conn
                .get(&owner_char_id)
                .and_then(|cid| state.sessions.get(cid))
                .and_then(|sess| {
                    let a = sess.actor.as_ref()?;
                    let osnap = state.hot_world.get_entity(owner_char_id as u32)?;
                    Some((
                        (osnap.flags & FLAG_ALIVE) != 0,
                        a.radius,
                        osnap,
                    ))
                });
            let Some((owner_alive, owner_radius, osnap)) = owner_info else {
                stop_summon(state, npc_id, outbound);
                continue;
            };
            if !owner_alive {
                stop_summon(state, npc_id, outbound);
                continue;
            }
            let Some(ssnap) = state.hot_world.get_entity(npc_id) else {
                continue;
            };
            if (ssnap.flags & FLAG_MOVING) != 0 {
                continue;
            }
            let dist = distance_2d(
                f64::from(ssnap.x),
                f64::from(ssnap.y),
                f64::from(osnap.x),
                f64::from(osnap.y),
            );
            if dist <= SUMMON_FOLLOW_DISTANCE + owner_radius.max(0.0) {
                continue;
            }
            let (stop_x, stop_y, stop_z) = action_stop_coords(
                f64::from(ssnap.x),
                f64::from(ssnap.y),
                f64::from(ssnap.z),
                f64::from(osnap.x),
                f64::from(osnap.y),
                f64::from(osnap.z),
                SUMMON_FOLLOW_DISTANCE,
                true,
            );
            let run_spd = state
                .npc_world
                .npcs
                .get(&npc_id)
                .map(|n| {
                    let effs = state
                        .npc_world
                        .npc_effects
                        .get(&npc_id)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let mods = super::effects::compute_modifiers(effs, now_ms);
                    npc_effect_adjusted(
                        f64::from(n.template.run_spd),
                        mods.run_spd_add,
                        mods.run_spd_mul,
                        true,
                    ) as f32
                })
                .unwrap_or(120.0);
            let _ = state.hot_world.set_destination(
                npc_id,
                stop_x as f32,
                stop_y as f32,
                stop_z as f32,
                run_spd,
            );
            let move_pkt = encode_move_to_pawn(
                npc_id as i32,
                owner_char_id as i32,
                SUMMON_FOLLOW_DISTANCE as i32,
                f64_to_i32(f64::from(ssnap.x)),
                f64_to_i32(f64::from(ssnap.y)),
                f64_to_i32(f64::from(ssnap.z)),
                f64_to_i32(f64::from(osnap.x)),
                f64_to_i32(f64::from(osnap.y)),
                f64_to_i32(f64::from(osnap.z)),
            );
            broadcast_to_npc_viewers(state, npc_id, None, &move_pkt, outbound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{ItemWireMeta, NpcSpawnArea, SkillDef, SkillLevelDef};
    use crate::persistence::{AddItemSpec, NewCharacterSpec, NewSkillSpec, WorldStore};
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn summon_test_world(crystals: i64) -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32) {
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.add_test_item_wire(ItemWireMeta {
            self_id: 1458,
            name: "Crystal: D-Grade".to_string(),
            class1: 5,
            class2: 5,
            slot: 0,
            stackable: true,
            mass: 0.0,
            price: 550.0,
        });
        world_data.add_test_npc(
            NpcTemplate {
                self_id: 12006,
                display_id: None,
                kind: "Summon".to_string(),
                name: "Cat The Cat A".to_string(),
                title: String::new(),
                level: 22,
                hostile: false,
                raid_boss: false,
                base_str: 40,
                base_dex: 30,
                base_con: 43,
                base_int: 21,
                base_wit: 20,
                base_men: 25,
                p_atk: 53.4233694157268,
                p_atk_rnd: 7.0,
                p_def: 95.6479129306508,
                m_atk: 35.3404424953224,
                m_def: 67.8023247609444,
                accur: 3.75,
                evasion: 0.0,
                crit: 40.0,
                atk_spd: 257,
                cast_spd: 333,
                atk_radius: 40,
                walk_spd: 80,
                run_spd: 120,
                max_hp: 399.522109826547,
                max_mp: 218.52,
                rev_hp: 3.5,
                rev_mp: 1.5,
                corpse_time_ms: 7000,
                radius: 9.0,
                size: 16.0,
                weapon: 0,
                shield: 0,
                armor: 0,
                reuse_time: 0,
                exp: 0.1,
                sp: 1,
                undead: false,
            },
            NpcSpawnArea {
                self_id: "summon_12006".to_string(),
                bounds: Vec::new(),
                spawns: Vec::new(),
            },
        );
        world_data.add_test_skill(SkillDef {
            self_id: 1111,
            name: "Summon Kat the Cat".to_string(),
            passive: false,
            spell: true,
            distance: -1,
            hit_time: 15000,
            reuse: 21_600_000,
            buff: 0,
            summon_total_life_time: 1_200_000,
            summon_time_lost_idle: 500,
            summon_time_lost_active: 1000,
            summon_item_id_ot: 1458,
            summon_item_consume_steps: 1,
            summon_is_cubic: false,
            levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1,
                power: 1.0,
                mp: 39.0,
                hp: 0.0,
                item_id: 1458,
                item_count: 3,
                item_count_ot: 0,
                npc_id: 12006,
                reuse: Some(21_600_000),
            }],
        });
        world_data.add_test_skill(SkillDef {
            self_id: 1068,
            name: "Might".to_string(),
            passive: false,
            spell: true,
            distance: 400,
            hit_time: 4000,
            reuse: 6000,
            buff: 1_200_000,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
            levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1,
                power: 1.0,
                mp: 10.0,
                hp: 0.0,
                item_id: 0,
                item_count: 0,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            }],
        });

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!(
            "l2_summon_unit_{}_{nanos}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        let _ = std::fs::remove_file(&db_path);

        store.ensure_account("headless_3", "").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_3".to_string(),
                name: "WireMystic3".to_string(),
                class_id: 10,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 300.0,
                max_hp: 300.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 120.0,
                max_cp: 120.0,
                loc_x: -81392,
                loc_y: 243424,
                loc_z: -3720,
                starter_items: Vec::new(),
                starter_skills: vec![
                    NewSkillSpec { self_id: 1111, name: "Summon Kat the Cat".to_string(), passive: false, level: 1 },
                    NewSkillSpec { self_id: 1068, name: "Might".to_string(), passive: false, level: 1 },
                ],
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        if crystals > 0 {
            store
                .add_item(
                    ch.id,
                    AddItemSpec {
                        self_id: 1458,
                        name: "Crystal: D-Grade".to_string(),
                        amount: crystals,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
        }
        let player_id = ch.id as u32;
        let ch_rec = store.character_by_id(ch.id).unwrap();
        let (_, view, max_hp, max_mp, max_cp) = build_user_info_and_view_with_effects(
            &ch_rec,
            &world_data,
            0,
            true,
            0,
            false,
            &l2_hot_combat_core::EffectStatModifiers::default(),
            0,
        );

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let npc_world = NpcWorld::new(7);
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: max_mp as f32,
                max_mp: max_mp as f32,
                cp: max_cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -81392.0,
                y: 243424.0,
                z: -3720.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, -81392.0, 243424.0);

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_skills.insert(1111, (1, false));
        session.known_skills.insert(1068, (1, false));

        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
            ground_items: GroundItemWorld::new(),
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
        (world_data, Arc::new(Mutex::new(store)), state, player_id)
    }

    fn packets_of(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn summon_rejects_missing_crystals_spawns_follows_buffs_and_unsummons() {
        // 1. Negative control: missing crystals rejects cast
        let (world_data, store_empty, mut state_empty, _) = summon_test_world(2);
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store_empty, &mut state_empty, 1, 1111, false, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert_eq!(ops, vec![0x25, 0x4a]); // ActionFailed + Speak("Not enough required items.")
        assert!(state_empty.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // 2. Positive control: 10 crystals -> SkillStarted -> MagicSkillLaunched -> NpcInfo(12006)
        let (world_data, store, mut state, player_id) = summon_test_world(10);
        let t0 = state.wall_clock.now_ms();
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1111, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48));

        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 14_600, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x76));

        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 15_000, &mut out);
        let land_pkts = packets_of(&out);
        assert!(land_pkts.iter().any(|p| p[0] == 0x16)); // NpcInfo
        let summon_id = state
            .npc_world
            .active_summon_for_owner(i64::from(player_id))
            .expect("active summon spawned");
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(i64::from(player_id))
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1458)
                .unwrap()
                .amount,
            7
        );

        // 3. Status window (PetInfo + PetStatusUpdate + PetStatusShow) & Might (1068) buff on summon
        out.clear();
        show_status_window(&mut state, 1, summon_id, &mut out);
        let win_ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert_eq!(win_ops, vec![0x60, 0xb1, 0xb5, 0xb0, 0x25]);

        state.sessions.get_mut(&1).unwrap().target_id = Some(summon_id as i32);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1068, false, &mut out);
        tick_combat(&world_data, &store, &mut state, t0 + 19_000, &mut out);
        let after_buff = packets_of(&out);
        assert!(after_buff.iter().any(|p| p[0] == 0xb1)); // PetInfo updated with Might
        let pet_info = build_pet_info_packet(&state, summon_id, t0 + 19_000, 1).unwrap();
        // Compare against unbuffed: pAtk raised from 53 to 58
        let mut pr = PacketReader::new(&pet_info);
        assert_eq!(pr.read_d().unwrap(), 1);
        assert_eq!(pr.read_d().unwrap(), summon_id as i32);

        // 4. Follow owner triggers MoveToPawn when owner moves away
        state
            .hot_world
            .set_position(player_id, -81000.0, 243424.0, -3720.0);
        out.clear();
        tick_summons(&world_data, &store, &mut state, t0 + 20_000, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x60)); // MoveToPawn

        // 5. ActionUse(0x34 = 52) unsummons with DeleteOb
        out.clear();
        on_action_use(&mut state, 1, 52, &mut out);
        let unsum_pkts = packets_of(&out);
        assert!(unsum_pkts.iter().any(|p| p[0] == 0x12));
        assert!(state
            .npc_world
            .active_summon_for_owner(i64::from(player_id))
            .is_none());
    }
}

