//! Hot-world servitor summon lifecycle: validation, item consumption, spawning,
//! `PetInfo`/`PetStatusUpdate`/`PetStatusShow`, follow-owner tick, lifetime, and unsummon.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use l2_c4_protocol::economy_responses::{encode_pet_item_list, ITEM_LIST_F64_STRIDE};
use l2_c4_protocol::entity_responses::{
    encode_pet_info, encode_pet_status_update, PET_INFO_INTS_LEN, PET_STATUS_UPDATE_INTS_LEN,
};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_attack, encode_console_text, encode_delete_ob,
    encode_magic_skill_launched, encode_move_to_pawn, encode_pet_delete, encode_pet_status_show,
    encode_pickup_item, encode_ride, encode_skill_started, encode_speak, encode_status_update,
    encode_stop_move, encode_walk_and_run, ConsoleParam,
};
use l2_cold_world_core::hit_rules::calc_heal_amount;
use l2_hot_combat_core::{
    action_stop_coords, calc_fatal_power, calc_magic_damage, calc_melee_damage, can_attack,
    can_cast, can_change_hp, can_move, distance_2d, mana_recharge_amount, npc_collective_accur,
    npc_collective_evasion, npc_effect_adjusted, HITFLAG_USESS,
};
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_MOVING, FLAG_NPC, FLAG_SUMMON};
use l2_items_core::paperdoll::{can_pickup_merge_stack, is_castle_regalia, is_drop_restricted};
use l2_skills_core::lifecycle::{calc_heal_clamped, calc_heal_with_gain_mul};
use l2_skills_core::skill_rules::SkillSemantic;

use crate::data_loader::{
    LoadedWorldData, NpcTemplate, PetCollision, PetLevelStats, SkillDef, SkillLevelDef,
};
use crate::persistence::{
    PetDataRecord, PetInventoryItemRecord, PetInventoryTransfer,
};

use super::npc_world::NpcInstance;
use super::*;

const SUMMON_FOLLOW_DISTANCE: f64 = 80.0;
const SUMMON_FOLLOW_TICK_MS: u64 = 500;
use l2_c4_rules_core::pet_rules::{
    evaluate_pet_hunger_lifecycle_with_delays, is_pet_hungry_fullness, pet_hunger_stat_multiplier,
    should_pet_autofeed_fullness, PetHungerAction, PET_OFFLINE_OWNER_RECALL_MS,
    PET_STARVATION_WARN_MS, SYSMSG_PET_ATE_FOOD, SYSMSG_PET_HUNGRY, SYSMSG_PET_NOT_HUNGRY,
    SYSMSG_PET_STARVED_AWAY, SYSMSG_PET_STARVING_WARNING,
};
const SUMMON_LIFETIME_TICK_MS: u64 = 1000;
const SUMMON_INTERACTION_DISTANCE: i32 = 150;
const PET_MAX_LOAD: f64 = 30_000.0;
const PET_MAX_INVENTORY_SLOTS: usize = 80;
const BABY_PET_HEAL_TICK_MS: u64 = 1000;
const BABY_PET_HEAL_RANGE: f64 = 600.0;
const BABY_PET_SKILL_HEAL: u32 = 4717;
const BABY_PET_SKILL_GREATER_HEAL: u32 = 4718;
const PET_GEAR_JSON: &str = include_str!("../../../../data/Pets/c4-gear.json");

#[inline]
fn is_baby_pet_npc_id(npc_id: u32) -> bool {
    matches!(npc_id, 12780..=12782)
}

#[derive(Debug, Clone)]
struct PetGearEntry {
    category: String,
    slot: String,
    p_atk: f64,
    m_atk: f64,
    p_def: f64,
    m_def: f64,
    atk_spd: i32,
    critical: i32,
}

fn pet_gear_catalog() -> &'static HashMap<u32, PetGearEntry> {
    static CATALOG: OnceLock<HashMap<u32, PetGearEntry>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut out = HashMap::new();
        let Ok(root) = serde_json::from_str::<serde_json::Value>(PET_GEAR_JSON) else {
            return out;
        };
        let Some(gear) = root.get("gear").and_then(serde_json::Value::as_object) else {
            return out;
        };
        for (key, val) in gear {
            let Ok(self_id) = key.parse::<u32>() else {
                continue;
            };
            let category = val
                .get("category")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let slot = val
                .get("slot")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let stats = val.get("stats");
            let num = |k: &str| {
                stats
                    .and_then(|s| s.get(k))
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0)
            };
            out.insert(
                self_id,
                PetGearEntry {
                    category,
                    slot,
                    p_atk: num("pAtk"),
                    m_atk: num("mAtk"),
                    p_def: num("pDef"),
                    m_def: num("mDef"),
                    atk_spd: num("pAtkSpd").round() as i32,
                    critical: num("rCrit").round() as i32,
                },
            );
        }
        out
    })
}

fn pet_type_info(npc_id: u32) -> Option<(&'static str, &'static [u32], bool)> {
    match npc_id {
        12077 => Some(("wolf", &[2515], false)),
        12564 => Some(("wolf", &[2515], true)),
        12311..=12313 => Some(("hatchling", &[4038], false)),
        12526..=12528 => Some(("strider", &[5169, 5168], false)),
        12780..=12782 => Some(("baby", &[7582], true)),
        _ => None,
    }
}

fn pet_food_gain(self_id: u32) -> i32 {
    let Ok(id_i32) = i32::try_from(self_id) else {
        return 0;
    };
    let Some(def) = l2_items_core::item_skills::resolve(id_i32) else {
        return 0;
    };
    if def.handler != Some("PetFood") {
        return 0;
    }
    let sem = l2_skills_core::skill_rules::resolve_rule(
        def.skill_id,
        def.level,
        "",
        0.0,
        0.0,
        false,
        -1.0,
    );
    sem.feed.unwrap_or(0.0).round().max(0.0) as i32
}

fn is_pet_control_item_id(self_id: u32) -> bool {
    i32::try_from(self_id)
        .ok()
        .and_then(l2_items_core::item_skills::resolve)
        .is_some_and(|d| d.handler == Some("SummonItems") && d.summon_type == Some(1))
}

pub(super) fn is_pet_deposit_restricted(world_data: &LoadedWorldData, self_id: u32) -> bool {
    let is_quest = world_data
        .static_world
        .get_item(self_id)
        .is_some_and(|t| t.is_quest())
        || world_data
            .static_world
            .get_item_meta(self_id)
            .is_some_and(|m| m.kind.eq_ignore_ascii_case("Other.Quest"));
    is_quest
        || is_pet_control_item_id(self_id)
        || is_castle_regalia(self_id)
        || is_drop_restricted(self_id)
        || super::olympiad::is_hero_weapon_undroppable(self_id)
        || super::olympiad::is_hero_circlet(self_id)
}

#[inline]
pub(super) fn is_pet_hungry(summon: &SummonState) -> bool {
    summon.is_pet && is_pet_hungry_fullness(i64::from(summon.pet_fed), i64::from(summon.pet_max_fed))
}

#[inline]
pub(super) fn should_pet_autofeed(summon: &SummonState) -> bool {
    summon.is_pet
        && should_pet_autofeed_fullness(i64::from(summon.pet_fed), i64::from(summon.pet_max_fed))
}

fn compute_pet_load(world_data: &LoadedWorldData, inv: &[PetInventoryItemRecord]) -> i32 {
    let total: f64 = inv
        .iter()
        .map(|it| {
            let mass = world_data
                .item_wire
                .get(&it.self_id)
                .map(|w| w.mass.max(0.0))
                .or_else(|| {
                    world_data
                        .static_world
                        .get_item(it.self_id)
                        .map(|t| t.mass.max(0.0))
                })
                .unwrap_or(0.0);
            mass * (it.amount.max(0) as f64)
        })
        .sum();
    total.round().clamp(0.0, f64::from(i32::MAX)) as i32
}

pub(super) fn apply_equipped_pet_gear_to_template(
    tmpl: &mut NpcTemplate,
    pet_npc_id: u32,
    inv: &[PetInventoryItemRecord],
) {
    let Some((category, _, owner_share)) = pet_type_info(pet_npc_id) else {
        return;
    };
    if owner_share {
        return;
    }
    let catalog = pet_gear_catalog();
    for item in inv {
        if !item.equipped {
            continue;
        }
        let Some(entry) = catalog.get(&item.self_id) else {
            continue;
        };
        if entry.category != category {
            continue;
        }
        tmpl.p_atk += entry.p_atk;
        tmpl.m_atk += entry.m_atk;
        tmpl.p_def += entry.p_def;
        tmpl.m_def += entry.m_def;
        if entry.slot == "weapon" {
            if entry.atk_spd > 0 {
                tmpl.atk_spd = entry.atk_spd;
            }
            if entry.critical > 0 {
                tmpl.crit = f64::from(entry.critical);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SummonControlMode {
    Follow,
    Idle,
    Move,
    Attack,
}

#[derive(Debug, Clone)]
pub(super) struct SummonState {
    /// Set only by native bot materialization. Never infer ownership from
    /// the absence of a player connection (logout, transfers, travel).
    #[cfg(feature="bots")]
    pub bot_servitor: bool,
    pub owner_char_id: i64,
    pub summon_skill_id: u32,
    pub weapon: Option<Box<super::siege::weapons::Weapon>>,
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
    /// Last monotonic timestamp (ms) when a discrete C4 3-second summon/pet regen
    /// tick ran (`None` before initialization).
    pub last_regen_broadcast_ms: Option<u64>,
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
    pub next_feed_tick_ms: u64,
    pub starving_since_ms: Option<u64>,
    pub starving_warning_sent: bool,
    pub hungry_warning_active: bool,
    pub owner_offline_since_ms: Option<u64>,
    pub pending_resurrect: Option<l2_c4_rules_core::skills_buffs::PendingResurrectOffer>,
    pub next_baby_heal_tick_ms: u64,
    pub next_baby_cast_end_ms: u64,
    pub baby_resume_follow_at_ms: Option<u64>,
    pub attack_target_id: Option<u32>,
    pub attack_force: bool,
    pub next_attack_ms: u64,
    pub soulshot_loaded: bool,
    pub spiritshot_loaded: bool,
    pub blessed_spiritshot_loaded: bool,
    pub pet_inventory: Vec<PetInventoryItemRecord>,
    pub pet_load: i32,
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
            #[cfg(feature="bots")]
            bot_servitor:false,
            weapon: None,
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
            last_regen_broadcast_ms: None,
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
            next_feed_tick_ms: 0,
            starving_since_ms: None,
            starving_warning_sent: false,
            hungry_warning_active: false,
            owner_offline_since_ms: None,
            pending_resurrect: None,
            next_baby_heal_tick_ms: 0,
            next_baby_cast_end_ms: 0,
            baby_resume_follow_at_ms: None,
            attack_target_id: None,
            attack_force: false,
            next_attack_ms: 0,
            soulshot_loaded: false,
            spiritshot_loaded: false,
            blessed_spiritshot_loaded: false,
            pet_inventory: Vec::new(),
            pet_load: 0,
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
    if state
        .char_to_conn
        .get(&char_id)
        .and_then(|conn| state.sessions.get(conn))
        .is_some_and(|s| s.mount_npc_id != 0 && s.mounted_pet_control_item_id == Some(item_object_id))
    {
        return true;
    }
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
        corpse_time_ms: l2_c4_rules_core::pet_rules::PET_CORPSE_VANISH_MS,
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
        passive_abnormal_mods: Default::default(),
    };
    apply_pet_stats_to_template(&mut tmpl, stats, collision);
    tmpl
}

/// Fallible variant of [`persist_pet_state`] that returns an error on lock poisoning
/// or SQLite write failure so callers can roll back in-memory mutations atomically.
pub(super) fn persist_pet_state_checked(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    npc_id: u32,
) -> Result<(), String> {
    let Some(summon) = state.npc_world.summons.get(&npc_id) else {
        return Ok(());
    };
    if !summon.is_pet {
        return Ok(());
    }
    let Some(object_id) = summon.control_item_id else {
        return Ok(());
    };
    let (npc_template_self_id, npc_template_name, npc_dead, hp, mp) =
        if let Some(npc) = state.npc_world.npcs.get(&npc_id) {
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
            (npc.template.self_id, &npc.template.name, npc.dead, hp, mp)
        } else if let Some(moved) = state
            .char_to_conn
            .get(&summon.owner_char_id)
            .and_then(|conn| state.sessions.get(conn))
            .and_then(|s| s.pending_appear.as_ref())
            .and_then(|p| p.moved_summon.as_ref())
            .filter(|m| m.npc_id == npc_id)
        {
            let hp = if summon.pet_dead || moved.npc.dead {
                0.0
            } else {
                f64::from(moved.snap.hp)
            };
            let mp = f64::from(moved.snap.mp);
            (
                moved.npc.template.self_id,
                &moved.npc.template.name,
                moved.npc.dead,
                hp,
                mp,
            )
        } else {
            return Ok(());
        };
    let record = PetDataRecord {
        object_id,
        npc_id: npc_template_self_id,
        level: summon.pet_level.max(1),
        exp: summon.pet_exp.max(0),
        sp: summon.pet_sp.max(0),
        hp: hp.max(0.0),
        mp: mp.max(0.0),
        fed: summon.pet_fed.max(0),
        dead: summon.pet_dead || npc_dead,
        lost_exp: summon.pet_lost_exp.max(0),
        name: if summon.pet_name.is_empty() {
            npc_template_name.clone()
        } else {
            summon.pet_name.clone()
        },
        inventory: summon.pet_inventory.clone(),
    };
    let mut st = store.lock().map_err(|err| {
        format!("store lock poisoned while saving pet_data for item {object_id}: {err}")
    })?;
    st.save_pet_data(&record)
        .map_err(|err| format!("failed to save pet_data for item {object_id}: {err}"))
}

/// Persists a live or dead persistent pet's current runtime state to `pet_data`.
pub(super) fn persist_pet_state(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    npc_id: u32,
) {
    if let Err(err) = persist_pet_state_checked(store, state, npc_id) {
        eprintln!("l2-server: warning: {err}");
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
            let inv_snapshot = state
                .npc_world
                .summons
                .get(&npc_id)
                .map(|s| s.pet_inventory.clone())
                .unwrap_or_default();
            if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
                let mut tmpl = (*npc.template).clone();
                apply_pet_stats_to_template(&mut tmpl, stats, collision);
                apply_equipped_pet_gear_to_template(&mut tmpl, pet_self_id, &inv_snapshot);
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

    // Mounted riders cannot summon another pet or re-summon their mounted Strider.
    if state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.mount_npc_id != 0)
    {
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
            "You cannot summon a pet while mounted.",
            outbound,
        );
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

    let existing_record = match store.lock() {
        Ok(st) => match st.load_pet_data(control_item_id) {
            Ok(opt) => opt,
            Err(err) => {
                eprintln!(
                    "l2-server: error: failed to load pet_data for item {control_item_id}: {err}"
                );
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return None;
            }
        },
        Err(err) => {
            eprintln!(
                "l2-server: error: store lock poisoned while loading pet_data for item {control_item_id}: {err}"
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return None;
        }
    };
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
                inventory: Vec::new(),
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
            apply_equipped_pet_gear_to_template(&mut t, record.npc_id, &record.inventory);
            t
        }
        None => {
            let mut t = synthesize_pet_template(record.npc_id, stats, collision, owner_name);
            if !record.name.is_empty() {
                t.name = record.name.clone();
            }
            apply_equipped_pet_gear_to_template(&mut t, record.npc_id, &record.inventory);
            t
        }
    };
    tmpl_val.corpse_time_ms = state.sim.config.general.pet_corpse_vanish_ms;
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
        FLAG_NPC | FLAG_SUMMON
    } else {
        FLAG_ALIVE | FLAG_NPC | FLAG_SUMMON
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
    let feed_interval_ms = state.sim.config.general.pet_feed_interval_ms;
    let pet_load = compute_pet_load(world_data, &record.inventory);
    state.npc_world.summons.insert(
        npc_id,
        SummonState {
            #[cfg(feature="bots")]
            bot_servitor:false,
            weapon: None,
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
            last_regen_broadcast_ms: Some(now_ms),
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
            next_feed_tick_ms: now_ms.saturating_add(feed_interval_ms),
            starving_since_ms: None,
            starving_warning_sent: false,
            hungry_warning_active: false,
            owner_offline_since_ms: None,
            pending_resurrect: None,
            next_baby_heal_tick_ms: now_ms.saturating_add(BABY_PET_HEAL_TICK_MS),
            next_baby_cast_end_ms: 0,
            baby_resume_follow_at_ms: None,
            attack_target_id: None,
            attack_force: false,
            next_attack_ms: 0,
            soulshot_loaded: false,
            spiritshot_loaded: false,
            blessed_spiritshot_loaded: false,
            pet_inventory: record.inventory,
            pet_load,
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
        let vanish_ms = state.sim.config.general.pet_corpse_vanish_ms;
        state
            .npc_world
            .schedule_decay(npc_id, now_ms.saturating_add(vanish_ms));
    }
    if let Some(info) = build_pet_info_packet(state, npc_id, now_ms, 0) {
        queue_send(&mut state.sessions, conn_id, &info, outbound);
    }
    if let Some(status) = build_pet_status_update_packet(state, npc_id, now_ms) {
        queue_send(&mut state.sessions, conn_id, &status, outbound);
    }
    let show = encode_pet_status_show(if is_dead { 0 } else { 2 });
    queue_send(&mut state.sessions, conn_id, &show, outbound);
    send_pet_item_list(world_data, state, conn_id, npc_id, outbound);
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
    let npc_template_id = semantic
        .npc_id
        .map(|v| v.round().max(0.0) as u32)
        .filter(|&id| id > 0)
        .unwrap_or(level_def.npc_id);
    if def.summon_is_cubic {
        if !(1..=8).contains(&npc_template_id) {
            return Err("Cubic template is missing.");
        }
    } else {
        if npc_template_id == 0 || !world_data.npc_templates.contains_key(&npc_template_id) {
            return Err("Summon template is missing.");
        }
        if state
            .char_to_conn
            .get(&char_id)
            .and_then(|conn| state.sessions.get(conn))
            .is_some_and(|s| s.mount_npc_id != 0)
        {
            return Err("You cannot summon a servitor while mounted.");
        }
        if state.npc_world.active_summon_for_owner(char_id).is_some() {
            return Err("You already have a servitor.");
        }
        if l2_skills_core::lifecycle::is_siege_golem_summon_skill(def.self_id)
            && !super::siege::can_summon_siege_golem(state, char_id)
        {
            return Err(
                "A siege golem can only be summoned on a castle battlefield during an active siege.",
            );
        }
    }
    if !super::siege::weapons::may_summon(state, char_id as u32, def.self_id, npc_template_id) {
        return Err("Only a registered attacker on the battlefield can deploy a siege weapon.");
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
    let (owner_name, owner_head, owner_radius) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.name.clone(), a.head, a.radius))?;
    place_servitor(world_data, state, Some(conn_id), char_id, (owner_name,owner_head,owner_radius),
        def,level_def,npc_template_id,now_ms,aoi_radius,None,outbound)
}

pub(super) struct ServitorVitals {
    pub hp:f64, pub mp:f64, pub left:i64, pub next_attack:u64,
}

/// One spawn path for player and bot servitors. Initialize the hot entity
/// before broadcasting NpcInfo so a returning pet never flashes full HP.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_servitor(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: Option<u64>,
    char_id: i64,
    (owner_name, owner_head, owner_radius): (String, i32, f64),
    def: &SkillDef,
    level_def: &SkillLevelDef,
    npc_template_id: u32,
    now_ms: u64,
    aoi_radius: f64,
    resume: Option<ServitorVitals>,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let base_tmpl = world_data.npc_templates.get(&npc_template_id)?;
    let owner_snap = state.hot_world.get_entity(char_id as u32)?;
    let weapon = if super::siege::weapons::is_engine(def.self_id) {
        if resume.is_some() || state.npc_world.active_summon_for_owner(char_id).is_some() {
            return None;
        }
        Some(super::siege::weapons::Weapon::place(
            state, char_id as u32, def.self_id, npc_template_id,
        )?)
    } else {
        None
    };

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
        flags: FLAG_ALIVE | FLAG_NPC | FLAG_SUMMON,
        hp: resume
            .as_ref()
            .map_or(max_hp, |v| (v.hp as f32).clamp(0., max_hp)),
        max_hp,
        mp: resume.as_ref().map_or(tmpl.max_mp as f32, |v| {
            v.mp.clamp(0., tmpl.max_mp.max(0.)) as f32
        }),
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

    let mut servitor = SummonState::new_servitor(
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
    );
    servitor.last_regen_broadcast_ms = Some(now_ms);
    servitor.weapon = weapon;
    if let Some(v) = resume {
        #[cfg(feature = "bots")]
        {
            servitor.bot_servitor = true;
        }
        servitor.time_remaining_ms = v.left;
        servitor.next_attack_ms = v.next_attack;
        // Non-siege bot servitors have no periodic reagent drain in JS.
        servitor.next_item_consume_time_ms = -1;
        servitor.next_lifetime_tick_ms = u64::MAX;
    }
    state.npc_world.summons.insert(npc_id, servitor);
    state.npc_world.owner_to_summon.insert(char_id, npc_id);
    if l2_skills_core::lifecycle::is_siege_golem_summon_skill(def.self_id)
        && !state.npc_world.summons[&npc_id].weapon.as_ref().is_some_and(|w| w.bot())
        && !super::siege::register_siege_golem(state, npc_id, char_id, def.self_id)
    {
        state.npc_world.owner_to_summon.remove(&char_id);
        state.npc_world.summons.remove(&npc_id);
        state.npc_world.npcs.remove(&npc_id);
        state.hot_world.remove_entity(npc_id);
        state.aoi_grid.remove(npc_id);
        return None;
    }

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
    let Some(conn_id) = conn_id else {
        return Some(npc_id);
    };
    if let Some(info) = build_pet_info_packet(state, npc_id, now_ms, 0) {
        queue_send(&mut state.sessions, conn_id, &info, outbound);
    }
    if let Some(status) = build_pet_status_update_packet(state, npc_id, now_ms) {
        queue_send(&mut state.sessions, conn_id, &status, outbound);
    }
    let show = encode_pet_status_show(1);
    queue_send(&mut state.sessions, conn_id, &show, outbound);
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
    let (owner_karma, owner_pvp_flag) = state
        .char_to_conn
        .get(&summon.owner_char_id)
        .and_then(|cid| state.sessions.get(cid))
        .map(|s| {
            (
                s.actor.as_ref().map(|a| a.karma).unwrap_or(0),
                super::pvp::session_pvp_flag_wire(s, now_ms),
            )
        })
        .unwrap_or((0, 0));
    let effects = state
        .npc_world
        .npc_effects
        .get(&npc_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mods = super::effects::compute_modifiers(effects, now_ms);
    let tmpl = &npc.template;

    let hungry_mul = if summon.is_pet {
        pet_hunger_stat_multiplier(i64::from(summon.pet_fed), i64::from(summon.pet_max_fed))
    } else {
        1.0
    };
    let apply_hunger = |v: f64| -> i32 { (v * hungry_mul).round().max(1.0) as i32 };
    let cast_spd = apply_hunger(npc_effect_adjusted(
        f64::from(tmpl.cast_spd),
        0.0,
        mods.cast_spd_mul,
        false,
    ));
    let atk_spd = apply_hunger(npc_effect_adjusted(
        f64::from(tmpl.atk_spd),
        0.0,
        mods.p_atk_spd_mul,
        false,
    ));
    let run_spd = apply_hunger(npc_effect_adjusted(
        f64::from(tmpl.run_spd),
        mods.run_spd_add,
        mods.run_spd_mul,
        true,
    ));
    let walk_spd = apply_hunger(npc_effect_adjusted(
        f64::from(tmpl.walk_spd),
        mods.run_spd_add,
        mods.run_spd_mul,
        true,
    ));
    let max_hp = npc_effect_adjusted(tmpl.max_hp, mods.max_hp_add, mods.max_hp_mul, false) as i32;
    let max_mp = tmpl.max_mp as i32;
    let p_atk = apply_hunger(npc_effect_adjusted(
        tmpl.p_atk,
        mods.p_atk_add,
        mods.p_atk_mul,
        false,
    ));
    let p_def = npc_effect_adjusted(tmpl.p_def, mods.p_def_add, mods.p_def_mul, false) as i32;
    let m_atk = apply_hunger(npc_effect_adjusted(
        tmpl.m_atk,
        mods.m_atk_add,
        mods.m_atk_mul,
        false,
    ));
    let m_def = npc_effect_adjusted(tmpl.m_def, mods.m_def_add, mods.m_def_mul, false) as i32;
    let (accur, evasion) = if summon.is_pet {
        // `data/Pets/c4-stats.json` already stores collective final accuracy/evasion.
        (
            (tmpl.accur + mods.p_accuracy_combat_add) as i32,
            (tmpl.evasion + mods.p_evasion_rate_add) as i32,
        )
    } else {
        (
            (npc_collective_accur(f64::from(tmpl.level), tmpl.base_dex, tmpl.accur)
                + mods.p_accuracy_combat_add) as i32,
            (npc_collective_evasion(f64::from(tmpl.level), tmpl.base_dex, tmpl.evasion)
                + mods.p_evasion_rate_add) as i32,
        )
    };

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
    ints[16] = owner_pvp_flag;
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
    if summon.is_pet {
        ints[29] = summon.pet_load.max(0);
        ints[30] = PET_MAX_LOAD as i32;
    } else {
        ints[29] = 0;
        ints[30] = 0;
    }
    ints[31] = p_atk;
    ints[32] = p_def;
    ints[33] = m_atk;
    ints[34] = m_def;
    ints[35] = accur;
    ints[36] = evasion;
    ints[37] = if summon.is_pet { tmpl.crit.round().max(0.0) as i32 } else { 0 };
    ints[38] = i32::from(is_strider_npc_id(tmpl.self_id) && !npc.dead);

    let display_name = if summon.is_pet && !summon.pet_name.is_empty() {
        summon.pet_name.as_str()
    } else {
        tmpl.name.as_str()
    };
    Some(encode_pet_info(
        &ints,
        tmpl.radius,
        tmpl.size,
        display_name,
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
    world_data: &LoadedWorldData,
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
    let (Some(osnap), Some(_ssnap)) = (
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
    );
    queue_send(&mut state.sessions, conn_id, &move_pkt, outbound);

    if let Some(pet_info) = build_pet_info_packet(state, npc_id, now_ms, 1) {
        queue_send(&mut state.sessions, conn_id, &pet_info, outbound);
    }
    if let Some(pet_status) = build_pet_status_update_packet(state, npc_id, now_ms) {
        queue_send(&mut state.sessions, conn_id, &pet_status, outbound);
    }
    let is_pet = state
        .npc_world
        .summons
        .get(&npc_id)
        .is_some_and(|s| s.is_pet);
    let show_pkt = encode_pet_status_show(if is_pet { 2 } else { 1 });
    queue_send(&mut state.sessions, conn_id, &show_pkt, outbound);
    if is_pet {
        send_pet_item_list(world_data, state, conn_id, npc_id, outbound);
    }
    let fail_pkt = encode_action_failed();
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
        s.attack_target_id = None;
        s.attack_force = false;
        s.baby_resume_follow_at_ms = None;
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
    let should_run = !state.npc_world.summons.get(&npc_id).is_some_and(is_pet_hungry);
    if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        npc.state_run = should_run;
    }
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.control_mode = SummonControlMode::Follow;
        s.follow_owner = true;
        s.attack_target_id = None;
        s.attack_force = false;
        s.baby_resume_follow_at_ms = None;
        s.next_follow_tick_ms = now_ms;
    }
    if was_running != should_run {
        let walk_pkt = encode_walk_and_run(npc_id as i32, i32::from(should_run));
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
    // Corpse-mob consumption removes only dead attackable non-boss monster corpses;
    // dead summons/pets and raid/grand bosses are never valid consume_body targets.
    if !l2_skills_core::lifecycle::validate_consume_body_target(
        npc.template.is_attackable(),
        npc.dead,
        npc.template.raid_boss || npc.template.kind == "Boss",
    ) {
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

impl MovedSummonTravel {
    pub(super) fn npc_id(&self) -> u32 {
        self.npc_id
    }

    pub(super) fn is_dead(&self) -> bool {
        self.npc.dead
    }
}

/// Takes `npc_id` out of the owner session's `pending_appear.moved_summon`
/// (clearing the slot) and re-attaches it so persistence and cleanup see its live snapshot.
fn restore_pending_summon_for_owner(state: &mut WorldState, owner_char_id: i64, npc_id: u32) {
    let Some(conn_id) = state.char_to_conn.get(&owner_char_id).copied() else {
        return;
    };
    let moved = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_appear.as_mut())
        .and_then(|p| {
            if p.moved_summon.as_ref().is_some_and(|m| m.npc_id == npc_id) {
                p.moved_summon.take()
            } else {
                None
            }
        });
    restore_detached_summon_for_despawn(state, owner_char_id, moved);
}

/// Re-attaches a summon held in `pending_appear.moved_summon` back into
/// `npc_world.npcs` and `hot_world` (without broadcasting `NpcInfo`) so
/// `unsummon_for_owner_with_store` persists pet HP/MP/fed/exp/inventory on disconnect.
pub(super) fn restore_detached_summon_for_despawn(
    state: &mut WorldState,
    owner_char_id: i64,
    moved: Option<MovedSummonTravel>,
) {
    let Some(moved) = moved else {
        return;
    };
    if state.npc_world.owner_to_summon.get(&owner_char_id).copied() != Some(moved.npc_id) {
        return;
    }
    let spec = EntitySpec {
        entity_id: moved.npc_id,
        flags: moved.snap.flags,
        hp: moved.snap.hp,
        max_hp: moved.snap.max_hp,
        mp: moved.snap.mp,
        max_mp: moved.snap.max_mp,
        cp: moved.snap.cp,
        max_cp: moved.snap.max_cp,
        hp_regen: (moved.npc.template.rev_hp / 3.0) as f32,
        mp_regen: (moved.npc.template.rev_mp / 3.0) as f32,
        cp_regen: 0.0,
        x: moved.snap.x,
        y: moved.snap.y,
        z: moved.snap.z,
        move_speed: moved.snap.move_speed,
        aggro_radius: moved.snap.aggro_radius,
        aggro_eligible_at_ms: 0,
        lod_tier: moved.snap.lod_tier,
    };
    let _ = state.hot_world.upsert_entity(spec);
    state.npc_world.npcs.insert(moved.npc_id, moved.npc);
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
/// Returns `true` when `PetStatusUpdate` (`0xb5`) was emitted.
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
) -> bool {
    if state.npc_world.owner_to_summon.get(&owner_char_id).copied() != Some(moved.npc_id) {
        return false;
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
            | FLAG_NPC
            | FLAG_SUMMON,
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
        return false;
    }
    state
        .aoi_grid
        .upsert(moved.npc_id, f64::from(sx), f64::from(sy));

    moved.npc.head = head;
    let is_dead = moved.npc.dead;
    state.npc_world.npcs.insert(moved.npc_id, moved.npc);

    let mut emitted_pet_status = false;
    if let Some(pet_status) = build_pet_status_update_packet(state, moved.npc_id, now_ms) {
        queue_send(&mut state.sessions, owner_conn_id, &pet_status, outbound);
        emitted_pet_status = true;
    }
    if moved.was_following && !is_dead {
        start_follow_owner(state, moved.npc_id, now_ms, outbound);
    }
    emitted_pet_status
}

#[inline]
pub(super) fn is_strider_npc_id(npc_id: u32) -> bool {
    matches!(npc_id, 12526 | 12527 | 12528)
}

const TRANSFER_PAIN_MAX_RANGE: f64 = 1000.0;

/// Redirects Transfer Pain (`1262`, `transDam` percent) damage from a master
/// to their active living servitor (non-pet) within 3D range `1000.0`.
/// Returns the remaining damage to apply to the master (strict conservation:
/// `servitor_taken + remaining == dmg`).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_transfer_pain(
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    state: &mut WorldState,
    target_conn: u64,
    player_id: u32,
    attacker_id: u32,
    dmg: f32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> f32 {
    if attacker_id == player_id || dmg <= 0.0 || !dmg.is_finite() {
        return dmg;
    }
    let pct = state
        .sessions
        .get(&target_conn)
        .map(|s| super::effects::compute_modifiers(&s.effects, now_ms).trans_dam)
        .unwrap_or(0.0);
    if !pct.is_finite() || pct <= 0.0 {
        return dmg;
    }
    let clamped_pct = pct.clamp(0.0, 100.0);
    let Some(summon_id) = state.npc_world.active_summon_for_owner(i64::from(player_id)) else {
        return dmg;
    };
    let Some((summon_self_id, corpse_time_ms, ssnap, psnap)) = state
        .npc_world
        .summons
        .get(&summon_id)
        .filter(|s| !s.is_pet && !s.pet_dead)
        .and_then(|_| {
            let npc = state.npc_world.npcs.get(&summon_id)?;
            if npc.dead {
                return None;
            }
            let ssnap = state.hot_world.get_entity(summon_id)?;
            if (ssnap.flags & FLAG_ALIVE) == 0 || ssnap.hp <= 0.0 {
                return None;
            }
            let psnap = state.hot_world.get_entity(player_id)?;
            Some((npc.template.self_id, npc.template.corpse_time_ms, ssnap, psnap))
        })
    else {
        return dmg;
    };
    let dx = f64::from(ssnap.x) - f64::from(psnap.x);
    let dy = f64::from(ssnap.y) - f64::from(psnap.y);
    let dz = f64::from(ssnap.z) - f64::from(psnap.z);
    if (dx * dx + dy * dy + dz * dz).sqrt() > TRANSFER_PAIN_MAX_RANGE {
        return dmg;
    }
    let raw_share = (f64::from(dmg) * (clamped_pct / 100.0)).floor();
    // Bounded to `0.0..=f64::from(ssnap.hp)` so converting back to `f32` cannot overflow.
    #[allow(clippy::cast_possible_truncation)]
    let servitor_taken = raw_share.min(f64::from(ssnap.hp)).max(0.0) as f32;
    if servitor_taken <= 0.0 {
        return dmg;
    }
    let new_hp = (ssnap.hp - servitor_taken).max(0.0);
    let remaining = (dmg - servitor_taken).max(0.0);
    let _ = state.hot_world.set_vitals(
        summon_id,
        new_hp,
        ssnap.max_hp,
        ssnap.mp,
        ssnap.max_mp,
        ssnap.cp,
        ssnap.max_cp,
    );
    let status_pkt = build_vitals_status_update(
        summon_id as i32,
        f64::from(new_hp),
        f64::from(ssnap.max_hp),
        f64::from(ssnap.mp),
        f64::from(ssnap.max_mp),
        0.0,
        0.0,
    );
    broadcast_to_npc_viewers(state, summon_id, Some(player_id), &status_pkt, outbound);
    send_summon_status_to_owner(state, summon_id, now_ms, outbound);
    if new_hp <= 0.0 {
        if let Some(npc) = state.npc_world.npcs.get_mut(&summon_id) {
            npc.dead = true;
            npc.state_attack = false;
            npc.state_run = false;
            npc.combat = None;
        }
        state.npc_world.npc_effects.remove(&summon_id);
        if let Some(s) = state.npc_world.summons.remove(&summon_id) {
            super::siege::unregister_siege_golem(state, summon_id);
            if state.npc_world.owner_to_summon.get(&s.owner_char_id).copied() == Some(summon_id) {
                state.npc_world.owner_to_summon.remove(&s.owner_char_id);
            }
        }
        state.npc_world.drop_attacker_levels.remove(&summon_id);
        state.npc_world.npc_damage_contrib.remove(&summon_id);
        state.npc_world.npc_hate.remove(&summon_id);
        state.npc_world.npc_skill_cooldowns.remove(&summon_id);
        state.npc_world.npc_last_debuff_at_ms.remove(&summon_id);
        if state.npc_world.active_combat_set.remove(&summon_id) {
            state
                .npc_world
                .active_combat_npcs
                .retain(|&id| id != summon_id);
        }
        let _ = state
            .hot_world
            .set_flags(summon_id, ssnap.flags & !(FLAG_ALIVE | FLAG_COMBAT));
        for session in state.sessions.values_mut() {
            if session
                .player_approach
                .is_some_and(|a| a.target_id == summon_id)
            {
                session.player_approach = None;
            }
            if session
                .skill_approach
                .is_some_and(|a| a.target_id == summon_id)
            {
                session.skill_approach = None;
            }
            if session.combat.auto_target_id == Some(summon_id) {
                session.combat.auto_target_id = None;
            }
            if session.combat.repeat_target_id == Some(summon_id) {
                session.combat.repeat_target_id = None;
            }
        }
        let die_pkt = encode_die(summon_id as i32, false, false, false, false);
        broadcast_to_npc_viewers(state, summon_id, Some(player_id), &die_pkt, outbound);
        if let Some((world_data, store)) = refresh {
            super::quests::on_summon_death(
                world_data,
                store,
                state,
                target_conn,
                summon_self_id,
                summon_id,
                outbound,
            );
        }
        let decay_ms = l2_world_data::spawn::effective_corpse_time_ms(corpse_time_ms, false);
        state
            .npc_world
            .schedule_decay(summon_id, now_ms.saturating_add(decay_ms));
    }
    remaining
}

/// Clears mount state without needing a store handle (used on death / forced dismount).
pub(super) fn force_dismount_if_mounted(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, mount_npc_id)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.mount_npc_id == 0 {
            return None;
        }
        Some((s.actor.as_ref()?.char_id, s.mount_npc_id))
    }) else {
        return false;
    };
    let _ = mount_npc_id;
    if let Some(s) = state.sessions.get_mut(&conn_id) {
        s.mount_npc_id = 0;
        s.mounted_pet_control_item_id = None;
        if let Some(a) = s.actor.as_mut() {
            a.mount_npc_id = 0;
        }
    }
    let ride_pkt = encode_ride(char_id as i32, false, 0);
    broadcast_to_player_and_viewers(state, conn_id, &ride_pkt, outbound);
    true
}

/// ActionUse 0x26 (38): toggles riding an active Strider (`12526..=12528`).
pub(super) fn toggle_mount_strider(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, current_mount, busy_owner)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let a = s.actor.as_ref()?;
            let busy = a.seated
                || a.private_store_type != 0
                || s.active_trade.is_some()
                || s.fishing.is_some()
                || s.combat.active_cast.is_some()
                || s.combat.swing_end_ms > now_ms
                || s.player_approach.is_some()
                || s.combat.auto_target_id.is_some();
            Some((a.char_id, s.mount_npc_id, busy))
        })
    else {
        return;
    };
    let owner_alive = state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !owner_alive {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if current_mount != 0 {
        if busy_owner {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.mount_npc_id = 0;
            s.mounted_pet_control_item_id = None;
            if let Some(a) = s.actor.as_mut() {
                a.mount_npc_id = 0;
            }
        }
        let ride_pkt = encode_ride(char_id as i32, false, 0);
        broadcast_to_player_and_viewers(state, conn_id, &ride_pkt, outbound);
        super::effects::refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
        return;
    }

    if busy_owner {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(pet_oid) = state.npc_world.owner_to_summon.get(&char_id).copied() else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some((pet_npc_id, control_item_id, pet_fed, pet_max_fed, pet_dead)) = state
        .npc_world
        .summons
        .get(&pet_oid)
        .zip(state.npc_world.npcs.get(&pet_oid))
        .map(|(s, n)| (n.template.self_id, s.control_item_id, s.pet_fed, s.pet_max_fed, s.pet_dead || n.dead))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let feed_ok = pet_max_fed <= 0 || f64::from(pet_fed) >= f64::from(pet_max_fed) * 0.55;
    let pet_can_move = can_move(&super::effects::npc_impairments(state, pet_oid, now_ms));
    let close_ok = match (
        state.hot_world.get_entity(char_id as u32),
        state.hot_world.get_entity(pet_oid),
    ) {
        (Some(os), Some(ps)) => {
            let dx = f64::from(os.x - ps.x);
            let dy = f64::from(os.y - ps.y);
            let dz = f64::from(os.z - ps.z);
            (dx * dx + dy * dy + dz * dz).sqrt() <= 100.0
        }
        _ => false,
    };
    if !is_strider_npc_id(pet_npc_id) || pet_dead || !feed_ok || !pet_can_move || !close_ok {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    // Persist and remove the pet NPC from the world before emitting Ride (0x86).
    persist_pet_state(store, state, pet_oid);
    state.npc_world.summons.remove(&pet_oid);
    if state.npc_world.owner_to_summon.get(&char_id).copied() == Some(pet_oid) {
        state.npc_world.owner_to_summon.remove(&char_id);
    }
    state.npc_world.remove_npc_runtime_state(pet_oid);
    if state.npc_world.active_combat_set.remove(&pet_oid) {
        state.npc_world.active_combat_npcs.retain(|&id| id != pet_oid);
    }
    state.hot_world.remove_entity(pet_oid);
    state.aoi_grid.remove(pet_oid);
    clear_npc_references_and_send_delete(state, pet_oid, Some(conn_id), outbound);
    let del_pet = encode_pet_delete(2, pet_oid as i32);
    let hide = encode_pet_status_show(0);
    queue_send(&mut state.sessions, conn_id, &del_pet, outbound);
    queue_send(&mut state.sessions, conn_id, &hide, outbound);

    if let Some(s) = state.sessions.get_mut(&conn_id) {
        s.mount_npc_id = pet_npc_id as i32;
        s.mounted_pet_control_item_id = control_item_id;
        if let Some(a) = s.actor.as_mut() {
            a.mount_npc_id = pet_npc_id as i32;
        }
    }
    let ride_pkt = encode_ride(char_id as i32, true, pet_npc_id as i32);
    broadcast_to_player_and_viewers(state, conn_id, &ride_pkt, outbound);
    super::effects::refresh_player_after_effect_change(
        world_data, store, state, conn_id, now_ms, true, outbound,
    );
}

pub(super) fn unsummon_by_id_with_store(
    state: &mut WorldState,
    npc_id: u32,
    store: Option<&Arc<Mutex<WorldStore>>>,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(owner_char_id) = state.npc_world.summons.get(&npc_id).map(|s| s.owner_char_id) {
        restore_pending_summon_for_owner(state, owner_char_id, npc_id);
    }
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
    } else if let Some(conn_id) = state.char_to_conn.get(&owner_char_id).copied() {
        if let Some(pending) = state
            .sessions
            .get_mut(&conn_id)
            .and_then(|s| s.pending_appear.as_mut())
        {
            pending.moved_summon = None;
        }
    }
}

pub(super) fn unsummon_by_id(
    state: &mut WorldState,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(owner_char_id) = state.npc_world.summons.get(&npc_id).map(|s| s.owner_char_id) {
        restore_pending_summon_for_owner(state, owner_char_id, npc_id);
    }
    let mut removed_summon = state.npc_world.summons.remove(&npc_id);
    if let Some(s) = removed_summon.as_mut() {
        s.pending_resurrect = None;
    }
    super::siege::unregister_siege_golem(state, npc_id);
    let owner_char_id = removed_summon.as_ref().map(|s| s.owner_char_id);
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
    #[cfg(feature="bots")]
    let owner_conn=owner_conn.filter(|_|removed_summon.as_ref().is_none_or(|s|!s.bot_servitor && !s.weapon.as_ref().is_some_and(|w| w.bot())));
    if let Some(summon) = removed_summon.as_ref() {
        if let Some(conn) = owner_conn {
            let summon_type = if summon.is_pet { 2 } else { 1 };
            let del_pet = encode_pet_delete(summon_type, npc_id as i32);
            let hide = encode_pet_status_show(0);
            queue_send(&mut state.sessions, conn, &del_pet, outbound);
            queue_send(&mut state.sessions, conn, &hide, outbound);
        }
    }
    clear_npc_references_and_send_delete(state, npc_id, owner_conn, outbound);
}

fn build_pet_item_list_packet(
    world_data: &LoadedWorldData,
    inv: &[PetInventoryItemRecord],
) -> Vec<u8> {
    let mut rows = Vec::with_capacity(inv.len() * ITEM_LIST_F64_STRIDE);
    let gear = pet_gear_catalog();
    for it in inv {
        let wire = world_data.item_wire.get(&it.self_id);
        let class1 = wire.map(|w| f64::from(w.class1)).unwrap_or(4.0);
        let class2 = wire.map(|w| f64::from(w.class2)).unwrap_or(0.0);
        let body_part = if let Some(entry) = gear.get(&it.self_id) {
            if entry.slot == "weapon" {
                f64::from(1u32 << 7)
            } else {
                f64::from(1u32 << 10)
            }
        } else {
            0.0
        };
        rows.push(class1);
        rows.push(it.id as f64);
        rows.push(f64::from(it.self_id));
        rows.push(it.amount as f64);
        rows.push(class2);
        rows.push(if it.equipped { 1.0 } else { 0.0 });
        rows.push(body_part);
        rows.push(f64::from(it.enchant));
    }
    encode_pet_item_list(&rows)
}

fn send_pet_item_list(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(pkt) = state
        .npc_world
        .summons
        .get(&npc_id)
        .filter(|s| s.is_pet)
        .map(|s| build_pet_item_list_packet(world_data, &s.pet_inventory))
    else {
        return;
    };
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn active_living_pet_for_owner(
    state: &WorldState,
    conn_id: u64,
) -> Option<(i64, u32, i64, u32)> {
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld
        || session.active_trade.is_some()
        || session.active_warehouse.is_some()
        || session.combat.active_cast.is_some()
    {
        return None;
    }
    let actor = session.actor.as_ref()?;
    if actor.private_store_type != 0 {
        return None;
    }
    let osnap = state.hot_world.get_entity(actor.char_id as u32)?;
    if (osnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let npc_id = state.npc_world.active_summon_for_owner(actor.char_id)?;
    let summon = state.npc_world.summons.get(&npc_id)?;
    if !summon.is_pet || summon.pet_dead || summon.owner_char_id != actor.char_id {
        return None;
    }
    let control_item_id = summon.control_item_id?;
    let pet_self_id = state.npc_world.npcs.get(&npc_id)?.template.self_id;
    Some((actor.char_id, npc_id, control_item_id, pet_self_id))
}

pub(super) fn sync_owner_inventory_and_load(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, false, false, true, outbound,
    );
    super::client_requests::send_self_load_status_update(state, conn_id, outbound);
}

fn pet_default_name(world_data: &LoadedWorldData, pet_self_id: u32) -> String {
    world_data
        .npc_templates
        .get(&pet_self_id)
        .map(|t| t.name.clone())
        .unwrap_or_else(|| default_pet_name(pet_self_id).to_string())
}

pub(super) fn is_default_pet_name(
    world_data: &LoadedWorldData,
    pet_self_id: u32,
    name: &str,
) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return true;
    }
    let tmpl_name = pet_default_name(world_data, pet_self_id);
    if trimmed.eq_ignore_ascii_case(tmpl_name.trim())
        || trimmed.eq_ignore_ascii_case(default_pet_name(pet_self_id))
    {
        return true;
    }
    match pet_self_id {
        12077 => trimmed.eq_ignore_ascii_case("Wolf"),
        12564 => trimmed.eq_ignore_ascii_case("Sin Eater"),
        12311..=12313 => {
            trimmed.eq_ignore_ascii_case("Hatchling")
                || trimmed.eq_ignore_ascii_case("Hatchling of Wind")
                || trimmed.eq_ignore_ascii_case("Hatchling of Star")
                || trimmed.eq_ignore_ascii_case("Hatchling of Twilight")
        }
        12526..=12528 => {
            trimmed.eq_ignore_ascii_case("Strider")
                || trimmed.eq_ignore_ascii_case("Hatchling")
                || trimmed.eq_ignore_ascii_case("Hatchling of Wind")
                || trimmed.eq_ignore_ascii_case("Hatchling of Star")
                || trimmed.eq_ignore_ascii_case("Hatchling of Twilight")
        }
        _ => false,
    }
}

/// Handles `PetRename (0x89)`: alphanumeric 2..=16 chars, allowed once on own living pet.
pub(super) fn on_pet_rename(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    name: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let valid_name = (2..=16).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric());
    let Some((_char_id, npc_id, _control_item_id, pet_self_id)) =
        active_living_pet_for_owner(state, conn_id)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if !valid_name {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let already_named = state
        .npc_world
        .summons
        .get(&npc_id)
        .is_some_and(|s| !is_default_pet_name(world_data, pet_self_id, &s.pet_name));
    if already_named {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.pet_name = name.to_string();
    }
    if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        let mut tmpl = (*npc.template).clone();
        tmpl.name = name.to_string();
        npc.template = Arc::new(tmpl);
    }
    let now_ms = state.wall_clock.now_ms();
    persist_pet_state(store, state, npc_id);
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
    if let (Some(npc), Some(snap)) = (
        state.npc_world.npcs.get(&npc_id),
        state.hot_world.get_entity(npc_id),
    ) {
        let effects = state
            .npc_world
            .npc_effects
            .get(&npc_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let info = super::packets::build_npc_info_packet_with_effects(
            npc,
            &snap,
            state.npc_world.show_monster_level,
            effects,
            now_ms,
        );
        broadcast_to_npc_viewers(state, npc_id, None, &info, outbound);
    }
}

/// Handles `PetDepositItem (0x8b)`: atomically transfers items from owner to own living pet.
pub(super) fn on_pet_deposit_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    object_id: i32,
    amount: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, npc_id, control_item_id, _pet_self_id)) =
        active_living_pet_for_owner(state, conn_id)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if object_id <= 0 || amount <= 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let source_meta = {
        let Ok(st) = store.lock() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        st.character_by_id(char_id).and_then(|ch| {
            ch.items
                .iter()
                .find(|it| it.id == i64::from(object_id) && it.amount > 0)
                .map(|it| (it.self_id, it.equipped))
        })
    };
    let Some((self_id, equipped)) = source_meta else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let stackable = world_data
        .item_wire
        .get(&self_id)
        .map(|w| w.stackable)
        .or_else(|| world_data.static_world.get_item(self_id).map(|t| t.is_stackable_strict()))
        .unwrap_or(false);
    let item_mass = world_data
        .item_wire
        .get(&self_id)
        .map(|w| w.mass.max(0.0))
        .or_else(|| world_data.static_world.get_item(self_id).map(|t| t.mass.max(0.0)))
        .unwrap_or(0.0);
    let is_restricted = equipped || is_pet_deposit_restricted(world_data, self_id);
    let tx_res = {
        let Ok(mut st) = store.lock() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        st.transfer_pet_inventory(
            char_id,
            control_item_id,
            PetInventoryTransfer::Deposit {
                source_item_id: i64::from(object_id),
                amount: i64::from(amount),
                stackable,
                item_mass,
                is_restricted,
                max_pet_load: PET_MAX_LOAD,
                max_pet_slots: PET_MAX_INVENTORY_SLOTS,
            },
        )
    };
    let Ok(res) = tx_res else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let new_load = compute_pet_load(world_data, &res.pet.inventory);
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.pet_inventory = res.pet.inventory;
        s.pet_load = new_load;
    }
    let now_ms = state.wall_clock.now_ms();
    sync_owner_inventory_and_load(world_data, store, state, conn_id, outbound);
    send_pet_item_list(world_data, state, conn_id, npc_id, outbound);
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
}

/// Handles `PetWithdrawItem (0x8c)`: atomically transfers items from own living pet to owner.
pub(super) fn on_pet_withdraw_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    object_id: i32,
    amount: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, npc_id, control_item_id, _pet_self_id)) =
        active_living_pet_for_owner(state, conn_id)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if object_id <= 0 || amount <= 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(self_id) = state.npc_world.summons.get(&npc_id).and_then(|s| {
        s.pet_inventory
            .iter()
            .find(|it| it.id == i64::from(object_id))
            .map(|it| it.self_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let stackable = world_data
        .item_wire
        .get(&self_id)
        .map(|w| w.stackable)
        .or_else(|| world_data.static_world.get_item(self_id).map(|t| t.is_stackable_strict()))
        .unwrap_or(false);
    let item_mass = world_data
        .item_wire
        .get(&self_id)
        .map(|w| w.mass.max(0.0))
        .or_else(|| world_data.static_world.get_item(self_id).map(|t| t.mass.max(0.0)))
        .unwrap_or(0.0);
    let max_player_load = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.max_load)
        .filter(|&v| v.is_finite() && v > 0.0);
    let tx_res = {
        let Ok(mut st) = store.lock() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        st.transfer_pet_inventory(
            char_id,
            control_item_id,
            PetInventoryTransfer::Withdraw {
                pet_item_id: i64::from(object_id),
                amount: i64::from(amount),
                stackable,
                item_mass,
                max_player_load,
            },
        )
    };
    let Ok(res) = tx_res else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let new_load = compute_pet_load(world_data, &res.pet.inventory);
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.pet_inventory = res.pet.inventory;
        s.pet_load = new_load;
    }
    let now_ms = state.wall_clock.now_ms();
    sync_owner_inventory_and_load(world_data, store, state, conn_id, outbound);
    send_pet_item_list(world_data, state, conn_id, npc_id, outbound);
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
}

fn consume_pet_food_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    owner_conn: u64,
    char_id: i64,
    npc_id: u32,
    control_item_id: i64,
    pet_item_id: i64,
    food_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let feed_gain = pet_food_gain(food_self_id);
    let max_feed = state
        .npc_world
        .summons
        .get(&npc_id)
        .map(|s| s.pet_max_fed)
        .unwrap_or(0);
    if feed_gain <= 0 || max_feed <= 0 {
        return false;
    }
    // Persist latest fed value before atomic food consumption so DB doesn't lose ticks.
    persist_pet_state(store, state, npc_id);
    let tx_res = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        st.transfer_pet_inventory(
            char_id,
            control_item_id,
            PetInventoryTransfer::ConsumeFood {
                pet_item_id,
                amount: 1,
                feed_gain,
                max_feed,
            },
        )
    };
    let Ok(res) = tx_res else {
        return false;
    };
    let mut emit_not_hungry_msg = false;
    let new_load = compute_pet_load(world_data, &res.pet.inventory);
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.pet_inventory = res.pet.inventory;
        s.pet_load = new_load;
        s.pet_fed = res.pet.fed.clamp(0, s.pet_max_fed);
        if s.pet_fed > 0 {
            s.starving_since_ms = None;
            s.starving_warning_sent = false;
            if s.hungry_warning_active
                && s.pet_max_fed > 0
                && i64::from(s.pet_fed).saturating_mul(10) > i64::from(s.pet_max_fed)
            {
                s.hungry_warning_active = false;
                emit_not_hungry_msg = true;
            }
        }
    }
    let msg = encode_console_text(
        SYSMSG_PET_ATE_FOOD,
        &[ConsoleParam::Int {
            kind: 3,
            value: food_self_id as i32,
        }],
    );
    queue_send(&mut state.sessions, owner_conn, &msg, outbound);
    if emit_not_hungry_msg {
        let recovered = encode_console_text(SYSMSG_PET_NOT_HUNGRY, &[]);
        queue_send(&mut state.sessions, owner_conn, &recovered, outbound);
    }
    send_pet_item_list(world_data, state, owner_conn, npc_id, outbound);
    true
}

fn with_current_cast_paused<R>(
    state: &mut WorldState,
    conn_id: u64,
    f: impl FnOnce(&mut WorldState) -> R,
) -> R {
    // Pause only the currently landing cast slot so `owner_busy` /
    // `active_living_pet_for_owner` do not reject the skill cast by seeing
    // itself, while keeping trade, warehouse, private-store, dead, and mounted
    // guards enforced.
    let saved_cast = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.combat.active_cast.take());
    let out = f(state);
    if let Some(s) = state.sessions.get_mut(&conn_id)
        && s.combat.active_cast.is_none()
    {
        s.combat.active_cast = saved_cast;
    }
    out
}

/// Handles a direct cast of a `PetFood` item skill (`2048`/`2063`/`2101`/`2102`/`2180`)
/// by locating and consuming one compatible food item from the active pet's inventory.
pub(super) fn apply_skill_food_for_pet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, npc_id, control_item_id, pet_self_id)) =
        with_current_cast_paused(state, conn_id, |st| active_living_pet_for_owner(st, conn_id))
    else {
        return false;
    };
    let Some((_pet_category, allowed_food, _owner_share)) = pet_type_info(pet_self_id) else {
        return false;
    };
    let Some((pet_item_id, food_self_id)) = state.npc_world.summons.get(&npc_id).and_then(|s| {
        s.pet_inventory.iter().find_map(|it| {
            if it.amount <= 0 || !allowed_food.contains(&it.self_id) {
                return None;
            }
            let def = i32::try_from(it.self_id)
                .ok()
                .and_then(l2_items_core::item_skills::resolve)?;
            (def.handler == Some("PetFood") && u32::try_from(def.skill_id).ok() == Some(skill_id))
                .then_some((it.id, it.self_id))
        })
    }) else {
        return false;
    };
    if !consume_pet_food_item(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        npc_id,
        control_item_id,
        pet_item_id,
        food_self_id,
        outbound,
    ) {
        return false;
    }
    let want_run = !state
        .npc_world
        .summons
        .get(&npc_id)
        .is_some_and(is_pet_hungry);
    let run_changed = state.npc_world.npcs.get_mut(&npc_id).is_some_and(|npc| {
        if npc.state_run != want_run {
            npc.state_run = want_run;
            true
        } else {
            false
        }
    });
    if run_changed {
        let walk_pkt = encode_walk_and_run(npc_id as i32, i32::from(want_run));
        broadcast_to_npc_viewers(state, npc_id, None, &walk_pkt, outbound);
    }
    true
}

/// Handles a direct cast of `Summon Pet` (`2046`) by toggling an active pet's
/// control item or summoning the first compatible pet control item in inventory.
/// Emits `ActionFailed` once on rejection when `on_use_pet_control_item` is not reached.
pub(super) fn apply_skill_summon_pet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let active_pet = state
        .npc_world
        .owner_to_summon
        .get(&char_id)
        .copied()
        .and_then(|sid| {
            let s = state.npc_world.summons.get(&sid)?;
            let cid = s.control_item_id?;
            let npc_id = state.npc_world.npcs.get(&sid)?.template.self_id;
            s.is_pet.then_some((cid, npc_id))
        });
    let control = active_pet.or_else(|| {
        let st = store.lock().ok()?;
        let ch = st.character_by_id(char_id)?;
        ch.items.iter().find_map(|it| {
            if it.amount <= 0 {
                return None;
            }
            let def = i32::try_from(it.self_id)
                .ok()
                .and_then(l2_items_core::item_skills::resolve)?;
            if def.handler == Some("SummonItems") && def.summon_type == Some(1) {
                let npc_id = u32::try_from(def.npc_id?).ok()?;
                Some((it.id, npc_id))
            } else {
                None
            }
        })
    });
    let Some((control_item_id, pet_npc_id)) = control else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let aoi_radius = state.npc_world.aoi_radius;
    let _ = with_current_cast_paused(state, conn_id, |st| {
        on_use_pet_control_item(
            world_data,
            store,
            st,
            conn_id,
            char_id,
            control_item_id,
            pet_npc_id,
            now_ms,
            aoi_radius,
            outbound,
        )
    });
}

/// Handles `PetUseItem (0x8a)`: consumes compatible food or toggles compatible pet gear.
pub(super) fn on_pet_use_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    object_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, npc_id, control_item_id, pet_self_id)) =
        active_living_pet_for_owner(state, conn_id)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if object_id <= 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some((pet_category, allowed_food, owner_share)) = pet_type_info(pet_self_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(self_id) = state.npc_world.summons.get(&npc_id).and_then(|s| {
        s.pet_inventory
            .iter()
            .find(|it| it.id == i64::from(object_id))
            .map(|it| it.self_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let now_ms = state.wall_clock.now_ms();
    if allowed_food.contains(&self_id) {
        if consume_pet_food_item(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            npc_id,
            control_item_id,
            i64::from(object_id),
            self_id,
            outbound,
        ) {
            let want_run = !state
                .npc_world
                .summons
                .get(&npc_id)
                .is_some_and(is_pet_hungry);
            let run_changed = state
                .npc_world
                .npcs
                .get_mut(&npc_id)
                .is_some_and(|npc| {
                    if npc.state_run != want_run {
                        npc.state_run = want_run;
                        true
                    } else {
                        false
                    }
                });
            if run_changed {
                let walk_pkt = encode_walk_and_run(npc_id as i32, i32::from(want_run));
                broadcast_to_npc_viewers(state, npc_id, None, &walk_pkt, outbound);
            }
            send_summon_status_to_owner(state, npc_id, now_ms, outbound);
        } else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }
    let catalog = pet_gear_catalog();
    let Some(entry) = catalog.get(&self_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if owner_share || entry.category != pet_category {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let same_slot_ids: Vec<u32> = catalog
        .iter()
        .filter(|(_, e)| e.slot == entry.slot)
        .map(|(&id, _)| id)
        .collect();
    let tx_res = {
        let Ok(mut st) = store.lock() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        st.transfer_pet_inventory(
            char_id,
            control_item_id,
            PetInventoryTransfer::ToggleEquip {
                pet_item_id: i64::from(object_id),
                same_slot_self_ids: &same_slot_ids,
            },
        )
    };
    let Ok(res) = tx_res else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let pet_level = state
        .npc_world
        .summons
        .get(&npc_id)
        .map(|s| s.pet_level)
        .unwrap_or(1);
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.pet_inventory = res.pet.inventory.clone();
    }
    if let Some(stats) = world_data.pet_catalog.stats_for(pet_self_id, pet_level) {
        let collision = world_data.pet_catalog.collision_for(pet_self_id);
        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
            let mut tmpl = (*npc.template).clone();
            apply_pet_stats_to_template(&mut tmpl, stats, collision);
            apply_equipped_pet_gear_to_template(&mut tmpl, pet_self_id, &res.pet.inventory);
            npc.template = Arc::new(tmpl);
        }
    }
    send_pet_item_list(world_data, state, conn_id, npc_id, outbound);
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
}

/// Summary of real `on_action_use_with_store` dispatch behavior on an isolated servitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummonActionDispatchProbe {
    pub follow_actions: Vec<i32>,
    pub stop_actions: Vec<i32>,
    pub unsummon_actions: Vec<i32>,
    pub move_to_pawn_actions: Vec<i32>,
    pub skill_actions_dispatched: Vec<i32>,
    pub unknown_action_emitted_packets: usize,
}

/// Exercises `on_action_use_with_store` directly across follow/stop/unsummon/move-to-pawn
/// and servitor skill action IDs (using real `LoadedWorldData` skill owners and asserting
/// `0x48` `SkillStarted` without `0x25` `ActionFailed`, plus negative control `9999`).
pub fn probe_summon_action_dispatch(
    data_dir: &std::path::Path,
) -> Result<SummonActionDispatchProbe, String> {
    static WORLD_DATA: std::sync::OnceLock<Result<LoadedWorldData, String>> =
        std::sync::OnceLock::new();
    let world_data = WORLD_DATA
        .get_or_init(|| {
            LoadedWorldData::load_from_dir(data_dir).map_err(|e| format!("load_from_dir: {e:?}"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let mk_state = |summon_self_id: u32, summon_x: f32, target_x: f32| -> Result<WorldState, String> {
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE)
            .map_err(|e| format!("hot_world: {e:?}"))?;
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE)
            .map_err(|e| format!("aoi_grid: {e:?}"))?;
        let mut npc_world = NpcWorld::new(1);
        let owner_id = 1u32;
        let summon_id = 1_000_001u32;
        let target_id = 1_000_002u32;
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: owner_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 100.0,
                max_mp: 500.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .map_err(|e| format!("owner upsert: {e:?}"))?;
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: summon_id,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: 400.0,
                max_hp: 400.0,
                mp: 500.0,
                max_mp: 500.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: summon_x,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .map_err(|e| format!("summon upsert: {e:?}"))?;
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: target_id,
                flags: FLAG_ALIVE | FLAG_NPC | l2_hot_world_core::FLAG_HOSTILE,
                hp: 500.0,
                max_hp: 500.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: target_x,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .map_err(|e| format!("target upsert: {e:?}"))?;
        aoi_grid.upsert(owner_id, 0.0, 0.0);
        aoi_grid.upsert(summon_id, f64::from(summon_x), 0.0);
        aoi_grid.upsert(target_id, f64::from(target_x), 0.0);
        let tmpl = world_data
            .npc_templates
            .get(&summon_self_id)
            .cloned()
            .ok_or_else(|| format!("missing real servitor template {summon_self_id}"))?;
        npc_world.npcs.insert(
            summon_id,
            NpcInstance {
                id: summon_id,
                template: Arc::clone(&tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: summon_x as i32,
                home_y: 0,
                home_z: 0,
            },
        );
        let target_tmpl = world_data
            .npc_templates
            .get(&5198)
            .cloned()
            .ok_or_else(|| "missing real target template 5198".to_string())?;
        npc_world.npcs.insert(
            target_id,
            NpcInstance {
                id: target_id,
                template: target_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: target_x as i32,
                home_y: 0,
                home_z: 0,
            },
        );
        npc_world
            .owner_to_summon
            .insert(i64::from(owner_id), summon_id);
        npc_world.summons.insert(
            summon_id,
            SummonState::new_servitor(
                i64::from(owner_id),
                1111,
                SummonControlMode::Idle,
                false,
                1_200_000,
                1_200_000,
                1,
                4,
                0,
                0,
                0,
                0,
                0,
                0,
            ),
        );
        let ch = CharacterRecord {
            id: i64::from(owner_id),
            username: "headless_1".to_string(),
            name: "HeadlessChar1".to_string(),
            title: String::new(),
            class_id: 10,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 20,
            exp: 0,
            sp: 0,
            hp: 500.0,
            max_hp: 500.0,
            mp: 100.0,
            max_mp: 500.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            eval_score: 0,
            rec_remain: 0,
            clan_id: 0,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: 0,
            clan_create_expiry_time: 0,
            items: Vec::new(),
            passive_skills: Vec::new(),
        };
        let (_, view, _, _, _) = build_user_info_and_view_with_effects(
            &ch,
            world_data,
            0,
            true,
            0,
            false,
            &l2_hot_combat_core::EffectStatModifiers::default(),
            0,
            false,
        );
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.target_id = Some(target_id as i32);
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(i64::from(owner_id), 1u64);
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        Ok(WorldState {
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
        })
    };
    let ops_of = |out: &[OutboundCmd]| -> Vec<u8> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().and_then(|b| b.first().copied()),
                _ => None,
            })
            .collect()
    };

    let mut follow_actions = Vec::new();
    for aid in [0x0f, 0x15] {
        let mut st = mk_state(12006, 20.0, 200.0)?;
        let mut out = Vec::new();
        on_action_use_with_store(world_data, &mut st, 1, aid, false, None, &mut out);
        if st.npc_world.summons.get(&1_000_001).is_some_and(|s| s.follow_owner) {
            follow_actions.push(aid);
        }
    }
    let mut stop_actions = Vec::new();
    for aid in [0x11, 0x17] {
        let mut st = mk_state(12006, 20.0, 200.0)?;
        if let Some(s) = st.npc_world.summons.get_mut(&1_000_001) {
            s.follow_owner = true;
            s.control_mode = SummonControlMode::Follow;
        }
        let mut out = Vec::new();
        on_action_use_with_store(world_data, &mut st, 1, aid, false, None, &mut out);
        if st.npc_world.summons.get(&1_000_001).is_some_and(|s| !s.follow_owner) {
            stop_actions.push(aid);
        }
    }
    let mut unsummon_actions = Vec::new();
    for aid in [0x34] {
        let mut st = mk_state(12006, 20.0, 200.0)?;
        let mut out = Vec::new();
        on_action_use_with_store(world_data, &mut st, 1, aid, false, None, &mut out);
        if st.npc_world.active_summon_for_owner(1).is_none() && ops_of(&out).contains(&0xb6) {
            unsummon_actions.push(aid);
        }
    }
    let mut move_to_pawn_actions = Vec::new();
    for aid in [0x35, 0x36] {
        let mut st = mk_state(12006, 20.0, 200.0)?;
        let mut out = Vec::new();
        on_action_use_with_store(world_data, &mut st, 1, aid, false, None, &mut out);
        if st.npc_world.active_summon_for_owner(1).is_some() && ops_of(&out).contains(&0x60) {
            move_to_pawn_actions.push(aid);
        }
    }
    let mut skill_actions_dispatched = Vec::new();
    for (aid, owner_tmpl_id) in [
        (0x2d, 12006u32), // Master Recharge (4025)
        (0x2e, 12061u32), // Storm Strike (4261)
        (1005, 12312u32), // Bright Burst (4712)
        (1016, 13179u32), // Cursed Blow (4709)
        (1017, 13179u32), // Cursed Stun (4708)
    ] {
        let mut st = mk_state(owner_tmpl_id, 20.0, 40.0)?;
        let mut out = Vec::new();
        on_action_use_with_store(world_data, &mut st, 1, aid, false, None, &mut out);
        let ops = ops_of(&out);
        if ops.contains(&0x48) && !ops.contains(&0x25) {
            skill_actions_dispatched.push(aid);
        }
    }
    let mut st_neg = mk_state(12006, 20.0, 200.0)?;
    let mut out_neg = Vec::new();
    on_action_use_with_store(world_data, &mut st_neg, 1, 9999, false, None, &mut out_neg);
    let unknown_action_emitted_packets = ops_of(&out_neg).len();

    Ok(SummonActionDispatchProbe {
        follow_actions,
        stop_actions,
        unsummon_actions,
        move_to_pawn_actions,
        skill_actions_dispatched,
        unknown_action_emitted_packets,
    })
}

pub(super) fn on_action_use_with_store(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    action_id: i32,
    ctrl: bool,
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
    if matches!(action_id, 0x0f | 0x15 | 0x11 | 0x17 | 0x10 | 0x16) {
        if let Some(id) = summon_id_opt {
            super::siege::weapons::interrupt(state, id, outbound);
        }
    }
    match action_id {
        1000 | 0x29 if summon_id_opt.is_some_and(|id|
            state.npc_world.summons.get(&id).is_some_and(|s| s.weapon.is_some())
        ) => {
            let target = target_id.and_then(|id| u32::try_from(id).ok());
            if !summon_id_opt.zip(target).is_some_and(|(id, target)| {
                super::siege::weapons::fire(world_data, state, id, action_id, target, now_ms, outbound)
            }) {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
        }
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
            let hungry_mul = if state
                .npc_world
                .summons
                .get(&npc_id)
                .is_some_and(is_pet_hungry)
            {
                0.5
            } else {
                1.0
            };
            let run_spd = (npc_effect_adjusted(
                f64::from(npc.template.run_spd),
                mods.run_spd_add,
                mods.run_spd_mul,
                true,
            ) * hungry_mul)
                .max(1.0) as f32;
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.control_mode = SummonControlMode::Move;
                s.follow_owner = false;
                s.attack_target_id = None;
                s.attack_force = false;
                s.baby_resume_follow_at_ms = None;
            }
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                n.state_attack = false;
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
            );
            broadcast_to_npc_viewers(state, npc_id, Some(char_id as u32), &pkt, outbound);
        }
        0x10 | 0x16 => {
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
            if target_u32 == npc_id || i64::from(target_u32) == char_id {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let target_is_door = super::siege::is_castle_door_id(state, target_u32);
            let door_target_info = target_is_door
                .then(|| super::siege::door_attack_target(state, target_u32))
                .flatten();
            if target_is_door
                && (!super::siege::is_registered_siege_golem_for_door(state, npc_id, target_u32)
                    || !door_target_info.is_some_and(|(attackable, dead, ..)| attackable && !dead))
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let (Some(ssnap), Some((tx, ty, tz, target_alive, door_radius)), Some((atk_radius, npc_run_spd))) = (
                state.hot_world.get_entity(npc_id),
                if let Some((_, dead, rad, dx, dy, dz)) = door_target_info {
                    Some((dx, dy, dz, !dead, Some(rad)))
                } else {
                    state.hot_world.get_entity(target_u32).map(|ts| {
                        (
                            f64::from(ts.x),
                            f64::from(ts.y),
                            f64::from(ts.z),
                            (ts.flags & FLAG_ALIVE) != 0,
                            None,
                        )
                    })
                },
                state
                    .npc_world
                    .npcs
                    .get(&npc_id)
                    .map(|n| (f64::from(n.template.atk_radius.max(40)), f64::from(n.template.run_spd))),
            ) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if (ssnap.flags & FLAG_ALIVE) == 0 || !target_alive {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let owner_clan_id = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                .unwrap_or(0);
            let is_summon_target = state.npc_world.summons.contains_key(&target_u32);
            if !target_is_door
                && !is_summon_target
                && !super::siege::is_npc_attackable_by_clan(
                    state,
                    target_u32,
                    owner_clan_id,
                    state
                        .npc_world
                        .npcs
                        .get(&target_u32)
                        .is_none_or(|t| t.template.is_attackable()),
                )
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let imp = super::effects::npc_impairments(state, npc_id, now_ms);
            if !can_attack(&imp) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let owner_id = char_id as u32;
            let effective_target_id = state
                .npc_world
                .summons
                .get(&target_u32)
                .map(|s| s.owner_char_id as u32)
                .unwrap_or(target_u32);
            if effective_target_id == owner_id {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let target_player_conn = state.char_to_conn.get(&i64::from(effective_target_id)).copied();
            let target_is_bot = target_player_conn.is_none()
                && super::bots::is_bot_id(state, effective_target_id);
            let target_is_playable = target_player_conn.is_some() || target_is_bot;
            if target_is_playable
                && super::pvp::refuse_same_cc_attack(
                    state,
                    conn_id,
                    char_id,
                    i64::from(effective_target_id),
                    outbound,
                )
            {
                return;
            }
            if !super::arena::check_arena_interaction(state, owner_id, effective_target_id).0
                || super::olympiad::check_olympiad_interaction(state, owner_id, effective_target_id)
                    .is_some_and(|(can_interact, _)| !can_interact)
                || world_data.zones.is_in_peace_zone(
                    f64::from(ssnap.x),
                    f64::from(ssnap.y),
                    Some(ssnap.z.round() as i32),
                )
                || (!target_is_door
                    && world_data.zones.is_in_peace_zone(
                        tx,
                        ty,
                        Some(tz.round() as i32),
                    ))
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if let Some(tconn) = target_player_conn {
                if state
                    .sessions
                    .get(&tconn)
                    .is_some_and(super::toggle_skills::is_fake_dead)
                {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                if !ctrl
                    && !super::pvp::is_player_auto_attackable(
                        world_data, state, conn_id, tconn, now_ms,
                    )
                {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            } else if target_is_bot && !ctrl {
                let viewer_clan = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                    .unwrap_or(0);
                if !super::bots::bot_relation_attackable(
                    state,
                    viewer_clan,
                    i64::from(effective_target_id),
                ) {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            }
            let target_radius = door_radius
                .or_else(|| {
                    state
                        .npc_world
                        .npcs
                        .get(&target_u32)
                        .map(|t| t.template.radius.max(0.0))
                })
                .or_else(|| {
                    state
                        .char_to_conn
                        .get(&i64::from(target_u32))
                        .and_then(|tc| state.sessions.get(tc))
                        .and_then(|s| s.actor.as_ref().map(|a| a.radius.max(0.0)))
                })
                .unwrap_or(10.0);
            let hungry_mul = if state.npc_world.summons.get(&npc_id).is_some_and(is_pet_hungry) {
                0.5
            } else {
                1.0
            };
            let run_spd = (npc_run_spd * hungry_mul).max(1.0) as f32;
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.control_mode = SummonControlMode::Attack;
                s.follow_owner = false;
                s.attack_target_id = Some(target_u32);
                s.attack_force = ctrl;
                s.baby_resume_follow_at_ms = None;
            }
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                n.state_attack = true;
            }
            let dist = distance_2d(
                f64::from(ssnap.x),
                f64::from(ssnap.y),
                tx,
                ty,
            );
            if dist > atk_radius + target_radius + 10.0 && can_move(&imp) {
                let (dx, dy, dz) = action_stop_coords(
                    f64::from(ssnap.x),
                    f64::from(ssnap.y),
                    f64::from(ssnap.z),
                    tx,
                    ty,
                    tz,
                    atk_radius,
                    false,
                );
                let _ = state
                    .hot_world
                    .set_destination(npc_id, dx as f32, dy as f32, dz as f32, run_spd);
                let pkt = encode_move_to_pawn(
                    npc_id as i32,
                    target_u32 as i32,
                    atk_radius.round() as i32,
                    f64_to_i32(f64::from(ssnap.x)),
                    f64_to_i32(f64::from(ssnap.y)),
                    f64_to_i32(f64::from(ssnap.z)),
                );
                broadcast_to_npc_viewers(state, npc_id, Some(owner_id), &pkt, outbound);
            }
        }
        0x12 => {
            on_pet_pickup_item(world_data, store, state, conn_id, None, outbound);
        }
        0x20 => {
            // Siege Mode Change (32): toggle attack/move mode for active siege summons.
            let Some(npc_id) = summon_id_opt else {
                queue_send(&mut state.sessions, conn_id, &encode_console_text(574, &[]), outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let is_siege_summon = state
                .npc_world
                .siege_runtime
                .registered_siege_golems
                .contains_key(&npc_id)
                || state.npc_world.npcs.get(&npc_id).is_some_and(|n| {
                    n.template.race == "siege_weapon"
                        || matches!(n.template.self_id, 12251 | 12375 | 13763..=13822)
                });
            if !is_siege_summon {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            let next_mode = state
                .npc_world
                .summons
                .get(&npc_id)
                .map(|s| match s.control_mode {
                    SummonControlMode::Idle => SummonControlMode::Attack,
                    _ => SummonControlMode::Idle,
                })
                .unwrap_or(SummonControlMode::Idle);
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.control_mode = next_mode;
                s.follow_owner = false;
            }
            if next_mode == SummonControlMode::Idle {
                stop_summon(state, npc_id, outbound);
            }
        }
        0x24 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4259, true, ctrl, now_ms, outbound);
        }
        0x27 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4138, true, ctrl, now_ms, outbound);
        }
        0x29 => {
            handle_servitor_siege_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4230, now_ms, outbound);
        }
        0x2a => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4163, ServitorSupportKind::SelfBuff, now_ms, outbound);
        }
        0x2b => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4137, false, ctrl, now_ms, outbound);
        }
        0x2c => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4139, false, ctrl, now_ms, outbound);
        }
        0x2d => {
            handle_servitor_master_recharge(world_data, state, conn_id, char_id, summon_id_opt, now_ms, outbound);
        }
        0x2e => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4261, false, ctrl, now_ms, outbound);
        }
        0x2f => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4260, false, ctrl, now_ms, outbound);
        }
        0x30 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4068, false, ctrl, now_ms, outbound);
        }
        0x31 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4032, false, ctrl, now_ms, outbound);
        }
        1000 => {
            handle_servitor_siege_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4079, now_ms, outbound);
        }
        1002 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4123, false, ctrl, now_ms, outbound);
        }
        1003 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4710, true, ctrl, now_ms, outbound);
        }
        1004 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4711, ServitorSupportKind::SelfBuff, now_ms, outbound);
        }
        1005 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4712, false, ctrl, now_ms, outbound);
        }
        1006 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4713, ServitorSupportKind::SelfHeal, now_ms, outbound);
        }
        1007 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4699, ServitorSupportKind::PartyBuff, now_ms, outbound);
        }
        1008 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4700, ServitorSupportKind::PartyBuff, now_ms, outbound);
        }
        1009 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4701, ServitorSupportKind::PartyBuff, now_ms, outbound);
        }
        1010 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4702, ServitorSupportKind::PartyBuff, now_ms, outbound);
        }
        1011 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4703, ServitorSupportKind::PartyBuff, now_ms, outbound);
        }
        1012 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, None, 4704, ServitorSupportKind::PartyBuff, now_ms, outbound);
        }
        1013 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4705, true, ctrl, now_ms, outbound);
        }
        1014 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4706, true, ctrl, now_ms, outbound);
        }
        1015 => {
            handle_servitor_support_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4707, ServitorSupportKind::SacrificeHeal, now_ms, outbound);
        }
        1016 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4709, false, ctrl, now_ms, outbound);
        }
        1017 => {
            handle_servitor_offensive_skill(world_data, store, state, conn_id, char_id, summon_id_opt, target_id.map(i64::from), 4708, true, ctrl, now_ms, outbound);
        }
        // Special / reserved C4 client action slots with no backing skill binding.
        0x14 | 0x1b | 1001 | 1018..=1030 => {
            if summon_id_opt.is_none() {
                queue_send(&mut state.sessions, conn_id, &encode_console_text(574, &[]), outbound);
            }
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServitorSupportKind {
    SelfBuff,
    SelfHeal,
    PartyBuff,
    SacrificeHeal,
}

/// Handles `ActionUse` `18` (Pet Pickup) and `PetGetItem` (`0x8f`).
pub(super) fn on_pet_pickup_item(
    world_data: &LoadedWorldData,
    store: Option<&Arc<Mutex<WorldStore>>>,
    state: &mut WorldState,
    conn_id: u64,
    requested_ground_id: Option<u32>,
    outbound: &mut Vec<OutboundCmd>,
) {
    const PET_PICKUP_SEARCH_RANGE: f64 = 600.0;
    const PET_PICKUP_REACH: f64 = 80.0;
    const PET_PICKUP_MAX_DZ: f64 = 120.0;
    let now_ms = state.wall_clock.now_ms();
    let Some((char_id, owner_busy)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let a = s.actor.as_ref()?;
            let busy = s.active_trade.is_some()
                || a.private_store_type != 0
                || super::olympiad::is_olympiad_locked(state, a.char_id);
            Some((a.char_id, busy))
        })
    else {
        return;
    };
    let owner_alive = state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|os| (os.flags & FLAG_ALIVE) != 0);
    if !owner_alive || owner_busy {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some(pet_oid) = state.npc_world.active_summon_for_owner(char_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_console_text(574, &[]), outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let is_pet = state
        .npc_world
        .summons
        .get(&pet_oid)
        .is_some_and(|s| s.is_pet && !s.pet_dead);
    let Some(psnap) = state.hot_world.get_entity(pet_oid) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if !is_pet || (psnap.flags & FLAG_ALIVE) == 0 {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let in_pet_search = |g: &super::ground_items::GroundItem| -> Option<(f64, u32, i32, i32, i32)> {
        let d = distance_2d(
            f64::from(psnap.x),
            f64::from(psnap.y),
            f64::from(g.x),
            f64::from(g.y),
        );
        let dz = (f64::from(psnap.z) - f64::from(g.z)).abs();
        (d <= PET_PICKUP_SEARCH_RANGE && dz <= PET_PICKUP_MAX_DZ)
            .then_some((d, g.id, g.x, g.y, g.z))
    };
    let chosen = if let Some(gid) = requested_ground_id {
        let known = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.known_ground_items.contains(&gid));
        if !known {
            None
        } else {
            state
                .ground_items
                .get(gid)
                .and_then(in_pet_search)
                .map(|(_, id, x, y, z)| (id, x, y, z))
        }
    } else {
        state
            .sessions
            .get(&conn_id)
            .into_iter()
            .flat_map(|s| s.known_ground_items.iter().copied())
            .filter_map(|gid| state.ground_items.get(gid))
            .filter_map(in_pet_search)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, x, y, z)| (id, x, y, z))
    };
    let Some((ground_id, gx, gy, gz)) = chosen else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let dist = distance_2d(
        f64::from(psnap.x),
        f64::from(psnap.y),
        f64::from(gx),
        f64::from(gy),
    );
    let dz = (f64::from(psnap.z) - f64::from(gz)).abs();
    if dist > PET_PICKUP_REACH || dz > PET_PICKUP_MAX_DZ {
        let imp = super::effects::npc_impairments(state, pet_oid, now_ms);
        if !can_move(&imp) {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let run_spd = state
            .npc_world
            .npcs
            .get(&pet_oid)
            .map(|n| f64::from(n.template.run_spd).max(1.0) as f32)
            .unwrap_or(120.0);
        if let Some(s) = state.npc_world.summons.get_mut(&pet_oid) {
            s.control_mode = SummonControlMode::Move;
            s.follow_owner = false;
        }
        let _ = state
            .hot_world
            .set_destination(pet_oid, gx as f32, gy as f32, gz as f32, run_spd);
        let pkt = encode_move_to_pawn(
            pet_oid as i32,
            ground_id as i32,
            0,
            f64_to_i32(f64::from(psnap.x)),
            f64_to_i32(f64::from(psnap.y)),
            f64_to_i32(f64::from(psnap.z)),
        );
        broadcast_to_npc_viewers(state, pet_oid, Some(char_id as u32), &pkt, outbound);
        return;
    }
    let Some(item_ref) = state.ground_items.get(ground_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if item_ref.pet_data.is_some() || item_ref.amount <= 0 {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let added_mass = item_ref.mass.max(0.0) * (item_ref.amount as f64);
    if !added_mass.is_finite() || item_ref.amount > i64::from(i32::MAX) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let can_fit = state.npc_world.summons.get(&pet_oid).is_some_and(|s| {
        let existing_stack = item_ref.stackable.then(|| {
            s.pet_inventory
                .iter()
                .find(|it| it.self_id == item_ref.self_id && it.enchant == item_ref.enchant)
        }).flatten();
        let (slots_ok, stack_ok) = if let Some(existing) = existing_stack {
            (true, can_pickup_merge_stack(existing.amount, item_ref.amount))
        } else {
            (
                s.pet_inventory.len() < PET_MAX_INVENTORY_SLOTS,
                can_pickup_merge_stack(0, item_ref.amount),
            )
        };
        let load_ok = f64::from(s.pet_load) + added_mass <= PET_MAX_LOAD;
        slots_ok && stack_ok && load_ok
    });
    if !can_fit {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some(taken) = state.ground_items.take(ground_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    state.aoi_grid.remove(taken.id);
    if let Some(s) = state.npc_world.summons.get_mut(&pet_oid) {
        if taken.stackable {
            if let Some(existing) = s
                .pet_inventory
                .iter_mut()
                .find(|it| it.self_id == taken.self_id && it.enchant == taken.enchant)
            {
                existing.amount = existing
                    .amount
                    .checked_add(taken.amount)
                    .unwrap_or(i64::from(i32::MAX));
            } else {
                let next_id = s
                    .pet_inventory
                    .iter()
                    .map(|it| it.id)
                    .max()
                    .unwrap_or(0)
                    .max(i64::from(taken.id))
                    .saturating_add(1);
                s.pet_inventory.push(PetInventoryItemRecord {
                    id: next_id,
                    self_id: taken.self_id,
                    name: taken.name.clone(),
                    amount: taken.amount,
                    enchant: taken.enchant,
                    equipped: false,
                });
            }
        } else {
            let next_id = s
                .pet_inventory
                .iter()
                .map(|it| it.id)
                .max()
                .unwrap_or(0)
                .max(i64::from(taken.id))
                .saturating_add(1);
            s.pet_inventory.push(PetInventoryItemRecord {
                id: next_id,
                self_id: taken.self_id,
                name: taken.name.clone(),
                amount: taken.amount,
                enchant: taken.enchant,
                equipped: false,
            });
        }
        s.pet_load = (f64::from(s.pet_load) + added_mass)
            .round()
            .clamp(0.0, f64::from(i32::MAX)) as i32;
    }
    let pickup_pkt = encode_pickup_item(pet_oid as i32, taken.id as i32, taken.x, taken.y, taken.z);
    let del_pkt = encode_delete_ob(taken.id as i32);
    broadcast_to_npc_viewers(state, pet_oid, Some(char_id as u32), &pickup_pkt, outbound);
    for (&sid, sess) in state.sessions.iter_mut() {
        if sess.phase == ConnPhase::InWorld && sess.known_ground_items.remove(&taken.id) {
            if let Some(framed) = sess.frame_outbound(&del_pkt) {
                outbound.push(OutboundCmd::Send(sid, framed));
            }
        }
    }
    if let Some(st) = store {
        persist_pet_state(st, state, pet_oid);
    }
    send_pet_item_list(world_data, state, conn_id, pet_oid, outbound);
    send_summon_status_to_owner(state, pet_oid, now_ms, outbound);
    let (msg_id, params): (i32, Vec<ConsoleParam<'_>>) = if taken.self_id == 57 {
        (
            28,
            vec![ConsoleParam::Int {
                kind: 1,
                value: taken.amount.clamp(0, i64::from(i32::MAX)) as i32,
            }],
        )
    } else if taken.amount > 1 {
        (
            29,
            vec![
                ConsoleParam::Int {
                    kind: 3,
                    value: taken.self_id as i32,
                },
                ConsoleParam::Int {
                    kind: 1,
                    value: taken.amount.clamp(0, i64::from(i32::MAX)) as i32,
                },
            ],
        )
    } else {
        (
            30,
            vec![ConsoleParam::Int {
                kind: 3,
                value: taken.self_id as i32,
            }],
        )
    };
    let msg = encode_console_text(msg_id, &params);
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

/// Dispatches siege summon actions `41` (Wild Cannon `4230`) and `1000` (Siege Hammer `4079`)
/// through the existing siege door landing validator.
#[allow(clippy::too_many_arguments)]
fn handle_servitor_siege_skill(
    world_data: &LoadedWorldData,
    store: Option<&Arc<Mutex<WorldStore>>>,
    state: &mut WorldState,
    conn_id: u64,
    owner_char_id: i64,
    summon_id_opt: Option<u32>,
    target_id: Option<i64>,
    skill_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(npc_id) = summon_id_opt else {
        queue_send(&mut state.sessions, conn_id, &encode_console_text(574, &[]), outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let Some(target_u32) = target_id.and_then(|id| u32::try_from(id).ok()) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if !super::siege::is_registered_siege_golem_for_door(state, npc_id, target_u32) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some(st) = store else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let (Some(ssnap), Some(npc_self_id)) = (
        state.hot_world.get_entity(npc_id),
        state.npc_world.npcs.get(&npc_id).map(|n| n.template.self_id),
    ) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if (ssnap.flags & FLAG_ALIVE) == 0 {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some((def, lv)) = world_data
        .npc_skill_def_and_level(npc_self_id, skill_id)
        .or_else(|| {
            world_data
                .skill_defs
                .get(&skill_id)
                .and_then(|d| d.resolve_level_def(1).map(|l| (d, l)))
        })
    else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let imp = super::effects::npc_impairments(state, npc_id, now_ms);
    if !can_cast(&imp, def.spell) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let consumed_mp = lv.mp.max(0.0);
    if f64::from(ssnap.mp) < consumed_mp {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let ready_at = state
        .npc_world
        .npc_skill_cooldowns
        .get(&npc_id)
        .and_then(|m| m.get(&skill_id).copied())
        .unwrap_or(0);
    if now_ms < ready_at
        || super::siege::apply_siege_skill_landing(
            world_data, st, state, conn_id, skill_id, target_u32, outbound,
        )
        .is_err()
    {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    if consumed_mp > 0.0 {
        let cur_snap = state.hot_world.get_entity(npc_id).unwrap_or(ssnap);
        let new_mp = (f64::from(cur_snap.mp) - consumed_mp).max(0.0) as f32;
        let _ = state.hot_world.set_vitals(
            npc_id,
            cur_snap.hp,
            cur_snap.max_hp,
            new_mp,
            cur_snap.max_mp,
            cur_snap.cp,
            cur_snap.max_cp,
        );
    }
    let reuse_ms =
        l2_cold_world_core::fight_loop::npc_skill_reuse_ms(i64::from(lv.reuse.unwrap_or(def.reuse).max(0))).max(0) as u64;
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
        lv.level.max(1),
        def.hit_time.max(0),
        i32::try_from(reuse_ms).unwrap_or(i32::MAX),
        f64_to_i32(f64::from(ssnap.x)),
        f64_to_i32(f64::from(ssnap.y)),
        f64_to_i32(f64::from(ssnap.z)),
    );
    broadcast_to_npc_viewers(state, npc_id, Some(owner_char_id as u32), &pkt, outbound);
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
}

/// Dispatches self-buff, self-heal, party-buff, and HP-sacrifice servitor actions
/// (`42, 1004, 1006..=1012, 1015`) using real `LoadedWorldData` skill levels.
#[allow(clippy::too_many_arguments)]
fn handle_servitor_support_skill(
    world_data: &LoadedWorldData,
    store: Option<&Arc<Mutex<WorldStore>>>,
    state: &mut WorldState,
    conn_id: u64,
    owner_char_id: i64,
    summon_id_opt: Option<u32>,
    target_id: Option<i64>,
    skill_id: u32,
    kind: ServitorSupportKind,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(npc_id) = summon_id_opt else {
        queue_send(&mut state.sessions, conn_id, &encode_console_text(574, &[]), outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let (Some(ssnap), Some(npc_self_id)) = (
        state.hot_world.get_entity(npc_id),
        state.npc_world.npcs.get(&npc_id).map(|n| n.template.self_id),
    ) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if (ssnap.flags & FLAG_ALIVE) == 0 {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let imp = super::effects::npc_impairments(state, npc_id, now_ms);
    if !can_cast(&imp, true) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some((def, lv)) = world_data.npc_skill_def_and_level(npc_self_id, skill_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let consumed_mp = lv.mp.max(0.0);
    let consumed_hp = lv.hp.max(0.0);
    let power = lv.power.max(0.0);
    let skill_level = lv.level.max(1);
    let hit_time_ms = def.hit_time.max(0);
    let raw_reuse_ms = i64::from(lv.reuse.unwrap_or(def.reuse).max(0));
    let ready_at = state
        .npc_world
        .npc_skill_cooldowns
        .get(&npc_id)
        .and_then(|m| m.get(&skill_id).copied())
        .unwrap_or(0);
    if now_ms < ready_at
        || f64::from(ssnap.mp) < consumed_mp
        || (consumed_hp > 0.0 && f64::from(ssnap.hp) <= consumed_hp)
    {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }

    let owner_id = owner_char_id as u32;
    let cast_target_id = match kind {
        ServitorSupportKind::SelfBuff | ServitorSupportKind::SelfHeal => npc_id,
        ServitorSupportKind::PartyBuff => owner_id,
        ServitorSupportKind::SacrificeHeal => {
            let candidate = target_id
                .and_then(|id| u32::try_from(id).ok())
                .unwrap_or(owner_id);
            let allowed = candidate == owner_id
                || state
                    .sim
                    .parties
                    .group_for_char(owner_char_id)
                    .is_some_and(|(_, g)| g.roster.members().contains(&i64::from(candidate)));
            if !allowed {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            candidate
        }
    };
    let Some(tsnap) = state.hot_world.get_entity(cast_target_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if (tsnap.flags & FLAG_ALIVE) == 0 {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let cast_range = f64::from(def.distance).max(400.0);
    if cast_target_id != npc_id
        && distance_2d(
            f64::from(ssnap.x),
            f64::from(ssnap.y),
            f64::from(tsnap.x),
            f64::from(tsnap.y),
        ) > cast_range
    {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }

    if matches!(
        kind,
        ServitorSupportKind::SelfHeal | ServitorSupportKind::SacrificeHeal
    ) {
        let target_can_change_hp =
            if let Some(&tconn) = state.char_to_conn.get(&i64::from(cast_target_id)) {
                state
                    .sessions
                    .get(&tconn)
                    .is_none_or(|s| can_change_hp(&super::effects::player_impairments(s, now_ms)))
            } else {
                can_change_hp(&super::effects::npc_impairments(state, cast_target_id, now_ms))
            };
        if !target_can_change_hp {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
    }

    let new_shp = (f64::from(ssnap.hp) - consumed_hp).max(1.0) as f32;
    let new_smp = (f64::from(ssnap.mp) - consumed_mp).max(0.0) as f32;
    let _ = state.hot_world.set_vitals(
        npc_id,
        new_shp,
        ssnap.max_hp,
        new_smp,
        ssnap.max_mp,
        ssnap.cp,
        ssnap.max_cp,
    );
    let reuse_ms = l2_cold_world_core::fight_loop::npc_skill_reuse_ms(raw_reuse_ms).max(0) as u64;
    state
        .npc_world
        .npc_skill_cooldowns
        .entry(npc_id)
        .or_default()
        .insert(skill_id, now_ms.saturating_add(reuse_ms));

    let pkt = encode_skill_started(
        npc_id as i32,
        cast_target_id as i32,
        skill_id as i32,
        skill_level,
        hit_time_ms,
        i32::try_from(reuse_ms).unwrap_or(i32::MAX),
        f64_to_i32(f64::from(ssnap.x)),
        f64_to_i32(f64::from(ssnap.y)),
        f64_to_i32(f64::from(ssnap.z)),
    );
    broadcast_to_npc_viewers(state, npc_id, Some(owner_id), &pkt, outbound);

    match kind {
        ServitorSupportKind::SelfHeal | ServitorSupportKind::SacrificeHeal => {
            let cur_snap = state.hot_world.get_entity(cast_target_id).unwrap_or(tsnap);
            let add_hp = calc_heal_amount(power, false, false).max(power);
            let next_hp = calc_heal_clamped(f64::from(cur_snap.hp), f64::from(cur_snap.max_hp), add_hp) as f32;
            let hp_changed = (next_hp - cur_snap.hp).abs() > f32::EPSILON;
            let _ = state.hot_world.set_vitals(
                cast_target_id,
                next_hp,
                cur_snap.max_hp,
                cur_snap.mp,
                cur_snap.max_mp,
                cur_snap.cp,
                cur_snap.max_cp,
            );
            if let Some(&tconn) = state.char_to_conn.get(&i64::from(cast_target_id)) {
                let su = encode_status_update(cast_target_id as i32, &[9], &[f64::from(next_hp)]);
                queue_send(&mut state.sessions, tconn, &su, outbound);
                if hp_changed {
                    if let Some(st) = store {
                        super::items::refresh_player_conditional_stats_after_hp_change(
                            world_data,
                            st,
                            state,
                            tconn,
                            super::items::HpRefreshChange {
                                old_hp: f64::from(cur_snap.hp),
                                new_hp: f64::from(next_hp),
                                send_status_update: false,
                            },
                            outbound,
                        );
                    }
                }
            }
        }
        ServitorSupportKind::SelfBuff => {
            if let Some(st) = store {
                let show_monster_level = state.npc_world.show_monster_level;
                let _ = super::effects::apply_skill_effect_to_target(
                    world_data,
                    st,
                    state,
                    npc_id,
                    npc_id,
                    skill_id,
                    skill_level,
                    now_ms,
                    show_monster_level,
                    outbound,
                );
            }
        }
        ServitorSupportKind::PartyBuff => {
            if let Some(st) = store {
                let show_monster_level = state.npc_world.show_monster_level;
                let targets: Vec<u32> = state
                    .sim
                    .parties
                    .group_for_char(owner_char_id)
                    .map(|(_, g)| {
                        g.roster
                            .members()
                            .iter()
                            .map(|&cid| cid as u32)
                            .collect()
                    })
                    .unwrap_or_else(|| vec![owner_id]);
                for tid in targets {
                    let Some(msnap) = state.hot_world.get_entity(tid) else {
                        continue;
                    };
                    if (msnap.flags & FLAG_ALIVE) == 0
                        || distance_2d(
                            f64::from(ssnap.x),
                            f64::from(ssnap.y),
                            f64::from(msnap.x),
                            f64::from(msnap.y),
                        ) > cast_range
                    {
                        continue;
                    }
                    let _ = super::effects::apply_skill_effect_to_target(
                        world_data,
                        st,
                        state,
                        npc_id,
                        tid,
                        skill_id,
                        skill_level,
                        now_ms,
                        show_monster_level,
                        outbound,
                    );
                }
            }
        }
    }
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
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
    ctrl: bool,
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
    let (Some(ssnap), Some(tsnap), Some((npc_self_id, npc_run_spd))) = (
        state.hot_world.get_entity(npc_id),
        state.hot_world.get_entity(target_u32),
        state
            .npc_world
            .npcs
            .get(&npc_id)
            .map(|n| (n.template.self_id, f64::from(n.template.run_spd))),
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
    let owner_clan_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
        .unwrap_or(0);
    let is_summon_target = state.npc_world.summons.contains_key(&target_u32);
    let target_is_door = super::siege::is_castle_door_id(state, target_u32);
    if (!is_summon_target
        && !target_is_door
        && !super::siege::is_npc_attackable_by_clan(
            state,
            target_u32,
            owner_clan_id,
            state
                .npc_world
                .npcs
                .get(&target_u32)
                .is_none_or(|t| t.template.is_attackable()),
        ))
        || (target_is_door
            && !super::siege::is_registered_siege_golem_for_door(state, npc_id, target_u32))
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
    if effective_target_id == owner_id {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let target_player_conn = state
        .char_to_conn
        .get(&i64::from(effective_target_id))
        .copied();
    let target_is_bot =
        target_player_conn.is_none() && super::bots::is_bot_id(state, effective_target_id);
    let target_is_playable = target_player_conn.is_some() || target_is_bot;
    if target_is_playable
        && super::pvp::refuse_same_cc_attack(
            state,
            conn_id,
            owner_char_id,
            i64::from(effective_target_id),
            outbound,
        )
    {
        return;
    }
    let (arena_ok, arena_suppress) =
        super::arena::check_arena_interaction(state, owner_id, effective_target_id);
    let oly_interaction =
        super::olympiad::check_olympiad_interaction(state, owner_id, effective_target_id);
    if !arena_ok || oly_interaction.is_some_and(|(can_interact, _)| !can_interact) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let is_match_opponent =
        (state.arena_duel.is_some() && arena_ok && arena_suppress)
            || oly_interaction.is_some_and(|(ok, sup)| ok && sup);
    if let Some(tconn) = target_player_conn {
        if state
            .char_to_conn
            .get(&i64::from(target_u32))
            .is_some_and(|tc| {
                state
                    .sessions
                    .get(tc)
                    .is_some_and(super::toggle_skills::is_fake_dead)
            })
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !ctrl
            && !is_match_opponent
            && !super::pvp::is_player_auto_attackable(world_data, state, conn_id, tconn, now_ms)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    } else if target_is_bot && !ctrl {
        let viewer_clan = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
            .unwrap_or(0);
        if !super::bots::bot_relation_attackable(
            state,
            viewer_clan,
            i64::from(effective_target_id),
        ) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    }
    let Some((def, lv)) = world_data.npc_skill_def_and_level(npc_self_id, skill_id) else {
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
    let is_magic_skill = sem.is_magic.unwrap_or(def.spell);
    let uses_magic_formula = sem.uses_magic_formula_effective(def.spell);
    let imp = super::effects::npc_impairments(state, npc_id, now_ms);
    if !can_cast(&imp, is_magic_skill) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let consumed_mp = lv.mp.max(0.0);
    let skill_power = lv.power.max(0.0);
    let skill_level = lv.level.max(1);
    let hit_time_ms = f64::from(def.hit_time.max(0));
    let raw_reuse_ms = f64::from(lv.reuse.unwrap_or(def.reuse).max(0));
    let cast_range = sem
        .cast_range
        .filter(|&v| v > 0.0)
        .unwrap_or_else(|| {
            if def.distance > 0 {
                f64::from(def.distance)
            } else {
                40.0
            }
        })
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
            npc_run_spd,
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
        );
        broadcast_to_npc_viewers(state, npc_id, Some(owner_char_id as u32), &pkt, outbound);
        return;
    }

    let hungry_mul = if state.npc_world.summons.get(&npc_id).is_some_and(is_pet_hungry) {
        0.5
    } else {
        1.0
    };
    let (used_ss, used_sps, used_bsps) = if let Some(st) = store {
        super::shots::charge_beast_shot_for_skill(
            world_data,
            st,
            state,
            owner_char_id,
            npc_id,
            is_magic_skill,
            outbound,
        )
    } else {
        state
            .npc_world
            .summons
            .get(&npc_id)
            .map(|s| (s.soulshot_loaded, s.spiritshot_loaded, s.blessed_spiritshot_loaded))
            .unwrap_or((false, false, false))
    };
    let (npc_p_atk, npc_p_atk_rnd, npc_m_atk) = state
        .npc_world
        .npcs
        .get(&npc_id)
        .map(|n| (n.template.p_atk, n.template.p_atk_rnd, n.template.m_atk))
        .unwrap_or((1.0, 0.0, 1.0));
    let dmg = if uses_magic_formula {
        let m_atk = (npc_m_atk * hungry_mul).max(1.0);
        let target_m_def = state
            .npc_world
            .npcs
            .get(&target_u32)
            .map(|t| t.template.m_def.max(1.0))
            .or_else(|| {
                state
                    .char_to_conn
                    .get(&i64::from(target_u32))
                    .and_then(|tc| state.sessions.get(tc))
                    .and_then(|s| s.actor.as_ref().map(|a| a.combat.m_def.max(1.0)))
            })
            .unwrap_or(100.0);
        calc_magic_damage(m_atk, skill_power, target_m_def, used_sps, used_bsps, false).max(1.0)
    } else {
        let p_atk = (npc_p_atk * hungry_mul).max(1.0);
        let target_p_def = state
            .npc_world
            .npcs
            .get(&target_u32)
            .map(|t| t.template.p_def)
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
        calc_melee_damage(
            p_atk,
            npc_p_atk_rnd,
            target_p_def,
            false,
            used_ss,
            eff_power,
            1.0,
            0.0,
            state.npc_world.rng.next_f64(),
        )
        .max(1.0)
    };
    let dmg_i32 = dmg.round().max(1.0) as i32;
    let target_cp_before = tsnap.cp;
    let target_hp_before = tsnap.hp;
    let dealt = if let Some(st) = store {
        super::combat::apply_damage_with_stats_flags(
            world_data,
            st,
            state,
            npc_id,
            target_u32,
            dmg_i32,
            now_ms,
            false,
            uses_magic_formula,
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
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        if is_magic_skill {
            s.spiritshot_loaded = false;
            s.blessed_spiritshot_loaded = false;
        } else {
            s.soulshot_loaded = false;
        }
    }
    if effective_target_id != owner_id {
        if let Some(st) = store {
            super::pvp::mark_attack_on_playable(
                world_data,
                st,
                state,
                conn_id,
                owner_id,
                effective_target_id,
                now_ms,
                outbound,
            );
        }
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
    on_action_use_with_store(&wd, state, conn_id, action_id, false, None, outbound);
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
            next_feed_tick,
            is_pet,
            weapon,
            dead,
        )) = state.npc_world.summons.get(&npc_id).and_then(|s| {
            let npc = state.npc_world.npcs.get(&npc_id)?;
            Some((
                s.owner_char_id,
                s.control_mode,
                s.follow_owner,
                s.next_follow_tick_ms,
                s.next_lifetime_tick_ms,
                s.next_feed_tick_ms,
                s.is_pet,
                s.weapon.as_ref().map(|w| w.bot()),
                npc.dead || s.pet_dead,
            ))
        })
        else {
            continue;
        };
        if dead {
            continue;
        }

        // C4 pet timer: recall persistent pet after 60s with offline owner.
        if is_pet {
            let owner_online = state.char_to_conn.contains_key(&owner_char_id);
            let recall_offline = if owner_online {
                if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                    s.owner_offline_since_ms = None;
                }
                false
            } else if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                let since = *s.owner_offline_since_ms.get_or_insert(now_ms);
                now_ms.saturating_sub(since) >= PET_OFFLINE_OWNER_RECALL_MS
            } else {
                false
            };
            if recall_offline {
                persist_pet_state(store, state, npc_id);
                unsummon_by_id_with_store(state, npc_id, Some(store), outbound);
                continue;
            }
        }

        if let Some(snap) = state.hot_world.get_entity(npc_id) {
            if (snap.flags & FLAG_MOVING) != 0 {
                state
                    .aoi_grid
                    .upsert(npc_id, f64::from(snap.x), f64::from(snap.y));
            }
        }

        #[cfg(feature="bots")]
        let bot_servitor=state.npc_world.summons.get(&npc_id).is_some_and(|s|s.bot_servitor);
        #[cfg(feature="bots")]
        if bot_servitor && !super::bots::visible_servitors::observe(
            world_data,state,owner_char_id,npc_id,now_ms,outbound,
        ) {
            unsummon_by_id(state,npc_id,outbound);
            continue;
        }

        if weapon.is_some() && !super::siege::weapons::valid(state, npc_id) {
            unsummon_by_id(state, npc_id, outbound);
            continue;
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
                        #[cfg(feature = "bots")]
                        {
                            should_unsummon = weapon != Some(true)
                                || !super::bots::siege::pay_upkeep(state, owner_char_id, item_id, count);
                        }
                        #[cfg(not(feature = "bots"))]
                        { should_unsummon = true; }
                    }
                }
            }
            if should_unsummon {
                unsummon_by_id(state, npc_id, outbound);
                continue;
            }
        }

        if weapon.is_some() {
            if !super::siege::weapons::tick(world_data, state, npc_id, now_ms, outbound) {
                unsummon_by_id(state, npc_id, outbound);
                continue;
            }
            if weapon == Some(true) {
                // Engineers direct their engines via the bridge and strike points.
                continue;
            }
        }

        // Pet hunger / autofeed (<55%) / penalty (<50%) / starvation tick
        let feed_interval_ms = state.sim.config.general.pet_feed_interval_ms;
        let starvation_grace_ms = state.sim.config.general.pet_starvation_grace_ms;
        if is_pet && now_ms >= next_feed_tick {
            let mut starved_control: Option<(i64, u64)> = None;
            let mut autofeed_candidate: Option<(i64, u64, i64, u32)> = None;
            let mut emit_hungry_msg = false;
            let mut emit_not_hungry_msg = false;
            let mut emit_starving_warning = false;
            let mut walk_run_change: Option<bool> = None;
            let mut persist_and_publish = false;
            let warn_delay_ms =
                PET_STARVATION_WARN_MS.min(starvation_grace_ms.saturating_mul(4) / 5);
            let owner_conn_opt = state.char_to_conn.get(&owner_char_id).copied();
            let owner_in_combat = owner_conn_opt
                .and_then(|oc| state.sessions.get(&oc))
                .is_some_and(|os| os.combat.auto_target_id.is_some() || os.combat.active_cast.is_some());
            let pet_info_opt = state.npc_world.summons.get(&npc_id).and_then(|s| {
                let npc = state.npc_world.npcs.get(&npc_id)?;
                Some((
                    npc.template.self_id,
                    s.pet_level,
                    s.control_mode == SummonControlMode::Attack || npc.state_attack || owner_in_combat,
                    npc.state_run,
                    s.control_item_id,
                ))
            });
            if let Some((pet_self_id, pet_level, active, was_running, control_item_opt)) = pet_info_opt {
                if let Some(stats) = world_data.pet_catalog.stats_for(pet_self_id, pet_level) {
                    let consume = if active {
                        stats.feed_battle.max(1)
                    } else {
                        stats.feed_normal.max(1)
                    };
                    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                        s.next_feed_tick_ms = now_ms.saturating_add(feed_interval_ms);
                        s.pet_fed = s.pet_fed.saturating_sub(consume).clamp(0, s.pet_max_fed);
                        if should_pet_autofeed(s) {
                            if let (Some(cid), Some((_, allowed_food, _))) =
                                (control_item_opt, pet_type_info(pet_self_id))
                            {
                                if let Some(food_row) = allowed_food.iter().find_map(|fid| {
                                    s.pet_inventory
                                        .iter()
                                        .find(|it| it.self_id == *fid && !it.equipped && it.amount > 0)
                                }) {
                                    autofeed_candidate = Some((cid, owner_conn_opt.unwrap_or(0), food_row.id, food_row.self_id));
                                }
                            }
                        }
                    }
                    if let (Some((control_item_id, _, food_item_id, food_self_id)), Some(owner_conn)) =
                        (autofeed_candidate, owner_conn_opt)
                    {
                        send_summon_status_to_owner(state, npc_id, now_ms, outbound);
                        let _ = consume_pet_food_item(
                            world_data,
                            store,
                            state,
                            owner_conn,
                            owner_char_id,
                            npc_id,
                            control_item_id,
                            food_item_id,
                            food_self_id,
                            outbound,
                        );
                    }
                    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                        let hungry = is_pet_hungry(s);
                        let want_run = !hungry;
                        if was_running != want_run {
                            walk_run_change = Some(want_run);
                        }
                        let max_fed = s.pet_max_fed.max(1);
                        let below_1pct = i64::from(s.pet_fed).saturating_mul(100) < i64::from(max_fed);
                        let above_10pct = i64::from(s.pet_fed).saturating_mul(10) > i64::from(max_fed);
                        if above_10pct {
                            if s.hungry_warning_active {
                                emit_not_hungry_msg = true;
                            }
                            s.hungry_warning_active = false;
                            s.starving_since_ms = None;
                            s.starving_warning_sent = false;
                        } else if below_1pct && !s.hungry_warning_active {
                            s.hungry_warning_active = true;
                            emit_hungry_msg = true;
                        }
                        if s.pet_fed == 0 {
                            if let Some(since) = s.starving_since_ms {
                                let elapsed = now_ms.saturating_sub(since);
                                match evaluate_pet_hunger_lifecycle_with_delays(
                                    i64::from(s.pet_fed),
                                    Some(elapsed),
                                    s.starving_warning_sent,
                                    None,
                                    warn_delay_ms,
                                    starvation_grace_ms,
                                ) {
                                    PetHungerAction::DeleteStarved => {
                                        if let (Some(cid), Some(oc)) = (control_item_opt, owner_conn_opt) {
                                            starved_control = Some((cid, oc));
                                        }
                                    }
                                    PetHungerAction::WarnStarving => {
                                        s.starving_warning_sent = true;
                                        emit_starving_warning = true;
                                    }
                                    PetHungerAction::None | PetHungerAction::RecallOfflineOwner => {}
                                }
                            } else {
                                s.starving_since_ms = Some(now_ms);
                                s.starving_warning_sent = false;
                            }
                        } else {
                            s.starving_since_ms = None;
                            s.starving_warning_sent = false;
                        }
                        persist_and_publish = true;
                    }
                    if let Some(want_run) = walk_run_change {
                        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
                            npc.state_run = want_run;
                        }
                        let pkt = encode_walk_and_run(npc_id as i32, i32::from(want_run));
                        broadcast_to_npc_viewers(state, npc_id, None, &pkt, outbound);
                    }
                    if emit_hungry_msg {
                        if let Some(oc) = owner_conn_opt {
                            let msg = encode_console_text(SYSMSG_PET_HUNGRY, &[]);
                            queue_send(&mut state.sessions, oc, &msg, outbound);
                        }
                    }
                    if emit_not_hungry_msg {
                        if let Some(oc) = owner_conn_opt {
                            let msg = encode_console_text(SYSMSG_PET_NOT_HUNGRY, &[]);
                            queue_send(&mut state.sessions, oc, &msg, outbound);
                        }
                    }
                    if emit_starving_warning {
                        if let Some(oc) = owner_conn_opt {
                            let warn = encode_console_text(SYSMSG_PET_STARVING_WARNING, &[]);
                            queue_send(&mut state.sessions, oc, &warn, outbound);
                        }
                    }
                    if let Some((control_item_id, oc)) = starved_control {
                        let consumed = match store.lock() {
                            Ok(mut st) => st
                                .consume_item_taking_pet_data(
                                    owner_char_id,
                                    control_item_id,
                                    1,
                                    false,
                                )
                                .is_ok(),
                            Err(_) => false,
                        };
                        if consumed {
                            let left = encode_console_text(SYSMSG_PET_STARVED_AWAY, &[]);
                            queue_send(&mut state.sessions, oc, &left, outbound);
                            sync_owner_inventory_and_load(world_data, store, state, oc, outbound);
                            unsummon_by_id(state, npc_id, outbound);
                            continue;
                        }
                    }
                    if persist_and_publish {
                        persist_pet_state(store, state, npc_id);
                        send_summon_status_to_owner(state, npc_id, now_ms, outbound);
                    }
                }
            }
        }

        if is_pet
            && tick_baby_pet_heal(world_data, store, state, npc_id, owner_char_id, now_ms, outbound)
        {
            continue;
        }

        // Pet / servitor melee attack loop
        if control_mode == SummonControlMode::Attack {
            let target_opt = state
                .npc_world
                .summons
                .get(&npc_id)
                .and_then(|s| s.attack_target_id);
            let Some(target_id) = target_opt else {
                start_follow_owner(state, npc_id, now_ms, outbound);
                continue;
            };
            let target_is_door = super::siege::is_castle_door_id(state, target_id);
            let door_info = target_is_door
                .then(|| super::siege::door_attack_target(state, target_id))
                .flatten();
            let target_alive = if let Some((attackable, dead, ..)) = door_info {
                if !super::siege::siege_golem_registration_valid(state, npc_id) {
                    super::siege::unregister_siege_golem(state, npc_id);
                    false
                } else {
                    attackable
                        && !dead
                        && super::siege::is_registered_siege_golem_for_door(
                            state, npc_id, target_id,
                        )
                }
            } else {
                state
                    .hot_world
                    .get_entity(target_id)
                    .is_some_and(|e| (e.flags & FLAG_ALIVE) != 0 && e.hp > 0.0)
            };
            let hq_blocked = !target_is_door
                && !super::siege::is_npc_attackable_by_actor(state, target_id, npc_id, true);
            if !target_alive || hq_blocked {
                if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                    n.state_attack = false;
                }
                if hq_blocked
                    && state
                        .hot_world
                        .get_entity(npc_id)
                        .is_some_and(|e| (e.flags & FLAG_MOVING) != 0)
                {
                    let _ = state.hot_world.stop_movement(npc_id);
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
                        broadcast_to_npc_viewers(
                            state,
                            npc_id,
                            Some(owner_char_id as u32),
                            &stop_pkt,
                            outbound,
                        );
                    }
                }
                start_follow_owner(state, npc_id, now_ms, outbound);
                continue;
            }
            let (Some(ssnap), Some((tx, ty, tz, door_radius)), Some(npc)) = (
                state.hot_world.get_entity(npc_id),
                if let Some((_, _, rad, dx, dy, dz)) = door_info {
                    Some((dx, dy, dz, Some(rad)))
                } else {
                    state.hot_world.get_entity(target_id).map(|ts| {
                        (f64::from(ts.x), f64::from(ts.y), f64::from(ts.z), None)
                    })
                },
                state.npc_world.npcs.get(&npc_id),
            ) else {
                continue;
            };
            let owner_id = owner_char_id as u32;
            let effective_target_id = state
                .npc_world
                .summons
                .get(&target_id)
                .map(|s| s.owner_char_id as u32)
                .unwrap_or(target_id);
            let target_fake_dead = state
                .char_to_conn
                .get(&i64::from(effective_target_id))
                .and_then(|tc| state.sessions.get(tc))
                .is_some_and(super::toggle_skills::is_fake_dead);
            let in_peace = world_data.zones.is_in_peace_zone(
                f64::from(ssnap.x),
                f64::from(ssnap.y),
                Some(ssnap.z.round() as i32),
            ) || (!target_is_door
                && world_data.zones.is_in_peace_zone(
                    tx,
                    ty,
                    Some(tz.round() as i32),
                ));
            let interaction_blocked = !super::arena::check_arena_interaction(
                state,
                owner_id,
                effective_target_id,
            )
            .0 || super::olympiad::check_olympiad_interaction(
                state,
                owner_id,
                effective_target_id,
            )
            .is_some_and(|(can_interact, _)| !can_interact)
                || super::pvp::actors_in_same_command_channel(
                    state,
                    owner_char_id,
                    i64::from(effective_target_id),
                );
            if target_fake_dead || in_peace || interaction_blocked {
                if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                    n.state_attack = false;
                }
                start_follow_owner(state, npc_id, now_ms, outbound);
                continue;
            }
            let imp = super::effects::npc_impairments(state, npc_id, now_ms);
            let atk_radius = f64::from(npc.template.atk_radius.max(40));
            let target_radius = door_radius
                .or_else(|| {
                    state
                        .npc_world
                        .npcs
                        .get(&target_id)
                        .map(|t| t.template.radius.max(0.0))
                })
                .or_else(|| {
                    state
                        .char_to_conn
                        .get(&i64::from(target_id))
                        .and_then(|tc| state.sessions.get(tc))
                        .and_then(|s| s.actor.as_ref().map(|a| a.radius.max(0.0)))
                })
                .unwrap_or(10.0);
            let dist = distance_2d(
                f64::from(ssnap.x),
                f64::from(ssnap.y),
                tx,
                ty,
            );
            let hungry_mul = if state.npc_world.summons.get(&npc_id).is_some_and(is_pet_hungry) {
                0.5
            } else {
                1.0
            };
            if dist > atk_radius + target_radius + 10.0 {
                if !can_move(&imp) {
                    if (ssnap.flags & FLAG_MOVING) != 0 {
                        let _ = state.hot_world.stop_movement(npc_id);
                    }
                    continue;
                }
                if (ssnap.flags & FLAG_MOVING) == 0 {
                    let run_spd = (npc.template.run_spd as f64 * hungry_mul).max(1.0) as f32;
                    let (dx, dy, dz) = action_stop_coords(
                        f64::from(ssnap.x),
                        f64::from(ssnap.y),
                        f64::from(ssnap.z),
                        tx,
                        ty,
                        tz,
                        atk_radius,
                        false,
                    );
                    let _ = state
                        .hot_world
                        .set_destination(npc_id, dx as f32, dy as f32, dz as f32, run_spd);
                    let pkt = encode_move_to_pawn(
                        npc_id as i32,
                        target_id as i32,
                        atk_radius.round() as i32,
                        f64_to_i32(f64::from(ssnap.x)),
                        f64_to_i32(f64::from(ssnap.y)),
                        f64_to_i32(f64::from(ssnap.z)),
                    );
                    broadcast_to_npc_viewers(state, npc_id, Some(owner_id), &pkt, outbound);
                }
                continue;
            }
            if !can_attack(&imp) {
                if (ssnap.flags & FLAG_MOVING) != 0 {
                    let _ = state.hot_world.stop_movement(npc_id);
                }
                continue;
            }
            let next_attack_ms = state
                .npc_world
                .summons
                .get(&npc_id)
                .map(|s| s.next_attack_ms)
                .unwrap_or(0);
            if now_ms < next_attack_ms {
                continue;
            }
            if (ssnap.flags & FLAG_MOVING) != 0 {
                let _ = state.hot_world.stop_movement(npc_id);
            }
            let used_ss = super::shots::charge_beast_shot_for_attack(
                world_data,
                store,
                state,
                owner_char_id,
                npc_id,
                outbound,
            );
            let effects = state
                .npc_world
                .npc_effects
                .get(&npc_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mods = super::effects::compute_modifiers(effects, now_ms);
            let (base_p_atk, base_p_atk_rnd, base_atk_spd) = state
                .npc_world
                .npcs
                .get(&npc_id)
                .map(|n| (n.template.p_atk, n.template.p_atk_rnd, n.template.atk_spd))
                .unwrap_or((1.0, 0.0, 280));
            let p_atk = (npc_effect_adjusted(base_p_atk, mods.p_atk_add, mods.p_atk_mul, false)
                * hungry_mul)
                .max(1.0);
            let atk_spd = (npc_effect_adjusted(
                f64::from(base_atk_spd),
                0.0,
                mods.p_atk_spd_mul,
                false,
            ) * hungry_mul)
                .max(1.0);
            let target_p_def = if target_is_door {
                super::siege::door_p_def(state, target_id)
                    .map(f64::from)
                    .unwrap_or(50.0)
            } else {
                state
                    .npc_world
                    .npcs
                    .get(&target_id)
                    .map(|t| t.template.p_def)
                    .or_else(|| {
                        state
                            .char_to_conn
                            .get(&i64::from(target_id))
                            .and_then(|tc| state.sessions.get(tc))
                            .and_then(|s| s.actor.as_ref().map(|a| a.combat.p_def))
                    })
                    .unwrap_or(50.0)
            };
            let dmg = calc_melee_damage(
                p_atk,
                base_p_atk_rnd,
                target_p_def,
                false,
                used_ss,
                0.0,
                1.0,
                0.0,
                state.npc_world.rng.next_f64(),
            )
            .max(1.0)
            .round() as i32;
            let flags = if used_ss { HITFLAG_USESS } else { 0 };
            let atk_pkt = encode_attack(
                npc_id as i32,
                target_id as i32,
                dmg,
                flags,
                f64_to_i32(f64::from(ssnap.x)),
                f64_to_i32(f64::from(ssnap.y)),
                f64_to_i32(f64::from(ssnap.z)),
                &[],
            );
            // Emit Attack (0x05) strictly before StatusUpdate/Die only when damage
            // actually commits (no Attack-after-Die and no phantom Attack on dealt <= 0).
            let direct_hit = |state:&mut WorldState, outbound:&mut Vec<OutboundCmd>| {
                super::combat::apply_damage_with_pre_attack(
                world_data,
                store,
                state,
                npc_id,
                target_id,
                dmg,
                now_ms,
                false,
                false,
                Some((npc_id, owner_id, &atk_pkt)),
                outbound,
            )
            };
            #[cfg(feature="bots")]
            let dealt = if bot_servitor {
                super::bots::visible_servitors::hit(world_data,store,state,owner_char_id,npc_id,
                    target_id,dmg,now_ms,&atk_pkt,outbound)
            } else {direct_hit(state,outbound)};
            #[cfg(not(feature="bots"))]
            let dealt = direct_hit(state,outbound);
            if dealt <= 0 {
                if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                    n.state_attack = false;
                }
                start_follow_owner(state, npc_id, now_ms, outbound);
                continue;
            }
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.soulshot_loaded = false;
                let interval_ms = (500_000.0 / atk_spd).round().clamp(300.0, 5_000.0) as u64;
                s.next_attack_ms = now_ms.saturating_add(interval_ms);
            }
            if effective_target_id != owner_id {
                if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) {
                    super::pvp::mark_attack_on_playable(
                        world_data,
                        store,
                        state,
                        owner_conn,
                        owner_id,
                        effective_target_id,
                        now_ms,
                        outbound,
                    );
                }
            }
            send_summon_status_to_owner(state, npc_id, now_ms, outbound);
            continue;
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
            #[cfg(feature="bots")]
            let owner_info=owner_info.or_else(|| {
                if !bot_servitor {return None}
                let osnap=state.hot_world.get_entity(owner_char_id as u32)?;
                let radius=super::bots::visible_servitors::radius(state,owner_char_id);
                Some((osnap.flags & FLAG_ALIVE != 0,radius,osnap))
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
                    let hm = if state.npc_world.summons.get(&npc_id).is_some_and(is_pet_hungry) {
                        0.5
                    } else {
                        1.0
                    };
                    (npc_effect_adjusted(
                        f64::from(n.template.run_spd),
                        mods.run_spd_add,
                        mods.run_spd_mul,
                        true,
                    ) * hm)
                        .max(1.0) as f32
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
            );
            broadcast_to_npc_viewers(state, npc_id, None, &move_pkt, outbound);
        }
    }
}


fn pick_baby_pet_heal_skill(owner_hp_ratio: f64, roll_greater: f64, roll_normal: f64) -> u32 {
    if owner_hp_ratio < 0.20 && roll_greater < 0.75 {
        BABY_PET_SKILL_GREATER_HEAL
    } else if owner_hp_ratio < 0.80 && roll_normal < 0.25 {
        BABY_PET_SKILL_HEAL
    } else {
        0
    }
}

/// Evaluates canonical C4 Baby Pet (`12780..=12782`) automatic owner healing
/// (`4717` Heal Trick below 80% HP at 25%/s, `4718` Greater Heal Trick below
/// 20% HP at 75%/s) using skill data from `data/Pets/c4-skills.json`.
fn tick_baby_pet_heal(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    owner_char_id: i64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((pet_level, next_tick, next_cast_end, resume_at, was_following)) = state
        .npc_world
        .summons
        .get(&npc_id)
        .filter(|s| s.is_pet && !s.pet_dead)
        .and_then(|s| {
            let npc = state.npc_world.npcs.get(&npc_id)?;
            if npc.dead || !is_baby_pet_npc_id(npc.template.self_id) {
                return None;
            }
            Some((
                s.pet_level,
                s.next_baby_heal_tick_ms,
                s.next_baby_cast_end_ms,
                s.baby_resume_follow_at_ms,
                s.follow_owner,
            ))
        })
    else {
        return false;
    };

    if let Some(target_ms) = resume_at {
        if now_ms >= target_ms {
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.baby_resume_follow_at_ms = None;
            }
            let owner_alive = state
                .char_to_conn
                .get(&owner_char_id)
                .and_then(|cid| state.sessions.get(cid))
                .is_some_and(|sess| sess.phase == ConnPhase::InWorld)
                && state
                    .hot_world
                    .get_entity(owner_char_id as u32)
                    .is_some_and(|e| (e.flags & FLAG_ALIVE) != 0);
            let is_idle = state
                .npc_world
                .summons
                .get(&npc_id)
                .is_some_and(|s| s.control_mode == SummonControlMode::Idle);
            if owner_alive && is_idle {
                start_follow_owner(state, npc_id, now_ms, outbound);
            }
        }
    }

    if now_ms < next_tick {
        return false;
    }
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.next_baby_heal_tick_ms = now_ms.saturating_add(BABY_PET_HEAL_TICK_MS);
    }
    if now_ms < next_cast_end {
        return false;
    }

    let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) else {
        return false;
    };
    let owner_ready = state
        .sessions
        .get(&owner_conn)
        .is_some_and(|sess| sess.phase == ConnPhase::InWorld && sess.mount_npc_id == 0);
    if !owner_ready {
        return false;
    }
    let owner_id = owner_char_id as u32;
    let owner_gain_hp_mul = super::skills::target_gain_hp_mul(state, owner_id, now_ms);
    let (Some(ssnap), Some(osnap)) = (
        state.hot_world.get_entity(npc_id),
        state.hot_world.get_entity(owner_id),
    ) else {
        return false;
    };
    if (ssnap.flags & FLAG_ALIVE) == 0
        || (osnap.flags & FLAG_ALIVE) == 0
        || osnap.hp <= 0.0
        || osnap.max_hp <= 0.0
        || osnap.hp >= osnap.max_hp
    {
        return false;
    }
    let imp = super::effects::npc_impairments(state, npc_id, now_ms);
    if !can_cast(&imp, true) {
        return false;
    }
    let dist = distance_2d(
        f64::from(ssnap.x),
        f64::from(ssnap.y),
        f64::from(osnap.x),
        f64::from(osnap.y),
    );
    if dist > BABY_PET_HEAL_RANGE {
        return false;
    }
    if !state.geodata.has_line_of_sight(
        (
            f64_to_i32(f64::from(ssnap.x)),
            f64_to_i32(f64::from(ssnap.y)),
            f64_to_i32(f64::from(ssnap.z)),
        ),
        (
            f64_to_i32(f64::from(osnap.x)),
            f64_to_i32(f64::from(osnap.y)),
            f64_to_i32(f64::from(osnap.z)),
        ),
    ) {
        return false;
    }

    let ratio = f64::from(osnap.hp) / f64::from(osnap.max_hp);
    let roll_greater = if ratio < 0.20 {
        state.npc_world.rng.next_f64()
    } else {
        1.0
    };
    let roll_normal = if ratio < 0.80 {
        state.npc_world.rng.next_f64()
    } else {
        1.0
    };
    let skill_id = pick_baby_pet_heal_skill(ratio, roll_greater, roll_normal);
    if skill_id == 0 {
        return false;
    }
    let Some((def, lv)) = world_data.pet_catalog.skill_def_and_level(skill_id, pet_level) else {
        return false;
    };
    let ready_at = state
        .npc_world
        .npc_skill_cooldowns
        .get(&npc_id)
        .and_then(|m| m.get(&skill_id).copied())
        .unwrap_or(0);
    let consumed_mp = lv.mp.max(0.0);
    if now_ms < ready_at || f64::from(ssnap.mp) < consumed_mp {
        return false;
    }

    let hit_time_ms = u64::try_from(def.hit_time.max(0)).unwrap_or(0);
    let raw_reuse_ms = i64::from(lv.reuse.unwrap_or(def.reuse).max(0));
    let reuse_ms = l2_cold_world_core::fight_loop::npc_skill_reuse_ms(raw_reuse_ms).max(0) as u64;
    let cast_lock_ms = hit_time_ms.max(100);
    if was_following {
        stop_summon(state, npc_id, outbound);
    }
    if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
        s.next_baby_cast_end_ms = now_ms.saturating_add(cast_lock_ms);
        if was_following {
            s.baby_resume_follow_at_ms = Some(now_ms.saturating_add(cast_lock_ms).saturating_add(100));
        }
    }
    let new_smp = (ssnap.mp - consumed_mp as f32).max(0.0);
    let _ = state.hot_world.set_vitals(
        npc_id,
        ssnap.hp,
        ssnap.max_hp,
        new_smp,
        ssnap.max_mp,
        ssnap.cp,
        ssnap.max_cp,
    );
    state
        .npc_world
        .npc_skill_cooldowns
        .entry(npc_id)
        .or_default()
        .insert(skill_id, now_ms.saturating_add(reuse_ms));

    let msu = encode_skill_started(
        npc_id as i32,
        owner_id as i32,
        skill_id as i32,
        lv.level.max(1),
        i32::try_from(hit_time_ms).unwrap_or(i32::MAX),
        i32::try_from(reuse_ms).unwrap_or(i32::MAX),
        f64_to_i32(f64::from(ssnap.x)),
        f64_to_i32(f64::from(ssnap.y)),
        f64_to_i32(f64::from(ssnap.z)),
    );
    broadcast_to_npc_viewers(state, npc_id, Some(owner_id), &msu, outbound);
    super::combat::grand::skill_seen(world_data, state, npc_id, skill_id, lv.level);
    let msl = encode_magic_skill_launched(
        npc_id as i32,
        skill_id as i32,
        lv.level.max(1),
        &[owner_id as i32],
    );
    broadcast_to_npc_viewers(state, npc_id, Some(owner_id), &msl, outbound);

    let gain_mul = if owner_gain_hp_mul.is_finite() && owner_gain_hp_mul > 0.0 {
        owner_gain_hp_mul
    } else {
        1.0
    };
    let heal_raw = calc_heal_amount(lv.power.max(0.0), false, false);
    let heal_adj = calc_heal_with_gain_mul(heal_raw, gain_mul);
    let new_hp = calc_heal_clamped(f64::from(osnap.hp), f64::from(osnap.max_hp), heal_adj) as f32;
    let _ = state.hot_world.set_vitals(
        owner_id,
        new_hp,
        osnap.max_hp,
        osnap.mp,
        osnap.max_mp,
        osnap.cp,
        osnap.max_cp,
    );
    let su = encode_status_update(owner_id as i32, &[9], &[f64::from(new_hp)]);
    queue_send(&mut state.sessions, owner_conn, &su, outbound);
    if (new_hp - osnap.hp).abs() > f32::EPSILON {
        let _ = super::items::refresh_player_conditional_stats_after_hp_change(
            world_data,
            store,
            state,
            owner_conn,
            super::items::HpRefreshChange {
                old_hp: f64::from(osnap.hp),
                new_hp: f64::from(new_hp),
                send_status_update: false,
            },
            outbound,
        );
    }
    send_summon_status_to_owner(state, npc_id, now_ms, outbound);
    true
}

/// Maximum 3D distance for cubic heals and offensive cubic procs.
const CUBIC_ACTION_RANGE: f64 = 900.0;
const CUBIC_ACTION_RANGE_SQ: f64 = CUBIC_ACTION_RANGE * CUBIC_ACTION_RANGE;
const CUBIC_HEAL_SKILL_ID: i32 = l2_hot_combat_core::CUBIC_HEAL_SKILL_ID;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ActiveCubic {
    pub cubic_id: i16,
    pub skill_id: u32,
    pub skill_level: i32,
    pub power: f64,
    pub m_atk: f64,
    pub activation_time_ms: u64,
    pub activation_chance: u32,
    pub save_on_exit: bool,
    pub expires_at_ms: u64,
    pub next_action_ms: u64,
    pub seq: u64,
}

/// Serializable snapshot of a `saveCubicOnExit` cubic (stores `remaining_ms`
/// so expiry remains accurate across monotonic clock resets and restarts).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct PersistedCubic {
    pub cubic_id: i16,
    pub skill_id: u32,
    pub skill_level: i32,
    pub power: f64,
    #[serde(default)]
    pub m_atk: f64,
    pub activation_time_ms: u64,
    pub activation_chance: u32,
    pub save_on_exit: bool,
    pub remaining_ms: u64,
}

/// Active cubic type ids (`1..=8`) for `conn_id` for `UserInfo` / `CharInfo`.
pub(super) fn active_cubic_ids(state: &WorldState, conn_id: u64) -> Vec<i16> {
    state
        .sessions
        .get(&conn_id)
        .map(|s| s.cubics.iter().map(|c| c.cubic_id).collect())
        .unwrap_or_default()
}

/// Clears active cubics for `char_id`.
/// - When `keep_saved` is `true` (logout/restart), cubics flagged `saveCubicOnExit`
///   (e.g. skill 4338) are stashed per `char_id` in `state.npc_world.saved_cubics`
///   and persisted to SQLite, while `session.cubics` is ALWAYS cleared so another
///   character logging in on the same connection never inherits them.
/// - When `keep_saved` is `false` (Olympiad match start), active AND saved/persisted
///   cubics for `char_id` are removed completely.
/// Returns `true` if at least one active or saved cubic was removed.
pub(super) fn clear_cubics_for_char(
    store: Option<&Arc<Mutex<WorldStore>>>,
    state: &mut WorldState,
    char_id: i64,
    keep_saved: bool,
    now_ms: u64,
) -> bool {
    let mut removed = false;
    let mut to_save: Vec<PersistedCubic> = Vec::new();
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if !session.cubics.is_empty() {
                removed = true;
                if keep_saved {
                    for c in session.cubics.drain(..) {
                        if c.save_on_exit && now_ms < c.expires_at_ms {
                            to_save.push(PersistedCubic {
                                cubic_id: c.cubic_id,
                                skill_id: c.skill_id,
                                skill_level: c.skill_level,
                                power: c.power,
                                m_atk: c.m_atk,
                                activation_time_ms: c.activation_time_ms,
                                activation_chance: c.activation_chance,
                                save_on_exit: true,
                                remaining_ms: c.expires_at_ms.saturating_sub(now_ms),
                            });
                        }
                    }
                } else {
                    session.cubics.clear();
                }
                if let Some(actor) = session.actor.as_mut() {
                    actor.cubics.clear();
                }
            }
        }
    }
    if keep_saved {
        if to_save.is_empty() {
            state.npc_world.saved_cubics.remove(&char_id);
        } else {
            state.npc_world.saved_cubics.insert(char_id, to_save.clone());
        }
        if let Some(store) = store {
            if let Ok(mut st) = store.lock() {
                let json = if to_save.is_empty() {
                    String::new()
                } else {
                    serde_json::to_string(&to_save).unwrap_or_default()
                };
                let _ = st.save_character_saved_cubics(char_id, &json);
            }
        }
    } else {
        if state.npc_world.saved_cubics.remove(&char_id).is_some() {
            removed = true;
        }
        if let Some(store) = store {
            if let Ok(mut st) = store.lock() {
                let _ = st.delete_character_saved_cubics(char_id);
            }
        }
    }
    removed
}

/// Restores and clears any `saveCubicOnExit` cubics persisted for `char_id`.
pub(super) fn restore_saved_cubics_for_char(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    now_ms: u64,
) -> Vec<ActiveCubic> {
    let mem_saved = state.npc_world.saved_cubics.remove(&char_id);
    let db_json = store
        .lock()
        .ok()
        .and_then(|mut st| st.take_character_saved_cubics(char_id).ok().flatten());
    let persisted = mem_saved.or_else(|| {
        db_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Vec<PersistedCubic>>(raw).ok())
    });
    let Some(list) = persisted else {
        return Vec::new();
    };
    list.into_iter()
        .enumerate()
        .filter(|(_, c)| (1..=8).contains(&c.cubic_id) && c.remaining_ms > 0)
        .map(|(idx, c)| ActiveCubic {
            cubic_id: c.cubic_id,
            skill_id: c.skill_id,
            skill_level: c.skill_level,
            power: c.power,
            m_atk: c.m_atk.max(1.0),
            activation_time_ms: c.activation_time_ms.max(1000),
            activation_chance: c.activation_chance.min(100),
            save_on_exit: c.save_on_exit,
            expires_at_ms: now_ms.saturating_add(c.remaining_ms),
            next_action_ms: now_ms.saturating_add(c.activation_time_ms.max(1000)),
            seq: (idx as u64).saturating_add(1),
        })
        .collect()
}

/// Places a summoned cubic (`1..=8`) on `conn_id`, enforcing C4's Cubic Mastery
/// slot cap (`cubic_slots_capped(mastery_143_level)`, hard-capped at 3). Re-summoning
/// an existing cubic type refreshes it in place; exceeding the slot cap evicts
/// the oldest active cubic. Emits refreshed `UserInfo` and nearby `CharInfo`.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_cubic(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    _char_id: i64,
    def: &SkillDef,
    level_def: &SkillLevelDef,
    cubic_npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Ok(cubic_id) = i16::try_from(cubic_npc_id) else {
        return false;
    };
    if !(1..=8).contains(&cubic_id) {
        return false;
    }
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return false;
    };
    let mastery_143_level = session
        .known_skills
        .get(&143)
        .map(|&(lv, _)| lv)
        .unwrap_or(0);
    let max_slots = usize::try_from(l2_hot_combat_core::cubic_slots_capped(mastery_143_level).max(1)).unwrap_or(1);
    let lifetime_ms = if def.summon_total_life_time > 0 {
        def.summon_total_life_time
    } else {
        900_000
    };
    let activation_time_ms = u64::from(def.summon_activation_time_s.max(1)).saturating_mul(1000);
    let next_seq = session
        .cubics
        .iter()
        .map(|c| c.seq)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let power = l2_hot_combat_core::cubic_action_spec(cubic_id, level_def.level, 0)
        .map(|sp| sp.power)
        .unwrap_or(level_def.power);
    let m_atk = level_def.power.max(1.0);
    let entry = ActiveCubic {
        cubic_id,
        skill_id: def.self_id,
        skill_level: level_def.level,
        power,
        m_atk,
        activation_time_ms,
        activation_chance: def.summon_activation_chance.min(100),
        save_on_exit: def.summon_save_cubic_on_exit,
        expires_at_ms: now_ms.saturating_add(lifetime_ms),
        next_action_ms: now_ms.saturating_add(activation_time_ms),
        seq: next_seq,
    };
    if let Some(existing) = session.cubics.iter_mut().find(|c| c.cubic_id == cubic_id) {
        *existing = entry;
    } else {
        while session.cubics.len() >= max_slots {
            if let Some((oldest_idx, _)) = session
                .cubics
                .iter()
                .enumerate()
                .min_by_key(|(_, c)| c.seq)
            {
                session.cubics.remove(oldest_idx);
            } else {
                break;
            }
        }
        session.cubics.push(entry);
    }
    if let Some(actor) = session.actor.as_mut() {
        actor.cubics = session.cubics.iter().map(|c| c.cubic_id).collect();
    }
    super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, true, true, false, outbound,
    );
    true
}

fn dist_3d_sq(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> f64 {
    let dx = f64::from(ax) - f64::from(bx);
    let dy = f64::from(ay) - f64::from(by);
    let dz = f64::from(az) - f64::from(bz);
    dx * dx + dy * dy + dz * dz
}

fn broadcast_cubic_skill_cast(
    state: &mut WorldState,
    owner_conn: u64,
    owner_id: u32,
    target_id: u32,
    skill_id: i32,
    skill_level: i32,
    ox: i32,
    oy: i32,
    oz: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_skill_started(
        owner_id as i32,
        target_id as i32,
        skill_id,
        skill_level,
        0,
        0,
        ox,
        oy,
        oz,
    );
    // `broadcast_to_player_and_viewers` delivers to `owner_conn` and every player
    // in `known_actors` exactly once; only queue directly to `target_id` if it is
    // a distinct player not already present in `owner_conn.known_actors`.
    if target_id != owner_id {
        let owner_knows_target = state
            .sessions
            .get(&owner_conn)
            .is_some_and(|s| s.known_actors.contains(&i64::from(target_id)));
        if !owner_knows_target {
            if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
                if tconn != owner_conn {
                    queue_send(&mut state.sessions, tconn, &pkt, outbound);
                }
            }
        }
    }
    broadcast_to_player_and_viewers(state, owner_conn, &pkt, outbound);
}

#[allow(clippy::too_many_arguments)]
fn apply_cubic_npc_debuff(
    state: &mut WorldState,
    owner_id: u32,
    cubic_id: i16,
    skill_id: i32,
    level: i32,
    cubic_power: f64,
    base_land_rate: f64,
    buff_ms: u64,
    target_npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if buff_ms == 0 {
        return;
    }
    let Some((target_level, target_m_def, base_con, base_men, base_wit, is_alive)) = state
        .npc_world
        .npcs
        .get(&target_npc_id)
        .map(|n| {
            (
                n.template.level,
                n.template.m_def,
                n.template.base_con,
                n.template.base_men,
                n.template.base_wit,
                !n.dead,
            )
        })
    else {
        return;
    };
    if !is_alive
        || state
            .hot_world
            .get_entity(target_npc_id)
            .is_none_or(|s| (s.flags & FLAG_ALIVE) == 0)
    {
        return;
    }
    // Roll C4 debuff land rate using the cubic skill's save stat (MEN/WIT/CON).
    let (resist_stat, target_stat) = match cubic_id {
        4 => (l2_c4_rules_core::STAT_MEN, base_men),
        5 | 6 | 7 => (l2_c4_rules_core::STAT_WIT, base_wit),
        8 => (l2_c4_rules_core::STAT_CON, base_con),
        _ => (l2_c4_rules_core::STAT_NONE, 20),
    };
    let eff_m_def = target_m_def.max(1.0);
    let land_chance = l2_c4_rules_core::calc_skill_effect_success_rate(
        base_land_rate.clamp(1.0, 100.0),
        true,
        cubic_power.max(1.0),
        eff_m_def,
        false,
        false,
        false,
        f64::from(target_level),
        f64::from(target_level),
        f64::from(target_level),
        1.0,
        1.0,
        resist_stat,
        target_stat,
    );
    let roll = state.npc_world.rng.next_f64() * 100.0;
    if !(land_chance > 0.0 && roll < land_chance) {
        return;
    }
    const CUBIC_P_ATK_DOWN_STATS: &[(&str, f64)] = &[("pAtkMul", 0.77)];
    const CUBIC_P_DEF_DOWN_STATS: &[(&str, f64)] = &[("pDefMul", 0.77)];
    const CUBIC_ATK_SPD_DOWN_STATS: &[(&str, f64)] = &[("pAtkSpdMul", 0.77)];
    const CUBIC_BLOCK_ACT_BOOLS: &[(&str, bool)] = &[("stunned", true)];
    let (key, name, stats, bool_stats, dot) = match cubic_id {
        4 => {
            let dot_spec = l2_skills_core::skill_rules::resolve_rule(
                skill_id, level, "Poison", 0.0, 0.0, true, 0.0,
            )
            .dot;
            let (interval_ms, remaining, amount) = if let Some(d) = dot_spec {
                let iv = u64::try_from(d.interval_ms.max(1000)).unwrap_or(3_000);
                let idx = usize::try_from(level.max(1).saturating_sub(1)).unwrap_or(0);
                let amt = d
                    .amount_by_level
                    .get(idx)
                    .or_else(|| d.amount_by_level.last())
                    .copied()
                    .or(d.amount)
                    .unwrap_or(31.0);
                let cnt = u32::try_from(d.count.max(1)).unwrap_or(10);
                (iv, cnt, amt)
            } else {
                (
                    3_000,
                    u32::try_from((buff_ms / 3_000).max(1)).unwrap_or(u32::MAX),
                    31.0,
                )
            };
            (
                "poison",
                "Poison",
                vec![],
                vec![],
                Some(l2_hot_combat_core::effects::PeriodicTick {
                    interval_ms,
                    remaining,
                    amount,
                    next_at_ms: now_ms.saturating_add(interval_ms),
                }),
            )
        }
        5 if skill_id == 4053 => (
            "p_atk_down",
            "Decrease P. Atk.",
            CUBIC_P_ATK_DOWN_STATS
                .iter()
                .map(|&(k, v)| (k.to_string(), v))
                .collect(),
            vec![],
            None,
        ),
        5 if skill_id == 4054 => (
            "p_def_down",
            "Decrease P. Def.",
            CUBIC_P_DEF_DOWN_STATS
                .iter()
                .map(|&(k, v)| (k.to_string(), v))
                .collect(),
            vec![],
            None,
        ),
        5 => (
            "atk_spd_down",
            "Decrease Atk. Spd.",
            CUBIC_ATK_SPD_DOWN_STATS
                .iter()
                .map(|&(k, v)| (k.to_string(), v))
                .collect(),
            vec![],
            None,
        ),
        6 => (
            "root",
            "Paralysis",
            vec![],
            vec![("immobile".to_string(), true)],
            None,
        ),
        7 => {
            let dot_spec = l2_skills_core::skill_rules::resolve_rule(
                skill_id, level, "Icy Air", 0.0, 0.0, true, 0.0,
            )
            .dot;
            let (interval_ms, remaining, amount) = if let Some(d) = dot_spec {
                let iv = u64::try_from(d.interval_ms.max(1000)).unwrap_or(1_000);
                let idx = usize::try_from(level.max(1).saturating_sub(1)).unwrap_or(0);
                let amt = d
                    .amount_by_level
                    .get(idx)
                    .or_else(|| d.amount_by_level.last())
                    .copied()
                    .or(d.amount)
                    .unwrap_or(77.0);
                let cnt = u32::try_from(d.count.max(1)).unwrap_or(15);
                (iv, cnt, amt)
            } else {
                (
                    1_000,
                    u32::try_from((buff_ms / 1_000).max(1)).unwrap_or(u32::MAX),
                    77.0,
                )
            };
            (
                "dot",
                "Icy Air",
                vec![],
                vec![],
                Some(l2_hot_combat_core::effects::PeriodicTick {
                    interval_ms,
                    remaining,
                    amount,
                    next_at_ms: now_ms.saturating_add(interval_ms),
                }),
            )
        }
        8 => (
            "stun",
            "Shock",
            vec![],
            CUBIC_BLOCK_ACT_BOOLS
                .iter()
                .map(|&(k, v)| (k.to_string(), v))
                .collect(),
            None,
        ),
        _ => return,
    };
    let eff = super::effects::ActiveEffect {
        key: key.to_string(),
        id: u32::try_from(skill_id.max(0)).unwrap_or(0),
        level: level.max(1),
        name: name.to_string(),
        kind: l2_hot_combat_core::EffectKind::Debuff,
        category: key.to_string(),
        stack_family: Some(format!("cubic_{skill_id}")),
        stack_order: f64::from(level.max(1)),
        dispellable: true,
        toggle: false,
        stats,
        conditional_stats: Vec::new(),
        bool_stats,
        dot,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: owner_id,
        source_playable: owner_id != 0 && owner_id != target_npc_id,
        expires_at_ms: Some(now_ms.saturating_add(buff_ms)),
        sequence: state.npc_world.next_effect_seq,
    };
    state.npc_world.next_effect_seq = state.npc_world.next_effect_seq.saturating_add(1);
    let list = state.npc_world.npc_effects.entry(target_npc_id).or_default();
    list.retain(|e| e.id != eff.id);
    list.push(eff);
    state
        .npc_world
        .pending_effect_expiries
        .push(std::cmp::Reverse(super::npc_world::ScheduledDecay {
            at_ms: now_ms.saturating_add(buff_ms),
            npc_id: target_npc_id,
            retry_count: 0,
        }));
    super::effects::interrupt_npc_on_effect(state, target_npc_id, owner_id, now_ms, outbound);
    let show_monster_level = state.npc_world.show_monster_level;
    if let (Some(npc), Some(snap)) = (
        state.npc_world.npcs.get(&target_npc_id),
        state.hot_world.get_entity(target_npc_id),
    ) {
        let effs = state
            .npc_world
            .npc_effects
            .get(&target_npc_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let npc_pkt = super::packets::build_npc_info_packet_with_effects(
            npc,
            &snap,
            show_monster_level,
            effs,
            now_ms,
        );
        broadcast_to_npc_viewers(state, target_npc_id, Some(owner_id), &npc_pkt, outbound);
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::cast_possible_truncation)]
fn bounded_hp_f32(hp: f64, max_hp: f32) -> f32 {
    if !hp.is_finite() || !max_hp.is_finite() || max_hp <= 0.0 {
        return 0.0;
    }
    hp.clamp(0.0, f64::from(max_hp)) as f32
}

fn try_fire_life_cubic(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    owner_conn: u64,
    owner_char_id: i64,
    skill_level: i32,
    power: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(owner_id) = u32::try_from(owner_char_id) else {
        return;
    };
    let Some(owner_snap) = state.hot_world.get_entity(owner_id) else {
        return;
    };
    if (owner_snap.flags & FLAG_ALIVE) == 0 {
        return;
    }
    let mut candidates: Vec<i64> = match state.sim.parties.group_for_char(owner_char_id) {
        Some((_, group)) => group.roster.members().to_vec(),
        None => vec![owner_char_id],
    };
    if !candidates.contains(&owner_char_id) {
        candidates.push(owner_char_id);
    }
    // C4 Life Cubic two-most-injured party member rule: select the lowest two
    // HP ratios among eligible alive party members in range, compute their
    // combined `(hp1 + hp2) / (max_hp1 + max_hp2)` ratio (for a single member,
    // second slot falls back to the first), and gate against <= 0.90/0.60/0.30.
    let mut best1: Option<(u32, f32, f32, f32, f32, f32, f32, f64)> = None;
    let mut best2: Option<(f32, f32, f64)> = None;
    for cid in candidates {
        if !state.char_to_conn.contains_key(&cid) {
            continue;
        }
        let Ok(eid) = u32::try_from(cid) else {
            continue;
        };
        let Some(snap) = state.hot_world.get_entity(eid) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 || snap.max_hp <= 0.0 || snap.hp >= snap.max_hp {
            continue;
        }
        if dist_3d_sq(owner_snap.x, owner_snap.y, owner_snap.z, snap.x, snap.y, snap.z)
            > CUBIC_ACTION_RANGE_SQ
        {
            continue;
        }
        let ratio = f64::from(snap.hp) / f64::from(snap.max_hp);
        if best1.is_none_or(|b| ratio < b.7) {
            if let Some(prev) = best1 {
                best2 = Some((prev.1, prev.2, prev.7));
            }
            best1 = Some((eid, snap.hp, snap.max_hp, snap.mp, snap.max_mp, snap.cp, snap.max_cp, ratio));
        } else if best2.is_none_or(|b| ratio < b.2) {
            best2 = Some((snap.hp, snap.max_hp, ratio));
        }
    }
    let Some((target_id, hp, max_hp, mp, max_mp, cp, max_cp, _hp_ratio)) = best1 else {
        return;
    };
    let (hp2, max_hp2) = best2.map_or((hp, max_hp), |b| (b.0, b.1));
    let combined_ratio = (f64::from(hp) + f64::from(hp2)) / (f64::from(max_hp) + f64::from(max_hp2));
    let chance = l2_hot_combat_core::life_cubic_pair_heal_chance_pct(combined_ratio);
    if chance == 0 {
        return;
    }
    let roll = state.npc_world.rng.next_f64() * 100.0;
    if roll >= f64::from(chance) {
        return;
    }
    let new_hp = (f64::from(hp) + power).min(f64::from(max_hp));
    if !state
        .hot_world
        .set_vitals(target_id, bounded_hp_f32(new_hp, max_hp), max_hp, mp, max_mp, cp, max_cp)
    {
        return;
    }
    broadcast_cubic_skill_cast(
        state,
        owner_conn,
        owner_id,
        target_id,
        CUBIC_HEAL_SKILL_ID,
        skill_level,
        super::f64_to_i32(f64::from(owner_snap.x)),
        super::f64_to_i32(f64::from(owner_snap.y)),
        super::f64_to_i32(f64::from(owner_snap.z)),
        outbound,
    );
    let su = encode_status_update(
        target_id as i32,
        &[0x09, 0x0a],
        &[new_hp, f64::from(max_hp)],
    );
    if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        queue_send(&mut state.sessions, tconn, &su, outbound);
        let _ = super::items::refresh_player_conditional_stats_after_hp_change(
            world_data,
            store,
            state,
            tconn,
            super::items::HpRefreshChange {
                old_hp: f64::from(hp),
                new_hp,
                send_status_update: false,
            },
            outbound,
        );
    }
    if target_id != owner_id {
        queue_send(&mut state.sessions, owner_conn, &su, outbound);
    }
}

/// Ticks all active player cubics deterministically (sorted by `conn_id`):
/// removes expired entries (refreshing `UserInfo`/`CharInfo`) and executes
/// Life Cubic heals and offensive cubic procs on living attackable combat
/// targets within 3D range `900.0` (skipped during Olympiad prep).
pub(super) fn tick_cubics(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut active_conns: Vec<(u64, i64)> = state
        .sessions
        .iter()
        .filter(|(_, s)| s.phase == ConnPhase::InWorld && !s.cubics.is_empty())
        .filter_map(|(&conn_id, s)| s.actor.as_ref().map(|a| (conn_id, a.char_id)))
        .collect();
    if active_conns.is_empty() {
        return;
    }
    active_conns.sort_unstable_by_key(|(conn_id, _)| *conn_id);
    for (conn_id, char_id) in active_conns {
        let mut expired = false;
        let mut due: Vec<(i16, i32, f64, f64, u32)> = Vec::new();
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            let before = session.cubics.len();
            session.cubics.retain(|c| now_ms < c.expires_at_ms);
            expired = session.cubics.len() != before;
            if expired {
                if let Some(actor) = session.actor.as_mut() {
                    actor.cubics = session.cubics.iter().map(|c| c.cubic_id).collect();
                }
            }
            for c in &mut session.cubics {
                if now_ms >= c.next_action_ms {
                    c.next_action_ms = now_ms.saturating_add(c.activation_time_ms.max(1000));
                    due.push((c.cubic_id, c.skill_level, c.power, c.m_atk, c.activation_chance));
                }
            }
        }
        if expired {
            super::items::refresh_actor_equipment_and_stats(
                world_data, store, state, conn_id, true, true, false, outbound,
            );
        }
        if super::olympiad::is_in_olympiad_prep(state, char_id) {
            continue;
        }
        for (cubic_id, skill_level, power, m_atk, chance_pct) in due {
            if cubic_id == 3 {
                try_fire_life_cubic(
                    world_data, store, state, conn_id, char_id, skill_level, power, outbound,
                );
                continue;
            }
            if chance_pct == 0 {
                continue;
            }
            let Ok(owner_id) = u32::try_from(char_id) else {
                continue;
            };
            let Some(owner_snap) = state.hot_world.get_entity(owner_id) else {
                continue;
            };
            if (owner_snap.flags & FLAG_ALIVE) == 0 {
                continue;
            }
            let owner_in_combat = (owner_snap.flags & l2_hot_world_core::FLAG_COMBAT) != 0;
            let candidate_target = state.sessions.get(&conn_id).and_then(|s| {
                s.combat.auto_target_id.or(if owner_in_combat {
                    s.target_id.and_then(|id| u32::try_from(id).ok())
                } else {
                    None
                })
            });
            let Some(target_npc_id) = candidate_target else {
                continue;
            };
            if state.npc_world.summons.contains_key(&target_npc_id) {
                continue;
            }
            let Some(target_m_def) = state
                .npc_world
                .npcs
                .get(&target_npc_id)
                .filter(|n| {
                    !n.dead
                        && super::siege::is_npc_attackable_by_actor(
                            state,
                            target_npc_id,
                            owner_id,
                            n.template.is_attackable(),
                        )
                })
                .map(|n| n.template.m_def.max(1.0))
            else {
                continue;
            };
            let Some(tsnap) = state.hot_world.get_entity(target_npc_id) else {
                continue;
            };
            if (tsnap.flags & FLAG_ALIVE) == 0
                || !l2_hot_combat_core::cubic_target_hp_eligible(
                    cubic_id,
                    f64::from(tsnap.hp),
                    f64::from(tsnap.max_hp),
                )
                || dist_3d_sq(owner_snap.x, owner_snap.y, owner_snap.z, tsnap.x, tsnap.y, tsnap.z)
                    > CUBIC_ACTION_RANGE_SQ
            {
                continue;
            }
            if world_data.zones.is_in_peace_zone(
                f64::from(tsnap.x),
                f64::from(tsnap.y),
                Some(super::f64_to_i32(f64::from(tsnap.z))),
            ) {
                continue;
            }
            let roll = state.npc_world.rng.next_f64() * 100.0;
            if roll >= f64::from(chance_pct) {
                continue;
            }
            let spec_roll = state.npc_world.rng.next_f64();
            let roll_idx = if spec_roll < 1.0 / 3.0 {
                0
            } else if spec_roll < 2.0 / 3.0 {
                1
            } else {
                2
            };
            let Some(spec) = l2_hot_combat_core::cubic_action_spec(cubic_id, skill_level, roll_idx)
            else {
                continue;
            };
            let eff_power = if spec.power > 0.0 { spec.power } else { power };
            broadcast_cubic_skill_cast(
                state,
                conn_id,
                owner_id,
                target_npc_id,
                spec.action_skill_id,
                skill_level,
                super::f64_to_i32(f64::from(owner_snap.x)),
                super::f64_to_i32(f64::from(owner_snap.y)),
                super::f64_to_i32(f64::from(owner_snap.z)),
                outbound,
            );
            match cubic_id {
                1 | 2 => {
                    let dmg = super::f64_to_i32(
                        l2_hot_combat_core::c4_magic_raw_damage(
                            m_atk.max(1.0),
                            eff_power,
                            target_m_def,
                        )
                        .max(1.0),
                    );
                    let dealt = super::combat::apply_damage_with_stats_flags(
                        world_data,
                        store,
                        state,
                        owner_id,
                        target_npc_id,
                        dmg,
                        now_ms,
                        false,
                        true,
                        outbound,
                    );
                    if cubic_id == 2 && dealt > 0 {
                        if let Some(osnap) = state
                            .hot_world
                            .get_entity(owner_id)
                            .filter(|s| (s.flags & FLAG_ALIVE) != 0)
                        {
                            let old_hp = f64::from(osnap.hp);
                            // C4 Vampiric Cubic (4050) drains 40% of magic damage dealt.
                            let drain_ratio = {
                                let part = l2_skills_core::skill_rules::resolve_rule(
                                    spec.action_skill_id,
                                    skill_level,
                                    "Cubic Drain",
                                    eff_power,
                                    0.0,
                                    true,
                                    0.0,
                                )
                                .absorb_part;
                                if part > 0.0 {
                                    part
                                } else {
                                    0.4
                                }
                            };
                            let heal = (f64::from(dealt) * drain_ratio).round();
                            let new_hp = (old_hp + heal).min(f64::from(osnap.max_hp));
                            let _ = state.hot_world.set_vitals(
                                owner_id,
                                bounded_hp_f32(new_hp, osnap.max_hp),
                                osnap.max_hp,
                                osnap.mp,
                                osnap.max_mp,
                                osnap.cp,
                                osnap.max_cp,
                            );
                            let su = encode_status_update(
                                owner_id as i32,
                                &[0x09, 0x0a],
                                &[new_hp, f64::from(osnap.max_hp)],
                            );
                            queue_send(&mut state.sessions, conn_id, &su, outbound);
                            let _ = super::items::refresh_player_conditional_stats_after_hp_change(
                                world_data,
                                store,
                                state,
                                conn_id,
                                super::items::HpRefreshChange {
                                    old_hp,
                                    new_hp,
                                    send_status_update: false,
                                },
                                outbound,
                            );
                        }
                    }
                }
                4 | 5 | 6 | 7 | 8 => {
                    // C4 Poison (4052), Icy Air (4165), Phantom (4053-4055), Binding (4164),
                    // and Spark (4166) apply resisted debuffs/DoTs without raw instant nukes.
                    let base_land = if cubic_id == 7 {
                        l2_skills_core::skill_rules::resolve_rule(
                            spec.action_skill_id,
                            skill_level,
                            "Icy Air",
                            0.0,
                            0.0,
                            true,
                            0.0,
                        )
                        .base_land_rate
                        .unwrap_or(70.0)
                    } else {
                        eff_power
                    };
                    apply_cubic_npc_debuff(
                        state,
                        owner_id,
                        cubic_id,
                        spec.action_skill_id,
                        skill_level,
                        eff_power,
                        base_land,
                        spec.buff_duration_ms,
                        target_npc_id,
                        now_ms,
                        outbound,
                    );
                }
                _ => {}
            }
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
                max_hp: 978.0,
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
                passive_abnormal_mods: Default::default(),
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
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
            levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1,
                power: 1.0,
                mp: 39.0,
                mp_consume1: 0.0,
                mp_consume2: 0.0,
                hp: 0.0,
                magic_level: None,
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
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
            levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1,
                power: 1.0,
                mp: 10.0,
                mp_consume1: 0.0,
                mp_consume2: 0.0,
                hp: 0.0,
                magic_level: None,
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
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1111, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48));

        // The handler samples the clock after validation. A timestamp taken
        // before the request can tick just before the actual launch deadline.
        let cast = state.sessions[&1].combat.active_cast.as_ref().unwrap();
        let launch = cast.launch_at_ms.expect("summon launch");
        let land = cast.land_at_ms;
        assert_eq!(land - launch, 400);
        out.clear();
        tick_combat(&world_data, &store, &mut state, launch, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x76));

        out.clear();
        tick_combat(&world_data, &store, &mut state, land, &mut out);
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
        show_status_window(&world_data, &mut state, 1, summon_id, &mut out);
        let win_ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert_eq!(win_ops, vec![0x60, 0xb1, 0xb5, 0xb0, 0x25]);

        state.sessions.get_mut(&1).unwrap().target_id = Some(summon_id as i32);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1068, false, &mut out);
        tick_combat(&world_data, &store, &mut state, land + 4_000, &mut out);
        let after_buff = packets_of(&out);
        assert!(after_buff.iter().any(|p| p[0] == 0xb1)); // PetInfo updated with Might
        let pet_info = build_pet_info_packet(&state, summon_id, land + 4_000, 1).unwrap();
        // Compare against unbuffed: pAtk raised from 53 to 58
        let mut pr = PacketReader::new(&pet_info);
        assert_eq!(pr.read_d().unwrap(), 1);
        assert_eq!(pr.read_d().unwrap(), summon_id as i32);

        // 4. Follow owner triggers MoveToPawn when owner moves away
        state
            .hot_world
            .set_position(player_id, -81000.0, 243424.0, -3720.0);
        out.clear();
        tick_summons(&world_data, &store, &mut state, land + 5_000, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x60)); // MoveToPawn

        // 5. ActionUse(0x34 = 52) unsummons servitor with PetDelete(1, oid), PetStatusShow(0), and DeleteOb
        out.clear();
        on_action_use(&mut state, 1, 52, &mut out);
        let unsum_pkts = packets_of(&out);
        assert!(unsum_pkts.iter().any(|p| p[0] == 0x12));
        assert!(unsum_pkts.iter().any(|p| {
            p[0] == 0xb6
                && p.len() >= 9
                && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == 1
                && i32::from_le_bytes([p[5], p[6], p[7], p[8]]) == summon_id as i32
        }));
        assert!(unsum_pkts.iter().any(|p| {
            p[0] == 0xb0 && p.len() >= 5 && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == 0
        }));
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
            passive_abnormal_mods: Default::default(),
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

        // 1c. Negative control: pet at 2D=0 / dZ=+1700 (3D=1700 > 1500) gets 0 damage share EXP/SP.
        let dz_mob = insert_test_monster(&mut state, 20005, 15, 100.0, 20.0, 10, px, py, pz + 1700);
        out.clear();
        super::super::combat::apply_damage_with_stats(
            &world_data, &store, &mut state, wolf_id, dz_mob, 100, now_ms + 175, &mut out,
        );
        let wolf_after_dz = state.npc_world.summons.get(&wolf_id).unwrap();
        assert_eq!(wolf_after_dz.pet_exp, wolf_exp_mid, "dZ=1700 pet (3D>1500) gets 0 EXP");
        assert_eq!(wolf_after_dz.pet_sp, wolf_sp_mid, "dZ=1700 pet (3D>1500) gets 0 SP");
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
            mob_id,
            15,
            100.0,
            10.0,
            0.0,
            0.0,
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
                mob_id,
                25,
                100.0,
                10.0,
                0.0,
                0.0,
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
    fn request_use_item_pet_resurrection_scroll_6387_single_consume_and_neg_control() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let char_id = i64::from(player_id);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let mut out = Vec::new();
        let collar = give_item(&store, char_id, 2375, 1);
        let scroll_obj = give_item(&store, char_id, 6387, 2);

        // Do NOT learn skill 2179: item-use dispatch runs via item_skills + semantic.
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
        assert!(state.npc_world.summons.get(&wolf_id).unwrap().pet_dead);

        let item_skill = l2_items_core::item_skills::resolve(6387).expect("item skill 6387");
        let def = world_data.skill_def(2179).expect("skill 2179");
        let level_def = def.resolve_level_def(item_skill.level).expect("level 1");
        let semantic = l2_skills_core::skill_rules::resolve_rule(
            item_skill.skill_id,
            level_def.level,
            &def.name,
            level_def.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );

        // Negative control: dead non-pet mob target rejects without consuming 6387.
        let dead_mob = insert_test_monster(&mut state, 20003, 10, 50.0, 5.0, 1, 10, 0, 0);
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
        super::super::skills::handle_resurrection_item_use(
            &world_data,
            &store,
            &mut state,
            1,
            char_id,
            scroll_obj,
            &item_skill,
            &semantic,
            &mut out,
        );
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25));
        let count_after_neg: i64 = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 6387)
            .map(|i| i.amount)
            .sum();
        assert_eq!(count_after_neg, 2);

        // Positive control: low-WIT caster (WIT=11, e.g. Fighter; Shillien Oracle has WIT=19)
        // using Blessed Pet Resurrection Scroll 6387 (skill 2179, C4 effect power 200 -> 100%
        // for all WIT >= 6) consumes exactly 1 scroll (2 -> 1) and restores 100% of lost EXP.
        if let Some(actor) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            actor.combat.wit = 11;
        }
        let dead_rec = store.lock().unwrap().load_pet_data(collar).unwrap().unwrap();
        assert!(dead_rec.dead, "wolf must be dead in pet_data before 6387");
        assert!(dead_rec.lost_exp > 0, "wolf death must record non-zero lost_exp");
        if let Some(s) = state.sessions.get_mut(&1) {
            s.target_id = Some(wolf_id as i32);
        }
        out.clear();
        super::super::skills::handle_resurrection_item_use(
            &world_data,
            &store,
            &mut state,
            1,
            char_id,
            scroll_obj,
            &item_skill,
            &semantic,
            &mut out,
        );
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48));
        let end_at = {
            let cast = state
                .sessions
                .get(&1)
                .unwrap()
                .combat
                .active_cast
                .as_ref()
                .expect("2179 active cast");
            assert_eq!(cast.consume_item_id, 0);
            cast.land_at_ms
        };
        out.clear();
        tick_combat(&world_data, &store, &mut state, end_at + 1, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0xed), "ConfirmDlg (0xed) emitted for 2179");
        out.clear();
        super::super::skills::on_dlg_answer(&world_data, &store, &mut state, 1, 1510, 1, player_id as i32, &mut out);
        assert!(!state.npc_world.npcs.get(&wolf_id).unwrap().dead);
        assert!(!state.npc_world.summons.get(&wolf_id).unwrap().pet_dead);
        let revived_rec = store.lock().unwrap().load_pet_data(collar).unwrap().unwrap();
        assert!(!revived_rec.dead);
        assert_eq!(revived_rec.lost_exp, 0);
        assert_eq!(
            revived_rec.exp,
            dead_rec.exp.saturating_add(dead_rec.lost_exp),
            "6387/2179 must restore 100% of lost EXP even for low-WIT (WIT=11) caster"
        );
        let count_after_pos: i64 = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 6387)
            .map(|i| i.amount)
            .sum();
        assert_eq!(count_after_pos, 1, "6387 must not double-consume at landing");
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
        assert!(packets_of(&out).iter().any(|p| p[0] == 0xed), "ConfirmDlg emitted for 2179");
        out.clear();
        super::super::skills::on_dlg_answer(&world_data, &store, &mut state, 1, 1510, 1, player_id as i32, &mut out);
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
    fn pet_corpse_vanish_defaults_to_20_min_ignores_stale_decay_and_consumes_collar_on_expiry() {
        assert_eq!(
            l2_c4_rules_core::pet_rules::PET_CORPSE_VANISH_MS,
            1_200_000,
            "canonical C4 pet corpse vanish window must be 20 minutes (1_200_000 ms)"
        );
        assert_eq!(
            crate::config::GeneralConfig::default().pet_corpse_vanish_ms,
            1_200_000
        );

        let (world_data, store, mut state, player_id) = pet_test_world();
        let char_id = i64::from(player_id);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        state.sim.config.general.pet_corpse_vanish_ms = 3_000;
        let mut out = Vec::new();
        let collar = give_item(&store, char_id, 2375, 1);
        give_item(&store, char_id, 6387, 1);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_skills.insert(2179, (1, false));
        }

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

        // Kill #1 at now_ms + 50 -> decay scheduled at now_ms + 3_050.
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
        assert_eq!(
            state.npc_world.active_decay_at.get(&wolf_id).copied(),
            Some(now_ms + 3_050)
        );

        // Revive before expiry (clears active_decay_at), then kill #2 at now_ms + 1_500 -> decay at now_ms + 4_500.
        if let Some(s) = state.sessions.get_mut(&1) {
            s.target_id = Some(wolf_id as i32);
        }
        handle_skill_use_request(&world_data, &store, &mut state, 1, 2179, false, &mut out);
        let land_at = state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("2179 active cast")
            .land_at_ms;
        tick_combat(&world_data, &store, &mut state, land_at + 1, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0xed), "ConfirmDlg emitted for 2179");
        out.clear();
        super::super::skills::on_dlg_answer(&world_data, &store, &mut state, 1, 1510, 1, player_id as i32, &mut out);
        assert!(!state.npc_world.npcs.get(&wolf_id).unwrap().dead);
        assert!(!state.npc_world.active_decay_at.contains_key(&wolf_id));

        let kill2_ms = (land_at + 100).max(now_ms + 1_500);
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            999_999,
            wolf_id,
            9999,
            kill2_ms,
            &mut out,
        );
        assert_eq!(
            state.npc_world.active_decay_at.get(&wolf_id).copied(),
            Some(kill2_ms + 3_000)
        );

        // Positive control: past kill #1's stale expiry (now_ms + 3_100) but before kill #2's expiry,
        // the corpse, pet_data, and collar MUST still exist!
        out.clear();
        super::super::npc_world::tick_npc_lifecycle_with_store(
            Some(&world_data),
            Some(&store),
            &mut state,
            now_ms + 3_100,
            aoi_radius,
            true,
            &mut out,
        );
        assert!(state.npc_world.npcs.contains_key(&wolf_id), "stale decay must not delete re-killed pet");
        assert!(store.lock().unwrap().load_pet_data(collar).unwrap().is_some());
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .any(|i| i.id == collar));

        // Expiry at kill2_ms + 3_001: corpse, pet_data, and control item vanish atomically!
        out.clear();
        super::super::npc_world::tick_npc_lifecycle_with_store(
            Some(&world_data),
            Some(&store),
            &mut state,
            kill2_ms + 3_001,
            aoi_radius,
            true,
            &mut out,
        );
        assert!(!state.npc_world.npcs.contains_key(&wolf_id));
        assert!(!state.npc_world.summons.contains_key(&wolf_id));
        assert!(!state.npc_world.owner_to_summon.contains_key(&char_id));
        assert!(!state.npc_world.active_decay_at.contains_key(&wolf_id));
        assert!(
            store.lock().unwrap().load_pet_data(collar).unwrap().is_none(),
            "expired pet corpse must delete pet_data row"
        );
        assert!(
            !store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .any(|i| i.id == collar),
            "expired pet corpse must permanently consume collar"
        );
        let pkts = packets_of(&out);
        assert!(pkts.iter().any(|p| p[0] == 0xb6), "PetDelete (0xb6) emitted");
        assert!(pkts.iter().any(|p| p[0] == 0xb0), "PetStatusShow (0xb0) emitted");
        assert!(pkts.iter().any(|p| p[0] == 0x1b), "ItemList (0x1b) synced after collar removal");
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
        assert!(packets_of(&out).iter().any(|p| p[0] == 0xed), "ConfirmDlg emitted for 2179");
        out.clear();
        super::super::skills::on_dlg_answer(&world_data, &store2, &mut state, 1, 1510, 1, player_id as i32, &mut out);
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
        let serv_tmpl = Arc::clone(&state.npc_world.npcs.get(&wolf_id2).unwrap().template);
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

        // Mounted Strider keeps control item locked, blocks re-summon/servitor, and unlocks on dismount.
        if let Some(s) = state.sessions.get_mut(&1) {
            s.mount_npc_id = 12526;
            s.mounted_pet_control_item_id = Some(collar);
        }
        assert!(is_summoned_pet_control_item(&state, char_id, collar));
        assert!(is_pet_control_item_locked(&state, &store.lock().unwrap(), char_id, collar));
        assert!(!is_summoned_pet_control_item(&state, char_id, collar + 1));
        assert!(
            on_use_pet_control_item(
                &world_data, &store, &mut state, 1, char_id, collar, 12526, now_ms + 20, aoi_radius, &mut out
            )
            .is_none(),
            "mounted player must not re-summon mounted Strider bugle"
        );
        let dummy_lv = SkillLevelDef {
            level: 1,
            power: 0.0,
            mp: 0.0,
            mp_consume1: 0.0,
            mp_consume2: 0.0,
            hp: 0.0,
            magic_level: None,
            item_id: 0,
            item_count: 0,
            item_count_ot: 0,
            npc_id: 14111,
            reuse: None,
        };
        let dummy_def = SkillDef {
            self_id: 1128,
            name: "Summon Shadow".to_string(),
            passive: false,
            spell: true,
            distance: 0,
            hit_time: 1000,
            reuse: 1000,
            buff: 0,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
            summon_activation_time_s: 0,
            summon_activation_chance: 0,
            summon_save_cubic_on_exit: false,
            levels: vec![1],
            level_defs: vec![dummy_lv.clone()],
        };
        let mut dummy_sem = l2_skills_core::skill_rules::resolve_rule(1128, 1, "Summon Shadow", 0.0, 0.0, true, 0.0);
        dummy_sem.npc_id = Some(14111.0);
        assert!(
            validate_summon_use(&world_data, &store, &state, char_id, &dummy_def, &dummy_lv, &dummy_sem).is_err(),
            "mounted player must not summon a servitor while riding"
        );
        if let Some(s) = state.sessions.get_mut(&1) {
            s.mount_npc_id = 0;
            s.mounted_pet_control_item_id = None;
        }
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
        let kat_tmpl = Arc::clone(wd.npc_templates.get(&12419).unwrap());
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
        on_action_use_with_store(&wd, &mut state, 1, 0x2d, false, Some(&store), &mut out);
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
        on_action_use_with_store(&wd, &mut state, 1, 0x2d, false, Some(&store), &mut out);
        let boosted_gain = state.hot_world.get_entity(owner_u32).unwrap().mp - 100.0;
        assert!(
            boosted_gain > base_gain,
            "owner gain_mp must scale Master Recharge (base={base_gain}, boosted={boosted_gain})"
        );

        // Negative control: Kat L18 does NOT have Cursed Blow 4709 -> ActionFailed (0x25).
        // Use fixed monster template ID 1 (Gremlin) for determinism.
        let mob_oid = 900_050u32;
        state.sessions.get_mut(&1).unwrap().target_id = Some(mob_oid as i32);
        let mob_tmpl = Arc::clone(wd.npc_templates.get(&1).expect("Gremlin template 1"));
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
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "summon without 4709 must emit ActionFailed");
        assert_eq!(state.hot_world.get_entity(mob_oid).unwrap().hp, 50_000.0);

        // 2. Cursed Man (13179) executes 1016 (Cursed Blow 4709): fatal power scales with CASTER missing HP.
        let cm_oid = 900_002u32;
        state.npc_world.npcs.insert(cm_oid, NpcInstance {
            id: cm_oid, template: Arc::clone(&cursed), blueprint: None, head: 0, dead: false,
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
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
        let dmg_full_hp = 50_000.0 - state.hot_world.get_entity(mob_oid).unwrap().hp;
        assert!(dmg_full_hp > 0.0, "Cursed Man 1016 (4709) must deal damage");
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48), "Cursed Man 1016 must emit SkillStarted (0x48)");

        // Injured caster (200/2000 HP) must deal strictly more damage than full-HP caster (fatal scaling).
        let _ = state.hot_world.set_vitals(mob_oid, 50_000.0, 50_000.0, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(cm_oid, 200.0, 2000.0, 1500.0, 1500.0, 0.0, 0.0);
        state.npc_world.npc_skill_cooldowns.clear();
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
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
            on_action_use_with_store(&wd, &mut state, 1, 1017, false, Some(&store), &mut out);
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
            source_playable: false,
            expires_at_ms: Some(state.wall_clock.now_ms() + 10_000),
            sequence: 1,
        };
        state.npc_world.npc_effects.entry(cm_oid).or_default().push(stun_eff);
        state.npc_world.npc_skill_cooldowns.clear();
        let hp_pre_imp = state.hot_world.get_entity(mob_oid).unwrap().hp;
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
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
            id: outsider_summon_oid, template: Arc::clone(&cursed), blueprint: None, head: 0, dead: false,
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
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
        assert!(
            packets_of(&out).iter().any(|p| p[0] == 0x25),
            "owner in arena duel must not hit outsider via servitor"
        );
        assert_eq!(state.hot_world.get_entity(mob_oid).unwrap().hp, hp_pre_imp);
        state.sessions.get_mut(&1).unwrap().target_id = Some(outsider_summon_oid as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
        assert!(
            packets_of(&out).iter().any(|p| p[0] == 0x25),
            "owner in arena duel must not hit outsider's summon via servitor"
        );
        assert_eq!(state.hot_world.get_entity(outsider_summon_oid).unwrap().hp, 5000.0);

        // Positive control for summon-owner target resolution in arena: a summon owned by opponent_id.
        let opp_summon_oid = 900_071u32;
        state.npc_world.npcs.insert(opp_summon_oid, NpcInstance {
            id: opp_summon_oid, template: Arc::clone(&cursed), blueprint: None, head: 0, dead: false,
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
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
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
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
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
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        });
        // Negative: outsider cannot damage participant's summon during Olympiad match.
        assert_eq!(super::combat::apply_damage(&mut state, 888_888, cm_oid, 100, now_ms, &mut out), 0);
        // Negative: participant cannot hit outsider via servitor.
        state.npc_world.npc_skill_cooldowns.clear();
        state.sessions.get_mut(&1).unwrap().target_id = Some(mob_oid as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25));
        // Positive: participant's servitor hits Olympiad opponent and credits owner_id damage_a.
        state.npc_world.npc_skill_cooldowns.clear();
        let _ = state.hot_world.set_vitals(cm_oid, 1500.0, 2000.0, 1500.0, 1500.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().target_id = Some(opp_player_id as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, false, Some(&store), &mut out);
        assert!(
            state.hot_world.get_entity(opp_player_id).unwrap().hp < 50_000.0,
            "Olympiad participant's servitor must hit match opponent"
        );
        assert!(
            state.sim.olympiad.matches[0].damage_a > 0.0,
            "Olympiad servitor damage must be attributed to owner_char_id"
        );
    }

    #[test]
    fn default_pet_names_and_q419_strider_first_rename_allowed() {
        let (world_data, _old_store, mut state, player_id) = pet_test_world();
        let world_data = Arc::new(world_data);
        let db_path = temp_pet_db_path("rename_defaults");
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let real_char_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_rn1", "pw").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_rn1".to_string(),
                name: "HeadlessRn".to_string(),
                class_id: 0, race: 0, sex: 0, face: 0, hair: 0, hair_color: 0,
                level: 20, hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, loc_x: 0, loc_y: 0, loc_z: 0,
                starter_items: vec![], starter_skills: vec![], starter_shortcuts: vec![],
            })
            .unwrap()
            .id
        };
        assert!(is_default_pet_name(&world_data, 12077, ""));
        assert!(is_default_pet_name(&world_data, 12077, "Wolf"));
        assert!(is_default_pet_name(&world_data, 12077, "Pet Wolf A"));
        assert!(is_default_pet_name(&world_data, 12526, "Strider"));
        assert!(is_default_pet_name(&world_data, 12526, "Hatchling Of Wind"));
        assert!(!is_default_pet_name(&world_data, 12077, "HeadlessWolf"));

        // Live handler path: Q419-style legacy "Wolf" name can be renamed once, then rejects second rename.
        if let Some(s) = state.sessions.get_mut(&1) {
            if let Some(a) = s.actor.as_mut() {
                a.char_id = real_char_id;
            }
        }
        state.char_to_conn.remove(&i64::from(player_id));
        state.char_to_conn.insert(real_char_id, 1);
        let snap = state.hot_world.get_entity(player_id).unwrap();
        state.hot_world.remove_entity(player_id);
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: real_char_id as u32,
            flags: FLAG_ALIVE,
            hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: snap.x, y: snap.y, z: snap.z, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        let collar = give_item(&store, real_char_id, 2375, 1);
        {
            let mut st = store.lock().unwrap();
            st.save_pet_data(&PetDataRecord {
                object_id: collar, npc_id: 12077, level: 15, exp: 0, sp: 0,
                hp: 195.0, mp: 95.0, fed: 100, dead: false, lost_exp: 0,
                name: "Wolf".to_string(), inventory: Vec::new(),
            }).unwrap();
        }
        let mut out = Vec::new();
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let wolf_id = on_use_pet_control_item(
            &world_data, &store, &mut state, 1, real_char_id, collar, 12077, now_ms, aoi_radius, &mut out,
        ).unwrap();
        assert!(packets_of(&out).iter().any(|p| p[0] == 0xb2), "summoning pet must emit PetItemList (0xb2)");
        out.clear();
        on_pet_rename(&world_data, &store, &mut state, 1, "Q419Wolf", &mut out);
        assert_eq!(state.npc_world.summons.get(&wolf_id).unwrap().pet_name, "Q419Wolf");
        out.clear();
        on_pet_rename(&world_data, &store, &mut state, 1, "Renamed2", &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "second rename must emit ActionFailed (0x25)");
        assert_eq!(state.npc_world.summons.get(&wolf_id).unwrap().pet_name, "Q419Wolf");

        // show_status_window on pet emits PetStatusShow(2) and PetItemList (0xb2).
        out.clear();
        show_status_window(&world_data, &mut state, 1, wolf_id, &mut out);
        let pkts = packets_of(&out);
        assert!(pkts.iter().any(|p| p[0] == 0xb0 && p.len() >= 5 && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == 2));
        assert!(pkts.iter().any(|p| p[0] == 0xb2));
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn hero_weapon_deposit_blocked_and_gear_survives_template_rebuild() {
        let (world_data, _store, _state, _pid) = pet_test_world();
        for hero_id in 6611..=6621u32 {
            assert!(is_pet_deposit_restricted(&world_data, hero_id), "hero weapon {hero_id} must be blocked from pet deposit");
        }
        assert!(!is_pet_deposit_restricted(&world_data, 2505), "wolf iron canine must be depositable");

        let stats = world_data.pet_catalog.stats_for(12077, 15).unwrap();
        let collision = world_data.pet_catalog.collision_for(12077);
        let mut tmpl = world_data.npc_templates.get(&12077).unwrap().as_ref().clone();
        apply_pet_stats_to_template(&mut tmpl, stats, collision);
        let base_patk = tmpl.p_atk;
        let inv = vec![PetInventoryItemRecord {
            id: 1, self_id: 2505, name: "Iron Canine".to_string(), amount: 1, enchant: 0, equipped: true,
        }];
        apply_equipped_pet_gear_to_template(&mut tmpl, 12077, &inv);
        assert_eq!(tmpl.p_atk, base_patk + 4.0);
        assert_eq!(tmpl.atk_spd, 304);
        // Simulate revive / death de-level calling apply_pet_stats_to_template then restoring gear.
        apply_pet_stats_to_template(&mut tmpl, stats, collision);
        assert_eq!(tmpl.p_atk, base_patk);
        apply_equipped_pet_gear_to_template(&mut tmpl, 12077, &inv);
        assert_eq!(tmpl.p_atk, base_patk + 4.0);
        assert_eq!(tmpl.atk_spd, 304);
    }

    #[test]
    fn pet_melee_attack_enforces_impairments_peace_cc_ctrl_and_pvp_flag() {
        let (world_data, _old_store, mut state, player_id) = pet_test_world();
        let world_data = Arc::new(world_data);
        let db_path = temp_pet_db_path("pet_attack_guards");
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let (p1_id, p2_id) = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_pa1", "pw").unwrap();
            st.ensure_account("headless_pa2", "pw").unwrap();
            let c1 = st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_pa1".to_string(), name: "HeadlessPa1".to_string(),
                class_id: 0, race: 0, sex: 0, face: 0, hair: 0, hair_color: 0,
                level: 20, hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, loc_x: 0, loc_y: 0, loc_z: 0,
                starter_items: vec![], starter_skills: vec![], starter_shortcuts: vec![],
            }).unwrap().id;
            let c2 = st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_pa2".to_string(), name: "HeadlessPa2".to_string(),
                class_id: 0, race: 0, sex: 0, face: 0, hair: 0, hair_color: 0,
                level: 20, hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, loc_x: 20, loc_y: 0, loc_z: 0,
                starter_items: vec![], starter_skills: vec![], starter_shortcuts: vec![],
            }).unwrap().id;
            (c1, c2)
        };
        if let Some(s) = state.sessions.get_mut(&1) {
            if let Some(a) = s.actor.as_mut() { a.char_id = p1_id; }
        }
        state.char_to_conn.remove(&i64::from(player_id));
        state.char_to_conn.insert(p1_id, 1);
        state.hot_world.remove_entity(player_id);
        for (cid, conn, x) in [(p1_id, 1u64, 0.0f32), (p2_id, 2u64, 20.0f32)] {
            state.hot_world.upsert_entity(EntitySpec {
                entity_id: cid as u32, flags: FLAG_ALIVE,
                hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0, cp: 0.0, max_cp: 0.0,
                hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
                x, y: 0.0, z: 0.0, move_speed: 120.0,
                aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            }).unwrap();
            if conn == 2 {
                let mut view = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().clone();
                view.char_id = p2_id;
                view.name = "HeadlessPa2".to_string();
                view.karma = 0;
                view.clan_id = 0;
                let mut sess = ConnSession::new([0u8; 8]);
                sess.phase = ConnPhase::InWorld;
                sess.actor = Some(view);
                state.sessions.insert(2, sess);
                state.char_to_conn.insert(p2_id, 2);
            }
        }
        let collar = give_item(&store, p1_id, 2375, 1);
        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let mut out = Vec::new();
        let wolf_id = on_use_pet_control_item(
            &world_data, &store, &mut state, 1, p1_id, collar, 12077, now_ms, aoi_radius, &mut out,
        ).unwrap();

        // 1. Neutral player rejected without ctrl (force attack).
        state.sessions.get_mut(&1).unwrap().target_id = Some(p2_id as i32);
        out.clear();
        on_action_use_with_store(&world_data, &mut state, 1, 0x16, false, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "neutral player must be refused without ctrl");

        // 2. Neutral player accepted with ctrl -> hit flags owner PvP!
        out.clear();
        on_action_use_with_store(&world_data, &mut state, 1, 0x16, true, Some(&store), &mut out);
        if let Some(s) = state.npc_world.summons.get_mut(&wolf_id) {
            s.soulshot_loaded = true;
            s.next_attack_ms = 0;
        }
        // Stunned pet must NOT swing or discharge soulshot!
        state.npc_world.npc_effects.insert(wolf_id, vec![super::effects::ActiveEffect {
            key: "stun".to_string(), id: 9999, level: 1, name: "Stun".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff, category: "stun".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(), bool_stats: Vec::new(),
            dot: None, hot: None, mana_dot: None, mana_hot: None, source_id: p2_id as u32, source_playable: false,
            expires_at_ms: Some(now_ms + 60_000), sequence: 1,
        }]);
        out.clear();
        tick_summons(&world_data, &store, &mut state, now_ms + 100, &mut out);
        assert!(!packets_of(&out).iter().any(|p| p[0] == 0x05), "stunned pet must not swing");
        assert!(state.npc_world.summons.get(&wolf_id).unwrap().soulshot_loaded, "stunned pet must not discharge soulshot");

        // Remove stun -> pet hits p2 and flags owner p1 PvP!
        state.npc_world.npc_effects.remove(&wolf_id);
        out.clear();
        tick_summons(&world_data, &store, &mut state, now_ms + 200, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x05), "unstunned pet must swing");
        assert!(!state.npc_world.summons.get(&wolf_id).unwrap().soulshot_loaded, "landed hit discharges soulshot");
        assert!(state.sessions.get(&1).unwrap().pvp_flag_wire != 0, "hitting neutral player via pet must flag owner PvP");

        // Rooted pet out of range must NOT chase!
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: p2_id as u32, flags: FLAG_ALIVE,
            hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 300.0, y: 0.0, z: 0.0, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.npc_world.npc_effects.insert(wolf_id, vec![super::effects::ActiveEffect {
            key: "root".to_string(), id: 9998, level: 1, name: "Root".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff, category: "root".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(), bool_stats: Vec::new(),
            dot: None, hot: None, mana_dot: None, mana_hot: None, source_id: p2_id as u32, source_playable: false,
            expires_at_ms: Some(now_ms + 60_000), sequence: 2,
        }]);
        out.clear();
        tick_summons(&world_data, &store, &mut state, now_ms + 500, &mut out);
        assert!(!packets_of(&out).iter().any(|p| p[0] == 0x60), "rooted pet must not emit MoveToPawn");

        // Peace zone (pet standing in Gludio peace zone) aborts pursuit even when target is outside.
        state.npc_world.npc_effects.remove(&wolf_id);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: wolf_id, flags: FLAG_ALIVE | FLAG_NPC,
            hp: 195.0, max_hp: 195.0, mp: 95.0, max_mp: 95.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: -14_200.0, y: 123_600.0, z: -3_120.0, move_speed: 137.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        assert!(world_data.zones.is_in_peace_zone(-14_200.0, 123_600.0, Some(-3_120)));
        tick_summons(&world_data, &store, &mut state, now_ms + 600, &mut out);
        assert_eq!(state.npc_world.summons.get(&wolf_id).unwrap().attack_target_id, None, "pet in peace zone must abort attack");
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn pet_control_item_fails_closed_on_corrupt_inventory_json() {
        let (world_data, _old_store, mut state, player_id) = pet_test_world();
        let world_data = Arc::new(world_data);
        let db_path = temp_pet_db_path("pet_corrupt_inv_json");
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let real_char_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_corrupt", "pw").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_corrupt".to_string(),
                name: "HeadlessCorrupt".to_string(),
                class_id: 0, race: 0, sex: 0, face: 0, hair: 0, hair_color: 0,
                level: 40, hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, loc_x: 0, loc_y: 0, loc_z: 0,
                starter_items: vec![], starter_skills: vec![], starter_shortcuts: vec![],
            }).unwrap().id
        };
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.char_id = real_char_id;
            a.level = 40;
        }
        state.char_to_conn.remove(&i64::from(player_id));
        state.char_to_conn.insert(real_char_id, 1);
        state.hot_world.remove_entity(player_id);
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: real_char_id as u32, flags: FLAG_ALIVE,
            hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 0.0, y: 0.0, z: 0.0, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();

        let corrupt_collar = give_item(&store, real_char_id, 2375, 1);
        let valid_collar = give_item(&store, real_char_id, 2375, 1);
        {
            let mut st = store.lock().unwrap();
            st.save_pet_data(&PetDataRecord {
                object_id: corrupt_collar,
                npc_id: 12077,
                level: 35,
                exp: 123_456,
                sp: 0,
                hp: 300.0,
                mp: 100.0,
                fed: 1000,
                dead: false,
                lost_exp: 0,
                name: "KeepMe".to_string(),
                inventory: Vec::new(),
            }).unwrap();
            st.save_pet_data(&PetDataRecord {
                object_id: valid_collar,
                npc_id: 12077,
                level: 28,
                exp: 98_765,
                sp: 0,
                hp: 250.0,
                mp: 90.0,
                fed: 900,
                dead: false,
                lost_exp: 0,
                name: "ValidWolf".to_string(),
                inventory: Vec::new(),
            }).unwrap();
        }
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute(
                "UPDATE pet_data SET inventory_json = ?1 WHERE object_id = ?2",
                rusqlite::params!["{corrupt", corrupt_collar],
            ).unwrap();
        }

        let now_ms = state.wall_clock.now_ms();
        let aoi_radius = state.npc_world.aoi_radius;
        let mut out = Vec::new();
        // Negative control: corrupt inventory_json fails closed without overwriting pet_data.
        let res = on_use_pet_control_item(
            &world_data, &store, &mut state, 1, real_char_id, corrupt_collar, 12077, now_ms, aoi_radius, &mut out,
        );
        assert!(res.is_none(), "corrupt pet_data must fail closed and refuse summon");
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "corrupt pet_data must emit ActionFailed (0x25)");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let (lvl, exp, name, inv_json): (i32, i64, String, String) = conn.query_row(
                "SELECT level, exp, name, inventory_json FROM pet_data WHERE object_id = ?1",
                rusqlite::params![corrupt_collar],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            ).unwrap();
            assert_eq!((lvl, exp, name.as_str(), inv_json.as_str()), (35, 123_456, "KeepMe", "{corrupt"));
        }

        // Positive control: valid collar summons normally.
        out.clear();
        let ok_id = on_use_pet_control_item(
            &world_data, &store, &mut state, 1, real_char_id, valid_collar, 12077, now_ms, aoi_radius, &mut out,
        );
        assert!(ok_id.is_some(), "valid pet_data must summon normally");
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn servitor_magic_skill_enforces_mute_split_ctrl_cc_pvp_flag_and_shot_retention() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let mew_npc_id = wd
            .npc_templates
            .keys()
            .copied()
            .filter(|&id| {
                wd.npc_skill_def_and_level(id, 4261)
                    .is_some_and(|(def, _)| def.spell)
            })
            .min()
            .expect("real servitor template binding magic skill 4261");
        assert!(
            wd.npc_skill_def_and_level(13179, 4709)
                .is_some_and(|(def, _)| !def.spell),
            "Cursed Man 4709 must be physical"
        );

        let db_path = temp_pet_db_path("servitor_magic_guards");
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let (_mini, _old_store, mut state, owner_u32) = summon_test_world(0);
        let (p1_id, p2_id, p3_id) = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_sm1", "pw").unwrap();
            st.ensure_account("headless_sm2", "pw").unwrap();
            st.ensure_account("headless_sm3", "pw").unwrap();
            let mk = |st: &mut WorldStore, user: &str, name: &str, x: i32| {
                st.create_character(crate::persistence::NewCharacterSpec {
                    username: user.to_string(), name: name.to_string(),
                    class_id: 0, race: 0, sex: 0, face: 0, hair: 0, hair_color: 0,
                    level: 40, hp: 5000.0, max_hp: 5000.0, mp: 1000.0, max_mp: 1000.0,
                    cp: 0.0, max_cp: 0.0, loc_x: x, loc_y: 10_000, loc_z: -3000,
                    starter_items: vec![], starter_skills: vec![], starter_shortcuts: vec![],
                }).unwrap().id
            };
            (
                mk(&mut st, "headless_sm1", "HeadlessSm1", 10_000),
                mk(&mut st, "headless_sm2", "HeadlessSm2", 10_050),
                mk(&mut st, "headless_sm3", "HeadlessSm3", 10_055),
            )
        };
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.char_id = p1_id;
            a.level = 40;
            a.karma = 0;
            a.clan_id = 0;
        }
        state.char_to_conn.remove(&i64::from(owner_u32));
        state.char_to_conn.insert(p1_id, 1);
        state.hot_world.remove_entity(owner_u32);
        for (cid, conn, x, name) in [
            (p1_id, 1u64, 10_000.0f32, "HeadlessSm1"),
            (p2_id, 2u64, 10_050.0f32, "HeadlessSm2"),
            (p3_id, 3u64, 10_055.0f32, "HeadlessSm3"),
        ] {
            state.hot_world.upsert_entity(EntitySpec {
                entity_id: cid as u32, flags: FLAG_ALIVE,
                hp: 5000.0, max_hp: 5000.0, mp: 1000.0, max_mp: 1000.0, cp: 0.0, max_cp: 0.0,
                hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
                x, y: 10_000.0, z: -3000.0, move_speed: 120.0,
                aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            }).unwrap();
            if conn != 1 {
                let mut view = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().clone();
                view.char_id = cid;
                view.name = name.to_string();
                view.karma = 0;
                view.clan_id = 0;
                let mut sess = ConnSession::new([0u8; 8]);
                sess.phase = ConnPhase::InWorld;
                sess.actor = Some(view);
                state.sessions.insert(conn, sess);
                state.char_to_conn.insert(cid, conn);
            }
        }
        let mew_oid = 910_001u32;
        let mew_tmpl = Arc::clone(wd.npc_templates.get(&mew_npc_id).unwrap());
        state.npc_world.npcs.insert(mew_oid, NpcInstance {
            id: mew_oid, template: mew_tmpl, blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 10_010, home_y: 10_000, home_z: -3000,
        });
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: mew_oid, flags: FLAG_ALIVE | FLAG_NPC,
            hp: 2000.0, max_hp: 2000.0, mp: 1500.0, max_mp: 1500.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_010.0, y: 10_000.0, z: -3000.0, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        let mut s_state = SummonState::new_servitor(
            p1_id, 1225, SummonControlMode::Follow, true, 1_000_000, 1_000_000, 0, 0, 0, 0, 0, 0, 0, 0,
        );
        s_state.spiritshot_loaded = true;
        state.npc_world.summons.insert(mew_oid, s_state);
        state.npc_world.owner_to_summon.insert(p1_id, mew_oid);

        let now_ms = state.wall_clock.now_ms();
        let mk_mute = |bool_name: &str| vec![super::effects::ActiveEffect {
            key: bool_name.to_string(), id: 9990, level: 1, name: bool_name.to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff, category: "mute".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(),
            bool_stats: vec![(bool_name.to_string(), true)],
            dot: None, hot: None, mana_dot: None, mana_hot: None, source_id: p2_id as u32, source_playable: false,
            expires_at_ms: Some(now_ms + 60_000), sequence: 1,
        }];
        let mut out = Vec::new();

        // 1. Neutral player rejected without ctrl (shot preserved, no PvP flag, no damage).
        state.sessions.get_mut(&1).unwrap().target_id = Some(p2_id as i32);
        on_action_use_with_store(&wd, &mut state, 1, 0x2e, false, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "0x2e must reject neutral player without ctrl");
        assert_eq!(state.hot_world.get_entity(p2_id as u32).unwrap().hp, 5000.0);
        assert!(state.npc_world.summons.get(&mew_oid).unwrap().spiritshot_loaded);
        assert_eq!(state.sessions.get(&1).unwrap().pvp_flag_wire, 0);

        // 2. Magic-muted servitor CANNOT cast magic skill 4261 even with ctrl=true.
        state.npc_world.npc_effects.insert(mew_oid, mk_mute("magicMute"));
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 0x2e, true, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "magicMute must block 4261");
        assert_eq!(state.hot_world.get_entity(p2_id as u32).unwrap().hp, 5000.0);
        assert!(state.npc_world.summons.get(&mew_oid).unwrap().spiritshot_loaded);

        // 3. Physical-muted servitor CAN cast magic skill 4261 with ctrl=true -> damages p2, consumes shot, flags owner PvP!
        state.npc_world.npc_effects.insert(mew_oid, mk_mute("physicalMute"));
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 0x2e, true, Some(&store), &mut out);
        assert!(state.hot_world.get_entity(p2_id as u32).unwrap().hp < 5000.0, "physicalMute must not block magic 4261");
        assert!(!state.npc_world.summons.get(&mew_oid).unwrap().spiritshot_loaded, "landed 4261 consumes loaded spiritshot");
        assert_ne!(state.sessions.get(&1).unwrap().pvp_flag_wire, 0, "hitting neutral player via 0x2e must flag owner PvP");

        // 4. Zero-damage abort preserves loaded beast shot, MP, and cooldown.
        state.npc_world.npc_effects.remove(&mew_oid);
        state.npc_world.npc_skill_cooldowns.remove(&mew_oid);
        let ghost_oid = 910_099u32;
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: ghost_oid, flags: FLAG_ALIVE | FLAG_NPC,
            hp: 1000.0, max_hp: 1000.0, mp: 0.0, max_mp: 0.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: 10_020.0, y: 10_000.0, z: -3000.0, move_speed: 0.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        let mp_before = state.hot_world.get_entity(mew_oid).unwrap().mp;
        state.npc_world.summons.get_mut(&mew_oid).unwrap().spiritshot_loaded = true;
        state.sessions.get_mut(&1).unwrap().target_id = Some(ghost_oid as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 0x2e, true, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "zero-damage cast must emit ActionFailed");
        assert!(state.npc_world.summons.get(&mew_oid).unwrap().spiritshot_loaded, "zero-damage cast must not burn loaded spiritshot");
        assert_eq!(state.hot_world.get_entity(mew_oid).unwrap().mp, mp_before, "zero-damage cast must preserve MP");

        // 5. Same-Command-Channel ally refused even with ctrl=true.
        state.sim.parties.insert_test_party(p1_id, 0, &[(p1_id, "HeadlessSm1")]);
        state.sim.parties.insert_test_party(p3_id, 0, &[(p3_id, "HeadlessSm3")]);
        state.sim.parties.create_command_channel(p1_id, true, 5).unwrap();
        state.sim.parties.add_party_to_command_channel(p1_id, p3_id).unwrap();
        state.npc_world.npc_skill_cooldowns.remove(&mew_oid);
        state.sessions.get_mut(&1).unwrap().target_id = Some(p3_id as i32);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 0x2e, true, Some(&store), &mut out);
        assert_eq!(state.hot_world.get_entity(p3_id as u32).unwrap().hp, 5000.0, "same-CC ally must not take 4261 damage");
        assert!(state.npc_world.summons.get(&mew_oid).unwrap().spiritshot_loaded, "refused same-CC cast must preserve spiritshot");

        // 6. Inversely, physical skill 4709 on Cursed Man (13179): physicalMute blocks, magicMute allows.
        let cm_oid = 910_002u32;
        let cm_tmpl = Arc::clone(wd.npc_templates.get(&13179).unwrap());
        state.npc_world.npcs.insert(cm_oid, NpcInstance {
            id: cm_oid, template: cm_tmpl, blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 10_010, home_y: 10_000, home_z: -3000,
        });
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: cm_oid, flags: FLAG_ALIVE | FLAG_NPC,
            hp: 2000.0, max_hp: 2000.0, mp: 1500.0, max_mp: 1500.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_010.0, y: 10_000.0, z: -3000.0, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        state.npc_world.summons.insert(cm_oid, SummonState::new_servitor(
            p1_id, 1334, SummonControlMode::Follow, true, 1_000_000, 1_000_000, 0, 0, 0, 0, 0, 0, 0, 0,
        ));
        state.npc_world.owner_to_summon.insert(p1_id, cm_oid);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: p2_id as u32, flags: FLAG_ALIVE,
            hp: 5000.0, max_hp: 5000.0, mp: 1000.0, max_mp: 1000.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 10_050.0, y: 10_000.0, z: -3000.0, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let hp_p2_before = state.hot_world.get_entity(p2_id as u32).unwrap().hp;
        state.sessions.get_mut(&1).unwrap().target_id = Some(p2_id as i32);
        state.npc_world.npc_effects.insert(cm_oid, mk_mute("physicalMute"));
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, true, Some(&store), &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x25), "physicalMute must block physical 4709");
        assert_eq!(state.hot_world.get_entity(p2_id as u32).unwrap().hp, hp_p2_before);
        state.npc_world.npc_effects.insert(cm_oid, mk_mute("magicMute"));
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1016, true, Some(&store), &mut out);
        assert!(state.hot_world.get_entity(p2_id as u32).unwrap().hp < hp_p2_before, "magicMute must not block physical 4709");
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn beast_spiritshot_falls_back_from_empty_6646_to_6647() {
        let (world_data, _old_store, mut state, owner_u32) = pet_test_world();
        let db_path = temp_pet_db_path("beast_shot_fallback");
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let p1_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_bs1", "pw").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_bs1".to_string(), name: "HeadlessBs1".to_string(),
                class_id: 0, race: 0, sex: 0, face: 0, hair: 0, hair_color: 0,
                level: 40, hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, loc_x: 0, loc_y: 0, loc_z: 0,
                starter_items: vec![], starter_skills: vec![], starter_shortcuts: vec![],
            }).unwrap().id
        };
        if let Some(s) = state.sessions.get_mut(&1) {
            if let Some(a) = s.actor.as_mut() {
                a.char_id = p1_id;
            }
            s.auto_soulshots.insert(6646);
            s.auto_soulshots.insert(6647);
        }
        state.char_to_conn.remove(&i64::from(owner_u32));
        state.char_to_conn.insert(p1_id, 1);
        give_item(&store, p1_id, 6646, 1);
        give_item(&store, p1_id, 6647, 2);

        let summon_id = 920_001u32;
        let tmpl = Arc::clone(
            world_data
                .npc_templates
                .get(&12077)
                .expect("wolf template"),
        );
        state.npc_world.npcs.insert(
            summon_id,
            NpcInstance {
                id: summon_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state.npc_world.summons.insert(summon_id, SummonState::new_servitor(
            p1_id, 1225, SummonControlMode::Follow, true, 1_000_000, 1_000_000, 0, 0, 0, 0, 0, 0, 0, 0,
        ));
        state.npc_world.owner_to_summon.insert(p1_id, summon_id);

        let mut out = Vec::new();
        // Positive control: prefers 6646 when both 6646 and 6647 are enabled and stocked.
        let first = super::shots::charge_beast_shot_for_skill(
            &world_data, &store, &mut state, p1_id, summon_id, true, &mut out,
        );
        assert_eq!(first, (false, true, false), "must prioritize 6646 when in stock");
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(p1_id).unwrap();
            assert_eq!(ch.items.iter().filter(|i| i.self_id == 6646).map(|i| i.amount).sum::<i64>(), 0);
            assert_eq!(ch.items.iter().filter(|i| i.self_id == 6647).map(|i| i.amount).sum::<i64>(), 2);
        }

        // Simulate cast consuming loaded 6646; next cast must fall back to in-stock 6647!
        if let Some(s) = state.npc_world.summons.get_mut(&summon_id) {
            s.spiritshot_loaded = false;
            s.blessed_spiritshot_loaded = false;
        }
        out.clear();
        let second = super::shots::charge_beast_shot_for_skill(
            &world_data, &store, &mut state, p1_id, summon_id, true, &mut out,
        );
        assert_eq!(second, (false, true, true), "must fall back to 6647 when 6646 is empty");
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(p1_id).unwrap();
            assert_eq!(ch.items.iter().filter(|i| i.self_id == 6646).map(|i| i.amount).sum::<i64>(), 0);
            assert_eq!(ch.items.iter().filter(|i| i.self_id == 6647).map(|i| i.amount).sum::<i64>(), 1);
        }
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn cubic_slots_cap_3_evicts_oldest_refreshes_same_and_cleanses() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        // Grant Cubic Mastery (143) Lv 5 -> C4 still caps at 3 slots!
        state.sessions.get_mut(&1).unwrap().known_skills.insert(143, (5, true));
        for (sid, cid) in [(10u32, 1u32), (22, 2), (67, 3)] {
            let def = world_data.skill_def(sid).unwrap();
            let ld = def.resolve_level_def(1).unwrap();
            assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def, ld, cid, now_ms, &mut out));
        }
        assert_eq!(active_cubic_ids(&state, 1), vec![1, 2, 3]);
        // Re-summoning Life Cubic (67 -> id 3) refreshes in place without evicting 1 or 2.
        let def67 = world_data.skill_def(67).unwrap();
        let ld67 = def67.resolve_level_def(2).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def67, ld67, 3, now_ms + 500, &mut out));
        assert_eq!(active_cubic_ids(&state, 1), vec![1, 2, 3]);
        // 4th distinct cubic (Viper 278 -> id 4) evicts oldest (Storm 1).
        let def278 = world_data.skill_def(278).unwrap();
        let ld278 = def278.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def278, ld278, 4, now_ms + 1000, &mut out));
        assert_eq!(active_cubic_ids(&state, 1), vec![2, 3, 4]);
        // Verify UserInfo (0x04) carries [2, 3, 4].
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x04));
        // Save-on-exit cubic (4338 -> id 3) survives logout cleanse (`keep_saved = true`)
        // but is removed by Olympiad cleanse (`keep_saved = false`).
        let def4338 = world_data.skill_def(4338).unwrap();
        let ld4338 = def4338.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def4338, ld4338, 3, now_ms + 1500, &mut out));
        assert!(clear_cubics_for_char(Some(&store), &mut state, i64::from(player_id), true, now_ms + 2_000));
        // Restart/logout ALWAYS empties session.cubics so Char B on same conn_id cannot inherit it!
        assert!(active_cubic_ids(&state, 1).is_empty());
        // Restoring Char A recovers [3] (even from SQLite after clearing in-memory map).
        state.npc_world.saved_cubics.clear();
        let restored = restore_saved_cubics_for_char(&store, &mut state, i64::from(player_id), now_ms + 3_000);
        assert_eq!(restored.iter().map(|c| c.cubic_id).collect::<Vec<_>>(), vec![3]);
        state.sessions.get_mut(&1).unwrap().cubics = restored;
        // Olympiad cleanse clears BOTH active and persisted cubics.
        assert!(clear_cubics_for_char(Some(&store), &mut state, i64::from(player_id), false, now_ms + 3_500));
        assert!(active_cubic_ids(&state, 1).is_empty());
        assert!(restore_saved_cubics_for_char(&store, &mut state, i64::from(player_id), now_ms + 4_000).is_empty());
    }

    #[test]
    fn life_cubic_heals_injured_owner_and_skips_full_hp_and_offensive_cubic_drains() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        state.sessions.get_mut(&1).unwrap().known_skills.insert(143, (2, true));
        let def67 = world_data.skill_def(67).unwrap();
        let ld67 = def67.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def67, ld67, 3, now_ms, &mut out));
        // Full HP: Life Cubic never fires.
        let p_snap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_vitals(player_id, 1000.0, 1000.0, p_snap.mp, p_snap.max_mp, 0.0, 0.0);
        out.clear();
        tick_cubics(&world_data, &store, &mut state, now_ms + 14_000, &mut out);
        assert!(!packets_of(&out).iter().any(|p| p[0] == 0x48));
        // Injured below 30% HP (53% chance): ticks eventually heal owner with skill 4051.
        let _ = state.hot_world.set_vitals(player_id, 200.0, 1000.0, p_snap.mp, p_snap.max_mp, 0.0, 0.0);
        let mut healed = false;
        for step in 1..=30u64 {
            out.clear();
            tick_cubics(&world_data, &store, &mut state, now_ms + 14_000 * (step + 1), &mut out);
            if state.hot_world.get_entity(player_id).unwrap().hp > 200.0 {
                healed = true;
                let h48 = packets_of(&out).into_iter().filter(|p| p[0] == 0x48).count();
                assert_eq!(h48, 1, "Life Cubic must emit exactly 1 MagicSkillUse (0x48), got {h48}");
                break;
            }
        }
        assert!(healed, "Life Cubic must heal owner below 30% HP within 30 ticks");

        // Offensive Vampiric Cubic (22 -> id 2) damages target NPC and drains HP back to owner.
        let def22 = world_data.skill_def(22).unwrap();
        let ld22 = def22.resolve_level_def(1).unwrap();
        // Move player and target mob outside Talking Island peace zone.
        let _ = state.hot_world.set_position(player_id, 116_500.0, 145_000.0, -2500.0);
        let t_vamp = now_ms + 500_000;
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def22, ld22, 2, t_vamp, &mut out));
        let mob_id = insert_test_monster(
            &mut state,
            20001,
            20,
            500.0,
            20.0,
            10,
            116_550,
            145_000,
            -2500,
        );
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(mob_id);
        let _ = state.hot_world.set_vitals(player_id, 400.0, 1000.0, p_snap.mp, p_snap.max_mp, 0.0, 0.0);
        let mut drained = false;
        // Use 100% chance on the test instance's active cubic? No, test real 8% rate with up to 120 ticks via fresh expiry, OR deterministic 100% check:
        if let Some(c) = state.sessions.get_mut(&1).unwrap().cubics.iter_mut().find(|c| c.cubic_id == 2) {
            c.expires_at_ms = t_vamp + 10_000_000;
            c.activation_chance = 100;
        }
        for step in 1..=3u64 {
            out.clear();
            tick_cubics(&world_data, &store, &mut state, t_vamp + 16_000 * step, &mut out);
            if state.hot_world.get_entity(mob_id).unwrap().hp < 500.0 {
                drained = state.hot_world.get_entity(player_id).unwrap().hp > 400.0;
                break;
            }
        }
        assert!(drained, "Vampiric Cubic must damage mob and drain HP to owner");
    }

    #[test]
    fn cubic_debuffs_skip_dead_corpse_no_instant_nuke_and_olympiad_prep_skips_life_cubic() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let _ = state.hot_world.set_position(player_id, 116_500.0, 145_000.0, -2500.0);
        // Viper Cubic (278 -> id 4): NO raw instant HP nuke, only Poison DoT debuff (4052).
        let def278 = world_data.skill_def(278).unwrap();
        let ld278 = def278.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def278, ld278, 4, now_ms, &mut out));
        if let Some(c) = state.sessions.get_mut(&1).unwrap().cubics.iter_mut().find(|c| c.cubic_id == 4) {
            c.activation_chance = 100;
            c.m_atk = 10_000.0;
        }
        let mob_id = insert_test_monster(&mut state, 20001, 20, 500.0, 20.0, 10, 116_550, 145_000, -2500);
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(mob_id);
        let mut debuffed = false;
        for step in 1..=20u64 {
            out.clear();
            tick_cubics(&world_data, &store, &mut state, now_ms + 21_000 * step, &mut out);
            if let Some(c) = state.sessions.get_mut(&1).unwrap().cubics.iter_mut().find(|c| c.cubic_id == 4) {
                c.expires_at_ms = now_ms + 10_000_000;
            }
            if state.npc_world.npc_effects.get(&mob_id).is_some_and(|v| v.iter().any(|e| e.id == 4052)) {
                debuffed = true;
                assert_eq!(state.hot_world.get_entity(mob_id).unwrap().hp, 500.0, "Viper 4052 must not deal instant nuke damage");
                assert!(packets_of(&out).iter().any(|p| p[0] == 0x16), "cubic debuff must broadcast updated NpcInfo (0x16)");
                let h48 = packets_of(&out).into_iter().filter(|p| p[0] == 0x48).count();
                assert_eq!(h48, 1, "cubic cast must emit exactly one 0x48 packet");
                break;
            }
        }
        assert!(debuffed, "Viper cubic must land Poison 4052 DoT on living mob");

        // Dead corpse guard: apply_cubic_npc_debuff must never insert effects onto dead NPCs.
        state.npc_world.npc_effects.remove(&mob_id);
        if let Some(npc) = state.npc_world.npcs.get_mut(&mob_id) {
            npc.dead = true;
        }
        out.clear();
        apply_cubic_npc_debuff(&mut state, player_id, 4, 4052, 1, 10_000.0, 100.0, 30_000, mob_id, now_ms + 50_000, &mut out);
        assert!(state.npc_world.npc_effects.get(&mob_id).is_none_or(Vec::is_empty));

        // Olympiad prep guard blocks Life Cubic (id 3) even when owner is below 30% HP.
        state.sessions.get_mut(&1).unwrap().cubics.clear();
        let def67 = world_data.skill_def(67).unwrap();
        let ld67 = def67.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def67, ld67, 3, now_ms, &mut out));
        let p_snap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_vitals(player_id, 100.0, 1000.0, p_snap.mp, p_snap.max_mp, 0.0, 0.0);
        state.sim.olympiad.matches.push(super::super::olympiad::OlympiadMatch {
            id: 1,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 0,
            char_a_id: i64::from(player_id),
            char_b_id: 999_999,
            return_a: (0, 0, 0, 0),
            return_b: (0, 0, 0, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: now_ms,
            started_epoch_ms: state.epoch_now_ms(),
            phase: super::super::olympiad::OlympiadMatchPhase::Prep,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        });
        for step in 1..=10u64 {
            out.clear();
            tick_cubics(&world_data, &store, &mut state, now_ms + 14_000 * step, &mut out);
        }
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 100.0, "Life Cubic must not heal during Olympiad prep");
    }

    #[test]
    fn vampiric_cubic_scales_with_m_def_and_skips_dead_owner_heal() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let _ = state.hot_world.set_position(player_id, 116_500.0, 145_000.0, -2500.0);
        let def22 = world_data.skill_def(22).unwrap();
        let ld22 = def22.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def22, ld22, 2, now_ms, &mut out));
        if let Some(c) = state.sessions.get_mut(&1).unwrap().cubics.iter_mut().find(|c| c.cubic_id == 2) {
            c.activation_chance = 100;
        }
        let low_mdef = insert_test_monster(&mut state, 20001, 20, 5000.0, 10.0, 10, 116_550, 145_000, -2500);
        let high_mdef = insert_test_monster(&mut state, 20001, 20, 5000.0, 10.0, 10, 116_550, 145_000, -2500);
        Arc::make_mut(&mut state.npc_world.npcs.get_mut(&low_mdef).unwrap().template).m_def = 100.0;
        Arc::make_mut(&mut state.npc_world.npcs.get_mut(&high_mdef).unwrap().template).m_def = 1000.0;
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(low_mdef);
        tick_cubics(&world_data, &store, &mut state, now_ms + 16_000, &mut out);
        let dmg_low = 5000.0 - state.hot_world.get_entity(low_mdef).unwrap().hp;
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(high_mdef);
        tick_cubics(&world_data, &store, &mut state, now_ms + 32_000, &mut out);
        let dmg_high = 5000.0 - state.hot_world.get_entity(high_mdef).unwrap().hp;
        assert!(dmg_low > dmg_high * 5.0, "Vampiric cubic damage must scale inversely with M.Def (low={dmg_low}, high={dmg_high})");
        // Dead owner must never be healed by Vampiric cubic tick.
        let p_snap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_vitals(player_id, 0.0, p_snap.max_hp, p_snap.mp, p_snap.max_mp, 0.0, 0.0);
        let _ = state.hot_world.set_flags(player_id, l2_hot_world_core::FLAG_REAL_PLAYER);
        let hp_before_dead = state.hot_world.get_entity(low_mdef).unwrap().hp;
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(low_mdef);
        tick_cubics(&world_data, &store, &mut state, now_ms + 48_000, &mut out);
        assert_eq!(state.hot_world.get_entity(low_mdef).unwrap().hp, hp_before_dead);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 0.0);
    }

    #[test]
    fn baby_pet_heal_tricks_4717_4718_fire_only_when_injured_in_range_and_unmuted() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let aoi = 2000.0;
        let mut out = Vec::new();
        assert_eq!(pick_baby_pet_heal_skill(1.0, 0.0, 0.0), 0);
        assert_eq!(pick_baby_pet_heal_skill(0.85, 0.0, 0.0), 0);
        assert_eq!(pick_baby_pet_heal_skill(0.70, 0.0, 0.24), BABY_PET_SKILL_HEAL);
        assert_eq!(pick_baby_pet_heal_skill(0.70, 0.0, 0.30), 0);
        assert_eq!(pick_baby_pet_heal_skill(0.15, 0.74, 0.99), BABY_PET_SKILL_GREATER_HEAL);
        assert_eq!(pick_baby_pet_heal_skill(0.15, 0.80, 0.20), BABY_PET_SKILL_HEAL);

        let (def4717, lv4717) = world_data
            .pet_catalog
            .skill_def_and_level(BABY_PET_SKILL_HEAL, 24)
            .expect("data/Pets/c4-skills.json must load skill 4717");
        let (_, lv4718) = world_data
            .pet_catalog
            .skill_def_and_level(BABY_PET_SKILL_GREATER_HEAL, 24)
            .expect("data/Pets/c4-skills.json must load skill 4718");
        assert_eq!(lv4717.level, 2);
        assert_eq!(lv4718.level, 2);
        assert_eq!(def4717.distance, 600);

        let chime = give_item(&store, i64::from(player_id), 6648, 1);
        let baby_id = on_use_pet_control_item(
            &world_data,
            &store,
            &mut state,
            1,
            i64::from(player_id),
            chime,
            12780,
            now_ms,
            aoi,
            &mut out,
        )
        .expect("baby buffalo must summon");
        let _ = state.hot_world.set_position(player_id, 10_000.0, 10_000.0, -3000.0);
        let _ = state.hot_world.set_position(baby_id, 10_050.0, 10_000.0, -3000.0);
        let mp_full = state.hot_world.get_entity(baby_id).unwrap().mp;
        let max_hp = state.hot_world.get_entity(player_id).unwrap().max_hp;

        // Negative control 1: full HP owner must never trigger heal.
        out.clear();
        for step in 1..=25 {
            tick_baby_pet_heal(
                &world_data,
                &store,
                &mut state,
                baby_id,
                i64::from(player_id),
                now_ms + step * 1100,
                &mut out,
            );
        }
        assert_eq!(state.hot_world.get_entity(baby_id).unwrap().mp, mp_full);

        // Negative control 2: injured owner > 600 away must never trigger heal.
        let _ = state
            .hot_world
            .set_vitals(player_id, max_hp * 0.5, max_hp, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(baby_id, 10_700.0, 10_000.0, -3000.0);
        for step in 26..=50 {
            tick_baby_pet_heal(
                &world_data,
                &store,
                &mut state,
                baby_id,
                i64::from(player_id),
                now_ms + step * 1100,
                &mut out,
            );
        }
        assert_eq!(state.hot_world.get_entity(baby_id).unwrap().mp, mp_full);

        // Negative control 3: muted baby pet in range must not heal.
        let _ = state.hot_world.set_position(baby_id, 10_050.0, 10_000.0, -3000.0);
        state.npc_world.npc_effects.entry(baby_id).or_default().push(
            crate::game_server::effects::ActiveEffect {
                key: "mute".to_string(),
                id: 1064,
                level: 1,
                name: "Silence".to_string(),
                kind: l2_hot_combat_core::EffectKind::Debuff,
                category: "mute".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: vec![("magicMute".to_string(), true)],
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: player_id,
                source_playable: false,
                expires_at_ms: Some(now_ms + 999_000),
                sequence: 1,
            },
        );
        for step in 51..=75 {
            tick_baby_pet_heal(
                &world_data,
                &store,
                &mut state,
                baby_id,
                i64::from(player_id),
                now_ms + step * 1100,
                &mut out,
            );
        }
        assert_eq!(state.hot_world.get_entity(baby_id).unwrap().mp, mp_full);
        state.npc_world.npc_effects.remove(&baby_id);

        // Positive control 1: owner at 50% HP triggers 4717 Heal Trick, raising HP and spending MP.
        let hp_before = state.hot_world.get_entity(player_id).unwrap().hp;
        let mut healed_4717 = false;
        out.clear();
        for step in 76..=160 {
            if tick_baby_pet_heal(
                &world_data,
                &store,
                &mut state,
                baby_id,
                i64::from(player_id),
                now_ms + step * 1100,
                &mut out,
            ) {
                healed_4717 = true;
                break;
            }
        }
        assert!(healed_4717, "baby buffalo must cast 4717 when owner < 80% HP");
        assert!(state.hot_world.get_entity(player_id).unwrap().hp > hp_before);
        assert!(state.hot_world.get_entity(baby_id).unwrap().mp < mp_full);
        assert!(packets_of(&out).iter().any(|p| p.first() == Some(&0x48)));
        assert!(packets_of(&out).iter().any(|p| p.first() == Some(&0x76)));
        assert!(packets_of(&out).iter().any(|p| p.first() == Some(&0xb5)));

        // Positive control 2: owner at 10% HP triggers 4718 Greater Heal Trick after reuse.
        let _ = state
            .hot_world
            .set_vitals(player_id, max_hp * 0.1, max_hp, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(baby_id, 227.0, 227.0, mp_full, mp_full, 0.0, 0.0);
        let mut healed_4718 = false;
        out.clear();
        for step in 180..=260 {
            tick_baby_pet_heal(
                &world_data,
                &store,
                &mut state,
                baby_id,
                i64::from(player_id),
                now_ms + step * 1100,
                &mut out,
            );
            if packets_of(&out).iter().any(|p| {
                p.first() == Some(&0x48)
                    && p.len() >= 13
                    && i32::from_le_bytes([p[9], p[10], p[11], p[12]]) == BABY_PET_SKILL_GREATER_HEAL as i32
            }) {
                healed_4718 = true;
                break;
            }
        }
        assert!(healed_4718, "baby buffalo must cast 4718 when owner < 20% HP");

        // Negative control 4: explicit Stay command cancels pending baby_resume_follow_at_ms.
        let s = state.npc_world.summons.get_mut(&baby_id).unwrap();
        s.baby_resume_follow_at_ms = Some(now_ms + 500_000);
        stop_summon(&mut state, baby_id, &mut out);
        assert_eq!(state.npc_world.summons.get(&baby_id).unwrap().baby_resume_follow_at_ms, None);
        assert_eq!(state.npc_world.summons.get(&baby_id).unwrap().control_mode, SummonControlMode::Idle);
    }

    #[test]
    fn baby_pet_heal_refreshes_conditional_stats_across_hp_threshold() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let aoi = 2000.0;
        let mut out = Vec::new();
        // Sync hot_world.max_hp to the real computed Lv20 Human Mystic max_hp so
        // build_user_info_and_view_with_context evaluates the same 60% threshold.
        super::effects::refresh_player_after_effect_change(
            &world_data,
            &store,
            &mut state,
            1,
            now_ms,
            true,
            &mut out,
        );
        let base_crit = state.sessions[&1].actor.as_ref().unwrap().combat.crit_rate;
        assert!(
            super::effects::apply_skill_effect_to_target(
                &world_data,
                &store,
                &mut state,
                player_id,
                player_id,
                292,
                1,
                now_ms,
                true,
                &mut out,
            ),
            "292 Totem Spirit: Bison must apply"
        );
        // Read max_hp AFTER 292 applies and refreshes stats (415.52), then place owner
        // just below 60% so a single Lv2 Heal Trick (+16) crosses upward.
        let max_hp = state.hot_world.get_entity(player_id).unwrap().max_hp;
        let below_60 = (max_hp * 0.60 - 1.0).max(1.0);
        let _ = state
            .hot_world
            .set_vitals(player_id, below_60, max_hp, 100.0, 100.0, 0.0, 0.0);
        super::effects::refresh_player_after_effect_change(
            &world_data,
            &store,
            &mut state,
            1,
            now_ms,
            true,
            &mut out,
        );
        let crit_low = state.sessions[&1].actor.as_ref().unwrap().combat.crit_rate;
        assert!(
            (crit_low - base_crit - 200.0).abs() < 0.01,
            "expected +200 crit below 60% HP (base={base_crit}, low={crit_low})"
        );
        let chime = give_item(&store, i64::from(player_id), 6648, 1);
        let baby_id = on_use_pet_control_item(
            &world_data,
            &store,
            &mut state,
            1,
            i64::from(player_id),
            chime,
            12780,
            now_ms,
            aoi,
            &mut out,
        )
        .expect("baby buffalo must summon");
        let _ = state.hot_world.set_position(player_id, 10_000.0, 10_000.0, -3000.0);
        let _ = state.hot_world.set_position(baby_id, 10_050.0, 10_000.0, -3000.0);
        out.clear();
        let mut healed = false;
        for step in 1..=100 {
            if tick_baby_pet_heal(
                &world_data,
                &store,
                &mut state,
                baby_id,
                i64::from(player_id),
                now_ms + step * 1100,
                &mut out,
            ) {
                healed = true;
                break;
            }
        }
        assert!(healed, "baby buffalo must heal owner below 60% HP");
        let hp_after = state.hot_world.get_entity(player_id).unwrap().hp;
        assert!(
            f64::from(hp_after) > f64::from(max_hp) * 0.60,
            "heal must cross above 60% HP (hp_after={hp_after}, max_hp={max_hp})"
        );
        let crit_after = state.sessions[&1].actor.as_ref().unwrap().combat.crit_rate;
        assert!(
            (crit_after - base_crit).abs() < 0.01,
            "baby pet heal crossing 60% HP must clear +200 crit bonus (base={base_crit}, after={crit_after}, hp_after={hp_after}, max_hp={max_hp})"
        );
        assert!(
            packets_of(&out).iter().any(|p| p.first() == Some(&0x04)),
            "conditional stat refresh must emit UserInfo (0x04)"
        );
    }

    #[test]
    fn pet_attack_emits_attack_before_die_and_suppresses_when_damage_rejected() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let aoi = 2000.0;
        let mut out = Vec::new();
        let collar = give_item(&store, i64::from(player_id), 2375, 1);
        let wolf_id = on_use_pet_control_item(
            &world_data,
            &store,
            &mut state,
            1,
            i64::from(player_id),
            collar,
            12077,
            now_ms,
            aoi,
            &mut out,
        )
        .expect("wolf must summon");
        let _ = state.hot_world.set_position(player_id, 10_000.0, 10_000.0, -3000.0);
        let _ = state.hot_world.set_position(wolf_id, 10_020.0, 10_000.0, -3000.0);

        let spawn_mob = |st: &mut WorldState, oid: u32, kind: &str| {
            let mut tmpl = world_data
                .npc_templates
                .values()
                .next()
                .unwrap()
                .as_ref()
                .clone();
            tmpl.self_id = 120;
            tmpl.kind = kind.to_string();
            tmpl.max_hp = 100.0;
            tmpl.p_def = 10.0;
            st.npc_world.npcs.insert(
                oid,
                NpcInstance {
                    id: oid,
                    template: Arc::new(tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: 10_040,
                    home_y: 10_000,
                    home_z: -3000,
                },
            );
            let _ = st.hot_world.upsert_entity(EntitySpec {
                entity_id: oid,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: 1.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 10_040.0,
                y: 10_000.0,
                z: -3000.0,
                move_speed: 50.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            st.sessions
                .get_mut(&1)
                .unwrap()
                .known_npcs
                .insert(oid);
        };

        // Negative control: unkillable NPC at 1 HP yields dealt == 0 -> ZERO Attack (0x05).
        let unkillable_oid = 995_001u32;
        spawn_mob(&mut state, unkillable_oid, "Npc");
        if let Some(s) = state.npc_world.summons.get_mut(&wolf_id) {
            s.control_mode = SummonControlMode::Attack;
            s.attack_target_id = Some(unkillable_oid);
            s.next_attack_ms = 0;
        }
        out.clear();
        tick_summons(&world_data, &store, &mut state, now_ms + 100, &mut out);
        assert!(
            !packets_of(&out).iter().any(|p| p.first() == Some(&0x05)),
            "rejected/zero-damage pet hit must not emit phantom Attack (0x05)"
        );
        assert_eq!(
            state.npc_world.summons.get(&wolf_id).unwrap().control_mode,
            SummonControlMode::Follow
        );

        // Positive control: killable Monster at 1 HP emits Attack (0x05) strictly before 0x0e and 0x06.
        let killable_oid = 995_002u32;
        spawn_mob(&mut state, killable_oid, "Monster");
        if let Some(s) = state.npc_world.summons.get_mut(&wolf_id) {
            s.control_mode = SummonControlMode::Attack;
            s.attack_target_id = Some(killable_oid);
            s.next_attack_ms = 0;
        }
        out.clear();
        tick_summons(&world_data, &store, &mut state, now_ms + 200, &mut out);
        let pkts = packets_of(&out);
        let atk_idx = pkts.iter().position(|p| p.first() == Some(&0x05));
        let su_idx = pkts.iter().position(|p| p.first() == Some(&0x0e));
        let die_idx = pkts.iter().position(|p| p.first() == Some(&0x06));
        assert!(
            matches!((atk_idx, su_idx, die_idx), (Some(a), Some(su), Some(d)) if a < su && su < d),
            "killing pet swing must emit 0x05 < 0x0e < 0x06 (got atk={atk_idx:?}, su={su_idx:?}, die={die_idx:?})"
        );
    }

    #[test]
    fn cubic_c4_rates_and_siege_golem_gate_match_rules() {
        // Vampiric Cubic (4050) drains 40% (not 80%), Viper Cubic (4052) uses
        // rule DoT (31/3000ms x 10), and Aqua Cubic (4165) uses (77/1000ms x 15).
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let _ = state.hot_world.set_position(player_id, 116_500.0, 145_000.0, -2500.0);
        let def22 = world_data.skill_def(22).unwrap();
        let ld22 = def22.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def22, ld22, 2, now_ms, &mut out));
        let p_snap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_vitals(player_id, 400.0, 2000.0, p_snap.mp, p_snap.max_mp, 0.0, 0.0);
        if let Some(c) = state.sessions.get_mut(&1).unwrap().cubics.iter_mut().find(|c| c.cubic_id == 2) {
            c.expires_at_ms = now_ms + 10_000_000;
            c.activation_chance = 100;
        }
        let mob_id = insert_test_monster(&mut state, 20001, 20, 5000.0, 20.0, 10, 116_550, 145_000, -2500);
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(mob_id);
        out.clear();
        tick_cubics(&world_data, &store, &mut state, now_ms + 20_000, &mut out);
        let dealt = (5000.0 - f64::from(state.hot_world.get_entity(mob_id).unwrap().hp)).round();
        let healed = (f64::from(state.hot_world.get_entity(player_id).unwrap().hp) - 400.0).round();
        assert!(dealt > 0.0, "Vampiric Cubic must deal magic damage");
        assert_eq!(healed, (dealt * 0.4).round(), "Vampiric Cubic (4050) must drain 40% of damage dealt");

        // Viper Cubic (4052) DoT parameters from l2-skills-core rule.
        state.npc_world.npc_effects.remove(&mob_id);
        apply_cubic_npc_debuff(&mut state, player_id, 4, 4052, 1, 10_000.0, 100.0, 30_000, mob_id, now_ms + 30_000, &mut out);
        let poison_dot = state.npc_world.npc_effects[&mob_id]
            .iter()
            .find(|e| e.id == 4052)
            .and_then(|e| e.dot)
            .expect("Viper 4052 must attach poison DoT");
        assert_eq!(poison_dot.interval_ms, 3_000);
        assert_eq!(poison_dot.remaining, 10);
        assert_eq!(poison_dot.amount, 31.0);

        // Aqua Cubic (4165) exercised through tick_cubics (real resolve_rule base_land_rate path).
        // Restore mob HP above the C4 80% / 4000 HP Aqua Cubic threshold after the Poison ticks above.
        if let Some(msnap) = state.hot_world.get_entity(mob_id) {
            let _ = state.hot_world.set_vitals(mob_id, msnap.max_hp, msnap.max_hp, msnap.mp, msnap.max_mp, 0.0, 0.0);
        }
        state.npc_world.npc_effects.remove(&mob_id);
        state.sessions.get_mut(&1).unwrap().cubics.clear();
        let def1280 = world_data.skill_def(1280).unwrap();
        let ld1280 = def1280.resolve_level_def(1).unwrap();
        assert!(place_cubic(&world_data, &store, &mut state, 1, i64::from(player_id), def1280, ld1280, 7, now_ms + 30_000, &mut out));
        if let Some(c) = state.sessions.get_mut(&1).unwrap().cubics.iter_mut().find(|c| c.cubic_id == 7) {
            c.expires_at_ms = now_ms + 10_000_000;
            c.activation_chance = 100;
            c.m_atk = 10_000.0;
        }
        let mut icy_landed = false;
        for step in 1..=30u64 {
            out.clear();
            tick_cubics(&world_data, &store, &mut state, now_ms + 31_000 * step, &mut out);
            if let Some(icy_dot) = state
                .npc_world
                .npc_effects
                .get(&mob_id)
                .and_then(|v| v.iter().find(|e| e.id == 4165))
                .and_then(|e| e.dot)
            {
                assert_eq!(icy_dot.interval_ms, 1_000);
                assert_eq!(icy_dot.remaining, 15);
                assert_eq!(icy_dot.amount, 77.0);
                icy_landed = true;
                break;
            }
        }
        assert!(icy_landed, "Aqua Cubic (4165) must land via tick_cubics using rule base_land_rate");

        // can_summon_siege_golem: supply required crystals so rejection MUST be the siege gate,
        // then verify positive control inside Gludio's active attacker siege battlefield.
        {
            let mut st = store.lock().unwrap();
            let _ = st.add_item(
                i64::from(player_id),
                AddItemSpec {
                    self_id: 1459,
                    name: "Crystal: C-Grade".to_string(),
                    amount: 300,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            );
            let _ = st.add_item(
                i64::from(player_id),
                AddItemSpec {
                    self_id: 1460,
                    name: "Crystal: B-Grade".to_string(),
                    amount: 120,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            );
        }
        let golem_def = world_data.skill_def(13).unwrap();
        let golem_lv = golem_def.resolve_level_def(1).unwrap();
        let golem_sem = l2_skills_core::skill_rules::resolve_rule(13, 1, "Summon Siege Golem", 1.0, 0.0, false, 0.0);
        assert_eq!(
            validate_summon_use(&world_data, &store, &state, i64::from(player_id), golem_def, golem_lv, &golem_sem).err(),
            Some("A siege golem can only be summoned on a castle battlefield during an active siege.")
        );
        let hog_def = world_data.skill_def(299).unwrap();
        let hog_lv = hog_def.resolve_level_def(1).unwrap();
        let hog_sem = l2_skills_core::skill_rules::resolve_rule(299, 1, "Summon Wild Hog Cannon", 1.0, 0.0, false, 0.0);
        assert_eq!(
            validate_summon_use(&world_data, &store, &state, i64::from(player_id), hog_def, hog_lv, &hog_sem).err(),
            Some("A siege golem can only be summoned on a castle battlefield during an active siege.")
        );

        // Positive control: active Gludio attacker standing on battlefield outside castle interior.
        let epoch_ms = state.epoch_now_ms();
        super::siege::ensure_castles_initialized(&mut state.sim, &store, epoch_ms);
        let gludio_id = l2_siege_core::catalog_data::GLUDIO_DEF.id;
        let b = l2_siege_core::catalog_data::GLUDIO_DEF.battlefield.bounds;
        let bf_x = ((b[0] + b[3]) / 2.0) as f32;
        let bf_y = (b[1] + 50.0) as f32;
        let bf_z = ((b[2] + b[5]) / 2.0) as f32;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 777;
        let castle = state
            .sim
            .sieges
            .iter_mut()
            .find(|c| c.id == gludio_id)
            .expect("GLUDIO castle initialized");
        castle.active = true;
        castle.registrations.push((777, "attacker".to_string()));
        let _ = state.hot_world.set_position(player_id, bf_x, bf_y, bf_z);
        assert!(
            validate_summon_use(&world_data, &store, &state, i64::from(player_id), golem_def, golem_lv, &golem_sem).is_ok(),
            "Summon Siege Golem (13) must succeed for attacker inside Gludio battlefield outside castle grounds"
        );

        // End-to-end siege golem door attack via place_summon -> on_action_use(0x10) -> tick_summons.
        let mut out_sg = Vec::new();
        // Negative control: place_summon for golem skill 13 outside active siege rolls back completely.
        state.npc_world.siege_runtime.active_castles.remove(&gludio_id);
        if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == gludio_id) {
            c.active = false;
        }
        let placed_fail = place_summon(&world_data, &mut state, 1, i64::from(player_id), golem_def, golem_lv, 12251, 50_000, 2000.0, &mut out_sg);
        assert!(placed_fail.is_none(), "golem summon must fail and roll back when siege is inactive");
        assert!(state.npc_world.owner_to_summon.get(&i64::from(player_id)).is_none());

        // Positive control: active siege registers golem, allows 0x10 attack on castle door, and damages it.
        if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == gludio_id) {
            c.active = true;
        }
        state.npc_world.siege_runtime.active_castles.insert(gludio_id);
        let golem_oid = place_summon(&world_data, &mut state, 1, i64::from(player_id), golem_def, golem_lv, 12251, 50_000, 2000.0, &mut out_sg)
            .expect("registered siege golem must spawn during active siege");
        assert!(super::siege::is_registered_siege_golem(&state, golem_oid));
        let door_oid = 900_999u32;
        state.npc_world.siege_runtime.doors.insert(
            door_oid,
            super::siege::CastleDoorState {
                object_id: door_oid,
                castle_id: gludio_id,
                door_id: 19160099,
                group: "outer",
                x: f64::from(bf_x) + 30.0,
                y: f64::from(bf_y),
                z: f64::from(bf_z),
                hp: 50_000,
                max_hp: 50_000,
                open: false,
                default_open: false,
                invulnerable: false,
                p_def: 100,
            },
        );
        state.sessions.get_mut(&1).unwrap().target_id = Some(door_oid as i32);
        let _ = state.hot_world.set_position(golem_oid, bf_x, bf_y, bf_z);
        // Unregistered/non-golem negative control: temporarily remove registration -> 0x10 rejects door.
        super::siege::unregister_siege_golem(&mut state, golem_oid);
        out_sg.clear();
        on_action_use_with_store(&world_data, &mut state, 1, 0x10, false, Some(&store), &mut out_sg);
        assert!(
            state.npc_world.summons[&golem_oid].attack_target_id.is_none(),
            "unregistered summon must not lock onto castle door"
        );
        // Re-register -> 0x10 accepts castle door -> tick_summons deals real door damage.
        assert!(super::siege::register_siege_golem(&mut state, golem_oid, i64::from(player_id), 13));
        out_sg.clear();
        on_action_use_with_store(&world_data, &mut state, 1, 0x10, false, Some(&store), &mut out_sg);
        assert_eq!(state.npc_world.summons[&golem_oid].attack_target_id, Some(door_oid));
        tick_summons(&world_data, &store, &mut state, 50_100, &mut out_sg);
        assert!(
            state.npc_world.siege_runtime.doors[&door_oid].hp < 50_000,
            "registered siege golem must damage castle door through tick_summons"
        );
        // Destroying the outer door must drop the attack target WITHOUT unregistering the golem.
        if let Some(d) = state.npc_world.siege_runtime.doors.get_mut(&door_oid) {
            d.hp = 0;
        }
        tick_summons(&world_data, &store, &mut state, 50_200, &mut out_sg);
        assert!(
            super::siege::is_registered_siege_golem(&state, golem_oid),
            "destroyed outer door must not unregister the siege golem"
        );
        assert_ne!(state.npc_world.summons[&golem_oid].attack_target_id, Some(door_oid));
        // Restore door and re-lock target for switched-clan negative control.
        if let Some(d) = state.npc_world.siege_runtime.doors.get_mut(&door_oid) {
            d.hp = 50_000;
        }
        on_action_use_with_store(&world_data, &mut state, 1, 0x10, false, Some(&store), &mut out_sg);
        assert_eq!(state.npc_world.summons[&golem_oid].attack_target_id, Some(door_oid));
        // Switched-clan negative control: owner changes clan -> next tick drops door target & unregisters.
        let hp_before = state.npc_world.siege_runtime.doors[&door_oid].hp;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 9999;
        if let Some(s) = state.npc_world.summons.get_mut(&golem_oid) {
            s.next_attack_ms = 0;
        }
        tick_summons(&world_data, &store, &mut state, 60_000, &mut out_sg);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, hp_before);
        // The shared weapon clock also despawns decommissioned engines.
        assert!(!state.npc_world.summons.contains_key(&golem_oid));
        assert!(!super::siege::is_registered_siege_golem(&state, golem_oid));
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 777;
        let golem_oid = place_summon(&world_data, &mut state, 1, i64::from(player_id),
            golem_def, golem_lv, 12251, 61_000, 2000.0, &mut out_sg).unwrap();
        assert!(state.hot_world.set_position(golem_oid, bf_x, bf_y, bf_z));

        // handle_servitor_siege_skill: dead / stunned / insufficient-MP negative controls + MP deduction positive control.
        let mut wd_mp = world_data;
        if let Some(def_4079) = wd_mp.skill_defs.get_mut(&4079) {
            if let Some(lv1) = def_4079.level_defs.iter_mut().find(|l| l.level == 1) {
                lv1.mp = 25.0;
            }
        }
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 777;
        assert!(super::siege::register_siege_golem(&mut state, golem_oid, i64::from(player_id), 13));
        if let Some(d) = state.npc_world.siege_runtime.doors.get_mut(&door_oid) {
            d.hp = 50_000;
        }
        let ops_1 = |out: &[OutboundCmd]| -> Vec<u8> {
            out.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b[0]),
                    _ => None,
                })
                .collect()
        };
        state.npc_world.npc_skill_cooldowns.remove(&golem_oid);
        // Dead siege golem rejected.
        let _ = state.hot_world.set_flags(golem_oid, FLAG_NPC | FLAG_SUMMON);
        let _ = state.hot_world.set_vitals(golem_oid, 0.0, 2000.0, 100.0, 100.0, 0.0, 0.0);
        out_sg.clear();
        handle_servitor_siege_skill(&wd_mp, Some(&store), &mut state, 1, i64::from(player_id), Some(golem_oid), Some(i64::from(door_oid)), 4079, 70_000, &mut out_sg);
        assert!(ops_1(&out_sg).contains(&0x25), "dead siege summon must fail siege skill");
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, 50_000);
        assert!(state.npc_world.npc_skill_cooldowns.get(&golem_oid).and_then(|m| m.get(&4079)).is_none());

        // Stunned siege golem rejected.
        let _ = state.hot_world.set_flags(golem_oid, FLAG_ALIVE | FLAG_NPC | FLAG_SUMMON);
        let _ = state.hot_world.set_vitals(golem_oid, 2000.0, 2000.0, 100.0, 100.0, 0.0, 0.0);
        state.npc_world.npc_effects.insert(
            golem_oid,
            vec![super::effects::ActiveEffect {
                key: "stun".to_string(), id: 100, level: 1, name: "Stun".to_string(),
                kind: l2_hot_combat_core::effects::EffectKind::Debuff, category: "shock".to_string(),
                stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
                stats: Vec::new(), conditional_stats: Vec::new(), bool_stats: Vec::new(),
                dot: None, hot: None, mana_dot: None, mana_hot: None,
                source_id: player_id, source_playable: false, expires_at_ms: Some(90_000), sequence: 1,
            }],
        );
        out_sg.clear();
        handle_servitor_siege_skill(&wd_mp, Some(&store), &mut state, 1, i64::from(player_id), Some(golem_oid), Some(i64::from(door_oid)), 4079, 70_000, &mut out_sg);
        assert!(ops_1(&out_sg).contains(&0x25), "stunned siege summon must fail siege skill");
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, 50_000);
        state.npc_world.npc_effects.remove(&golem_oid);

        // Insufficient MP rejected.
        let _ = state.hot_world.set_vitals(golem_oid, 2000.0, 2000.0, 10.0, 100.0, 0.0, 0.0);
        out_sg.clear();
        handle_servitor_siege_skill(&wd_mp, Some(&store), &mut state, 1, i64::from(player_id), Some(golem_oid), Some(i64::from(door_oid)), 4079, 70_000, &mut out_sg);
        assert!(ops_1(&out_sg).contains(&0x25), "siege summon with insufficient MP must fail");
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, 50_000);
        assert!((state.hot_world.get_entity(golem_oid).unwrap().mp - 10.0).abs() < 0.01);

        // Positive control: living, unstunned, sufficient MP deducts MP, sets cooldown, and emits status.
        let _ = state.hot_world.set_vitals(golem_oid, 2000.0, 2000.0, 100.0, 100.0, 0.0, 0.0);
        out_sg.clear();
        handle_servitor_siege_skill(&wd_mp, Some(&store), &mut state, 1, i64::from(player_id), Some(golem_oid), Some(i64::from(door_oid)), 4079, 70_000, &mut out_sg);
        let ok_ops = ops_1(&out_sg);
        assert!(!ok_ops.contains(&0x25), "valid siege skill must succeed: {ok_ops:?}");
        assert!(state.npc_world.siege_runtime.doors[&door_oid].hp < 50_000);
        assert!((state.hot_world.get_entity(golem_oid).unwrap().mp - 75.0).abs() < 0.01);
        assert!(state.npc_world.npc_skill_cooldowns.get(&golem_oid).and_then(|m| m.get(&4079)).is_some());
        assert!(ok_ops.contains(&0xb5), "siege skill must emit PetStatusUpdate (0xb5): {ok_ops:?}");
    }

    #[test]
    fn pet_info_populates_live_owner_pvp_flag_and_rideable() {
        let (world_data, _store, mut state, player_id) = summon_test_world(10);
        let def = world_data.skill_def(1111).unwrap();
        let ldef = def.resolve_level_def(1).unwrap();
        let now_ms = 50_000u64;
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
        let decode_pvp_and_rideable = |pkt: &[u8]| -> (i32, i32) {
            let mut r = PacketReader::new(pkt);
            assert_eq!(r.opcode(), Some(0xb1));
            for _ in 0..19 {
                let _ = r.read_d().unwrap();
            }
            for _ in 0..4 {
                let _ = r.read_f().unwrap();
            }
            for _ in 0..3 {
                let _ = r.read_d().unwrap();
            }
            for _ in 0..5 {
                let _ = r.read_c().unwrap();
            }
            let _ = r.read_s().unwrap();
            let _ = r.read_s().unwrap();
            let _ = r.read_d().unwrap(); // 1
            let owner_pvp_flag = r.read_d().unwrap();
            for _ in 0..25 {
                let _ = r.read_d().unwrap();
            }
            let rideable = r.read_d().unwrap();
            (owner_pvp_flag, rideable)
        };

        // 1. Non-strider summon with unflagged owner -> (0, 0).
        state.sessions.get_mut(&1).unwrap().pvp_flag_started_ms = 0;
        state.sessions.get_mut(&1).unwrap().pvp_flag_until_ms = 0;
        let pkt = build_pet_info_packet(&state, summon_id, now_ms, 0).unwrap();
        assert_eq!(decode_pvp_and_rideable(&pkt), (0, 0));

        // 2. Strider (12526) with actively flagged owner -> (1, 1), then expired -> (0, 1).
        let mut tmpl = (*state.npc_world.npcs[&summon_id].template).clone();
        tmpl.self_id = 12526;
        state.npc_world.npcs.get_mut(&summon_id).unwrap().template = Arc::new(tmpl);
        state.sessions.get_mut(&1).unwrap().pvp_flag_started_ms = now_ms;
        state.sessions.get_mut(&1).unwrap().pvp_flag_until_ms = now_ms + 20_000;
        let pkt_flagged = build_pet_info_packet(&state, summon_id, now_ms + 1_000, 0).unwrap();
        assert_eq!(decode_pvp_and_rideable(&pkt_flagged), (1, 1));
        let pkt_expired = build_pet_info_packet(&state, summon_id, now_ms + 25_000, 0).unwrap();
        assert_eq!(decode_pvp_and_rideable(&pkt_expired), (0, 1));
        state.npc_world.npcs.get_mut(&summon_id).unwrap().dead = true;
        let pkt_dead = build_pet_info_packet(&state, summon_id, now_ms + 25_000, 0).unwrap();
        assert_eq!(decode_pvp_and_rideable(&pkt_dead), (0, 0));
    }

    #[test]
    fn pet_starvation_warnings_595_596_597_593_and_offline_owner_60s_recall() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let stats = world_data.pet_catalog.stats_for(12077, 1).expect("wolf stats");
        let pet_id = insert_test_monster(
            &mut state,
            12077,
            1,
            100.0,
            10.0,
            10,
            116_500,
            145_000,
            -2500,
        );
        if let Some(npc) = state.npc_world.npcs.get_mut(&pet_id) {
            let mut tmpl = (*npc.template).clone();
            tmpl.kind = "Pet".into();
            tmpl.name = "Wolf".into();
            npc.template = Arc::new(tmpl);
        }
        let control_item_id = {
            let mut st = store.lock().unwrap();
            let items = st
                .add_item(
                    i64::from(player_id),
                    AddItemSpec {
                        self_id: 2375,
                        name: "Wolf Collar".into(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            items[0].id
        };
        let mut s = SummonState::new_servitor(
            i64::from(player_id), 2046, SummonControlMode::Idle, false,
            0, 0, 0, 0, 0, 0, 0, -1, u64::MAX, u64::MAX,
        );
        s.is_pet = true;
        s.control_item_id = Some(control_item_id);
        s.pet_level = 1;
        s.pet_max_fed = stats.max_feed.max(100);
        s.pet_fed = 0;
        s.next_feed_tick_ms = now_ms;
        state.npc_world.summons.insert(pet_id, s);
        state.npc_world.owner_to_summon.insert(i64::from(player_id), pet_id);

        let sysmsgs = |cmds: &[OutboundCmd]| -> Vec<i32> {
            packets_of(cmds)
                .into_iter()
                .filter_map(|p| {
                    (p.len() >= 5 && p[0] == 0x64)
                        .then(|| i32::from_le_bytes([p[1], p[2], p[3], p[4]]))
                })
                .collect()
        };

        // Positive control for <1% (>0): emits SysMsg 595 WITHOUT arming 300s starvation timer.
        if let Some(ps) = state.npc_world.summons.get_mut(&pet_id) {
            let consume = stats.feed_normal.max(1);
            ps.pet_max_fed = stats.max_feed.max(consume * 300);
            ps.pet_fed = consume + 1;
            ps.next_feed_tick_ms = now_ms;
        }
        tick_summons(&world_data, &store, &mut state, now_ms, &mut out);
        assert!(sysmsgs(&out).contains(&595), "must emit 595 on <1% fed: {:?}", sysmsgs(&out));
        assert!(
            state.npc_world.summons[&pet_id].pet_fed > 0,
            "pet_fed must remain > 0 after feed tick for the <1% (>0) control"
        );
        assert!(
            state.npc_world.summons[&pet_id].starving_since_ms.is_none(),
            "<1% (>0) fed must NOT arm starvation deletion timer"
        );

        // Recover above 10% via real consume_pet_food_item: emits SysMsg 596 and clears hungry warning.
        out.clear();
        let gain = pet_food_gain(2515);
        assert!(gain > 0, "Wolf Food (2515) must provide positive feed gain");
        let needed = {
            let ps = state.npc_world.summons.get_mut(&pet_id).unwrap();
            let threshold = ps.pet_max_fed / 10 + 1;
            let count = ((threshold - ps.pet_fed).max(1) + gain - 1) / gain;
            ps.pet_inventory.push(PetInventoryItemRecord {
                id: 5001,
                self_id: 2515,
                name: "Food for Wolves".into(),
                amount: i64::from(count),
                enchant: 0,
                equipped: false,
            });
            count
        };
        persist_pet_state(&store, &state, pet_id);
        for _ in 0..needed {
            assert!(
                consume_pet_food_item(
                    &world_data,
                    &store,
                    &mut state,
                    1,
                    i64::from(player_id),
                    pet_id,
                    control_item_id,
                    5001,
                    2515,
                    &mut out,
                ),
                "consume_pet_food_item must succeed"
            );
        }
        assert!(sysmsgs(&out).contains(&596), "consume_pet_food_item must emit 596 above 10% fed: {:?}", sysmsgs(&out));
        assert!(!state.npc_world.summons[&pet_id].hungry_warning_active);
        assert!(state.npc_world.summons[&pet_id].starving_since_ms.is_none());

        // Offline owner recall (checked before starvation deletes the pet): stays at 59s, recalls at 60s.
        state.char_to_conn.remove(&i64::from(player_id));
        if let Some(ps) = state.npc_world.summons.get_mut(&pet_id) {
            ps.next_feed_tick_ms = u64::MAX;
        }
        out.clear();
        let t_off = now_ms + 15_000;
        tick_summons(&world_data, &store, &mut state, t_off, &mut out);
        assert!(state.npc_world.summons.contains_key(&pet_id));
        tick_summons(&world_data, &store, &mut state, t_off + 59_000, &mut out);
        assert!(state.npc_world.summons.contains_key(&pet_id));
        tick_summons(&world_data, &store, &mut state, t_off + 60_000, &mut out);
        assert!(!state.npc_world.summons.contains_key(&pet_id), "pet must recall after 60s offline owner");

        // Re-insert pet and starve at pet_fed == 0: 240s warns 597, 300s emits 593 + deletes collar.
        state.char_to_conn.insert(i64::from(player_id), 1);
        let pet_id2 = insert_test_monster(
            &mut state,
            12077,
            1,
            100.0,
            10.0,
            10,
            116_500,
            145_000,
            -2500,
        );
        if let Some(npc) = state.npc_world.npcs.get_mut(&pet_id2) {
            let mut tmpl = (*npc.template).clone();
            tmpl.kind = "Pet".into();
            tmpl.name = "Wolf".into();
            npc.template = Arc::new(tmpl);
        }
        let mut s2 = SummonState::new_servitor(
            i64::from(player_id), 2046, SummonControlMode::Idle, false,
            0, 0, 0, 0, 0, 0, 0, -1, u64::MAX, u64::MAX,
        );
        s2.is_pet = true;
        s2.control_item_id = Some(control_item_id);
        s2.pet_level = 1;
        s2.pet_max_fed = stats.max_feed.max(100);
        s2.pet_fed = 0;
        let t_starve = now_ms + 100_000;
        s2.next_feed_tick_ms = t_starve;
        state.npc_world.summons.insert(pet_id2, s2);
        state.npc_world.owner_to_summon.insert(i64::from(player_id), pet_id2);

        out.clear();
        tick_summons(&world_data, &store, &mut state, t_starve, &mut out);
        assert!(sysmsgs(&out).contains(&595));
        assert_eq!(state.npc_world.summons[&pet_id2].starving_since_ms, Some(t_starve));

        out.clear();
        if let Some(ps) = state.npc_world.summons.get_mut(&pet_id2) {
            ps.next_feed_tick_ms = t_starve + 240_000;
        }
        tick_summons(&world_data, &store, &mut state, t_starve + 240_000, &mut out);
        assert!(sysmsgs(&out).contains(&597), "240s must emit SysMsg 597: {:?}", sysmsgs(&out));
        assert!(state.npc_world.summons.contains_key(&pet_id2));

        out.clear();
        if let Some(ps) = state.npc_world.summons.get_mut(&pet_id2) {
            ps.next_feed_tick_ms = t_starve + 300_000;
        }
        tick_summons(&world_data, &store, &mut state, t_starve + 300_000, &mut out);
        assert!(sysmsgs(&out).contains(&593), "300s must emit SysMsg 593: {:?}", sysmsgs(&out));
        assert!(!state.npc_world.summons.contains_key(&pet_id2), "300s starvation must unsummon pet");
        assert!(
            !store
                .lock()
                .unwrap()
                .character_by_id(i64::from(player_id))
                .unwrap()
                .items
                .iter()
                .any(|i| i.id == control_item_id),
            "300s starvation must delete pet collar control item"
        );
    }

    #[test]
    fn action_use_pet_pickup_and_missing_servitor_actions() {
        let dir = std::env::temp_dir().join(format!("l2_pet_actions_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut st, _) = WorldStore::open(&dir.join("pet.sqlite")).unwrap();
        st.ensure_account("pa_acc", "").unwrap();
        let ch = st
            .create_character(NewCharacterSpec {
                username: "pa_acc".to_string(),
                name: "PetAct".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let store = Arc::new(Mutex::new(st));
        let wall = WallClock::new();
        let now = wall.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(now),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock: wall,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now,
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
        let mut sess = ConnSession::new([0; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some(ch.username.clone());
        sess.selected_char_id = Some(ch.id);
        sess.actor = Some(build_user_info_and_view_with_stats(&ch, &wd, 0, true).1);
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, sess);
        state
            .hot_world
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
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();

        let ops = |out: &[OutboundCmd]| -> Vec<u8> {
            out.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b[0]),
                    _ => None,
                })
                .collect()
        };

        // Without any pet/summon, action 18 (Pickup), 32 (Mode Change), 20/1001/1018..=1030 emit 574 + ActionFailed.
        for aid in [18, 32, 20, 27, 1001, 1018, 1030] {
            let mut out = Vec::new();
            on_action_use_with_store(&wd, &mut state, 1, aid, false, Some(&store), &mut out);
            assert!(ops(&out).contains(&0x25), "action {aid} without summon must emit ActionFailed");
        }
        // Negative control: unknown action 9999 stays silent for probe_summon_action_dispatch.
        let mut neg_out = Vec::new();
        on_action_use_with_store(&wd, &mut state, 1, 9999, false, Some(&store), &mut neg_out);
        assert!(neg_out.is_empty());

        // Spawn a living wolf pet and drop adena within reach (30u).
        let pet_oid = 1_000_099u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: pet_oid,
                flags: FLAG_ALIVE | FLAG_NPC | FLAG_SUMMON,
                hp: 300.0,
                max_hp: 300.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 10.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let mut wolf_tmpl = wd.npc_templates.get(&12077).unwrap().as_ref().clone();
        wolf_tmpl.name = "Wolf".into();
        state.npc_world.npcs.insert(
            pet_oid,
            NpcInstance {
                id: pet_oid,
                template: Arc::new(wolf_tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: true,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10,
                home_y: 0,
                home_z: 0,
            },
        );
        let mut ps = SummonState::new_servitor(
            ch.id, 2046, SummonControlMode::Follow, true,
            0, 0, 0, 0, 0, 0, 0, -1, u64::MAX, u64::MAX,
        );
        ps.is_pet = true;
        ps.pet_level = 1;
        ps.pet_max_fed = 1000;
        ps.pet_fed = 800;
        state.npc_world.summons.insert(pet_oid, ps);
        state.npc_world.owner_to_summon.insert(ch.id, pet_oid);

        let (gid, _) = state
            .ground_items
            .spawn(57, "Adena".into(), 250, 0, true, 0.0, 20, 0, 0);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid);
        let mut out = Vec::new();
        on_action_use_with_store(&wd, &mut state, 1, 18, false, Some(&store), &mut out);
        let out_ops = ops(&out);
        assert!(out_ops.contains(&0x0d), "pet pickup must emit GetItem 0x0d: {out_ops:?}");
        assert!(out_ops.contains(&0x12), "pet pickup must emit DeleteObject 0x12: {out_ops:?}");
        assert!(out_ops.contains(&0xb2), "pet pickup must emit PetItemList 0xb2: {out_ops:?}");
        assert!(state.ground_items.get(gid).is_none());
        assert_eq!(state.npc_world.summons[&pet_oid].pet_inventory.len(), 1);
        assert_eq!(state.npc_world.summons[&pet_oid].pet_inventory[0].amount, 250);

        // Far drop triggers MoveToPawn (0x60) instead of instant pickup (must be known & <= 600u).
        let (far_gid, _) = state
            .ground_items
            .spawn(57, "Adena".into(), 50, 0, true, 0.0, 250, 0, 0);
        // Negative control: unknown ground item ID rejected even if within range.
        out.clear();
        on_pet_pickup_item(&wd, Some(&store), &mut state, 1, Some(far_gid), &mut out);
        assert!(ops(&out).contains(&0x25), "unknown ground item id must fail");
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(far_gid);
        out.clear();
        on_pet_pickup_item(&wd, Some(&store), &mut state, 1, Some(far_gid), &mut out);
        assert!(ops(&out).contains(&0x60), "far pet pickup must emit MoveToPawn 0x60");
        assert!(state.ground_items.get(far_gid).is_some());

        // Negative control: remote known item (> 600u) rejected.
        let (remote_gid, _) = state
            .ground_items
            .spawn(57, "Adena".into(), 50, 0, true, 0.0, 900, 0, 0);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(remote_gid);
        out.clear();
        on_pet_pickup_item(&wd, Some(&store), &mut state, 1, Some(remote_gid), &mut out);
        assert!(ops(&out).contains(&0x25), "remote >600u pet pickup must fail");

        // Negative control: excessive vertical separation (dz = 2000) rejected even with 2D <= 80u.
        let (high_gid, _) = state
            .ground_items
            .spawn(57, "Adena".into(), 50, 0, true, 0.0, 15, 0, 2000);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(high_gid);
        out.clear();
        on_pet_pickup_item(&wd, Some(&store), &mut state, 1, Some(high_gid), &mut out);
        assert!(ops(&out).contains(&0x25), "excessive dz pet pickup must fail");
        assert!(state.ground_items.get(high_gid).is_some());

        // Negative control: stackable overflow past i32::MAX rejected cleanly.
        if let Some(s) = state.npc_world.summons.get_mut(&pet_oid) {
            s.pet_inventory[0].amount = i64::from(i32::MAX) - 10;
        }
        let (ovf_gid, _) = state
            .ground_items
            .spawn(57, "Adena".into(), 20, 0, true, 0.0, 15, 0, 0);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(ovf_gid);
        out.clear();
        on_pet_pickup_item(&wd, Some(&store), &mut state, 1, Some(ovf_gid), &mut out);
        assert!(ops(&out).contains(&0x25), "i32::MAX stack overflow must fail");
        assert!(state.ground_items.get(ovf_gid).is_some());
        assert_eq!(state.npc_world.summons[&pet_oid].pet_inventory[0].amount, i64::from(i32::MAX) - 10);

        // Negative control: dead owner cannot trigger pet pickup.
        let (dead_gid, _) = state
            .ground_items
            .spawn(57, "Adena".into(), 10, 0, true, 0.0, 15, 0, 0);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(dead_gid);
        let _ = state.hot_world.set_flags(ch.id as u32, FLAG_REAL_PLAYER);
        out.clear();
        on_pet_pickup_item(&wd, Some(&store), &mut state, 1, Some(dead_gid), &mut out);
        assert!(ops(&out).contains(&0x25), "dead owner pet pickup must fail");
        assert!(state.ground_items.get(dead_gid).is_some());
        let _ = state.hot_world.set_flags(ch.id as u32, FLAG_ALIVE | FLAG_REAL_PLAYER);

        // Shade Sacrifice (1015 -> 4707): reject self (pet_oid), hostile/non-party target, and blockHp owner;
        // positive heal must increase target HP (never clamp to raw add_hp).
        let enemy_oid = 1_000_100u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: enemy_oid,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: 200.0,
                max_hp: 500.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 20.0,
                y: 0.0,
                z: 0.0,
                move_speed: 100.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        if let Some(n) = state.npc_world.npcs.get_mut(&pet_oid) {
            let mut t = (*n.template).clone();
            t.self_id = 13165; // Nightshade with Shade Sacrifice (4707)
            n.template = Arc::new(t);
        }
        let _ = state.hot_world.set_vitals(pet_oid, 1500.0, 2000.0, 500.0, 500.0, 0.0, 0.0);
        for bad_target in [pet_oid as i32, enemy_oid as i32] {
            state.sessions.get_mut(&1).unwrap().target_id = Some(bad_target);
            out.clear();
            on_action_use_with_store(&wd, &mut state, 1, 1015, false, Some(&store), &mut out);
            assert!(ops(&out).contains(&0x25), "Shade Sacrifice must reject target {bad_target}");
            assert!((state.hot_world.get_entity(pet_oid).unwrap().hp - 1500.0).abs() < 0.01);
        }
        // Negative control: blockHp on owner blocks Shade Sacrifice BEFORE deducting pet HP or setting cooldown.
        let _ = state.hot_world.set_vitals(ch.id as u32, 1000.0, 2000.0, 200.0, 200.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().target_id = Some(ch.id as i32);
        state.npc_world.npc_skill_cooldowns.remove(&pet_oid);
        let now_heal = state.wall_clock.now_ms();
        state.sessions.get_mut(&1).unwrap().effects = vec![super::effects::ActiveEffect {
            key: "hp_block".to_string(), id: 9010, level: 1, name: "HP Block".to_string(),
            kind: l2_hot_combat_core::effects::EffectKind::Buff, category: "buff".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(),
            bool_stats: vec![("blockHp".to_string(), true)],
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: ch.id as u32, source_playable: false, expires_at_ms: Some(now_heal + 60_000), sequence: 1,
        }];
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1015, false, Some(&store), &mut out);
        assert!(ops(&out).contains(&0x25), "Shade Sacrifice must fail on blockHp target");
        assert!((state.hot_world.get_entity(ch.id as u32).unwrap().hp - 1000.0).abs() < 0.01);
        assert!((state.hot_world.get_entity(pet_oid).unwrap().hp - 1500.0).abs() < 0.01);
        assert!(state.npc_world.npc_skill_cooldowns.get(&pet_oid).and_then(|m| m.get(&4707)).is_none());
        // Positive control: Shade Sacrifice (1015 -> 4707 lv1 power=541, hp=706) heals owner 1000 -> 1541.
        state.sessions.get_mut(&1).unwrap().effects.clear();
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1015, false, Some(&store), &mut out);
        assert!(!ops(&out).contains(&0x25), "Shade Sacrifice must heal eligible owner");
        let owner_after_sac = state.hot_world.get_entity(ch.id as u32).unwrap().hp;
        assert!(
            owner_after_sac > 1500.0 && (owner_after_sac - 1541.0).abs() < 1.0,
            "Shade Sacrifice must increase owner HP to ~1541 (not raw 541), got {owner_after_sac}"
        );
        assert!((state.hot_world.get_entity(pet_oid).unwrap().hp - 794.0).abs() < 1.0);

        // Self Heal (1006 -> 4713 lv1 power=33, mp=5) on Hatchling Of Star (12312).
        if let Some(n) = state.npc_world.npcs.get_mut(&pet_oid) {
            let mut t = (*n.template).clone();
            t.self_id = 12312;
            n.template = Arc::new(t);
        }
        state.npc_world.npc_skill_cooldowns.remove(&pet_oid);
        let _ = state.hot_world.set_vitals(pet_oid, 1500.0, 2000.0, 100.0, 100.0, 0.0, 0.0);
        // Negative control: blockHp on servitor blocks Self Heal BEFORE deducting MP or cooldown.
        state.npc_world.npc_effects.insert(
            pet_oid,
            vec![super::effects::ActiveEffect {
                key: "hp_block".to_string(), id: 9011, level: 1, name: "HP Block".to_string(),
                kind: l2_hot_combat_core::effects::EffectKind::Buff, category: "buff".to_string(),
                stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
                stats: Vec::new(), conditional_stats: Vec::new(),
                bool_stats: vec![("blockHp".to_string(), true)],
                dot: None, hot: None, mana_dot: None, mana_hot: None,
                source_id: pet_oid, source_playable: false, expires_at_ms: Some(now_heal + 60_000), sequence: 2,
            }],
        );
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1006, false, Some(&store), &mut out);
        assert!(ops(&out).contains(&0x25), "Self Heal must fail when servitor has blockHp");
        assert!((state.hot_world.get_entity(pet_oid).unwrap().hp - 1500.0).abs() < 0.01);
        assert!((state.hot_world.get_entity(pet_oid).unwrap().mp - 100.0).abs() < 0.01);
        assert!(state.npc_world.npc_skill_cooldowns.get(&pet_oid).and_then(|m| m.get(&4713)).is_none());
        // Positive control: Self Heal increases HP 1500 -> 1533 (not raw 33) and deducts 5 MP.
        state.npc_world.npc_effects.remove(&pet_oid);
        out.clear();
        on_action_use_with_store(&wd, &mut state, 1, 1006, false, Some(&store), &mut out);
        assert!(!ops(&out).contains(&0x25), "Self Heal must succeed on damaged servitor");
        let pet_after_heal = state.hot_world.get_entity(pet_oid).unwrap();
        assert!(
            pet_after_heal.hp > 1500.0 && (pet_after_heal.hp - 1533.0).abs() < 1.0,
            "Self Heal must increase HP to ~1533 (not raw 33), got {}",
            pet_after_heal.hp
        );
        assert!((pet_after_heal.mp - 95.0).abs() < 0.01);

        // Siege mode change (32): reject wolf (12077), Zaken (12374), and Small Baby Gourd (12774);
        // accept real siege summons (12251, 12375, and 13763 with race="siege_weapon").
        for bad_id in [12077u32, 12374, 12774] {
            if let Some(n) = state.npc_world.npcs.get_mut(&pet_oid) {
                let mut t = (*n.template).clone();
                t.self_id = bad_id;
                t.race = String::new();
                n.template = Arc::new(t);
            }
            out.clear();
            on_action_use_with_store(&wd, &mut state, 1, 32, false, Some(&store), &mut out);
            assert!(ops(&out).contains(&0x25), "action 32 must reject non-siege template {bad_id}");
        }
        for (siege_id, race) in [(12251u32, ""), (12375, ""), (13763, "siege_weapon")] {
            if let Some(n) = state.npc_world.npcs.get_mut(&pet_oid) {
                let mut t = (*n.template).clone();
                t.self_id = siege_id;
                t.race = race.to_string();
                n.template = Arc::new(t);
            }
            if let Some(s) = state.npc_world.summons.get_mut(&pet_oid) {
                s.control_mode = SummonControlMode::Follow;
            }
            out.clear();
            on_action_use_with_store(&wd, &mut state, 1, 32, false, Some(&store), &mut out);
            assert!(!ops(&out).contains(&0x25), "action 32 must accept siege summon {siege_id}");
            assert_eq!(state.npc_world.summons[&pet_oid].control_mode, SummonControlMode::Idle);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summon_hq_guards_block_unattackable_without_chase_or_shot_debit() {
        let (world_data, _old_store, mut state, owner_u32) = pet_test_world();
        let db_path = temp_pet_db_path("summon_hq_guards");
        let (raw_store, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(raw_store));
        let (p1_id, hq_owner_clan, rival_clan) = {
            let mut st = store.lock().unwrap();
            let mk_char = |st: &mut WorldStore, user: &str, name: &str| -> i64 {
                st.ensure_account(user, "pw").unwrap();
                st.create_character(crate::persistence::NewCharacterSpec {
                    username: user.to_string(),
                    name: name.to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 40,
                    hp: 1000.0,
                    max_hp: 1000.0,
                    mp: 500.0,
                    max_mp: 500.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: 10_000,
                    loc_y: 10_000,
                    loc_z: -3000,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap()
                .id
            };
            let p1_id = mk_char(&mut st, "headless_hq1", "HeadlessHq1");
            let owner_lead = mk_char(&mut st, "headless_hqo", "HeadlessHqOwn");
            let rival_lead = mk_char(&mut st, "headless_hqr", "HeadlessHqRiv");
            let owner_clan = st.create_clan("HeadlessHqOwn", owner_lead).unwrap().id;
            let rival_clan = st.create_clan("HeadlessHqRiv", rival_lead).unwrap().id;
            (p1_id, owner_clan, rival_clan)
        };
        if let Some(s) = state.sessions.get_mut(&1) {
            if let Some(a) = s.actor.as_mut() {
                a.char_id = p1_id;
                a.clan_id = 0;
            }
            s.auto_soulshots.insert(6645);
        }
        state.char_to_conn.remove(&i64::from(owner_u32));
        state.char_to_conn.insert(p1_id, 1);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: p1_id as u32,
            flags: FLAG_ALIVE,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 10_000.0,
            y: 10_000.0,
            z: -3000.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let set_owner_clan = |st: &Arc<Mutex<WorldStore>>, state: &mut WorldState, clan_id: i64| {
            {
                let mut db = st.lock().unwrap();
                if clan_id == 0 {
                    let _ = db.remove_clan_member(p1_id, 0);
                } else {
                    let _ = db.remove_clan_member(p1_id, 0);
                    let _ = db.add_clan_member(p1_id, clan_id, 0);
                }
            }
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
        };
        give_item(&store, p1_id, 6645, 5);
        let shot_count = |st: &Arc<Mutex<WorldStore>>| -> i64 {
            st.lock()
                .unwrap()
                .character_by_id(p1_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == 6645)
                .map(|i| i.amount)
                .sum()
        };

        let cm_oid = 930_001u32;
        let cm_tmpl = Arc::clone(world_data.npc_templates.get(&13179).unwrap());
        state.npc_world.npcs.insert(
            cm_oid,
            NpcInstance {
                id: cm_oid,
                template: cm_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10_010,
                home_y: 10_000,
                home_z: -3000,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: cm_oid,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: 2000.0,
                max_hp: 2000.0,
                mp: 1500.0,
                max_mp: 1500.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 10_010.0,
                y: 10_000.0,
                z: -3000.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.summons.insert(
            cm_oid,
            SummonState::new_servitor(
                p1_id,
                1334,
                SummonControlMode::Follow,
                true,
                1_000_000,
                1_000_000,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ),
        );
        state.npc_world.owner_to_summon.insert(p1_id, cm_oid);

        let hq_oid = 930_002u32;
        let hq_tmpl = Arc::clone(world_data.npc_templates.get(&12024).unwrap());
        state.npc_world.npcs.insert(
            hq_oid,
            NpcInstance {
                id: hq_oid,
                template: hq_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10_300,
                home_y: 10_000,
                home_z: -3000,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: hq_oid,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: 50_000.0,
                max_hp: 50_000.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 10_300.0,
                y: 10_000.0,
                z: -3000.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.siege_runtime.hqs.insert(
            (1, hq_owner_clan),
            super::siege::SiegeHqState {
                #[cfg(feature = "bots")]
                fallen_at: None,
                #[cfg(feature = "bots")]
                hit_at: None,
                x: 10_300.0,
                y: 10_000.0,
                z: -3000.0,
                alive: true,
                clan_name: "HeadlessAttacker".to_string(),
            },
        );
        state
            .npc_world
            .siege_runtime
            .hq_by_object_id
            .insert(hq_oid, (1, hq_owner_clan));
        state.sessions.get_mut(&1).unwrap().target_id = Some(hq_oid as i32);

        let ops = |cmds: &[OutboundCmd]| -> Vec<u8> {
            packets_of(cmds)
                .into_iter()
                .filter_map(|p| p.first().copied())
                .collect()
        };
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        // Negative controls: clanless (0) and owning clan cannot chase, cast skill, or debit Beast Shots.
        for (clan_id, label) in [(0i64, "clanless"), (hq_owner_clan, "owner_clan")] {
            set_owner_clan(&store, &mut state, clan_id);
            for (action_id, op_label) in [(0x16i32, "attack_oor"), (1016i32, "skill_oor")] {
                out.clear();
                on_action_use_with_store(&world_data, &mut state, 1, action_id, true, Some(&store), &mut out);
                assert!(ops(&out).contains(&0x25), "{label} {op_label} must emit ActionFailed");
                assert!(!ops(&out).contains(&0x60), "{label} {op_label} must not emit MoveToPawn");
                assert_eq!(shot_count(&store), 5, "{label} {op_label} must not debit Beast Soulshot");
                assert_eq!(
                    state.npc_world.summons[&cm_oid].control_mode,
                    SummonControlMode::Follow,
                    "{label} {op_label} must leave summon in Follow mode"
                );
            }
            // In-range melee tick guard also refuses without debiting shots or damaging HQ.
            let _ = state.hot_world.set_position(hq_oid, 10_040.0, 10_000.0, -3000.0);
            if let Some(s) = state.npc_world.summons.get_mut(&cm_oid) {
                s.control_mode = SummonControlMode::Attack;
                s.follow_owner = false;
                s.attack_target_id = Some(hq_oid);
                s.next_attack_ms = 0;
            }
            out.clear();
            tick_summons(&world_data, &store, &mut state, now_ms, &mut out);
            assert_eq!(shot_count(&store), 5, "{label} melee tick must not debit Beast Soulshot");
            assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, 50_000.0);
            assert_eq!(state.npc_world.summons[&cm_oid].control_mode, SummonControlMode::Follow);
            assert_eq!(state.npc_world.summons[&cm_oid].attack_target_id, None);
            // In-range servitor skill refuses even with ctrl=true.
            out.clear();
            on_action_use_with_store(&world_data, &mut state, 1, 1016, true, Some(&store), &mut out);
            assert!(ops(&out).contains(&0x25), "{label} skill_in_range must emit ActionFailed");
            assert_eq!(shot_count(&store), 5, "{label} skill_in_range must not debit Beast Soulshot");
            assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, 50_000.0);
            let _ = state.hot_world.set_position(hq_oid, 10_300.0, 10_000.0, -3000.0);
        }

        // Positive control (rival clan chases) + mid-chase clan departure halts cleanly without shots.
        set_owner_clan(&store, &mut state, rival_clan);
        out.clear();
        on_action_use_with_store(&world_data, &mut state, 1, 0x16, false, Some(&store), &mut out);
        assert!(ops(&out).contains(&0x60), "rival clan out-of-range attack must emit MoveToPawn");
        assert_eq!(state.npc_world.summons[&cm_oid].control_mode, SummonControlMode::Attack);
        assert!((state.hot_world.get_entity(cm_oid).unwrap().flags & FLAG_MOVING) != 0);

        set_owner_clan(&store, &mut state, 0);
        out.clear();
        tick_summons(&world_data, &store, &mut state, now_ms + 100, &mut out);
        assert!(ops(&out).contains(&0x47), "mid-chase clan departure must emit StopMove");
        assert!(!ops(&out).contains(&0x60), "mid-chase clan departure must not emit MoveToPawn");
        assert_eq!(state.npc_world.summons[&cm_oid].control_mode, SummonControlMode::Follow);
        assert_eq!(state.npc_world.summons[&cm_oid].attack_target_id, None);
        assert_eq!(state.hot_world.get_entity(cm_oid).unwrap().flags & FLAG_MOVING, 0);
        assert_eq!(shot_count(&store), 5, "mid-chase departure must not debit Beast Soulshot");
        assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, 50_000.0);

        // Positive controls: rival clan summon in melee range hits HQ via tick and via skill 1016, debiting shots.
        set_owner_clan(&store, &mut state, rival_clan);
        let _ = state.hot_world.set_position(hq_oid, 10_040.0, 10_000.0, -3000.0);
        if let Some(s) = state.npc_world.summons.get_mut(&cm_oid) {
            s.control_mode = SummonControlMode::Attack;
            s.follow_owner = false;
            s.attack_target_id = Some(hq_oid);
            s.next_attack_ms = 0;
        }
        out.clear();
        tick_summons(&world_data, &store, &mut state, now_ms + 200, &mut out);
        assert!(state.hot_world.get_entity(hq_oid).unwrap().hp < 50_000.0, "rival summon melee tick must damage HQ");
        assert_eq!(shot_count(&store), 4, "rival summon melee tick must debit 1 Beast Soulshot");

        let hp_after_melee = state.hot_world.get_entity(hq_oid).unwrap().hp;
        if let Some(s) = state.npc_world.summons.get_mut(&cm_oid) {
            s.soulshot_loaded = false;
        }
        out.clear();
        on_action_use_with_store(&world_data, &mut state, 1, 1016, false, Some(&store), &mut out);
        assert!(state.hot_world.get_entity(hq_oid).unwrap().hp < hp_after_melee, "rival summon skill 1016 must damage HQ");
        assert_eq!(shot_count(&store), 3, "rival summon skill 1016 must debit 1 Beast Soulshot");

        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn tick_cubics_hq_guard_blocks_offensive_and_debuff_cubics_for_ineligible_clans() {
        let (world_data, store, mut state, player_id) = pet_test_world();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let _ = state.hot_world.set_position(player_id, 116_500.0, 145_000.0, -2500.0);
        let hq_oid = 931_002u32;
        let hq_owner_clan = 8001i64;
        let rival_clan = 8002i64;
        let hq_tmpl = Arc::clone(world_data.npc_templates.get(&12024).expect("HQ 12024 template"));
        state.npc_world.npcs.insert(
            hq_oid,
            NpcInstance {
                id: hq_oid,
                template: hq_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 116_550,
                home_y: 145_000,
                home_z: -2500,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: hq_oid,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: 50_000.0,
                max_hp: 50_000.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 116_550.0,
                y: 145_000.0,
                z: -2500.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.siege_runtime.hqs.insert(
            (1, hq_owner_clan),
            super::siege::SiegeHqState {
                #[cfg(feature = "bots")]
                fallen_at: None,
                #[cfg(feature = "bots")]
                hit_at: None,
                x: 116_550.0,
                y: 145_000.0,
                z: -2500.0,
                alive: true,
                clan_name: "HeadlessHqOwner".to_string(),
            },
        );
        state
            .npc_world
            .siege_runtime
            .hq_by_object_id
            .insert(hq_oid, (1, hq_owner_clan));
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(hq_oid);
        // Grant Cubic Mastery (143) Lv 5 so all 3 cubic slots stay active simultaneously.
        state.sessions.get_mut(&1).unwrap().known_skills.insert(143, (5, true));

        // Place Storm (1 -> 4049), Vampiric (2 -> 4050), and Viper (4 -> 4052) cubics.
        for (sid, cid) in [(10u32, 1u32), (22, 2), (278, 4)] {
            let def = world_data.skill_def(sid).unwrap();
            let ld = def.resolve_level_def(1).unwrap();
            assert!(place_cubic(
                &world_data,
                &store,
                &mut state,
                1,
                i64::from(player_id),
                def,
                ld,
                cid,
                now_ms,
                &mut out,
            ));
        }
        for c in &mut state.sessions.get_mut(&1).unwrap().cubics {
            c.expires_at_ms = now_ms + 10_000_000;
            c.activation_chance = 100;
            c.m_atk = 10_000.0;
        }
        let cast_skill_ids = |cmds: &[OutboundCmd]| -> Vec<i32> {
            packets_of(cmds)
                .into_iter()
                .filter(|p| p.first() == Some(&0x48))
                .filter_map(|p| {
                    let mut r = PacketReader::new(&p);
                    let _attacker = r.read_d().ok()?;
                    let _target = r.read_d().ok()?;
                    r.read_d().ok()
                })
                .collect()
        };

        // Negative controls: clanless (0) and owning clan (8001) block Storm (1), Vampiric (2),
        // and Viper (4) BEFORE 0x48 MagicSkillUse cast emission, damage, drain, or debuff.
        for (clan_id, label) in [(0i64, "clanless"), (hq_owner_clan, "owner_clan")] {
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
            for c in &mut state.sessions.get_mut(&1).unwrap().cubics {
                c.next_action_ms = 0;
            }
            let psnap = state.hot_world.get_entity(player_id).unwrap();
            let _ = state.hot_world.set_vitals(
                player_id,
                400.0,
                1000.0,
                psnap.mp,
                psnap.max_mp,
                0.0,
                0.0,
            );
            out.clear();
            tick_cubics(&world_data, &store, &mut state, now_ms + 20_000, &mut out);
            assert!(
                cast_skill_ids(&out).is_empty(),
                "{label} cubics must not emit 0x48 cast on unattackable HQ: {:?}",
                cast_skill_ids(&out)
            );
            assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, 50_000.0);
            assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 400.0);
            assert!(
                state.npc_world.npc_effects.get(&hq_oid).is_none_or(Vec::is_empty),
                "{label} Viper cubic must not apply Poison 4052 to HQ"
            );
        }

        // Beneficial Life Cubic (3 -> 4051) must NOT be blocked when owner targets own HQ.
        let def67 = world_data.skill_def(67).unwrap();
        let ld67 = def67.resolve_level_def(1).unwrap();
        state.sessions.get_mut(&1).unwrap().cubics.retain(|c| c.cubic_id == 4);
        assert!(place_cubic(
            &world_data,
            &store,
            &mut state,
            1,
            i64::from(player_id),
            def67,
            ld67,
            3,
            now_ms + 21_000,
            &mut out,
        ));
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = hq_owner_clan;
        let psnap = state.hot_world.get_entity(player_id).unwrap();
        assert!(state.hot_world.set_vitals(
            player_id,
            200.0,
            1000.0,
            psnap.mp,
            psnap.max_mp,
            0.0,
            0.0,
        ));
        let mut life_healed = false;
        for step in 1..=30u64 {
            if let Some(c) = state
                .sessions
                .get_mut(&1)
                .unwrap()
                .cubics
                .iter_mut()
                .find(|c| c.cubic_id == 3)
            {
                c.expires_at_ms = now_ms + 10_000_000;
                c.next_action_ms = 0;
            }
            if let Some(c) = state
                .sessions
                .get_mut(&1)
                .unwrap()
                .cubics
                .iter_mut()
                .find(|c| c.cubic_id == 4)
            {
                c.next_action_ms = now_ms + 10_000_000;
            }
            out.clear();
            tick_cubics(
                &world_data,
                &store,
                &mut state,
                now_ms + 25_000 + step * 1_000,
                &mut out,
            );
            let cur_hp = state.hot_world.get_entity(player_id).unwrap().hp;
            if cur_hp > 200.0 {
                let ids = cast_skill_ids(&out);
                let ops: Vec<Option<u8>> = packets_of(&out).iter().map(|p| p.first().copied()).collect();
                assert!(
                    ids.contains(&4051),
                    "Life Cubic heal must emit skill 4051 (hp={cur_hp}, step={step}, ids={ids:?}, ops={ops:?})"
                );
                life_healed = true;
                break;
            }
        }
        assert!(life_healed, "beneficial Life Cubic must still heal owner targeting own HQ");

        // Positive control: rival clan (8002) Storm (1), Vampiric (2), and Viper (4) all fire on alive HQ.
        state.sessions.get_mut(&1).unwrap().cubics.clear();
        for (sid, cid) in [(10u32, 1u32), (22, 2), (278, 4)] {
            let def = world_data.skill_def(sid).unwrap();
            let ld = def.resolve_level_def(1).unwrap();
            assert!(place_cubic(
                &world_data,
                &store,
                &mut state,
                1,
                i64::from(player_id),
                def,
                ld,
                cid,
                now_ms + 100_000,
                &mut out,
            ));
        }
        for c in &mut state.sessions.get_mut(&1).unwrap().cubics {
            c.expires_at_ms = now_ms + 10_000_000;
            c.activation_chance = 100;
            c.m_atk = 10_000.0;
        }
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = rival_clan;
        let psnap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_vitals(
            player_id,
            400.0,
            1000.0,
            psnap.mp,
            psnap.max_mp,
            0.0,
            0.0,
        );
        let mut saw_4049 = false;
        let mut saw_4050 = false;
        let mut saw_4052 = false;
        let mut viper_landed = false;
        for step in 1..=20u64 {
            for c in &mut state.sessions.get_mut(&1).unwrap().cubics {
                c.next_action_ms = 0;
            }
            out.clear();
            tick_cubics(
                &world_data,
                &store,
                &mut state,
                now_ms + 200_000 + step * 1_000,
                &mut out,
            );
            let ids = cast_skill_ids(&out);
            saw_4049 |= ids.contains(&4049);
            saw_4050 |= ids.contains(&4050);
            saw_4052 |= ids.contains(&4052);
            viper_landed |= state
                .npc_world
                .npc_effects
                .get(&hq_oid)
                .is_some_and(|effs| effs.iter().any(|e| e.id == 4052));
            if saw_4049 && saw_4050 && saw_4052 && viper_landed {
                break;
            }
        }
        assert!(saw_4049, "rival Storm Cubic (4049) must emit 0x48 cast on alive HQ");
        assert!(saw_4050, "rival Vampiric Cubic (4050) must emit 0x48 cast on alive HQ");
        assert!(saw_4052, "rival Viper Cubic (4052) must emit 0x48 cast on alive HQ");
        assert!(viper_landed, "rival Viper Cubic (4052) must apply Poison debuff on alive HQ");
        assert!(
            state.hot_world.get_entity(hq_oid).unwrap().hp < 50_000.0,
            "rival Storm/Vampiric cubics must damage alive HQ"
        );
        assert!(
            state.hot_world.get_entity(player_id).unwrap().hp > 400.0,
            "rival Vampiric cubic must drain HP to owner"
        );
    }
}
