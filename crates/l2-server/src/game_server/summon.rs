//! Hot-world servitor summon lifecycle: validation, item consumption, spawning,
//! `PetInfo`/`PetStatusUpdate`/`PetStatusShow`, follow-owner tick, lifetime, and unsummon.

use std::sync::Arc;

use l2_c4_protocol::entity_responses::{
    encode_pet_info, encode_pet_status_update, PET_INFO_INTS_LEN, PET_STATUS_UPDATE_INTS_LEN,
};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_delete_ob, encode_move_to_pawn, encode_pet_delete,
    encode_pet_status_show, encode_skill_started, encode_speak, encode_status_update,
    encode_stop_move, encode_walk_and_run,
};
use l2_hot_combat_core::{
    action_stop_coords, calc_fatal_power, calc_melee_damage, can_cast, can_move, distance_2d,
    mana_recharge_amount, npc_collective_accur, npc_collective_evasion, npc_effect_adjusted,
};
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_MOVING, FLAG_NPC};
use l2_skills_core::skill_rules::SkillSemantic;

use crate::data_loader::{
    LoadedWorldData, NpcTemplate, PetCollision, PetLevelStats, SkillDef, SkillLevelDef,
};
use crate::persistence::PetDataRecord;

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
    pub summon_skill_id: u32,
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
    /// True for persistent pets summoned from control items (collars/flutes/horns).
    pub is_pet: bool,
    /// SQLite `pet_data.object_id` (control item `items.id`) for persistent pets.
    pub control_item_id: Option<i64>,
    pub pet_level: i32,
    pub pet_exp: i64,
    pub pet_sp: i64,
    pub pet_fed: i32,
    pub pet_max_fed: i32,
    pub pet_dead: bool,
    pub pet_lost_exp: i64,
    pub pet_exp_this: i64,
    pub pet_exp_next: i64,
    pub pet_name: String,
}

impl SummonState {
    /// Default persistent-pet fields disabled (for temporary servitors).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_servitor(
        owner_char_id: i64,
        summon_skill_id: u32,
        control_mode: SummonControlMode,
        follow_owner: bool,
        time_remaining_ms: i64,
        total_life_time_ms: i64,
        time_lost_idle_ms: i64,
        time_lost_active_ms: i64,
        item_consume_id: u32,
        item_consume_count: i64,
        item_consume_steps: u32,
        next_item_consume_time_ms: i64,
        next_follow_tick_ms: u64,
        next_lifetime_tick_ms: u64,
    ) -> Self {
        Self {
            owner_char_id,
            summon_skill_id,
            control_mode,
            follow_owner,
            time_remaining_ms,
            total_life_time_ms,
            time_lost_idle_ms,
            time_lost_active_ms,
            item_consume_id,
            item_consume_count,
            item_consume_steps,
            next_item_consume_time_ms,
            next_follow_tick_ms,
            next_lifetime_tick_ms,
            is_pet: false,
            control_item_id: None,
            pet_level: 1,
            pet_exp: 0,
            pet_sp: 0,
            pet_fed: 0,
            pet_max_fed: 0,
            pet_dead: false,
            pet_lost_exp: 0,
            pet_exp_this: 0,
            pet_exp_next: 0,
            pet_name: String::new(),
        }
    }
}

/// Returns true if `item_object_id` is the control item of `char_id`'s currently
/// summoned persistent pet (alive OR dead corpse).
pub(super) fn is_summoned_pet_control_item(
    state: &WorldState,
    char_id: i64,
    item_object_id: i64,
) -> bool {
    let Some(npc_id) = state.npc_world.owner_to_summon.get(&char_id).copied() else {
        return false;
    };
    state
        .npc_world
        .summons
        .get(&npc_id)
        .is_some_and(|s| s.is_pet && s.control_item_id == Some(item_object_id))
}

/// Returns true if `item_object_id` is locked as a pet control item because
/// it is currently summoned OR persisted as dead (`l2_items_core::eligibility::is_pet_locked`).
pub(super) fn is_pet_control_item_locked(
    state: &WorldState,
    store: &crate::persistence::WorldStore,
    char_id: i64,
    item_object_id: i64,
) -> bool {
    let in_use = is_summoned_pet_control_item(state, char_id, item_object_id);
    let dead = match store.load_pet_data(item_object_id) {
        Ok(Some(rec)) => rec.dead,
        Ok(None) => false,
        Err(_) => true, // fail closed on DB read error
    };
    l2_items_core::eligibility::is_pet_locked(in_use, dead, false)
}

/// Helper returning `(exp_this, exp_next)` thresholds for a pet level.
pub(super) fn pet_exp_bounds(
    world_data: &LoadedWorldData,
    pet_npc_id: u32,
    level: i32,
) -> (i64, i64) {
    let exp_this = world_data
        .pet_catalog
        .stats_for(pet_npc_id, level)
        .map(|s| s.exp)
        .unwrap_or(0);
    let exp_next = world_data.pet_catalog.exp_next(pet_npc_id, level);
    (exp_this, exp_next)
}

pub(super) fn apply_pet_stats_to_template(
    tmpl: &mut NpcTemplate,
    stats: &PetLevelStats,
    collision: Option<PetCollision>,
) {
    tmpl.level = stats.level;
    tmpl.max_hp = stats.max_hp.max(1.0);
    tmpl.max_mp = stats.max_mp.max(0.0);
    tmpl.p_atk = stats.p_atk;
    tmpl.p_def = stats.p_def;
    tmpl.m_atk = stats.m_atk;
    tmpl.m_def = stats.m_def;
    tmpl.accur = stats.accur;
    tmpl.evasion = stats.evasion;
    tmpl.crit = f64::from(stats.critical);
    if stats.run_spd > 0 {
        tmpl.run_spd = stats.run_spd;
        tmpl.walk_spd = (stats.run_spd * 2 / 3).max(1);
    }
    if stats.atk_spd > 0 {
        tmpl.atk_spd = stats.atk_spd;
    }
    if stats.cast_spd > 0 {
        tmpl.cast_spd = stats.cast_spd;
    }
    tmpl.rev_hp = stats.rev_hp;
    tmpl.rev_mp = stats.rev_mp;
    if let Some(col) = collision {
        tmpl.radius = col.radius;
        tmpl.size = col.size;
    }
}

fn default_pet_name(npc_id: u32) -> &'static str {
    match npc_id {
        12077 => "Wolf",
        12311 => "Hatchling of Wind",
        12312 => "Hatchling of Star",
        12313 => "Hatchling of Twilight",
        12526 => "Wind Strider",
        12527 => "Star Strider",
        12528 => "Twilight Strider",
        12564 => "Sin Eater",
        12780 => "Baby Buffalo",
        12781 => "Baby Cougar",
        12782 => "Baby Kookaburra",
        _ => "Pet",
    }
}

fn synthesize_pet_template(
    npc_id: u32,
    stats: &PetLevelStats,
    collision: Option<PetCollision>,
    owner_name: String,
) -> NpcTemplate {
    let mut tmpl = NpcTemplate {
        self_id: npc_id,
        display_id: None,
        kind: "Pet".to_string(),
        name: default_pet_name(npc_id).to_string(),
        title: owner_name,
        level: stats.level,
        hostile: false,
        raid_boss: false,
        base_str: 40,
        base_dex: 30,
        base_con: 43,
        base_int: 21,
        base_wit: 20,
        base_men: 25,
        p_atk: stats.p_atk,
        p_atk_rnd: 7.0,
        p_def: stats.p_def,
        m_atk: stats.m_atk,
        m_def: stats.m_def,
        accur: stats.accur,
        evasion: stats.evasion,
        crit: f64::from(stats.critical),
        atk_spd: stats.atk_spd.max(1),
        cast_spd: stats.cast_spd.max(1),
        atk_radius: 40,
        walk_spd: (stats.run_spd * 2 / 3).max(1),
        run_spd: stats.run_spd.max(1),
        max_hp: stats.max_hp.max(1.0),
        max_mp: stats.max_mp.max(0.0),
        rev_hp: stats.rev_hp,
        rev_mp: stats.rev_mp,
        corpse_time_ms: 600_000,
        radius: 10.0,
        size: 15.0,
        weapon: 0,
        shield: 0,
        armor: 0,
        reuse_time: 0,
        exp: 0.0,
        sp: 0,
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: "animal".to_string(),
        undead: false,
        passive_damage_modifiers: l2_hot_combat_core::DamageModifierStats::default(),
    };
    apply_pet_stats_to_template(&mut tmpl, stats, collision);
    tmpl
}

/// Persists a live or dead persistent pet's current runtime state to `pet_data`.
pub(super) fn persist_pet_state(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    npc_id: u32,
) {
    let Some(summon) = state.npc_world.summons.get(&npc_id) else {
        return;
    };
    if !summon.is_pet {
        return;
    }
    let Some(object_id) = summon.control_item_id else {
        return;
    };
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return;
    };
    let (hp, mp) = state
        .hot_world
        .get_entity(npc_id)
        .map(|s| {
            if summon.pet_dead || npc.dead {
                (0.0, f64::from(s.mp))
            } else {
                (f64::from(s.hp), f64::from(s.mp))
            }
        })
        .unwrap_or((0.0, 0.0));
    let record = PetDataRecord {
        object_id,
        npc_id: npc.template.self_id,
        level: summon.pet_level.max(1),
        exp: summon.pet_exp.max(0),
        sp: summon.pet_sp.max(0),
        hp: hp.max(0.0),
        mp: mp.max(0.0),
        fed: summon.pet_fed.max(0),
        dead: summon.pet_dead || npc.dead,
        lost_exp: summon.pet_lost_exp.max(0),
        name: if summon.pet_name.is_empty() {
            npc.template.name.clone()
        } else {
            summon.pet_name.clone()
        },
    };
    match store.lock() {
        Ok(mut st) => {
            if let Err(err) = st.save_pet_data(&record) {
                eprintln!(
                    "l2-server: warning: failed to save pet_data for item {object_id}: {err}"
                );
            }
        }
        Err(err) => {
            eprintln!(
                "l2-server: warning: store lock poisoned while saving pet_data for item {object_id}: {err}"
            );
        }
    }
}

/// Refreshes a persistent pet's level stats, persists `pet_data`, and emits
/// `PetInfo` (on level change) and `PetStatusUpdate` to its owner.
#[allow(clippy::too_many_arguments)]
pub(super) fn refresh_pet_after_exp_change(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    new_level: i32,
    new_exp: i64,
    new_sp: i64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((owner_char_id, pet_self_id, old_level)) = state
        .npc_world
        .summons
        .get(&npc_id)
        .filter(|s| s.is_pet)
        .and_then(|s| {
            let npc = state.npc_world.npcs.get(&npc_id)?;
            Some((s.owner_char_id, npc.template.self_id, s.pet_level))
        })
    else {
        return;
    };
    let clamped_level = new_level.max(1);
    let mut leveled_changed = false;
    let (exp_this, exp_next) = pet_exp_bounds(world_data, pet_self_id, clamped_level);
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.pet_level = clamped_level;
        s.pet_exp = new_exp.max(0);
        s.pet_sp = new_sp.max(0);
        s.pet_exp_this = exp_this;
        s.pet_exp_next = exp_next;
        if clamped_level != old_level {
            leveled_changed = true;
            if let Some(stats) = world_data.pet_catalog.stats_for(pet_self_id, clamped_level) {
                s.pet_max_fed = stats.max_feed;
                s.pet_fed = s.pet_fed.min(stats.max_feed);
            }
        }
    }
    if leveled_changed {
        if let Some(stats) = world_data.pet_catalog.stats_for(pet_self_id, clamped_level) {
            let collision = world_data.pet_catalog.collision_for(pet_self_id);
            if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
                let mut tmpl = (*npc.template).clone();
                apply_pet_stats_to_template(&mut tmpl, stats, collision);
                npc.template = Arc::new(tmpl);
            }
            if let Some(snap) = state.hot_world.get_entity(npc_id) {
                let new_max_hp = stats.max_hp.max(1.0) as f32;
                let new_max_mp = stats.max_mp.max(0.0) as f32;
                let hp = if (snap.flags & FLAG_ALIVE) == 0 {
                    0.0
                } else {
                    snap.hp.min(new_max_hp)
                };
                let mp = snap.mp.min(new_max_mp);
                let _ = state.hot_world.set_vitals(
                    npc_id,
                    hp,
                    new_max_hp,
                    mp,
                    new_max_mp,
                    snap.cp,
                    snap.max_cp,
                );
            }
        }
    }
    persist_pet_state(store, state, npc_id);
    if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) {
        if leveled_changed {
            if let Some(info) = build_pet_info_packet(state, npc_id, now_ms, 0) {
                queue_send(&mut state.sessions, owner_conn, &info, outbound);
            }
        }
        if let Some(status) = build_pet_status_update_packet(state, npc_id, now_ms) {
            queue_send(&mut state.sessions, owner_conn, &status, outbound);
        }
    }
}

/// Applies kill EXP/SP to a persistent pet using `pet.xp_rates_and_caps`, persists
/// its updated `pet_data`, and emits owner pet status updates.
#[allow(clippy::too_many_arguments)]
pub(super) fn award_pet_exp_sp(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    gain_exp_base: f64,
    gain_sp_base: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_mul: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((pet_self_id, cur_exp, cur_sp, dead)) = state
        .npc_world
        .summons
        .get(&npc_id)
        .filter(|s| s.is_pet)
        .and_then(|s| {
            let npc = state.npc_world.npcs.get(&npc_id)?;
            Some((npc.template.self_id, s.pet_exp, s.pet_sp, s.pet_dead || npc.dead))
        })
    else {
        return;
    };
    if dead {
        return;
    }
    let Some(table) = world_data.pet_catalog.exp_table(pet_self_id) else {
        return;
    };
    if gain_exp_base <= 0.0 && gain_sp_base <= 0.0 {
        return;
    }
    let out = l2_c4_rules_core::pet_rules::apply_pet_xp_gain_f64(
        table,
        cur_exp,
        cur_sp,
        gain_exp_base,
        gain_sp_base,
        exp_rate,
        sp_rate,
        exp_mul,
    );
    if out.exp_gain == 0 && out.sp_gain == 0 && out.exp_after == cur_exp && out.sp_after == cur_sp {
        return;
    }
    refresh_pet_after_exp_change(
        world_data,
        store,
        state,
        npc_id,
        out.level as i32,
        out.exp_after,
        out.sp_after,
        now_ms,
        outbound,
    );
}

/// Summons or recalls a persistent pet using a control item (collar/flute/horn).
#[allow(clippy::too_many_arguments)]
pub(super) fn on_use_pet_control_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    control_item_id: i64,
    pet_npc_id: u32,
    now_ms: u64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    // Owner busy-state guards matching item-use handlers: refuse while dead,
    // trading, browsing warehouse, running a private store, or casting a skill.
    let owner_busy = state.sessions.get(&conn_id).is_some_and(|s| {
        s.active_trade.is_some()
            || s.active_warehouse.is_some()
            || s.combat.active_cast.is_some()
            || s.actor.as_ref().is_some_and(|a| a.private_store_type != 0)
    });
    let owner_alive = state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !owner_alive || owner_busy {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return None;
    }

    // Toggling the same active or dead pet control item recalls and saves it.
    if let Some(existing_id) = state.npc_world.owner_to_summon.get(&char_id).copied() {
        if state
            .npc_world
            .summons
            .get(&existing_id)
            .is_some_and(|s| s.is_pet && s.control_item_id == Some(control_item_id))
        {
            unsummon_by_id_with_store(state, existing_id, Some(store), outbound);
            return None;
        }
        let (actor_id, actor_name) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map(|a| (a.char_id as i32, a.name.clone()))
            .unwrap_or((char_id as i32, String::new()));
        send_summon_rejection(
            state,
            conn_id,
            actor_id,
            &actor_name,
            "You already have a servitor or pet.",
            outbound,
        );
        return None;
    }

    let (owner_name, owner_level, owner_head, owner_radius) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.name.clone(), a.level.max(1), a.head, a.radius))?;
    let owner_snap = state.hot_world.get_entity(char_id as u32)?;

    let existing_record = store
        .lock()
        .ok()
        .and_then(|st| st.load_pet_data(control_item_id).ok().flatten());
    let record = match existing_record {
        Some(r) => r,
        None => {
            let init_level = crate::data_loader::PetCatalog::default_initial_level(
                pet_npc_id,
                owner_level,
            );
            let stats = world_data.pet_catalog.stats_for(pet_npc_id, init_level)?;
            let name = world_data
                .npc_templates
                .get(&pet_npc_id)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| default_pet_name(pet_npc_id).to_string());
            let rec = PetDataRecord {
                object_id: control_item_id,
                npc_id: pet_npc_id,
                level: stats.level,
                exp: stats.exp,
                sp: 0,
                hp: stats.max_hp.max(1.0),
                mp: stats.max_mp.max(0.0),
                fed: stats.max_feed,
                dead: false,
                lost_exp: 0,
                name,
            };
            match store.lock() {
                Ok(mut st) => {
                    if let Err(err) = st.save_pet_data(&rec) {
                        eprintln!(
                            "l2-server: warning: failed to initialize pet_data for item {control_item_id}: {err}"
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "l2-server: warning: store lock poisoned while initializing pet_data for item {control_item_id}: {err}"
                    );
                }
            }
            rec
        }
    };

    let stats = world_data
        .pet_catalog
        .stats_for(record.npc_id, record.level)?;
    let collision = world_data.pet_catalog.collision_for(record.npc_id);
    let mut tmpl_val = match world_data.npc_templates.get(&record.npc_id) {
        Some(base) => {
            let mut t = (**base).clone();
            t.kind = "Pet".to_string();
            t.title = owner_name;
            if !record.name.is_empty() {
                t.name = record.name.clone();
            }
            apply_pet_stats_to_template(&mut t, stats, collision);
            t
        }
        None => {
            let mut t = synthesize_pet_template(record.npc_id, stats, collision, owner_name);
            if !record.name.is_empty() {
                t.name = record.name.clone();
            }
            t
        }
    };
    tmpl_val.corpse_time_ms = 600_000;
    let tmpl = Arc::new(tmpl_val);

    let angle = (f64::from(owner_head) / 65535.0) * std::f64::consts::PI * 2.0;
    let offset = owner_radius.max(40.0);
    let sx = (f64::from(owner_snap.x) + angle.cos() * offset).round() as i32;
    let sy = (f64::from(owner_snap.y) + angle.sin() * offset).round() as i32;
    let sz = f64::from(owner_snap.z).round() as i32;

    let npc_id = state.npc_world.allocate_id();
    let max_hp = tmpl.max_hp.max(1.0) as f32;
    let max_mp = tmpl.max_mp.max(0.0) as f32;
    let is_dead = record.dead;
    let cur_hp = if is_dead {
        0.0
    } else {
        (record.hp as f32).clamp(1.0, max_hp)
    };
    let cur_mp = (record.mp as f32).clamp(0.0, max_mp);
    let flags = if is_dead {
        FLAG_NPC
    } else {
        FLAG_ALIVE | FLAG_NPC
    };

    let spec = EntitySpec {
        entity_id: npc_id,
        flags,
        hp: cur_hp,
        max_hp,
        mp: cur_mp,
        max_mp,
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

    let pet_name = tmpl.name.clone();
    state.npc_world.npcs.insert(
        npc_id,
        NpcInstance {
            id: npc_id,
            template: tmpl,
            blueprint: None,
            head: owner_head,
            dead: is_dead,
            state_run: false,
            show_summon_animation: !is_dead,
            state_attack: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: sx,
            home_y: sy,
            home_z: sz,
        },
    );

    let (exp_this, exp_next) = pet_exp_bounds(world_data, record.npc_id, record.level.max(1));
    state.npc_world.summons.insert(
        npc_id,
        SummonState {
            owner_char_id: char_id,
            summon_skill_id: 2046,
            control_mode: SummonControlMode::Idle,
            follow_owner: false,
            time_remaining_ms: 0,
            total_life_time_ms: 0,
            time_lost_idle_ms: 0,
            time_lost_active_ms: 0,
            item_consume_id: 0,
            item_consume_count: 0,
            item_consume_steps: 0,
            next_item_consume_time_ms: -1,
            next_follow_tick_ms: now_ms.saturating_add(SUMMON_FOLLOW_TICK_MS),
            next_lifetime_tick_ms: now_ms.saturating_add(SUMMON_LIFETIME_TICK_MS),
            is_pet: true,
            control_item_id: Some(control_item_id),
            pet_level: record.level.max(1),
            pet_exp: record.exp.max(0),
            pet_sp: record.sp.max(0),
            pet_fed: record.fed.clamp(0, stats.max_feed),
            pet_max_fed: stats.max_feed,
            pet_dead: is_dead,
            pet_lost_exp: record.lost_exp.max(0),
            pet_exp_this: exp_this,
            pet_exp_next: exp_next,
            pet_name,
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
    if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        npc.show_summon_animation = false;
    }
    if is_dead {
        let die_pkt =
            l2_c4_protocol::game_responses::encode_die(npc_id as i32, false, false, false, false);
        broadcast_to_npc_viewers(state, npc_id, None, &die_pkt, outbound);
        state
            .npc_world
            .schedule_decay(npc_id, now_ms.saturating_add(600_000));
    }
    if let Some(info) = build_pet_info_packet(state, npc_id, now_ms, 0) {
        queue_send(&mut state.sessions, conn_id, &info, outbound);
    }
    if let Some(status) = build_pet_status_update_packet(state, npc_id, now_ms) {
        queue_send(&mut state.sessions, conn_id, &status, outbound);
    }
    let show = encode_pet_status_show(if is_dead { 0 } else { 2 });
    queue_send(&mut state.sessions, conn_id, &show, outbound);
    Some(npc_id)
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
                    .filter(|it| it.self_id == item_id && !it.equipped && it.amount > 0)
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
    let updated_items = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        if st.consume_item_across_stacks(char_id, item_id, item_count).is_err() {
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
            show_summon_animation: true,
            state_attack: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: sx,
            home_y: sy,
            home_z: sz,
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
        SummonState::new_servitor(
            char_id,
            def.self_id,
            SummonControlMode::Idle,
            false,
            total_life,
            total_life,
            idle_loss,
            active_loss,
            consume_id,
            consume_count,
            consume_steps,
            next_consume,
            now_ms.saturating_add(SUMMON_FOLLOW_TICK_MS),
            now_ms.saturating_add(SUMMON_LIFETIME_TICK_MS),
        ),
    );
    state.npc_world.owner_to_summon.insert(char_id, npc_id);

    // C4 fresh summons spawn in run/follow mode and play the client summon
    // materialization animation, so the run state must be set before NpcInfo.
    start_follow_owner(state, npc_id, now_ms, outbound);
    notify_npc_spawned_to_nearby(
        state,
        npc_id,
        f64::from(sx),
        f64::from(sy),
        aoi_radius,
        state.npc_world.show_monster_level,
        outbound,
    );
    if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        npc.show_summon_animation = false;
    }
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
    ints[0] = if summon.is_pet { 2 } else { 1 }; // summon_type: 2 pet, 1 servitor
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
    if summon.is_pet {
        ints[18] = summon.pet_fed.max(0);
        ints[19] = summon.pet_max_fed.max(0);
    } else {
        ints[18] = summon.time_remaining_ms.max(0) as i32;
        ints[19] = summon.total_life_time_ms.max(0) as i32;
    }
    ints[20] = (f64::from(snap.hp).round() as i32).min(max_hp);
    ints[21] = max_hp;
    ints[22] = snap.mp as i32;
    ints[23] = max_mp;
    if summon.is_pet {
        ints[24] = summon.pet_sp.clamp(0, i64::from(i32::MAX)) as i32;
        ints[25] = summon.pet_level.max(1);
        ints[26] = summon.pet_exp.clamp(0, i64::from(i32::MAX)) as i32;
        ints[27] = summon.pet_exp_this.clamp(0, i64::from(i32::MAX)) as i32;
        ints[28] = summon.pet_exp_next.clamp(0, i64::from(i32::MAX)) as i32;
    } else {
        ints[24] = 0; // sp
        ints[25] = tmpl.level;
        ints[26] = 0;
        ints[27] = 0;
        ints[28] = 0;
    }
    ints[29..=30].fill(0); // load, max_load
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

    let (summon_type, cur_fed, max_fed, level, exp, exp_this, exp_next) = if summon.is_pet {
        (
            2,
            summon.pet_fed.max(0),
            summon.pet_max_fed.max(0),
            summon.pet_level.max(1),
            summon.pet_exp.clamp(0, i64::from(i32::MAX)) as i32,
            summon.pet_exp_this.clamp(0, i64::from(i32::MAX)) as i32,
            summon.pet_exp_next.clamp(0, i64::from(i32::MAX)) as i32,
        )
    } else {
        (
            1,
            summon.time_remaining_ms.max(0) as i32,
            summon.total_life_time_ms.max(0) as i32,
            npc.template.level,
            0,
            0,
            0,
        )
    };
    let ints: [i32; PET_STATUS_UPDATE_INTS_LEN] = [
        summon_type,
        npc_id as i32,
        f64_to_i32(f64::from(snap.x)),
        f64_to_i32(f64::from(snap.y)),
        f64_to_i32(f64::from(snap.z)),
        cur_fed,
        max_fed,
        (f64::from(snap.hp).round() as i32).min(max_hp),
        max_hp,
        snap.mp as i32,
        npc.template.max_mp as i32,
        level,
        exp,
        exp_this,
        exp_next,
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

pub(super) fn clear_npc_references_and_send_delete(
    state: &mut WorldState,
    npc_id: u32,
    extra_conn: Option<u64>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let npc_i32 = npc_id as i32;
    let del_pkt = encode_delete_ob(npc_i32);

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
        if knew || extra_conn == Some(conn_id) {
            if let Some(framed) = session.frame_outbound(&del_pkt) {
                outbound.push(OutboundCmd::Send(conn_id, framed));
            }
        }
    }
}

/// Removes a consumed monster corpse immediately and tells its viewers
/// `DeleteObject`; the already-scheduled respawn entry keeps running.
pub(super) fn consume_npc_corpse(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return;
    };
    // Corpse-mob summons consume only dead attackable monster corpses; dead
    // summons/pets are killable but never valid corpse targets.
    if !npc.dead || !npc.template.is_attackable() {
        return;
    }
    state.npc_world.remove_npc_runtime_state(npc_id);
    if state.npc_world.active_combat_set.remove(&npc_id) {
        state
            .npc_world
            .active_combat_npcs
            .retain(|&id| id != npc_id);
    }
    state.hot_world.remove_entity(npc_id);
    state.aoi_grid.remove(npc_id);
    clear_npc_references_and_send_delete(state, npc_id, None, outbound);
}

pub(super) struct MovedSummonTravel {
    npc_id: u32,
    npc: NpcInstance,
    snap: l2_hot_world_core::EntitySnapshot,
    was_following: bool,
}

/// Detaches the owner's active summon from the origin AOI/hot-world and notifies
/// viewers + owner with `DeleteObject` (`PetTravel.js::begin`).
pub(super) fn begin_summon_travel(
    state: &mut WorldState,
    owner_char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<MovedSummonTravel> {
    let npc_id = state.npc_world.active_summon_for_owner(owner_char_id)?;
    let snap = state.hot_world.get_entity(npc_id)?;
    let mut npc = state.npc_world.npcs.remove(&npc_id)?;
    npc.state_attack = false;
    npc.combat = None;

    let was_following = if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        let f = s.follow_owner;
        if s.control_mode == SummonControlMode::Attack {
            s.control_mode = SummonControlMode::Idle;
        }
        s.follow_owner = false;
        f
    } else {
        false
    };

    if state.npc_world.active_combat_set.remove(&npc_id) {
        state
            .npc_world
            .active_combat_npcs
            .retain(|&id| id != npc_id);
    }
    state.hot_world.remove_entity(npc_id);
    state.aoi_grid.remove(npc_id);

    let owner_conn = state.char_to_conn.get(&owner_char_id).copied();
    clear_npc_references_and_send_delete(state, npc_id, owner_conn, outbound);

    Some(MovedSummonTravel {
        npc_id,
        npc,
        snap,
        was_following,
    })
}

/// Places the detached summon beside the owner at `(loc_x, loc_y, loc_z, head)`
/// and restores follow + pet status window (`PetTravel.js::finish`).
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_summon_travel(
    state: &mut WorldState,
    owner_conn_id: u64,
    owner_char_id: i64,
    mut moved: MovedSummonTravel,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    head: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.owner_to_summon.get(&owner_char_id).copied() != Some(moved.npc_id) {
        return;
    }
    let owner_radius = state
        .sessions
        .get(&owner_conn_id)
        .and_then(|s| s.actor.as_ref())
        .map_or(9.0, |a| a.radius);
    let angle = (f64::from(head) / 65535.0) * std::f64::consts::PI * 2.0;
    let offset = owner_radius.max(40.0);
    let sx = (f64::from(loc_x) + angle.cos() * offset).round() as i32;
    let sy = (f64::from(loc_y) + angle.sin() * offset).round() as i32;
    let sz = loc_z;

    let spec = EntitySpec {
        entity_id: moved.npc_id,
        flags: (moved.snap.flags & !(FLAG_MOVING | l2_hot_world_core::FLAG_COMBAT))
            | FLAG_NPC,
        hp: moved.snap.hp,
        max_hp: moved.snap.max_hp,
        mp: moved.snap.mp,
        max_mp: moved.snap.max_mp,
        cp: moved.snap.cp,
        max_cp: moved.snap.max_cp,
        hp_regen: (moved.npc.template.rev_hp / 3.0) as f32,
        mp_regen: (moved.npc.template.rev_mp / 3.0) as f32,
        cp_regen: 0.0,
        x: sx as f32,
        y: sy as f32,
        z: sz as f32,
        move_speed: moved.snap.move_speed,
        aggro_radius: moved.snap.aggro_radius,
        aggro_eligible_at_ms: 0,
        lod_tier: moved.snap.lod_tier,
    };
    if state.hot_world.upsert_entity(spec).is_err() {
        return;
    }
    state
        .aoi_grid
        .upsert(moved.npc_id, f64::from(sx), f64::from(sy));

    moved.npc.head = head;
    let is_dead = moved.npc.dead;
    state.npc_world.npcs.insert(moved.npc_id, moved.npc);

    if let Some(pet_status) = build_pet_status_update_packet(state, moved.npc_id, now_ms) {
        queue_send(&mut state.sessions, owner_conn_id, &pet_status, outbound);
    }
    if moved.was_following && !is_dead {
        start_follow_owner(state, moved.npc_id, now_ms, outbound);
    }
}

pub(super) fn unsummon_by_id_with_store(
    state: &mut WorldState,
    npc_id: u32,
    store: Option<&Arc<Mutex<WorldStore>>>,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(st) = store {
        persist_pet_state(st, state, npc_id);
    }
    unsummon_by_id(state, npc_id, outbound);
}

pub(super) fn unsummon_for_owner_with_store(
    state: &mut WorldState,
    owner_char_id: i64,
    store: Option<&Arc<Mutex<WorldStore>>>,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(npc_id) = state.npc_world.owner_to_summon.get(&owner_char_id).copied() {
        unsummon_by_id_with_store(state, npc_id, store, outbound);
    }
}

pub(super) fn unsummon_by_id(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let removed_summon = state.npc_world.summons.remove(&npc_id);
    let owner_char_id = removed_summon.as_ref().map(|s| s.owner_char_id);
    let was_pet = removed_summon.as_ref().is_some_and(|s| s.is_pet);
    if let Some(cid) = owner_char_id {
        if state.npc_world.owner_to_summon.get(&cid).copied() == Some(npc_id) {
            state.npc_world.owner_to_summon.remove(&cid);
        }
    }
    state.npc_world.remove_npc_runtime_state(npc_id);
    if state.npc_world.active_combat_set.remove(&npc_id) {
        state
            .npc_world
            .active_combat_npcs
            .retain(|&id| id != npc_id);
    }
    state.hot_world.remove_entity(npc_id);
    state.aoi_grid.remove(npc_id);

    let owner_conn = owner_char_id.and_then(|cid| state.char_to_conn.get(&cid).copied());
    if was_pet {
        if let Some(conn) = owner_conn {
            let del_pet = encode_pet_delete(2, npc_id as i32);
            let hide = encode_pet_status_show(0);
            queue_send(&mut state.sessions, conn, &del_pet, outbound);
            queue_send(&mut state.sessions, conn, &hide, outbound);
        }
    }
    clear_npc_references_and_send_delete(state, npc_id, owner_conn, outbound);
}

pub(super) fn on_action_use_with_store(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    action_id: i32,
    store: Option<&Arc<Mutex<WorldStore>>>,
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
            unsummon_by_id_with_store(state, npc_id, store, outbound);
        }
        0x35 | 0x36 => {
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
            broadcast_to_npc_viewers(state, npc_id, Some(char_id as u32), &pkt, outbound);
        }
        0x2d => {
            handle_servitor_master_recharge(world_data, state, conn_id, char_id, summon_id_opt, now_ms, outbound);
        }
        1016 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4709, false, now_ms, outbound);
        }
        1017 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4708, true, now_ms, outbound);
        }
        _ => {}
    }
}

/// Dispatches servitor action `0x2d` (Master Recharge, skill `4025`) to restore
/// the owner's MP using `mana_recharge_amount` and the real servitor template level.
fn handle_servitor_master_recharge(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    owner_char_id: i64,
    summon_id_opt: Option<u32>,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    const SKILL_MASTER_RECHARGE: u32 = 4025;
    let Some(npc_id) = summon_id_opt else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let owner_id = owner_char_id as u32;
    let (Some(ssnap), Some(osnap), Some(npc)) = (
        state.hot_world.get_entity(npc_id),
        state.hot_world.get_entity(owner_id),
        state.npc_world.npcs.get(&npc_id),
    ) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if (ssnap.flags & FLAG_ALIVE) == 0 || (osnap.flags & FLAG_ALIVE) == 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let imp = super::effects::npc_impairments(state, npc_id, now_ms);
    if !can_cast(&imp, true) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some((def, lv)) = world_data.npc_skill_def_and_level(npc.template.self_id, SKILL_MASTER_RECHARGE) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let consumed_mp = lv.mp.max(0.0);
    let power = lv.power.max(0.0);
    let cast_range = f64::from(def.distance).max(400.0);
    let hit_time_ms = f64::from(def.hit_time.max(0));
    let raw_reuse_ms = f64::from(lv.reuse.unwrap_or(def.reuse).max(0));
    let skill_level = lv.level.max(1);
    let ready_at = state
        .npc_world
        .npc_skill_cooldowns
        .get(&npc_id)
        .and_then(|m| m.get(&SKILL_MASTER_RECHARGE).copied())
        .unwrap_or(0);
    if now_ms < ready_at || f64::from(ssnap.mp) < consumed_mp {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let dist = distance_2d(
        f64::from(ssnap.x),
        f64::from(ssnap.y),
        f64::from(osnap.x),
        f64::from(osnap.y),
    );
    if dist > cast_range {
        start_follow_owner(state, npc_id, now_ms, outbound);
        return;
    }

    let (owner_level, owner_gain_mp) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.level, a.combat.gain_mp)))
        .unwrap_or((1, 0.0));
    let summon_level = state
        .npc_world
        .summons
        .get(&npc_id)
        .filter(|s| s.is_pet)
        .map(|s| s.pet_level.max(1))
        .unwrap_or_else(|| npc.template.level.max(1));

    if let Some(cur_ssnap) = state.hot_world.get_entity(npc_id) {
        let new_smp = (cur_ssnap.mp - consumed_mp as f32).max(0.0);
        let _ = state.hot_world.set_vitals(
            npc_id,
            cur_ssnap.hp,
            cur_ssnap.max_hp,
            new_smp,
            cur_ssnap.max_mp,
            cur_ssnap.cp,
            cur_ssnap.max_cp,
        );
    }
    let reuse_ms =
        l2_cold_world_core::fight_loop::npc_skill_reuse_ms(raw_reuse_ms.round() as i64).max(0) as u64;
    state
        .npc_world
        .npc_skill_cooldowns
        .entry(npc_id)
        .or_default()
        .insert(SKILL_MASTER_RECHARGE, now_ms.saturating_add(reuse_ms));

    let pkt = encode_skill_started(
        npc_id as i32,
        owner_id as i32,
        SKILL_MASTER_RECHARGE as i32,
        skill_level,
        hit_time_ms.round().max(0.0) as i32,
        i32::try_from(reuse_ms).unwrap_or(i32::MAX),
        f64_to_i32(f64::from(ssnap.x)),
        f64_to_i32(f64::from(ssnap.y)),
        f64_to_i32(f64::from(ssnap.z)),
    );
    broadcast_to_npc_viewers(state, npc_id, Some(owner_char_id as u32), &pkt, outbound);

    let add_mp = mana_recharge_amount(power, owner_gain_mp, summon_level, owner_level);
    let new_omp = (f64::from(osnap.mp) + add_mp).clamp(0.0, f64::from(osnap.max_mp)) as f32;
    let _ = state.hot_world.set_vitals(
        owner_id,
        osnap.hp,
        osnap.max_hp,
        new_omp,
        osnap.max_mp,
        osnap.cp,
        osnap.max_cp,
    );
    let su = encode_status_update(owner_id as i32, &[11], &[f64::from(new_omp)]);
    queue_send(&mut state.sessions, conn_id, &su, outbound);
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
}

/// Dispatches servitor offensive skill actions (`1016` -> Cursed Blow `4709`,
/// `1017` -> Cursed Strike/Stun `4708`) with approach-when-out-of-range,
/// peace-zone enforcement, cooldowns, MP consumption, physical damage, and
/// shock/stun debuff application.
#[allow(clippy::too_many_arguments)]
fn handle_servitor_offensive_skill(
    world_data: &LoadedWorldData,
    store: Option<&Arc<Mutex<WorldStore>>>,
    state: &mut WorldState,
    conn_id: u64,
    owner_char_id: i64,
    summon_id_opt: Option<u32>,
    target_id: Option<i64>,
    skill_id: u32,
    apply_stun: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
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
    if target_u32 == npc_id || i64::from(target_u32) == owner_char_id {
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
    if (ssnap.flags & FLAG_ALIVE) == 0 || (tsnap.flags & FLAG_ALIVE) == 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let imp = super::effects::npc_impairments(state, npc_id, now_ms);
    if !can_cast(&imp, false) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let is_summon_target = state.npc_world.summons.contains_key(&target_u32);
    if (!is_summon_target
        && state
            .npc_world
            .npcs
            .get(&target_u32)
            .is_some_and(|t| !t.template.is_attackable()))
        || super::siege::is_castle_door_id(state, target_u32)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let owner_id = owner_char_id as u32;
    let effective_target_id = state
        .npc_world
        .summons
        .get(&target_u32)
        .map(|s| s.owner_char_id as u32)
        .unwrap_or(target_u32);
    if !super::arena::check_arena_interaction(state, owner_id, effective_target_id).0
        || super::olympiad::check_olympiad_interaction(state, owner_id, effective_target_id)
            .is_some_and(|(can_interact, _)| !can_interact)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_u32)) {
        if state
            .sessions
            .get(&tconn)
            .is_some_and(super::toggle_skills::is_fake_dead)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    }
    let Some((def, lv)) = world_data.npc_skill_def_and_level(npc.template.self_id, skill_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let sem = l2_skills_core::skill_rules::resolve_rule(
        skill_id as i32,
        lv.level,
        &def.name,
        lv.power,
        f64::from(def.buff.max(0)),
        def.spell,
        f64::from(def.distance),
    );
    let consumed_mp = lv.mp.max(0.0);
    let skill_power = lv.power.max(0.0);
    let skill_level = lv.level.max(1);
    let hit_time_ms = f64::from(def.hit_time.max(0));
    let raw_reuse_ms = f64::from(lv.reuse.unwrap_or(def.reuse).max(0));
    let cast_range = if def.distance > 0 {
        f64::from(def.distance)
    } else {
        sem.cast_range.unwrap_or(40.0)
    }
    .max(40.0);
    if world_data
        .zones
        .is_in_peace_zone(f64::from(ssnap.x), f64::from(ssnap.y), Some(ssnap.z.round() as i32))
        || world_data
            .zones
            .is_in_peace_zone(f64::from(tsnap.x), f64::from(tsnap.y), Some(tsnap.z.round() as i32))
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let ready_at = state
        .npc_world
        .npc_skill_cooldowns
        .get(&npc_id)
        .and_then(|m| m.get(&skill_id).copied())
        .unwrap_or(0);
    if now_ms < ready_at || f64::from(ssnap.mp) < consumed_mp {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let dist = distance_2d(
        f64::from(ssnap.x),
        f64::from(ssnap.y),
        f64::from(tsnap.x),
        f64::from(tsnap.y),
    );
    if dist > cast_range {
        if !can_move(&imp) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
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
        let (dx, dy, dz) = action_stop_coords(
            f64::from(ssnap.x),
            f64::from(ssnap.y),
            f64::from(ssnap.z),
            f64::from(tsnap.x),
            f64::from(tsnap.y),
            f64::from(tsnap.z),
            cast_range,
            false,
        );
        if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
            s.control_mode = SummonControlMode::Move;
            s.follow_owner = false;
        }
        let _ = state
            .hot_world
            .set_destination(npc_id, dx as f32, dy as f32, dz as f32, run_spd);
        let pkt = encode_move_to_pawn(
            npc_id as i32,
            target_u32 as i32,
            cast_range.round() as i32,
            f64_to_i32(f64::from(ssnap.x)),
            f64_to_i32(f64::from(ssnap.y)),
            f64_to_i32(f64::from(ssnap.z)),
            f64_to_i32(f64::from(tsnap.x)),
            f64_to_i32(f64::from(tsnap.y)),
            f64_to_i32(f64::from(tsnap.z)),
        );
        broadcast_to_npc_viewers(state, npc_id, Some(owner_char_id as u32), &pkt, outbound);
        return;
    }

    let p_atk = f64::from(npc.template.p_atk);
    let p_atk_rnd = f64::from(npc.template.p_atk_rnd);
    let target_p_def = state
        .npc_world
        .npcs
        .get(&target_u32)
        .map(|t| f64::from(t.template.p_def))
        .or_else(|| {
            state
                .char_to_conn
                .get(&i64::from(target_u32))
                .and_then(|tc| state.sessions.get(tc))
                .and_then(|s| s.actor.as_ref().map(|a| a.combat.p_def))
        })
        .unwrap_or(100.0);
    // Cursed Blow (4709) is a `fatal` skill: power scales with the caster's missing HP.
    let eff_power = if skill_id == 4709 {
        calc_fatal_power(skill_power, f64::from(ssnap.hp), f64::from(ssnap.max_hp))
    } else {
        skill_power
    };
    let dmg = calc_melee_damage(
        p_atk,
        p_atk_rnd,
        target_p_def,
        false,
        false,
        eff_power,
        1.0,
        0.0,
        state.npc_world.rng.next_f64(),
    )
    .max(1.0);
    let dmg_i32 = dmg.round().max(1.0) as i32;
    let target_cp_before = tsnap.cp;
    let target_hp_before = tsnap.hp;
    let dealt = if let Some(st) = store {
        super::combat::apply_damage_with_stats(
            world_data,
            st,
            state,
            npc_id,
            target_u32,
            dmg_i32,
            now_ms,
            outbound,
        )
    } else {
        super::combat::apply_damage(state, npc_id, target_u32, dmg_i32, now_ms, outbound)
    };
    let target_after = state.hot_world.get_entity(target_u32);
    let damaged = dealt > 0
        || target_after.is_some_and(|e| e.hp < target_hp_before || e.cp < target_cp_before);
    if !damaged {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if let Some(cur_ssnap) = state.hot_world.get_entity(npc_id) {
        let new_smp = (cur_ssnap.mp - consumed_mp as f32).max(0.0);
        let _ = state.hot_world.set_vitals(
            npc_id,
            cur_ssnap.hp,
            cur_ssnap.max_hp,
            new_smp,
            cur_ssnap.max_mp,
            cur_ssnap.cp,
            cur_ssnap.max_cp,
        );
    }
    let reuse_ms =
        l2_cold_world_core::fight_loop::npc_skill_reuse_ms(raw_reuse_ms.round() as i64).max(0) as u64;
    state
        .npc_world
        .npc_skill_cooldowns
        .entry(npc_id)
        .or_default()
        .insert(skill_id, now_ms.saturating_add(reuse_ms));

    let pkt = encode_skill_started(
        npc_id as i32,
        target_u32 as i32,
        skill_id as i32,
        skill_level,
        hit_time_ms.round().max(0.0) as i32,
        i32::try_from(reuse_ms).unwrap_or(i32::MAX),
        f64_to_i32(f64::from(ssnap.x)),
        f64_to_i32(f64::from(ssnap.y)),
        f64_to_i32(f64::from(ssnap.z)),
    );
    broadcast_to_npc_viewers(state, npc_id, Some(owner_char_id as u32), &pkt, outbound);
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);

    let target_alive = target_after.is_some_and(|e| (e.flags & FLAG_ALIVE) != 0 && e.hp > 0.0);
    if apply_stun && target_alive {
        if let Some(st) = store {
            let show_monster_level = state.npc_world.show_monster_level;
            let _ = super::effects::apply_skill_effect_to_target(
                world_data,
                st,
                state,
                npc_id,
                target_u32,
                skill_id,
                skill_level,
                now_ms,
                show_monster_level,
                outbound,
            );
        }
    }
}

#[cfg(test)]
pub(super) fn on_action_use(
    state: &mut WorldState,
    conn_id: u64,
    action_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let wd = LoadedWorldData::minimal_builtin();
    on_action_use_with_store(&wd, state, conn_id, action_id, None, outbound);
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
                strong_type_max_hp_mul: 1.0,
                strong_type_skill_ids: Vec::new(),
                race: String::new(),
                undead: false,
                passive_damage_modifiers: Default::default(),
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
            false,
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
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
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

    const GOLDEN_SUMMON_BUFF_STANCE_JSON: &str =
        include_str!("../../tests/fixtures/summon_buff_stance_golden.json");

    fn golden_entry(label: &str) -> (usize, String) {
        let root =
            crate::json::parse_json(GOLDEN_SUMMON_BUFF_STANCE_JSON).expect("parse summon golden");
        let arr = root.as_array().expect("summon golden array");
        let entry = arr
            .iter()
            .find(|v| v.get("label").and_then(|s| s.as_str()) == Some(label))
            .unwrap_or_else(|| panic!("missing golden label {label}"));
        let len = entry
            .get("byteLen")
            .and_then(|v| v.as_i64())
            .expect("golden byteLen") as usize;
        let hex = entry
            .get("canonicalHex")
            .and_then(|v| v.as_str())
            .expect("golden canonicalHex")
            .to_string();
        (len, hex)
    }

    fn mask_range(buf: &mut [u8], start: usize, end: usize) {
        let s = start.min(buf.len());
        let e = end.min(buf.len());
        for b in &mut buf[s..e] {
            *b = 0xee;
        }
    }

    /// Mirrors `scripts/wire-suite.js::canonicalizePacket` for `summon-buff-stance`.
    fn canonicalize_summon_packet(name: &str, raw: &[u8]) -> Vec<u8> {
        let mut buf = raw.to_vec();
        match name {
            "SkillStarted" => {
                mask_range(&mut buf, 5, 9);
                mask_range(&mut buf, 25, 37);
            }
            "NpcInfo" if buf.len() >= 29 => {
                mask_range(&mut buf, 1, 5);
                mask_range(&mut buf, 13, 29);
            }
            "PetInfo" if buf.len() >= 33 => {
                mask_range(&mut buf, 5, 9);
                mask_range(&mut buf, 17, 33);
                let mut off = 113;
                for _ in 0..2 {
                    while off + 1 < buf.len() && !(buf[off] == 0 && buf[off + 1] == 0) {
                        off += 2;
                    }
                    off += 2;
                }
                if off + 48 <= buf.len() {
                    mask_range(&mut buf, off + 28, off + 36);
                }
            }
            "PetStatusUpdate" if buf.len() >= 37 => {
                mask_range(&mut buf, 5, 21);
                let mut off = 21;
                while off + 1 < buf.len() && !(buf[off] == 0 && buf[off + 1] == 0) {
                    off += 2;
                }
                off += 2;
                mask_range(&mut buf, off, off + 8);
            }
            "MagicSkillLaunched" => {
                let len = buf.len();
                mask_range(&mut buf, 17, len);
            }
            "AbnormalStatusUpdate" if buf.len() >= 3 => {
                let count = u16::from_le_bytes([buf[1], buf[2]]) as usize;
                for i in 0..count {
                    let base = 3 + i * 10;
                    if base + 10 <= buf.len() {
                        mask_range(&mut buf, base + 6, base + 10);
                    }
                }
            }
            _ => {}
        }
        buf
    }

    fn hex_encode(bytes: &[u8]) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(bytes.len() * 2);
        for &b in bytes {
            out.push(HEX[usize::from(b >> 4)] as char);
            out.push(HEX[usize::from(b & 0x0f)] as char);
        }
        out
    }

    fn assert_matches_summon_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = golden_entry(label);
        assert_eq!(
            raw.len(),
            exp_len,
            "byte length mismatch for {label} ({name})"
        );
        let actual_hex = hex_encode(&canonicalize_summon_packet(name, raw));
        assert_eq!(
            actual_hex, exp_hex,
            "canonical hex mismatch for {label} ({name})"
        );
    }

    #[test]
    fn summon_buff_stance_packets_match_golden_byte_for_byte() {
        use l2_c4_protocol::game_responses::{
            encode_magic_skill_launched, encode_pet_status_show, encode_skill_started,
        };
        use l2_c4_protocol::social_responses::encode_abnormal_status_update;

        let (world_data, store, mut state, player_id) = summon_test_world(10);
        assert_eq!(player_id, 2_000_002 - 2); // ensure unit world can test literal id below

        // Build literal caster_id = 2_000_002 (0x1e8482) to match WireMystic3 golden.
        let caster_id = 2_000_002i32;
        let started_pkt =
            encode_skill_started(caster_id, caster_id, 1111, 1, 15000, 21_600_000, -81392, 243424, -3720);
        assert_matches_summon_golden("summon.SkillStarted.1111", "SkillStarted", &started_pkt);

        // Negative control: wrong skill id fails canonical match
        let wrong_started =
            encode_skill_started(caster_id, caster_id, 1040, 1, 15000, 21_600_000, -81392, 243424, -3720);
        assert_ne!(
            hex_encode(&canonicalize_summon_packet("SkillStarted", &wrong_started)),
            golden_entry("summon.SkillStarted.1111").1
        );

        // Spawn Kat the Cat via place_summon and verify NpcInfo, PetInfo, PetStatusUpdate, PetStatusShow
        let def = world_data.skill_def(1111).unwrap();
        let ldef = def.resolve_level_def(1).unwrap();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let summon_id = place_summon(
            &world_data,
            &mut state,
            1,
            i64::from(player_id),
            def,
            ldef,
            12006,
            now_ms,
            3200.0,
            &mut out,
        )
        .expect("place_summon");
        let spawn_pkts = packets_of(&out);
        let npc_info = spawn_pkts
            .iter()
            .find(|p| p[0] == 0x16)
            .expect("NpcInfo emitted on place_summon");
        assert_matches_summon_golden("summon.NpcInfo.12006", "NpcInfo", npc_info);
        // Fresh C4 summons must spawn in run state with the summon materialization
        // flag (state_invisible=2) and the real movement speed ratio (1.0 unbuffed).
        assert_eq!(npc_info[118], 1, "fresh summon NpcInfo state_run");
        assert_eq!(npc_info[121], 2, "fresh summon NpcInfo summon spawn flag");
        assert_eq!(
            f64::from_le_bytes(npc_info[73..81].try_into().unwrap()),
            1.0,
            "fresh summon NpcInfo movement speed ratio"
        );

        let pet_info = build_pet_info_packet(&state, summon_id, now_ms, 1).unwrap();
        assert_matches_summon_golden("summon.PetInfo", "PetInfo", &pet_info);

        let pet_status = build_pet_status_update_packet(&state, summon_id, now_ms).unwrap();
        assert_matches_summon_golden("summon.PetStatusUpdate", "PetStatusUpdate", &pet_status);

        let pet_show = encode_pet_status_show(1);
        assert_matches_summon_golden("summon.PetStatusShow", "PetStatusShow", &pet_show);

        let launched_1068 = encode_magic_skill_launched(caster_id, 1068, 1, &[summon_id as i32]);
        assert_matches_summon_golden(
            "summon.buff.MagicSkillLaunched.1068",
            "MagicSkillLaunched",
            &launched_1068,
        );

        let abn_1040 = encode_abnormal_status_update(&[1040, 1, 1200]);
        assert_matches_summon_golden(
            "self.buff.AbnormalStatusUpdate.1040",
            "AbnormalStatusUpdate",
            &abn_1040,
        );
        drop(store);
    }

    #[test]
    fn live_summon_buff_stance_matches_golden_over_tcp() {
        use crate::game_server::tests as mod_tests;
        use l2_c4_protocol::wire::PacketWriter;
        use std::time::Duration;

        let temp = mod_tests::TempDirGuard::new("golden_summon_live");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        store.set_world_data(Arc::clone(&world_data));

        // Provision 3 characters so WireMystic3 receives char_id = 2_000_002 (matching golden)
        for (acct, name, race, class_id) in [
            ("headless_1", "WireHuman1", 0, 0),
            ("headless_2", "WireDwarf2", 4, 53),
            ("headless_3", "WireMystic3", 0, 10),
        ] {
            store.ensure_account(acct, "").unwrap();
            let _ = store
                .create_character(NewCharacterSpec {
                    username: acct.to_string(),
                    name: name.to_string(),
                    class_id,
                    race,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: if class_id == 10 { 20 } else { 1 },
                    hp: if class_id == 10 { 300.0 } else { 80.0 },
                    max_hp: if class_id == 10 { 300.0 } else { 80.0 },
                    mp: if class_id == 10 { 400.0 } else { 30.0 },
                    max_mp: if class_id == 10 { 400.0 } else { 30.0 },
                    cp: 120.0,
                    max_cp: 120.0,
                    loc_x: -81392,
                    loc_y: 243424,
                    loc_z: -3720,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
        }
        let mystic = store.character_by_name("WireMystic3").unwrap();
        assert_eq!(mystic.id, 2_000_002);
        store
            .upsert_skills(
                mystic.id,
                &[
                    NewSkillSpec { self_id: 1111, name: "Summon Kat the Cat".to_string(), passive: false, level: 1 },
                    NewSkillSpec { self_id: 1068, name: "Might".to_string(), passive: false, level: 1 },
                    NewSkillSpec { self_id: 1040, name: "Shield".to_string(), passive: false, level: 1 },
                ],
            )
            .unwrap();
        store
            .add_item(
                mystic.id,
                AddItemSpec {
                    self_id: 1458,
                    name: "Crystal: D-Grade".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        let store = Arc::new(Mutex::new(store));
        let admissions = crate::auth_server::SessionAdmissionBook::new();
        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: false,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(opts, world_data, store, admissions).unwrap();
        let port = server.local_port();

        let mut c3 = mod_tests::RawClient::connect(port, [0u8; 8]);
        c3.set_read_timeout(Duration::from_secs(22));
        mod_tests::send_protocol_version(&mut c3, 656);
        assert_eq!(c3.recv_packet()[0], 0x00);
        mod_tests::send_auth_login(&mut c3, "headless_3", 0, 0);
        assert_eq!(c3.recv_packet()[0], 0x13);
        mod_tests::send_char_selected(&mut c3, 0);
        assert_eq!(c3.recv_packet()[0], 0x15);
        mod_tests::send_enter_world(&mut c3);
        let ui = c3.recv_until_opcode(0x04);
        assert_eq!(ui[0], 0x04);
        let _ = c3.recv_until_opcode(0x1b); // ItemsList
        let _ = c3.recv_until_opcode(0x04); // computed UserInfo

        // 1. Cast Summon Kat the Cat (1111, hitTime=15000ms) -> SkillStarted -> NpcInfo(12006)
        let mut sk1 = PacketWriter::new(0x2f);
        sk1.write_d(1111).write_d(0).write_c(0);
        c3.send_packet(sk1.finish(false));

        let started_1111 = c3.recv_until_opcode(0x48);
        assert_matches_summon_golden("summon.SkillStarted.1111", "SkillStarted", &started_1111);

        let npc_info_12006 = loop {
            let p = c3.recv_packet();
            if p.first().copied() == Some(0x16) && p.len() >= 9 {
                let tmpl_id = i32::from_le_bytes([p[5], p[6], p[7], p[8]]) - 1_000_000;
                if tmpl_id == 12006 {
                    break p;
                }
            }
        };
        assert_matches_summon_golden("summon.NpcInfo.12006", "NpcInfo", &npc_info_12006);
        let mut nr = PacketReader::new(&npc_info_12006);
        let pet_obj_id = nr.read_d().unwrap();
        let _ = nr.read_d().unwrap();
        let _ = nr.read_d().unwrap();
        let pet_x = nr.read_d().unwrap();
        let pet_y = nr.read_d().unwrap();
        let pet_z = nr.read_d().unwrap();

        // 2. Click 1 selects summon (DestSelected); Click 2 opens status window (PetInfo + PetStatusUpdate + PetStatusShow)
        let mut act1 = PacketWriter::new(0x04);
        act1.write_d(pet_obj_id)
            .write_d(pet_x)
            .write_d(pet_y)
            .write_d(pet_z)
            .write_c(0);
        c3.send_packet(act1.finish(false));
        let dest_sel = c3.recv_until_opcode(0xa6);
        assert_eq!(PacketReader::new(&dest_sel).read_d().unwrap(), pet_obj_id);

        let mut act2 = PacketWriter::new(0x04);
        act2.write_d(pet_obj_id)
            .write_d(pet_x)
            .write_d(pet_y)
            .write_d(pet_z)
            .write_c(0);
        c3.send_packet(act2.finish(false));

        let mut pet_info = None;
        let mut pet_status = None;
        let mut pet_show = None;
        for _ in 0..16 {
            let p = c3.recv_packet();
            match p.first().copied() {
                Some(0xb1) => pet_info = Some(p),
                Some(0xb5) => pet_status = Some(p),
                Some(0xb0) => pet_show = Some(p),
                _ => {}
            }
            if pet_info.is_some() && pet_status.is_some() && pet_show.is_some() {
                break;
            }
        }
        assert_matches_summon_golden(
            "summon.PetInfo",
            "PetInfo",
            pet_info.as_ref().expect("PetInfo"),
        );
        assert_matches_summon_golden(
            "summon.PetStatusUpdate",
            "PetStatusUpdate",
            pet_status.as_ref().expect("PetStatusUpdate"),
        );
        assert_matches_summon_golden(
            "summon.PetStatusShow",
            "PetStatusShow",
            pet_show.as_ref().expect("PetStatusShow"),
        );

        // 3. Buff Might (1068) on own summon -> MagicSkillLaunched(1068)
        let mut sk2 = PacketWriter::new(0x2f);
        sk2.write_d(1068).write_d(0).write_c(0);
        c3.send_packet(sk2.finish(false));
        let launch_1068 = c3.recv_until_opcode(0x76);
        assert_matches_summon_golden(
            "summon.buff.MagicSkillLaunched.1068",
            "MagicSkillLaunched",
            &launch_1068,
        );

        // 4. Select self + cast Shield (1040) -> AbnormalStatusUpdate(0x7f)
        let mut act_self = PacketWriter::new(0x04);
        act_self
            .write_d(mystic.id as i32)
            .write_d(-81392)
            .write_d(243424)
            .write_d(-3720)
            .write_c(0);
        c3.send_packet(act_self.finish(false));
        let _ = c3.recv_until_opcode(0xa6);

        let mut sk3 = PacketWriter::new(0x2f);
        sk3.write_d(1040).write_d(0).write_c(0);
        c3.send_packet(sk3.finish(false));
        let abn_1040 = c3.recv_until_opcode(0x7f);
        assert_matches_summon_golden(
            "self.buff.AbnormalStatusUpdate.1040",
            "AbnormalStatusUpdate",
            &abn_1040,
        );

        // 5. Unsummon via ActionUse (0x45, actionId=52) -> DeleteOb(pet_obj_id)
        let mut unsum = PacketWriter::new(0x45);
        unsum.write_d(52).write_d(0).write_c(0);
        c3.send_packet(unsum.finish(false));
        let del_pkt = loop {
            let p = c3.recv_packet();
            if p.first().copied() == Some(0x12) && p.len() >= 5 {
                let oid = i32::from_le_bytes([p[1], p[2], p[3], p[4]]);
                if oid == pet_obj_id {
                    break p;
                }
            }
        };
        assert_eq!(PacketReader::new(&del_pkt).read_d().unwrap(), pet_obj_id);

        let logout = PacketWriter::new(0x09);
        c3.send_packet(logout.finish(false));
        assert_eq!(c3.recv_until_opcode(0x7e)[0], 0x7e);

        server.close();
    }

    fn temp_pet_db_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "l2_pet_contract_{tag}_{}_{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn insert_test_monster(
        state: &mut WorldState,
        npc_self_id: u32,
        level: i32,
        max_hp: f64,
        exp: f64,
        sp: i64,
        x: i32,
        y: i32,
        z: i32,
    ) -> u32 {
        let npc_id = state.npc_world.allocate_id();
        let tmpl = Arc::new(NpcTemplate {
            self_id: npc_self_id,
            display_id: None,
            kind: "Monster".to_string(),
            name: "Test Mob".to_string(),
            title: String::new(),
            level,
            hostile: false,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 25,
            p_atk: 10.0,
            p_atk_rnd: 2.0,
            p_def: 50.0,
            m_atk: 5.0,
            m_def: 40.0,
            accur: 50.0,
            evasion: 40.0,
            crit: 40.0,
            atk_spd: 250,
            cast_spd: 250,
            atk_radius: 40,
            walk_spd: 50,
            run_spd: 100,
            max_hp,
            max_mp: 50.0,
            rev_hp: 1.0,
            rev_mp: 1.0,
            corpse_time_ms: 10_000,
            radius: 12.0,
            size: 20.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp,
            sp,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: "animal".to_string(),
            undead: false,
            passive_damage_modifiers: l2_hot_combat_core::DamageModifierStats::default(),
        });
        state.npc_world.npcs.insert(
            npc_id,
            NpcInstance {
                id: npc_id,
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
                home_x: x,
                home_y: y,
                home_z: z,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_id,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: 50.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                move_speed: 100.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_npcs.insert(npc_id);
        }
        npc_id
    }

    fn give_item(store: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32, amount: i64) -> i64 {
        let mut st = store.lock().unwrap();
        let items = st
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id,
                    name: format!("item-{self_id}"),
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable: amount > 1,
                },
            )
            .unwrap();
        items
            .iter()
            .rev()
            .find(|i| i.self_id == self_id)
            .unwrap()
            .id
    }

    fn pet_test_world() -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32) {
        let (_minimal, store, state, player_id) = summon_test_world(0);
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).unwrap();
        (world_data, store, state, player_id)
    }

    #[test]
    fn persistent_pet_collar_summon_unsummon_survives_db_reopen() {
        let db_path = temp_pet_db_path("persist");
        let (world_data, _old_store, mut state, player_id) = pet_test_world();
        let world_data = Arc::new(world_data);
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let real_char_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_pet1", "pw").unwrap();
            let ch = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_pet1".to_string(),
                    name: "HeadlessPet".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 20,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            if let Some(s) = state.sessions.get_mut(&1) {
                if let Some(a) = s.actor.as_mut() {
                    a.char_id = ch.id;
                    a.level = 20;
                }
            }
            state.char_to_conn.clear();
            state.char_to_conn.insert(ch.id, 1);
            let snap = state.hot_world.get_entity(player_id).unwrap();
            state.hot_world.remove_entity(player_id);
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch.id as u32,
                    hp: snap.hp,
                    max_hp: snap.max_hp,
                    mp: snap.mp,
                    max_mp: snap.max_mp,
                    cp: snap.cp,
                    max_cp: snap.max_cp,
                    hp_regen: 1.0,
                    mp_regen: 1.0,
                    cp_regen: 0.0,
                    x: snap.x,
                    y: snap.y,
                    z: snap.z,
                    move_speed: snap.move_speed,
                    aggro_radius: snap.aggro_radius,
                    aggro_eligible_at_ms: 0,
                    lod_tier: snap.lod_tier,
                    flags: snap.flags,
                })
                .unwrap();
            ch.id
        };
        let wolf_collar = give_item(&store, real_char_id, 2375, 1);
        let hatch_flute = give_item(&store, real_char_id, 3500, 1);

        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(summon_test_world(0).2),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        // 1. Summon Wolf (2375 -> 12077) via UseItem.
        let mut out = Vec::new();
        let pet_id = {
            rt.on_use_item(&mut state, 1, wolf_collar as i32, &mut out);
            let pkts = packets_of(&out);
            assert!(pkts.iter().any(|p| p[0] == 0xb1), "PetInfo emitted");
            assert!(pkts.iter().any(|p| p[0] == 0xb5), "PetStatusUpdate emitted");
            let id = state
                .npc_world
                .active_summon_for_owner(real_char_id)
                .expect("wolf summoned");
            let ps = state.npc_world.summons.get(&id).unwrap();
            assert!(ps.is_pet);
            assert_eq!(ps.control_item_id, Some(wolf_collar));
            assert_eq!(ps.pet_level, 15);
            id
        };

        // 2. Negative control: second pet collar rejected while Wolf is out.
        out.clear();
        {
            rt.on_use_item(&mut state, 1, hatch_flute as i32, &mut out);
            let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
            assert_eq!(ops, vec![0x25, 0x4a], "second pet rejected");
        }

        // 3. Award EXP/SP, lower fed, recall via UseItem (saves to SQLite).
        let (saved_level, saved_exp, saved_sp, saved_fed) = {
            let now_ms = state.wall_clock.now_ms();
            award_pet_exp_sp(
                &world_data,
                &store,
                &mut state,
                pet_id,
                50_000.0,
                123.0,
                1.0,
                1.0,
                1.0,
                now_ms,
                &mut out,
            );
            let ps = state.npc_world.summons.get_mut(&pet_id).unwrap();
            ps.pet_fed = 77;
            let tuple = (ps.pet_level, ps.pet_exp, ps.pet_sp, ps.pet_fed);
            out.clear();
            rt.on_use_item(&mut state, 1, wolf_collar as i32, &mut out);
            assert!(state.npc_world.active_summon_for_owner(real_char_id).is_none());
            tuple
        };
        assert!(saved_level > 15, "wolf leveled up from EXP award");

        // 4. Reopen SQLite from disk and verify persisted pet_data row.
        drop(rt);
        drop(store);
        let (reopened, _) = WorldStore::open(&db_path).unwrap();
        let rec = reopened
            .load_pet_data(wolf_collar)
            .unwrap()
            .expect("persisted pet_data row");
        assert_eq!(rec.npc_id, 12077);
        assert_eq!(rec.level, saved_level);
        assert_eq!(rec.exp, saved_exp);
        assert_eq!(rec.sp, saved_sp);
        assert_eq!(rec.fed, saved_fed);
        assert!(!rec.dead);
        drop(reopened);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn pet_damage_share_owner_share_level_penalty_and_xp_cap() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let char_id = i64::from(player_id);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let mut out = Vec::new();
        let collar = give_item(&store, char_id, 2375, 1);

        // 1. Damage-share pet (Wolf 12077) at Lv15 deals 50/100 HP to Lv15 mob.
        // Place player outside any peace zone so death EXP loss applies.
        let p_old = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: player_id,
            flags: p_old.flags,
            hp: p_old.hp,
            max_hp: p_old.max_hp,
            mp: p_old.mp,
            max_mp: p_old.max_mp,
            cp: p_old.cp,
            max_cp: p_old.max_cp,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: p_old.move_speed,
            aggro_radius: p_old.aggro_radius,
            aggro_eligible_at_ms: 0,
            lod_tier: p_old.lod_tier,
        });
        assert!(
            !world_data.zones.is_in_peace_zone(0.0, 0.0, Some(0)),
            "test coords must be outside peace zone"
        );
        let wolf_id = on_use_pet_control_item(
            &world_data,
            &store,
            &mut state,
            1,
            char_id,
            collar,
            12077,
            now_ms,
            aoi_radius,
            &mut out,
        )
        .unwrap();
        let wolf_exp_before = state.npc_world.summons.get(&wolf_id).unwrap().pet_exp;
        let p_snap = state.hot_world.get_entity(player_id).unwrap();
        let (px, py, pz) = (p_snap.x.round() as i32, p_snap.y.round() as i32, p_snap.z.round() as i32);
        let mob_id = insert_test_monster(&mut state, 20001, 15, 100.0, 20.0, 10, px + 10, py, pz);
        out.clear();
        let dealt = super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            wolf_id,
            mob_id,
            50,
            now_ms,
            &mut out,
        );
        assert_eq!(dealt, 50);
        // Kill mob with player for the remaining 50 HP -> 50% share each.
        out.clear();
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            mob_id,
            50,
            now_ms + 100,
            &mut out,
        );
        let wolf_after = state.npc_world.summons.get(&wolf_id).unwrap();
        assert!(wolf_after.pet_exp > wolf_exp_before, "wolf earned damage share EXP");
        assert!(wolf_after.pet_sp > 0, "wolf earned damage share SP");

        // 1b. Negative control: pet > 2500 distance from slain mob earns 0 damage share.
        let wolf_exp_pre_far = wolf_after.pet_exp;
        let wolf_sp_pre_far = wolf_after.pet_sp;
        let far_mob = insert_test_monster(&mut state, 20004, 15, 100.0, 20.0, 10, px + 3000, py, pz);
        out.clear();
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            wolf_id,
            far_mob,
            100,
            now_ms + 150,
            &mut out,
        );
        let wolf_after_far = state.npc_world.summons.get(&wolf_id).unwrap();
        assert_eq!(wolf_after_far.pet_exp, wolf_exp_pre_far, "far pet (>2500) gets 0 EXP");
        assert_eq!(wolf_after_far.pet_sp, wolf_sp_pre_far, "far pet (>2500) gets 0 SP");

        // 2. Negative control: pet >= 9 levels above mob gets 0 EXP/SP (`pet.level_penalty`).
        let wolf_exp_mid = wolf_after_far.pet_exp;
        let wolf_sp_mid = wolf_after_far.pet_sp;
        let low_mob = insert_test_monster(&mut state, 20002, 1, 100.0, 20.0, 10, px + 10, py, pz);
        out.clear();
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            wolf_id,
            low_mob,
            100,
            now_ms + 200,
            &mut out,
        );
        let wolf_after_low = state.npc_world.summons.get(&wolf_id).unwrap();
        assert_eq!(wolf_after_low.pet_exp, wolf_exp_mid, "lv15 wolf vs lv1 mob gets 0 EXP");
        assert_eq!(wolf_after_low.pet_sp, wolf_sp_mid, "lv15 wolf vs lv1 mob gets 0 SP");

        // 3. Owner-share pet (Baby Buffalo 12780): 70/30 below Lv20, 90/10 at Lv20+.
        unsummon_by_id_with_store(&mut state, wolf_id, Some(&store), &mut out);
        let baby_item = give_item(&store, char_id, 6648, 1);
        let baby_id = on_use_pet_control_item(
            &world_data,
            &store,
            &mut state,
            1,
            char_id,
            baby_item,
            12780,
            now_ms + 300,
            aoi_radius,
            &mut out,
        )
        .unwrap();
        // Set baby to Lv15 (70/30 split).
        refresh_pet_after_exp_change(
            &world_data,
            &store,
            &mut state,
            baby_id,
            15,
            world_data.pet_catalog.stats_for(12780, 15).unwrap().exp,
            0,
            now_ms + 300,
            &mut out,
        );
        let baby_exp_before = state.npc_world.summons.get(&baby_id).unwrap().pet_exp;
        let (owner_exp, owner_sp) = super::super::progression::apply_owner_pet_share_for_member(
            &world_data,
            &store,
            &mut state,
            char_id,
            15,
            100.0,
            10.0,
            1.0,
            1.0,
            1.0,
            now_ms + 400,
            &mut out,
        );
        assert!((owner_exp - 70.0).abs() < 1e-9);
        assert!((owner_sp - 7.0).abs() < 1e-9);
        assert_eq!(
            state.npc_world.summons.get(&baby_id).unwrap().pet_exp,
            baby_exp_before + 30
        );
        // Set baby to Lv25 (90/10 split).
        refresh_pet_after_exp_change(
            &world_data,
            &store,
            &mut state,
            baby_id,
            25,
            world_data.pet_catalog.stats_for(12780, 25).unwrap().exp,
            0,
            now_ms + 500,
            &mut out,
        );
        let (owner_exp_25, owner_sp_25) =
            super::super::progression::apply_owner_pet_share_for_member(
                &world_data,
                &store,
                &mut state,
                char_id,
                25,
                100.0,
                10.0,
                1.0,
                1.0,
                1.0,
                now_ms + 600,
                &mut out,
            );
        assert!((owner_exp_25 - 90.0).abs() < 1e-9);
        assert!((owner_sp_25 - 9.0).abs() < 1e-9);

        // 4. XP cap (`pet.xp_rates_and_caps`): massive award clamps to table max_exp.
        let max_exp =
            l2_c4_rules_core::pet_rules::pet_max_exp(world_data.pet_catalog.exp_table(12780).unwrap());
        award_pet_exp_sp(
            &world_data,
            &store,
            &mut state,
            baby_id,
            1e15,
            100.0,
            10.0,
            1.0,
            1.0,
            now_ms + 700,
            &mut out,
        );
        assert_eq!(
            state.npc_world.summons.get(&baby_id).unwrap().pet_exp,
            max_exp
        );
    }

    #[test]
    fn pet_death_loss_retains_corpse_and_skill_2179_resurrects_consuming_6387() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let char_id = i64::from(player_id);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let mut out = Vec::new();
        let collar = give_item(&store, char_id, 2375, 1);

        // Learn skill 2179 (Blessed Scroll of Resurrection: For Pets).
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_skills.insert(2179, (1, false));
        }

        // Place player outside any peace zone so death EXP loss applies.
        let p_old = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: player_id,
            flags: p_old.flags,
            hp: p_old.hp,
            max_hp: p_old.max_hp,
            mp: p_old.mp,
            max_mp: p_old.max_mp,
            cp: p_old.cp,
            max_cp: p_old.max_cp,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: p_old.move_speed,
            aggro_radius: p_old.aggro_radius,
            aggro_eligible_at_ms: 0,
            lod_tier: p_old.lod_tier,
        });
        assert!(
            !world_data.zones.is_in_peace_zone(0.0, 0.0, Some(0)),
            "test coords must be outside peace zone"
        );
        let wolf_id = on_use_pet_control_item(
            &world_data,
            &store,
            &mut state,
            1,
            char_id,
            collar,
            12077,
            now_ms,
            aoi_radius,
            &mut out,
        )
        .unwrap();
        let start_exp = world_data.pet_catalog.stats_for(12077, 15).unwrap().exp + 5000;
        refresh_pet_after_exp_change(
            &world_data,
            &store,
            &mut state,
            wolf_id,
            15,
            start_exp,
            10,
            now_ms,
            &mut out,
        );
        if let Some(s) = state.sessions.get_mut(&1) {
            s.target_id = Some(wolf_id as i32);
        }

        // Negative control 1: casting 2179 on an alive pet is rejected.
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 2179, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25));
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // Kill the Wolf -> death loss applied, corpse retained in `summons` and `owner_to_summon`.
        let expected_death = l2_c4_rules_core::pet_rules::compute_pet_death_loss(
            world_data.pet_catalog.exp_table(12077).unwrap(),
            l2_c4_rules_core::pet_rules::PetDeathLossInput {
                level: 15,
                exp_before: start_exp,
                peace_zone: false,
                pvp_flag: false,
                safe_cell: false,
                recovery: 100.0,
            },
        )
        .unwrap();
        out.clear();
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            999_999,
            wolf_id,
            9999,
            now_ms + 50,
            &mut out,
        );
        assert!(state.npc_world.npcs.get(&wolf_id).unwrap().dead);
        assert!(state.npc_world.summons.get(&wolf_id).unwrap().pet_dead);
        assert_eq!(
            state.npc_world.owner_to_summon.get(&char_id).copied(),
            Some(wolf_id),
            "dead pet corpse retained for resurrection"
        );
        assert_eq!(
            state.npc_world.active_summon_for_owner(char_id),
            None,
            "dead pet is not reported as an active living summon"
        );
        assert_eq!(
            state.npc_world.summons.get(&wolf_id).unwrap().pet_exp,
            expected_death.exp_after
        );
        assert!(expected_death.lost_exp > 0);
        assert!(store.lock().unwrap().load_pet_data(collar).unwrap().unwrap().dead);

        // Negative control 2: casting 2179 on a dead non-pet mob is rejected.
        let p_snap = state.hot_world.get_entity(player_id).unwrap();
        let dead_mob = insert_test_monster(
            &mut state,
            20003,
            10,
            50.0,
            5.0,
            1,
            p_snap.x.round() as i32 + 10,
            p_snap.y.round() as i32,
            p_snap.z.round() as i32,
        );
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            dead_mob,
            999,
            now_ms + 60,
            &mut out,
        );
        if let Some(s) = state.sessions.get_mut(&1) {
            s.target_id = Some(dead_mob as i32);
        }
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 2179, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25));
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // Negative control 3: casting 2179 on dead pet WITHOUT scroll 6387 is rejected.
        if let Some(s) = state.sessions.get_mut(&1) {
            s.target_id = Some(wolf_id as i32);
        }
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 2179, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25));
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // Positive control: give 1x scroll 6387, cast 2179 on dead Wolf -> consumes 6387, revives pet!
        give_item(&store, char_id, 6387, 1);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 2179, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48), "SkillStarted emitted");
        let (launch_at, end_at) = {
            let cast = state
                .sessions
                .get(&1)
                .unwrap()
                .combat
                .active_cast
                .as_ref()
                .expect("2179 active cast");
            (cast.launch_at_ms, cast.land_at_ms)
        };
        if let Some(la) = launch_at {
            out.clear();
            tick_combat(&world_data, &store, &mut state, la + 1, &mut out);
            assert!(packets_of(&out).iter().any(|p| p[0] == 0x76), "MagicSkillLaunched emitted");
        }
        out.clear();
        tick_combat(&world_data, &store, &mut state, end_at + 1, &mut out);
        let revive_pkts = packets_of(&out);
        let ops: Vec<u8> = revive_pkts.iter().map(|p| p[0]).collect();
        assert!(revive_pkts.iter().any(|p| p[0] == 0x07), "Revive emitted; got ops {ops:?}");
        assert!(revive_pkts.iter().any(|p| p[0] == 0xb1), "PetInfo emitted");
        assert!(revive_pkts.iter().any(|p| p[0] == 0xb5), "PetStatusUpdate emitted");
        assert!(!state.npc_world.npcs.get(&wolf_id).unwrap().dead);
        assert!(!state.npc_world.summons.get(&wolf_id).unwrap().pet_dead);
        assert_ne!(
            state.hot_world.get_entity(wolf_id).unwrap().flags & FLAG_ALIVE,
            0
        );
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == 6387)
                .map(|i| i.amount)
                .sum::<i64>(),
            0,
            "scroll 6387 consumed"
        );
        let revived_rec = store.lock().unwrap().load_pet_data(collar).unwrap().unwrap();
        assert!(!revived_rec.dead);
        assert_eq!(revived_rec.lost_exp, 0);
        assert_eq!(revived_rec.exp, expected_death.exp_after_revive);
    }

    #[test]
    fn dead_pet_lost_exp_persists_across_recall_reopen_and_resummon_and_2179_checks_range_and_servitor() {
        let db_path = temp_pet_db_path("dead_lost_exp");
        let (world_data, _old_store, mut state, player_id) = pet_test_world();
        let world_data = Arc::new(world_data);
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let real_char_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_pet2", "pw").unwrap();
            let ch = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_pet2".to_string(),
                    name: "HeadlessPet2".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 20,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            if let Some(s) = state.sessions.get_mut(&1) {
                if let Some(a) = s.actor.as_mut() {
                    a.char_id = ch.id;
                    a.level = 20;
                }
                s.known_skills.insert(2179, (1, false));
            }
            state.char_to_conn.clear();
            state.char_to_conn.insert(ch.id, 1);
            let snap = state.hot_world.get_entity(player_id).unwrap();
            state.hot_world.remove_entity(player_id);
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch.id as u32,
                    hp: snap.hp,
                    max_hp: snap.max_hp,
                    mp: snap.mp,
                    max_mp: snap.max_mp,
                    cp: snap.cp,
                    max_cp: snap.max_cp,
                    hp_regen: 1.0,
                    mp_regen: 1.0,
                    cp_regen: 0.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    move_speed: snap.move_speed,
                    aggro_radius: snap.aggro_radius,
                    aggro_eligible_at_ms: 0,
                    lod_tier: snap.lod_tier,
                    flags: snap.flags,
                })
                .unwrap();
            ch.id
        };
        let collar = give_item(&store, real_char_id, 2375, 1);
        give_item(&store, real_char_id, 6387, 1);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let mut out = Vec::new();

        // Summon Wolf outside peace zone, give EXP, kill it, recall it.
        let wolf_id = on_use_pet_control_item(
            &world_data,
            &store,
            &mut state,
            1,
            real_char_id,
            collar,
            12077,
            now_ms,
            aoi_radius,
            &mut out,
        )
        .unwrap();
        let start_exp = world_data.pet_catalog.stats_for(12077, 15).unwrap().exp + 5000;
        refresh_pet_after_exp_change(
            &world_data, &store, &mut state, wolf_id, 15, start_exp, 10, now_ms, &mut out,
        );
        let expected = l2_c4_rules_core::pet_rules::compute_pet_death_loss(
            world_data.pet_catalog.exp_table(12077).unwrap(),
            l2_c4_rules_core::pet_rules::PetDeathLossInput {
                level: 15,
                exp_before: start_exp,
                peace_zone: false,
                pvp_flag: false,
                safe_cell: false,
                recovery: 100.0,
            },
        )
        .unwrap();
        super::super::combat::apply_damage_with_stats(
            &world_data, &store, &mut state, 999_999, wolf_id, 9999, now_ms + 10, &mut out,
        );
        assert!(expected.lost_exp > 0);
        // Recall dead pet -> emits PetDelete (0xb6) and saves lost_exp!
        out.clear();
        unsummon_by_id_with_store(&mut state, wolf_id, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0xb6), "PetDelete emitted on recall");

        // Reopen DB from disk and verify lost_exp survived!
        drop(store);
        let (reopened, _) = WorldStore::open(&db_path).unwrap();
        let rec = reopened.load_pet_data(collar).unwrap().unwrap();
        assert!(rec.dead);
        assert_eq!(rec.lost_exp, expected.lost_exp);
        let store2 = Arc::new(Mutex::new(reopened));

        // Re-summon dead pet -> corpse spawns dead with preserved lost_exp and scheduled decay!
        out.clear();
        let wolf_id2 = on_use_pet_control_item(
            &world_data,
            &store2,
            &mut state,
            1,
            real_char_id,
            collar,
            12077,
            now_ms + 100,
            aoi_radius,
            &mut out,
        )
        .unwrap();
        assert!(state.npc_world.summons.get(&wolf_id2).unwrap().pet_dead);
        assert_eq!(
            state.npc_world.summons.get(&wolf_id2).unwrap().pet_lost_exp,
            expected.lost_exp
        );
        assert!(!state.npc_world.pending_decays.is_empty(), "dead re-summon schedules decay");

        // Negative control: moving caster past effect_range (600) aborts 2179 without consuming 6387!
        if let Some(s) = state.sessions.get_mut(&1) {
            s.target_id = Some(wolf_id2 as i32);
        }
        out.clear();
        handle_skill_use_request(&world_data, &store2, &mut state, 1, 2179, false, &mut out);
        let (launch_at, end_at) = {
            let cast = state.sessions.get(&1).unwrap().combat.active_cast.as_ref().unwrap();
            (cast.launch_at_ms, cast.land_at_ms)
        };
        let p_snap = state.hot_world.get_entity(real_char_id as u32).unwrap();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: real_char_id as u32,
            flags: p_snap.flags,
            hp: p_snap.hp,
            max_hp: p_snap.max_hp,
            mp: p_snap.mp,
            max_mp: p_snap.max_mp,
            cp: p_snap.cp,
            max_cp: p_snap.max_cp,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 750.0, // > 600 effect_range
            y: 0.0,
            z: 0.0,
            move_speed: p_snap.move_speed,
            aggro_radius: p_snap.aggro_radius,
            aggro_eligible_at_ms: 0,
            lod_tier: p_snap.lod_tier,
        });
        if let Some(la) = launch_at {
            out.clear();
            tick_combat(&world_data, &store2, &mut state, la + 1, &mut out);
        }
        out.clear();
        tick_combat(&world_data, &store2, &mut state, end_at + 1, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "out-of-range 2179 emits ActionFailed");
        assert!(state.npc_world.summons.get(&wolf_id2).unwrap().pet_dead, "pet stays dead");
        assert_eq!(
            store2.lock().unwrap().character_by_id(real_char_id).unwrap().items.iter().filter(|i| i.self_id == 6387).map(|i| i.amount).sum::<i64>(),
            1,
            "scroll 6387 NOT consumed on out-of-range abort"
        );

        // Move back in range and cast 2179 -> restores full persisted lost_exp and consumes 6387!
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: real_char_id as u32,
            flags: p_snap.flags,
            hp: p_snap.hp,
            max_hp: p_snap.max_hp,
            mp: p_snap.mp,
            max_mp: p_snap.max_mp,
            cp: p_snap.cp,
            max_cp: p_snap.max_cp,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: p_snap.move_speed,
            aggro_radius: p_snap.aggro_radius,
            aggro_eligible_at_ms: 0,
            lod_tier: p_snap.lod_tier,
        });
        out.clear();
        handle_skill_use_request(&world_data, &store2, &mut state, 1, 2179, false, &mut out);
        let (launch_at2, end_at2) = {
            let cast = state.sessions.get(&1).unwrap().combat.active_cast.as_ref().unwrap();
            (cast.launch_at_ms, cast.land_at_ms)
        };
        if let Some(la) = launch_at2 {
            out.clear();
            tick_combat(&world_data, &store2, &mut state, la + 1, &mut out);
        }
        out.clear();
        tick_combat(&world_data, &store2, &mut state, end_at2 + 1, &mut out);
        let revived = store2.lock().unwrap().load_pet_data(collar).unwrap().unwrap();
        assert!(!revived.dead);
        assert_eq!(revived.lost_exp, 0);
        assert_eq!(revived.exp, expected.exp_after_revive, "persisted lost_exp fully restored");
        assert_eq!(
            store2.lock().unwrap().character_by_id(real_char_id).unwrap().items.iter().filter(|i| i.self_id == 6387).map(|i| i.amount).sum::<i64>(),
            0,
            "scroll 6387 consumed"
        );

        // Negative control: dead NON-pet servitor target is rejected by 2179.
        give_item(&store2, real_char_id, 6387, 1);
        let servitor_id = state.npc_world.allocate_id();
        let serv_tmpl = state.npc_world.npcs.get(&wolf_id2).unwrap().template.clone();
        state.npc_world.npcs.insert(
            servitor_id,
            NpcInstance {
                id: servitor_id,
                template: serv_tmpl,
                blueprint: None,
                head: 0,
                dead: true,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state.npc_world.summons.insert(
            servitor_id,
            SummonState::new_servitor(
                real_char_id,
                1111,
                SummonControlMode::Idle,
                false,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                -1,
                0,
                0,
            ),
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: servitor_id,
                flags: FLAG_NPC,
                hp: 0.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 10.0,
                y: 0.0,
                z: 0.0,
                move_speed: 100.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_npcs.insert(servitor_id);
            s.target_id = Some(servitor_id as i32);
        }
        out.clear();
        handle_skill_use_request(&world_data, &store2, &mut state, 1, 2179, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "2179 rejects dead servitor");
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());
        assert_eq!(
            store2.lock().unwrap().character_by_id(real_char_id).unwrap().items.iter().filter(|i| i.self_id == 6387).map(|i| i.amount).sum::<i64>(),
            1,
            "scroll 6387 NOT consumed for dead servitor"
        );
        drop(store2);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn pet_control_item_lock_busy_guards_and_fractional_exp_mul() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let char_id = i64::from(player_id);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let mut out = Vec::new();
        let collar = give_item(&store, char_id, 2375, 1);

        // Positive control before summon: control item is NOT locked.
        assert!(!is_summoned_pet_control_item(&state, char_id, collar));

        // Busy guard: active trade blocks summoning.
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_trade = Some(super::super::trade::ActiveTrade {
                partner_char_id: 999,
                confirmed: false,
                items: vec![],
            });
        }
        out.clear();
        assert!(
            on_use_pet_control_item(
                &world_data, &store, &mut state, 1, char_id, collar, 12077, now_ms, aoi_radius, &mut out
            )
            .is_none()
        );
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25));
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_trade = None;
        }

        // Summon Wolf -> control item IS locked while alive AND while dead.
        let wolf_id = on_use_pet_control_item(
            &world_data, &store, &mut state, 1, char_id, collar, 12077, now_ms, aoi_radius, &mut out,
        )
        .unwrap();
        assert!(is_summoned_pet_control_item(&state, char_id, collar));

        // Check fractional EXP with exp_mul: 0.4 * 5.0 * 2.0 = 4 (NOT 0).
        let exp_before = state.npc_world.summons.get(&wolf_id).unwrap().pet_exp;
        award_pet_exp_sp(
            &world_data, &store, &mut state, wolf_id, 0.4, 0.25, 5.0, 4.0, 2.0, now_ms, &mut out,
        );
        let after = state.npc_world.summons.get(&wolf_id).unwrap();
        assert_eq!(after.pet_exp, exp_before + 4, "fractional 0.4 * 5 * 2 = 4 preserved");
        assert_eq!(after.pet_sp, 2, "fractional 0.25 * 4 * 2 = 2 preserved");

        // Kill pet -> control item remains locked while dead corpse is out.
        super::super::combat::apply_damage_with_stats(
            &world_data, &store, &mut state, 999_999, wolf_id, 9999, now_ms + 10, &mut out,
        );
        assert!(is_summoned_pet_control_item(&state, char_id, collar));

        // Recall dead pet -> control item is unlocked (positive control).
        unsummon_by_id_with_store(&mut state, wolf_id, Some(&store), &mut out);
        assert!(!is_summoned_pet_control_item(&state, char_id, collar));
    }

    #[test]
    fn summoned_pet_control_item_is_blocked_in_drop_warehouse_trade_sell_and_private_store() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let world_data = Arc::new(world_data);
        let char_id = i64::from(player_id);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let p_snap = state.hot_world.get_entity(player_id).unwrap();
        let (px, py, pz) = (p_snap.x.round() as i32, p_snap.y.round() as i32, p_snap.z.round() as i32);
        let mut out = Vec::new();
        let collar = give_item(&store, char_id, 2375, 1);

        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(summon_test_world(0).2),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        // Summon Wolf so collar is locked.
        let wolf_id = on_use_pet_control_item(
            &world_data, &store, &mut state, 1, char_id, collar, 12077, now_ms, aoi_radius, &mut out,
        )
        .unwrap();

        // Give Adena (for warehouse deposit fee) and a non-summoned spare collar (2375) as positive controls.
        let _adena = give_item(&store, char_id, 57, 1000);
        let spare_collar = give_item(&store, char_id, 2375, 1);

        // 1. Drop rejected for summoned collar.
        out.clear();
        rt.on_drop_item(&mut state, 1, collar as i32, 1, px, py, pz, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "drop blocked for summoned pet collar");

        // 2. Warehouse deposit: real warehouse keeper self_id 7005 (Wilford); summoned collar rejected, spare succeeds.
        let wh_npc_id = insert_test_monster(&mut state, 7005, 1, 100.0, 0.0, 0, px + 5, py, pz);
        if let Some(n) = state.npc_world.npcs.get_mut(&wh_npc_id) {
            let mut t = (*n.template).clone();
            t.kind = "Npc".to_string();
            t.title = "Warehouse Keeper".to_string();
            n.template = Arc::new(t);
        }
        if let Some(s) = state.sessions.get_mut(&1) {
            s.username = Some("headless_3".to_string());
            s.active_npc_talk = Some(super::super::npc_dialog::ActiveNpcTalk {
                self_id: 7005,
                object_id: wh_npc_id,
                name: "Wilford".to_string(),
                title: "Warehouse Keeper".to_string(),
            });
            s.active_warehouse = Some(super::super::warehouse::ActiveWarehouse {
                scope: super::super::warehouse::WarehouseScope::Personal,
                mode: super::super::warehouse::WarehouseMode::Deposit,
            });
        }
        out.clear();
        rt.on_warehouse_deposit(&mut state, 1, Some(vec![collar as i32, 1]), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "warehouse deposit blocked");
        assert!(
            store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().any(|i| i.id == collar),
            "summoned collar stayed in inventory after blocked warehouse deposit"
        );
        // Positive control: non-summoned spare collar deposits cleanly.
        let wh_spare = give_item(&store, char_id, 2375, 1);
        out.clear();
        rt.on_warehouse_deposit(&mut state, 1, Some(vec![wh_spare as i32, 1]), &mut out);
        assert!(
            !packets_of(&out).iter().any(|p| p[0] == 0x25),
            "warehouse deposit positive control succeeded"
        );
        assert!(
            !store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().any(|i| i.id == wh_spare),
            "non-summoned spare collar moved to warehouse"
        );
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_warehouse = None;
        }

        // 3. NPC sell: real merchant self_id 7001; summoned collar rejected, non-summoned spare succeeds.
        let merchant_id = insert_test_monster(&mut state, 7001, 1, 100.0, 0.0, 0, px + 5, py, pz);
        if let Some(n) = state.npc_world.npcs.get_mut(&merchant_id) {
            let mut t = (*n.template).clone();
            t.kind = "Npc".to_string();
            t.title = "Trader".to_string();
            n.template = Arc::new(t);
        }
        let mut sell_items = HashMap::new();
        sell_items.insert(collar, (2375, 100));
        sell_items.insert(spare_collar, (2375, 100));
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_npc_talk = Some(super::super::npc_dialog::ActiveNpcTalk {
                self_id: 7001,
                object_id: merchant_id,
                name: "Lector".to_string(),
                title: "Trader".to_string(),
            });
            s.active_npc_sell_shop = Some(super::super::shop::ActiveNpcSellShop {
                npc_self_id: 7001,
                npc_object_id: merchant_id,
                items: sell_items,
            });
        }
        out.clear();
        rt.on_sell(&mut state, 1, Some(vec![collar as i32, 2375, 1]), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "NPC sell blocked");
        assert!(
            store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().any(|i| i.id == collar),
            "summoned collar stayed in inventory after blocked sell"
        );
        // Positive control: selling non-summoned spare collar succeeds.
        out.clear();
        rt.on_sell(&mut state, 1, Some(vec![spare_collar as i32, 2375, 1]), &mut out);
        assert!(
            !packets_of(&out).iter().any(|p| p[0] == 0x25),
            "NPC sell positive control succeeded"
        );
        assert!(
            !store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().any(|i| i.id == spare_collar),
            "non-summoned spare collar sold to merchant"
        );
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_npc_sell_shop = None;
            s.active_npc_talk = None;
        }

        // 4. Private store sell (PRIVATE_STORE_SELL_MANAGE = 2):
        // Point the summoned pet's control_item_id at a non-Other.PetCollar item (1865)
        // so is_restricted_store_item does not short-circuit before is_summoned_pet_control_item.
        let ps_locked = give_item(&store, char_id, 1865, 1);
        let ps_spare = give_item(&store, char_id, 1865, 1);
        state.npc_world.summons.get_mut(&wolf_id).unwrap().control_item_id = Some(ps_locked);
        if let Some(s) = state.sessions.get_mut(&1) {
            if let Some(a) = s.actor.as_mut() {
                a.private_store_type = super::super::private_store::PRIVATE_STORE_SELL_MANAGE;
            }
        }
        out.clear();
        rt.on_private_store_list_sell(&mut state, 1, Some((false, vec![ps_locked as i32, 1, 100])), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "private store sell blocked for summoned control item");
        assert_eq!(
            state.sessions.get(&1).unwrap().actor.as_ref().unwrap().private_store_type,
            super::super::private_store::PRIVATE_STORE_SELL_MANAGE,
            "store stayed in manage mode after rejection"
        );
        // Positive control: non-summoned 1865 opens private sell store.
        out.clear();
        rt.on_private_store_list_sell(&mut state, 1, Some((false, vec![ps_spare as i32, 1, 100])), &mut out);
        assert!(
            !packets_of(&out).iter().any(|p| p[0] == 0x25),
            "private store sell positive control succeeded"
        );
        assert_eq!(
            state.sessions.get(&1).unwrap().actor.as_ref().unwrap().private_store_type,
            1,
            "private store transitioned to active selling (PRIVATE_STORE_SELL = 1)"
        );
        if let Some(s) = state.sessions.get_mut(&1) {
            s.private_store = None;
            if let Some(a) = s.actor.as_mut() {
                a.private_store_type = 0;
            }
        }

        // 5. Trade add (partner confirmed: false) & trade done (partner confirmed: true)
        // with a REAL persisted partner character in SQLite so settle_player_trade can succeed.
        let partner_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_tp", "pw").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_tp".to_string(),
                name: "HeadlessPartner".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: px,
                loc_y: py,
                loc_z: pz,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
            .id
        };
        let mut partner_actor = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().clone();
        partner_actor.char_id = partner_id;
        partner_actor.name = "HeadlessPartner".to_string();
        partner_actor.max_load = 100_000.0;
        let mut partner_sess = ConnSession::new([0u8; 8]);
        partner_sess.phase = ConnPhase::InWorld;
        partner_sess.actor = Some(partner_actor);
        partner_sess.active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: char_id,
            confirmed: false,
            items: vec![],
        });
        state.sessions.insert(2, partner_sess);
        state.char_to_conn.insert(partner_id, 2);
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: partner_id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: p_snap.x,
                y: p_snap.y,
                z: p_snap.z,
                move_speed: 115.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_trade = Some(super::super::trade::ActiveTrade {
                partner_char_id: partner_id,
                confirmed: false,
                items: vec![],
            });
        }
        // Negative control: non-Other.PetCollar summoned control_item_id (ps_locked) rejected
        // directly by is_summoned_pet_control_item (partner confirmed = false).
        out.clear();
        rt.on_add_trade_item(&mut state, 1, 1, ps_locked as i32, 1, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "trade add blocked for summoned control item");
        assert!(state.sessions.get(&1).unwrap().active_trade.as_ref().unwrap().items.is_empty());
        // Positive control: non-summoned 1865 (ps_spare) accepted into trade add.
        out.clear();
        rt.on_add_trade_item(&mut state, 1, 1, ps_spare as i32, 1, &mut out);
        assert!(
            !packets_of(&out).iter().any(|p| p[0] == 0x25),
            "trade add positive control succeeded"
        );
        assert_eq!(
            state.sessions.get(&1).unwrap().active_trade.as_ref().unwrap().items.len(),
            1,
            "non-summoned 1865 added to trade offer"
        );
        // Simulate pre-existing trade offer before pet was summoned -> TradeDone cancels pair
        // silently without calling settle_player_trade (no SystemMessage 0x64 failure text).
        state.npc_world.summons.get_mut(&wolf_id).unwrap().control_item_id = Some(collar);
        if let Some(s) = state.sessions.get_mut(&2) {
            s.active_trade.as_mut().unwrap().confirmed = true;
        }
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_trade = Some(super::super::trade::ActiveTrade {
                partner_char_id: partner_id,
                confirmed: false,
                items: vec![super::super::trade::TradeOfferLine {
                    object_id: collar,
                    self_id: 2375,
                    count: 1,
                    enchant: 0,
                }],
            });
        }
        out.clear();
        rt.on_trade_done(&mut state, 1, 1, &mut out);
        assert!(state.sessions.get(&1).unwrap().active_trade.is_none(), "owner trade cancelled on summoned collar");
        assert!(state.sessions.get(&2).unwrap().active_trade.is_none(), "partner trade cancelled on summoned collar");
        assert!(
            !packets_of(&out).iter().any(|p| p[0] == 0x64),
            "no settle_player_trade error message emitted on summoned-pet cancel"
        );
        assert!(
            store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().any(|i| i.id == collar),
            "collar still in owner inventory after all blocked transfers"
        );
        // Positive control: TradeDone settles a non-summoned 1866 (Suede, stackable) between both real characters!
        let trade_ok_item = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 1866,
                    name: "Suede".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .rev()
            .find(|i| i.self_id == 1866)
            .unwrap()
            .id;
        if let Some(s) = state.sessions.get_mut(&2) {
            s.active_trade = Some(super::super::trade::ActiveTrade {
                partner_char_id: char_id,
                confirmed: true,
                items: vec![],
            });
        }
        if let Some(s) = state.sessions.get_mut(&1) {
            s.active_trade = Some(super::super::trade::ActiveTrade {
                partner_char_id: partner_id,
                confirmed: false,
                items: vec![super::super::trade::TradeOfferLine {
                    object_id: trade_ok_item,
                    self_id: 1866,
                    count: 1,
                    enchant: 0,
                }],
            });
        }
        out.clear();
        rt.on_trade_done(&mut state, 1, 1, &mut out);
        assert!(
            store.lock().unwrap().character_by_id(partner_id).unwrap().items.iter().any(|i| i.self_id == 1866),
            "positive-control trade settled 1866 to partner; pkts={:?}",
            packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        assert!(
            !store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().any(|i| i.id == trade_ok_item),
            "positive-control trade removed 1866 from owner"
        );

        // Positive control: after recalling pet, drop succeeds and removes collar from inventory.
        unsummon_by_id_with_store(&mut state, wolf_id, Some(&store), &mut out);
        out.clear();
        rt.on_drop_item(&mut state, 1, collar as i32, 1, px, py, pz, &mut out);
        assert!(
            !store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().any(|i| i.id == collar),
            "drop succeeds after recalling pet"
        );
    }

    #[test]
    fn servitor_actions_master_recharge_and_cursed_man_skills_execute_on_real_data() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");

        // Positive controls: real C4 templates & skill bindings exist.
        for id in [12419u32, 12446] {
            let tmpl = wd.npc_templates.get(&id).expect("Kat/Boxer L18 template");
            assert!(tmpl.level >= 70, "expected high-level L18 servitor, got {}", tmpl.level);
            assert!(
                wd.npc_skill_def_and_level(id, 4025).is_some(),
                "servitor {id} must bind Master Recharge 4025"
            );
        }
        let cursed = wd.npc_templates.get(&13179).expect("Cursed Man 13179 template");
        assert!(wd.npc_skill_def_and_level(13179, 4708).is_some());
        assert!(wd.npc_skill_def_and_level(13179, 4709).is_some());

        // 1. Master Recharge (0x2d -> 4025) restores MP (respecting gain_mp), deducts summon MP,
        // and emits SkillStarted (0x48).
        let (_mini, store, mut state, owner_u32) = summon_test_world(0);
        let owner_id = i64::from(owner_u32);
        let kat_oid = 900_001u32;
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.level = 78;
            a.combat.gain_mp = 0.0;
        }
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: owner_u32, flags: FLAG_ALIVE, hp: 2000.0, max_hp: 2000.0,
            mp: 100.0, max_mp: 1500.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_000.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let kat_tmpl = wd.npc_templates.get(&12419).unwrap().clone();
        state.npc_world.npcs.insert(kat_oid, NpcInstance {
            id: kat_oid, template: kat_tmpl, blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 10_000, home_y: 10_000, home_z: -3000,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: kat_oid, flags: FLAG_ALIVE | FLAG_NPC, hp: 2800.0, max_hp: 2800.0,
            mp: 1500.0, max_mp: 1500.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_040.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.npc_world.summons.insert(
            kat_oid,
            SummonState::new_servitor(owner_id, 1111, SummonControlMode::Follow, true, 1_000_000, 1_000_000, 0, 0, 0, 0, 0, 0, 0, 0),
        );
        state.npc_world.owner_to_summon.insert(owner_id, kat_oid);

        let mut out = Vec::new();
        on_action_use_with_store(&wd, &mut state, 1, 0x2d, Some(&store), &mut out);
        let owner_mp_base = state.hot_world.get_entity(owner_u32).unwrap().mp;
        let kat_mp_after = state.hot_world.get_entity(kat_oid).unwrap().mp;
        assert!(owner_mp_base > 100.0, "Kat L18 Master Recharge must restore > 0 MP to Lv 78 owner, got {owner_mp_base}");
        assert!(kat_mp_after < 1500.0, "Master Recharge must consume servitor MP, got {kat_mp_after}");
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48), "Master Recharge must emit SkillStarted (0x48)");
        // Verify PetStatusUpdate (0xb5) wire layout matches canonical C4 offsets (no scrambled fields).
        let pet_su = packets_of(&out)
            .into_iter()
            .find(|p| p[0] == 0xb5)
            .expect("Master Recharge must emit PetStatusUpdate (0xb5)");
        let mut pr = PacketReader::new(&pet_su);
        assert_eq!(pr.read_d().unwrap(), 1, "summon_type");
        assert_eq!(pr.read_d().unwrap(), kat_oid as i32, "object_id");
        assert_eq!(pr.read_d().unwrap(), 10_040, "x");
        assert_eq!(pr.read_d().unwrap(), 10_000, "y");
        assert_eq!(pr.read_d().unwrap(), -3000, "z");
        assert_eq!(pr.read_s().unwrap(), "", "title");
        let _cur_fed = pr.read_d().unwrap();
        let _max_fed = pr.read_d().unwrap();
        let kat_tmpl = wd.npc_templates.get(&12419).unwrap();
        let expected_max_hp = npc_effect_adjusted(kat_tmpl.max_hp, 0.0, 1.0, false) as i32;
        assert_eq!(pr.read_d().unwrap(), 2800i32.min(expected_max_hp), "hp");
        assert_eq!(pr.read_d().unwrap(), expected_max_hp, "max_hp");
        assert_eq!(pr.read_d().unwrap(), kat_mp_after as i32, "mp");
        assert_eq!(pr.read_d().unwrap(), kat_tmpl.max_mp as i32, "max_mp");

        // Positive control for owner gain_mp bonus: restoring again with gain_mp=50.0 yields strictly more MP.
        let base_gain = owner_mp_base - 100.0;
        let _ = state.hot_world.set_vitals(owner_u32, 2000.0, 2000.0, 100.0, 1500.0, 0.0, 0.0);
        state.npc_world.npc_skill_cooldowns.clear();
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.combat.gain_mp = 50.0;
        }
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 0x2d, Some(&store), &mut out);
        let boosted_gain = state.hot_world.get_entity(owner_u32).unwrap().mp - 100.0;
        assert!(
            boosted_gain > base_gain,
            "owner gain_mp must scale Master Recharge (base={base_gain}, boosted={boosted_gain})"
        );

        // Negative control: Kat L18 does NOT have Cursed Blow 4709 -> ActionFailed (0x25).
        // Use fixed monster template ID 1 (Gremlin) for determinism.
        let mob_oid = 900_050u32;
        state.sessions.get_mut(&1).unwrap().target_id = Some(mob_oid as i32);
        let mob_tmpl = wd.npc_templates.get(&1).expect("Gremlin template 1").clone();
        assert!(mob_tmpl.is_attackable(), "template 1 must be attackable");
        state.npc_world.npcs.insert(mob_oid, NpcInstance {
            id: mob_oid, template: mob_tmpl, blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 10_060, home_y: 10_000, home_z: -3000,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: mob_oid, flags: FLAG_ALIVE | FLAG_NPC, hp: 50_000.0, max_hp: 50_000.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_060.0, y: 10_000.0, z: -3000.0, move_speed: 50.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "summon without 4709 must emit ActionFailed");
        assert_eq!(state.hot_world.get_entity(mob_oid).unwrap().hp, 50_000.0);

        // 2. Cursed Man (13179) executes 1016 (Cursed Blow 4709): fatal power scales with CASTER missing HP.
        let cm_oid = 900_002u32;
        state.npc_world.npcs.insert(cm_oid, NpcInstance {
            id: cm_oid, template: cursed.clone(), blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 10_040, home_y: 10_000, home_z: -3000,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: cm_oid, flags: FLAG_ALIVE | FLAG_NPC, hp: 2000.0, max_hp: 2000.0,
            mp: 1500.0, max_mp: 1500.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_040.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.npc_world.summons.insert(
            cm_oid,
            SummonState::new_servitor(owner_id, 1334, SummonControlMode::Follow, true, 1_000_000, 1_000_000, 0, 0, 0, 0, 0, 0, 0, 0),
        );
        state.npc_world.owner_to_summon.insert(owner_id, cm_oid);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        let dmg_full_hp = 50_000.0 - state.hot_world.get_entity(mob_oid).unwrap().hp;
        assert!(dmg_full_hp > 0.0, "Cursed Man 1016 (4709) must deal damage");
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48), "Cursed Man 1016 must emit SkillStarted (0x48)");

        // Injured caster (200/2000 HP) must deal strictly more damage than full-HP caster (fatal scaling).
        let _ = state.hot_world.set_vitals(mob_oid, 50_000.0, 50_000.0, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(cm_oid, 200.0, 2000.0, 1500.0, 1500.0, 0.0, 0.0);
        state.npc_world.npc_skill_cooldowns.clear();
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        let dmg_low_hp = 50_000.0 - state.hot_world.get_entity(mob_oid).unwrap().hp;
        assert!(
            dmg_low_hp > dmg_full_hp * 2.0,
            "Cursed Blow 4709 must scale with caster missing HP (full={dmg_full_hp}, low={dmg_low_hp})"
        );

        // 3. Cursed Man (13179) executes 1017 (Cursed Stun 4708) via canonical apply_skill_effect_to_target.
        let _ = state.hot_world.set_vitals(mob_oid, 50_000.0, 50_000.0, 100.0, 100.0, 0.0, 0.0);
        let mut stun_landed = false;
        for seed in 1u64..=20 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            state.npc_world.npc_skill_cooldowns.clear();
            state.npc_world.npc_effects.remove(&mob_oid);
            let hp_before = state.hot_world.get_entity(mob_oid).unwrap().hp;
            out.clear();
            on_action_use_with_store(&wd, &mut state, 1, 1017, Some(&store), &mut out);
            assert!(state.hot_world.get_entity(mob_oid).unwrap().hp < hp_before);
            assert!(packets_of(&out).iter().any(|p| p[0] == 0x48));
            if state
                .npc_world
                .npc_effects
                .get(&mob_oid)
                .is_some_and(|e| e.iter().any(|ef| ef.key == "stun" && ef.expires_at_ms.is_some()))
            {
                stun_landed = true;
                break;
            }
        }
        assert!(stun_landed, "Cursed Stun 4708 must apply scheduled stun effect via canonical effect path");
        assert!(
            !state.npc_world.pending_effect_expiries.is_empty(),
            "canonical stun application must schedule effect expiry"
        );

        // Negative control: impaired (stunned) servitor cannot cast Master Recharge or Cursed Man skills.
        let stun_eff = super::effects::ActiveEffect {
            key: "stun".to_string(),
            id: 4708,
            level: 1,
            name: "Stun".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "shock".to_string(),
            stack_family: Some("stun".to_string()),
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: vec![("stun".to_string(), true)],
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: mob_oid,
            expires_at_ms: Some(state.wall_clock.now_ms() + 10_000),
            sequence: 1,
        };
        state.npc_world.npc_effects.entry(cm_oid).or_default().push(stun_eff);
        state.npc_world.npc_skill_cooldowns.clear();
        let hp_pre_imp = state.hot_world.get_entity(mob_oid).unwrap().hp;
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "stunned servitor must emit ActionFailed");
        assert_eq!(state.hot_world.get_entity(mob_oid).unwrap().hp, hp_pre_imp);

        // Arena isolation uses owner_char_id (not servitor npc_id):
        // Owner in duel vs opponent 900_090 -> servitor BLOCKED from hitting outsider mob_oid,
        // and ALLOWED to hit opponent 900_090 (through both summon.rs and combat.rs).
        state.npc_world.npc_effects.remove(&cm_oid);
        state.npc_world.npc_skill_cooldowns.clear();
        let opponent_id = 900_090u32;
        state.arena_duel = Some(super::arena::ActiveArenaDuel {
            state: l2_hot_world_core::arena::ArenaDuelState::Fighting,
            player_id: owner_u32,
            char_id: owner_id,
            opponent_id,
            opponent_name: "headless-char-opp".to_string(),
            opponent_level: 70,
            opponent_class_id: 0,
            opponent_race: 0,
            opponent_sex: 0,
            opponent_max_hp: 50_000.0,
            opponent_max_mp: 100.0,
            opponent_max_cp: 0.0,
            opponent_cp: 0.0,
            entered_arena: true,
            prepared_at_ms: state.wall_clock.now_ms(),
            buff_mode: super::arena::ArenaBuffMode::None,
            arena_death: false,
            return_pos: None,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: opponent_id, flags: FLAG_ALIVE, hp: 50_000.0, max_hp: 50_000.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_060.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        // Test both outsider mob and outsider-owned summon are blocked during owner's arena duel.
        let outsider_summon_oid = 900_070u32;
        state.npc_world.npcs.insert(outsider_summon_oid, NpcInstance {
            id: outsider_summon_oid, template: cursed.clone(), blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 10_060, home_y: 10_000, home_z: -3000,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: outsider_summon_oid, flags: FLAG_ALIVE | FLAG_NPC, hp: 5000.0, max_hp: 5000.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_060.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.npc_world.summons.insert(
            outsider_summon_oid,
            SummonState::new_servitor(777_777, 1334, SummonControlMode::Follow, true, 1_000_000, 1_000_000, 0, 0, 0, 0, 0, 0, 0, 0),
        );
        // Register outsider attacker 888_888 in hot_world so a_resolves == true.
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: 888_888, flags: FLAG_ALIVE, hp: 5000.0, max_hp: 5000.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_060.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        // Combat path protects a duelist's summon from an outsider attacker (negative)
        // and permits the duel opponent to hit that same summon (positive).
        out.clear();
        let now_ms = state.wall_clock.now_ms();
        let blocked_dmg = super::combat::apply_damage(
            &mut state,
            888_888,
            cm_oid,
            100,
            now_ms,
            &mut out,
        );
        assert_eq!(blocked_dmg, 0, "outsider must not damage arena duelist's summon");
        let allowed_dmg = super::combat::apply_damage(
            &mut state,
            opponent_id,
            cm_oid,
            50,
            now_ms,
            &mut out,
        );
        assert!(allowed_dmg > 0, "arena opponent must be allowed to damage duelist's summon");

        state.sessions.get_mut(&1).unwrap().target_id = Some(mob_oid as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(
            packets_of(&out).iter().any(|p| p[0] == 0x25),
            "owner in arena duel must not hit outsider via servitor"
        );
        assert_eq!(state.hot_world.get_entity(mob_oid).unwrap().hp, hp_pre_imp);
        state.sessions.get_mut(&1).unwrap().target_id = Some(outsider_summon_oid as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(
            packets_of(&out).iter().any(|p| p[0] == 0x25),
            "owner in arena duel must not hit outsider's summon via servitor"
        );
        assert_eq!(state.hot_world.get_entity(outsider_summon_oid).unwrap().hp, 5000.0);

        // Positive control for summon-owner target resolution in arena: a summon owned by opponent_id.
        let opp_summon_oid = 900_071u32;
        state.npc_world.npcs.insert(opp_summon_oid, NpcInstance {
            id: opp_summon_oid, template: cursed.clone(), blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 10_060, home_y: 10_000, home_z: -3000,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: opp_summon_oid, flags: FLAG_ALIVE | FLAG_NPC, hp: 50_000.0, max_hp: 50_000.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_060.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.npc_world.summons.insert(
            opp_summon_oid,
            SummonState::new_servitor(i64::from(opponent_id), 1334, SummonControlMode::Follow, true, 1_000_000, 1_000_000, 0, 0, 0, 0, 0, 0, 0, 0),
        );
        state.npc_world.npc_skill_cooldowns.clear();
        state.sessions.get_mut(&1).unwrap().target_id = Some(opp_summon_oid as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(
            state.hot_world.get_entity(opp_summon_oid).unwrap().hp < 50_000.0,
            "owner in arena duel must hit opponent's summon via servitor"
        );
        assert!(
            super::combat::apply_damage(&mut state, owner_u32, opp_summon_oid, 25, now_ms, &mut out) > 0,
            "owner must damage opponent's summon through combat::apply_damage"
        );

        state.sessions.get_mut(&1).unwrap().target_id = Some(opponent_id as i32);
        state.npc_world.npc_skill_cooldowns.clear();
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(
            state.hot_world.get_entity(opponent_id).unwrap().hp < 50_000.0,
            "owner in arena duel must hit valid opponent via servitor"
        );
        assert!(
            packets_of(&out).iter().any(|p| p[0] == 0x48),
            "arena duel servitor hit must emit SkillStarted (0x48)"
        );

        // Olympiad summon-owner isolation & damage attribution (positive + negative controls).
        state.arena_duel = None;
        let opp_player_id = 900_095u32;
        let mut opp_view = state.sessions.get(&1).unwrap().actor.clone().unwrap();
        opp_view.char_id = i64::from(opp_player_id);
        opp_view.name = "headless-char-oly".to_string();
        let mut opp_sess = ConnSession::new([0u8; 8]);
        opp_sess.phase = ConnPhase::InWorld;
        opp_sess.actor = Some(opp_view);
        state.sessions.insert(2, opp_sess);
        state.char_to_conn.insert(i64::from(opp_player_id), 2);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: opp_player_id, flags: FLAG_ALIVE | FLAG_REAL_PLAYER, hp: 50_000.0, max_hp: 50_000.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_060.0, y: 10_000.0, z: -3000.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.sim.olympiad.matches.push(super::olympiad::OlympiadMatch {
            id: 42,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 0,
            char_a_id: owner_id,
            char_b_id: i64::from(opp_player_id),
            return_a: (10_000, 10_000, -3000, 0),
            return_b: (10_060, 10_000, -3000, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: now_ms,
            started_epoch_ms: now_ms as i64,
            phase: super::olympiad::OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
        });
        // Negative: outsider cannot damage participant's summon during Olympiad match.
        assert_eq!(super::combat::apply_damage(&mut state, 888_888, cm_oid, 100, now_ms, &mut out), 0);
        // Negative: participant cannot hit outsider via servitor.
        state.npc_world.npc_skill_cooldowns.clear();
        state.sessions.get_mut(&1).unwrap().target_id = Some(mob_oid as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25));
        // Positive: participant's servitor hits Olympiad opponent and credits owner_id damage_a.
        state.npc_world.npc_skill_cooldowns.clear();
        let _ = state.hot_world.set_vitals(cm_oid, 1500.0, 2000.0, 1500.0, 1500.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().target_id = Some(opp_player_id as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, Some(&store), &mut out);
        assert!(
            state.hot_world.get_entity(opp_player_id).unwrap().hp < 50_000.0,
            "Olympiad participant's servitor must hit match opponent"
        );
        assert!(
            state.sim.olympiad.matches[0].damage_a > 0.0,
            "Olympiad servitor damage must be attributed to owner_char_id"
        );
    }
}
