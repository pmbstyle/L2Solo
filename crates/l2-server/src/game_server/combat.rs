//! Hot-world combat execution: target validation, melee approach & auto-attack loop,
//! NPC retaliation loop, shared `apply_damage`, and death/corpse transitions.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_attack, encode_auto_attack_start, encode_auto_attack_stop,
    encode_console_text, encode_die, encode_magic_skill_launched, encode_move_to_location,
    encode_move_to_pawn, encode_skill_started, encode_stop_move, encode_walk_and_run,
};
use l2_hot_combat_core::{
    action_stop_coords, attack_times, critical_anger_proc, distance_2d,
    sa_critical_drain_cap, sa_critical_drain_heal, sa_proc_triggered,
    is_facing, is_within_range, movement_stop_radius,
    position_context, resolve_melee_hit, DamageTrait, MeleeAttacker, MeleeDefender, PvpDamageKind,
};
use l2_hot_world_core::{
    can_social_assist, evaluate_aggro_target_validity, evaluate_attack_request,
    social_assist_spawn_ready,
    evaluate_festival_swarm_aggro, town_guard_can_engage_flags, AggroDetectionInput,
    AggroTargetClass, AggroTargetState, AggroTargetValidityInput, AttackRequestDecision,
    AttackRequestGate, SocialAssistInput, AGGRO_SCAN_RADIUS, FLAG_ALIVE, FLAG_COMBAT,
    FLAG_FESTIVAL_MEMBER, FLAG_FESTIVAL_MOB, FLAG_FESTIVAL_SWARM, FLAG_HOSTILE, FLAG_RAID_BOSS,
    FLAG_SIEGE_GUARD, FLAG_SILENT_MOVING, FLAG_TOWN_GUARD, NORMAL_AGGRO_MAX_Z,
    PASSIVE_GRAND_BOSS_SELF_ID, SILENT_SIEGE_GUARD_RADIUS, SOCIAL_ASSIST_SCRIPT_SELF_ID,
    TOWN_GUARD_AGGRO_RADIUS,
};

use super::npc_world::NPC_COMBAT_START_DELAY_MS;
use super::skills::{
    handle_skill_use_request, tick_player_skill_approach, tick_player_skill_cast, PlayerActiveCast,
};
use super::*;

mod npc_blow;
pub(super) mod grand;

const PLAYER_STANCE_IDLE_MS: u64 = 15_000;
pub(super) const APPROACH_REPATH_INTERVAL_MS: u64 = 300;
pub(super) const WORLD_CLIENT_VIEW_RADIUS: f64 = 6000.0;
/// `NpcAggro` runs once per second at the 1 Hz C4 AI cadence.
const AGGRO_SWEEP_INTERVAL_MS: u64 = 1000;
/// C4 `SystemMessageId::CANT_SEE_TARGET` ("Cannot see target.").
const SYSMSG_CANT_SEE_TARGET: i32 = 181;

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerApproachState {
    pub target_id: u32,
    pub attack_range: f64,
    pub talk: bool,
    pub next_repath_ms: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerPendingHit {
    pub target_id: u32,
    pub hit_at_ms: u64,
    pub damage: i32,
    pub landed: bool,
    pub critical: bool,
    pub critical_anger_hp_cost: f64,
    pub reflected: i32,
    pub weapon_self_id: u32,
}



#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct WeaponSaProcTrigger {
    pub skill_id: u32,
    pub level: i32,
    pub chance: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct WeaponSaCheapShot {
    pub mp: f64,
    pub chance: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct WeaponSaMiser {
    pub count: u32,
    pub chance: f64,
}

#[derive(Debug, Clone)]
pub(super) struct WeaponSaProcDef {
    pub skill_id: u32,
    pub level: i32,
    pub name: String,
    pub spell: bool,
    pub power: Option<f64>,
    pub buff_time_ms: u64,
    pub semantic: l2_skills_core::skill_rules::SkillSemantic,
}

#[derive(Debug, Clone, Default)]
pub(super) struct WeaponSaProcCatalog {
    pub oncrit: HashMap<u32, WeaponSaProcTrigger>,
    pub oncast: HashMap<u32, WeaponSaProcTrigger>,
    pub cheap_shot: HashMap<u32, WeaponSaCheapShot>,
    pub miser: HashMap<u32, WeaponSaMiser>,
    pub procs: HashMap<(u32, i32), WeaponSaProcDef>,
}

fn parse_sa_proc_trigger(raw: Option<&crate::json::JsonValue>) -> Option<WeaponSaProcTrigger> {
    let obj = raw?.as_object()?;
    let skill_id = obj.get("skillId")?.as_u32()?;
    let level = obj.get("level").and_then(crate::json::JsonValue::as_i64).and_then(|n| i32::try_from(n).ok()).unwrap_or(1);
    let chance = obj
        .get("chance")
        .and_then(crate::json::JsonValue::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)?;
    Some(WeaponSaProcTrigger { skill_id, level, chance })
}

fn parse_sa_proc_def(raw: &crate::json::JsonValue) -> Option<WeaponSaProcDef> {
    let skill_id = raw.get("selfId")?.as_u32()?;
    let level = raw.get("level").and_then(crate::json::JsonValue::as_i64).and_then(|n| i32::try_from(n).ok()).unwrap_or(1);
    let name = raw
        .get("name")
        .and_then(crate::json::JsonValue::as_str)
        .unwrap_or("")
        .to_string();
    let spell = raw.get("spell").and_then(crate::json::JsonValue::as_bool).unwrap_or(false);
    let raw_power = raw
        .get("power")
        .and_then(crate::json::JsonValue::as_f64)
        .filter(|v| v.is_finite());
    let power = raw_power.unwrap_or(0.0);
    let buff_time_ms = raw
        .get("buffTime")
        .and_then(crate::json::JsonValue::as_i64)
        .and_then(|v| u64::try_from(v).ok())
        .unwrap_or(0);
    let mut semantic = l2_skills_core::skill_rules::resolve_rule(
        skill_id as i32,
        level,
        &name,
        power,
        buff_time_ms as f64,
        spell,
        0.0,
    );
    if let Some(sem) = raw.get("semantic").and_then(crate::json::JsonValue::as_object) {
        if let Some(v) = sem.get("isMagic").and_then(crate::json::JsonValue::as_bool) {
            semantic.is_magic = Some(v);
        }
        if let Some(v) = sem.get("baseLandRate").and_then(crate::json::JsonValue::as_f64) {
            semantic.base_land_rate = Some(v);
        }
        if let Some(v) = sem.get("levelDepend").and_then(crate::json::JsonValue::as_f64) {
            semantic.level_depend = Some(v);
        }
        if let Some(v) = sem.get("magicLevel").and_then(crate::json::JsonValue::as_f64) {
            semantic.magic_level = Some(v);
        }
        if let Some(v) = sem.get("durationMs").and_then(crate::json::JsonValue::as_f64) {
            semantic.duration_ms = Some(v);
        }
        if let Some(v) = sem.get("skillType").and_then(crate::json::JsonValue::as_str) {
            semantic.skill_type = v.to_string();
        }
        if let Some(v) = sem.get("effect").and_then(crate::json::JsonValue::as_str) {
            semantic.effect = Some(v.to_string());
        }
        if let Some(v) = sem.get("effectType").and_then(crate::json::JsonValue::as_str) {
            semantic.effect_type = Some(v.to_string());
        }
        if let Some(v) = sem.get("target").and_then(crate::json::JsonValue::as_str) {
            semantic.target = v.to_string();
        }
        if let Some(v) = sem.get("trait").and_then(crate::json::JsonValue::as_str) {
            semantic.trait_name = v.to_string();
            semantic.effect_trait = Some(v.to_string());
        }
        if let Some(v) = sem.get("stackFamily").and_then(crate::json::JsonValue::as_str) {
            semantic.stack_family = Some(v.to_string());
        }
        if let Some(v) = sem.get("stackOrder").and_then(crate::json::JsonValue::as_f64) {
            semantic.stack_order = Some(v);
        }
        if let Some(dot) = sem.get("dot").and_then(crate::json::JsonValue::as_object) {
            let count = dot.get("count").and_then(crate::json::JsonValue::as_i64).and_then(|n| i32::try_from(n).ok()).unwrap_or(1);
            let interval_ms = dot
                .get("intervalMs")
                .and_then(crate::json::JsonValue::as_i64)
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(3000);
            let amount = dot.get("damage").and_then(crate::json::JsonValue::as_f64);
            semantic.dot = Some(l2_skills_core::skill_rules::ResolvedTick {
                count,
                interval_ms,
                amount,
                amount_by_level: &[],
            });
        }
        if let Some(stats) = sem.get("stats").and_then(crate::json::JsonValue::as_object) {
            for (k, v) in stats {
                if let Some(n) = v.as_f64() {
                    if let Some(slot) = semantic.stats.iter_mut().find(|(ek, _)| ek == k) {
                        slot.1 = l2_skills_core::skill_rules::StatValue::Num(n);
                    } else {
                        semantic.stats.push((
                            k.clone(),
                            l2_skills_core::skill_rules::StatValue::Num(n),
                        ));
                    }
                }
            }
        }
        if let Some(bools) = sem.get("boolStats").and_then(crate::json::JsonValue::as_object) {
            for (k, v) in bools {
                if let Some(b) = v.as_bool() {
                    if let Some(slot) = semantic.stats.iter_mut().find(|(ek, _)| ek == k) {
                        slot.1 = l2_skills_core::skill_rules::StatValue::Bool(b);
                    } else {
                        semantic.stats.push((
                            k.clone(),
                            l2_skills_core::skill_rules::StatValue::Bool(b),
                        ));
                    }
                }
            }
        }
    }
    if matches!(skill_id, 3075 | 3079) {
        // Canonical C4 Magic Paralyze semantic (`sa.weapon_procs`).
        semantic.skill_type = "effect".to_string();
        semantic.effect = Some("paralyze".to_string());
        semantic.effect_type = Some("debuff".to_string());
        semantic.target = "enemy".to_string();
        semantic.trait_name = "paralyze".to_string();
        semantic.duration_ms = Some(l2_hot_combat_core::SA_MAGIC_PARALYZE_DURATION_MS);
        semantic.base_land_rate = Some(l2_hot_combat_core::SA_MAGIC_PARALYZE_BASE_LAND_RATE);
        semantic.level_depend = Some(l2_hot_combat_core::SA_MAGIC_PARALYZE_LV_BONUS_RATE);
        semantic.stack_family = Some("paralyze".to_string());
        semantic.stack_order = Some(1.0);
    }
    Some(WeaponSaProcDef {
        skill_id,
        level,
        name,
        spell,
        power: raw_power,
        buff_time_ms,
        semantic,
    })
}

pub(super) fn load_weapon_sa_proc_catalog(data_dir: &std::path::Path) -> WeaponSaProcCatalog {
    let mut cat = WeaponSaProcCatalog::default();
    let path = data_dir.join("Items").join("weapon_sa.json");
    let raw_json = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                eprintln!("l2-server: warning: failed reading {}: {err}", path.display());
            }
            return cat;
        }
    };
    let Ok(root) = crate::json::parse_json(&raw_json) else {
        eprintln!("l2-server: warning: failed parsing {}", path.display());
        return cat;
    };
    {
        if let Some(weapons) = root.get("weapons").and_then(crate::json::JsonValue::as_object) {
            for (key, raw) in weapons {
                let Ok(self_id) = key.parse::<u32>() else {
                    continue;
                };
                if let Some(t) = parse_sa_proc_trigger(raw.get("oncrit")) {
                    cat.oncrit.insert(self_id, t);
                }
                if let Some(t) = parse_sa_proc_trigger(raw.get("oncast")) {
                    cat.oncast.insert(self_id, t);
                }
                if let Some(c) = raw
                    .get("cheapShot")
                    .and_then(crate::json::JsonValue::as_object)
                    .and_then(|obj| {
                        let mp = obj.get("mp")?.as_f64().filter(|v| v.is_finite() && *v >= 0.0)?;
                        let chance = obj
                            .get("chance")
                            .and_then(crate::json::JsonValue::as_f64)
                            .filter(|v| v.is_finite() && *v > 0.0)?;
                        Some(WeaponSaCheapShot { mp, chance })
                    })
                {
                    cat.cheap_shot.insert(self_id, c);
                }
                if let Some(m) = raw
                    .get("miser")
                    .and_then(crate::json::JsonValue::as_object)
                    .and_then(|obj| {
                        let count = obj.get("count")?.as_u32()?;
                        let chance = obj
                            .get("chance")
                            .and_then(crate::json::JsonValue::as_f64)
                            .filter(|v| v.is_finite() && *v > 0.0)?;
                        Some(WeaponSaMiser { count, chance })
                    })
                {
                    cat.miser.insert(self_id, m);
                }
            }
        }
        if let Some(procs_obj) = root.get("procs").and_then(crate::json::JsonValue::as_object) {
            for raw in procs_obj.values() {
                if let Some(def) = parse_sa_proc_def(raw) {
                    cat.procs.insert((def.skill_id, def.level), def);
                }
            }
        }
    }
    cat
}

/// Summary of one loaded weapon SA proc skill definition (`load_weapon_sa_proc_catalog`).
#[derive(Debug, Clone, PartialEq)]
pub struct SaProcSkillProbe {
    pub skill_id: u32,
    pub level: i32,
    pub spell: bool,
    pub skill_type: String,
    pub effect: Option<String>,
    pub effect_type: Option<String>,
    pub target: String,
    pub trait_name: String,
    pub duration_ms: Option<f64>,
    pub base_land_rate: Option<f64>,
    pub level_depend: Option<f64>,
    pub magic_level: Option<f64>,
    pub resist_stat: &'static str,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
}

/// Summary of one loaded weapon SA on-cast/on-crit binding (`load_weapon_sa_proc_catalog`).
#[derive(Debug, Clone, PartialEq)]
pub struct SaProcBindingProbe {
    pub weapon_id: u32,
    pub skill_id: u32,
    pub level: i32,
    pub chance: f64,
}

/// Snapshot returned by [`probe_weapon_sa_proc_catalog`].
#[derive(Debug, Clone, PartialEq)]
pub struct SaProcCatalogProbe {
    pub skills: Vec<SaProcSkillProbe>,
    pub oncast_bindings: Vec<SaProcBindingProbe>,
    pub has_3079_level_3: bool,
}

/// Loads `data/Items/weapon_sa.json` via the production `load_weapon_sa_proc_catalog`
/// loader and exposes the requested proc skills and on-cast bindings for C4 conformance.
pub fn probe_weapon_sa_proc_catalog(
    data_dir: &std::path::Path,
    skill_keys: &[(u32, i32)],
    weapon_ids: &[u32],
) -> SaProcCatalogProbe {
    let cat = load_weapon_sa_proc_catalog(data_dir);
    let mut skills = Vec::new();
    for &(skill_id, level) in skill_keys {
        if let Some(def) = cat.procs.get(&(skill_id, level)) {
            let resist_stat = match l2_c4_rules_core::debuff_resist_stat_code(
                &def.semantic.trait_name,
                def.semantic.effect.as_deref().unwrap_or(""),
            ) {
                l2_c4_rules_core::STAT_CON => "con",
                l2_c4_rules_core::STAT_MEN => "men",
                l2_c4_rules_core::STAT_WIT => "wit",
                _ => "none",
            };
            skills.push(SaProcSkillProbe {
                skill_id: def.skill_id,
                level: def.level,
                spell: def.spell,
                skill_type: def.semantic.skill_type.clone(),
                effect: def.semantic.effect.clone(),
                effect_type: def.semantic.effect_type.clone(),
                target: def.semantic.target.clone(),
                trait_name: def.semantic.trait_name.clone(),
                duration_ms: def.semantic.duration_ms,
                base_land_rate: def.semantic.base_land_rate,
                level_depend: def.semantic.level_depend,
                magic_level: def.semantic.magic_level,
                resist_stat,
                stack_family: def.semantic.stack_family.clone(),
                stack_order: def.semantic.stack_order,
            });
        }
    }
    let mut oncast_bindings = Vec::new();
    for &weapon_id in weapon_ids {
        if let Some(b) = cat.oncast.get(&weapon_id) {
            oncast_bindings.push(SaProcBindingProbe {
                weapon_id,
                skill_id: b.skill_id,
                level: b.level,
                chance: b.chance,
            });
        }
    }
    SaProcCatalogProbe {
        skills,
        oncast_bindings,
        has_3079_level_3: cat.procs.contains_key(&(3079, 3)),
    }
}

pub(super) fn reflect_dam_for_entity(state: &WorldState, entity_id: u32, now_ms: u64) -> f64 {
    if let Some(&conn_id) = state.char_to_conn.get(&i64::from(entity_id)) {
        if let Some(session) = state.sessions.get(&conn_id) {
            let base = session
                .actor
                .as_ref()
                .map(|a| a.combat.reflect_dam)
                .unwrap_or(0.0);
            let active = super::effects::compute_modifiers(&session.effects, now_ms).reflect_dam;
            return base.max(active).max(0.0);
        }
    }
    if let Some(pct) = super::bots::bot_reflect_dam(state, entity_id) {
        return pct;
    }
    state
        .npc_world
        .npc_effects
        .get(&entity_id)
        .map(|effects| super::effects::compute_modifiers(effects, now_ms).reflect_dam.max(0.0))
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Default)]
pub(super) struct PlayerCombatState {
    pub auto_target_id: Option<u32>,
    pub repeat_target_id: Option<u32>,
    pub swing_end_ms: u64,
    pub pending_hit: Option<PlayerPendingHit>,
    /// Extra targets swept by a polearm/cone melee swing (`sa.attack_angle`).
    pub extra_hits: Vec<PlayerPendingHit>,
    pub active_cast: Option<PlayerActiveCast>,
    pub queued_skill: Option<(i32, bool)>,
    pub queued_move: Option<(i32, i32, i32)>,
    pub in_stance: bool,
    pub stance_expires_at_ms: u64,
    /// True when the current swing captured a loaded soulshot at swing start;
    /// the loaded flag is cleared at swing completion even if the swing missed.
    pub swing_with_soulshot: bool,
}

impl PlayerCombatState {
    pub(super) fn clear_pending_hits(&mut self) {
        self.pending_hit = None;
        self.extra_hits.clear();
    }

    pub(super) fn reset(&mut self) {
        self.auto_target_id = None;
        self.repeat_target_id = None;
        self.swing_end_ms = 0;
        self.clear_pending_hits();
        self.active_cast = None;
        self.queued_skill = None;
        self.queued_move = None;
        self.in_stance = false;
        self.stance_expires_at_ms = 0;
        self.swing_with_soulshot = false;
    }

    #[inline]
    pub(super) fn is_active(&self) -> bool {
        self.auto_target_id.is_some()
            || self.repeat_target_id.is_some()
            || self.swing_end_ms > 0
            || self.pending_hit.is_some()
            || !self.extra_hits.is_empty()
            || self.active_cast.is_some()
            || self.in_stance
    }
}

/// Applies `damage` from `attacker_id` to `target_id` (NPC or player) in `WorldState`.
///
/// Updates live HP in `HotWorldEngine`, broadcasts `StatusUpdate` vitals to viewers,
/// triggers NPC combat retaliation (`AutoAttackStart`) when an attackable NPC survives,
/// and handles death (`Die`, corpse decay scheduling, respawn scheduling, and clearing
/// active combat/approaches targeting the dead entity).
///
/// Returns the actual HP damage dealt (`0` if target is missing, dead, or protected at 1 HP).
pub(super) fn apply_damage(
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    apply_damage_inner(
        state,
        attacker_id,
        target_id,
        damage,
        now_ms,
        outbound,
        None,
        false,
        false,
        false,
        None,
    )
}

/// `apply_damage` for live paths that hold the runtime's world/store: after a
/// surviving player's HP changes, refresh HP-percent conditional stats
/// (Rsk. Evasion, Final Frenzy, ...) so `session.actor.combat` stays current.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_with_stats(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    apply_damage_with_stats_flags(
        world_data, store, state, attacker_id, target_id, damage, now_ms, false, false, outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_with_stats_flags(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    is_crit: bool,
    is_magic: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    apply_damage_inner(
        state,
        attacker_id,
        target_id,
        damage,
        now_ms,
        outbound,
        Some((world_data, store)),
        false,
        is_crit,
        is_magic,
        None,
    )
}

#[inline]
pub(super) fn emit_pre_attack(
    state: &mut WorldState,
    pre_attack: Option<(u32, u32, &[u8])>,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some((source_id, extra_owner, atk_pkt)) = pre_attack {
        broadcast_to_npc_viewers(state, source_id, Some(extra_owner), atk_pkt, outbound);
    }
}

/// Applies damage and emits `pre_attack` (`source_npc_id`, `extra_owner_id`,
/// encoded `Attack (0x05)`) strictly before `StatusUpdate`/`Die` only when
/// damage actually commits (preventing both `Attack`-after-`Die` and phantom
/// `Attack` frames when `dealt <= 0`).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_with_pre_attack(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    is_crit: bool,
    is_magic: bool,
    pre_attack: Option<(u32, u32, &[u8])>,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    apply_damage_inner(
        state,
        attacker_id,
        target_id,
        damage,
        now_ms,
        outbound,
        Some((world_data, store)),
        false,
        is_crit,
        is_magic,
        pre_attack,
    )
}

/// `apply_damage_with_stats` for a hot skill hit that carries the C4
/// `OverhitReward` capture (`semantic.overHit`). The damage path records the
/// overhit context on the NPC; the kill-reward path consumes it for the
/// overhit EXP bonus and `SystemMessage 361`.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_with_stats_overhit(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    over_hit_skill: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    apply_damage_with_stats_overhit_flags(
        world_data,
        store,
        state,
        attacker_id,
        target_id,
        damage,
        now_ms,
        over_hit_skill,
        false,
        false,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_with_stats_overhit_flags(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    over_hit_skill: bool,
    is_crit: bool,
    is_magic: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    apply_damage_inner(
        state,
        attacker_id,
        target_id,
        damage,
        now_ms,
        outbound,
        Some((world_data, store)),
        over_hit_skill,
        is_crit,
        is_magic,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_damage_inner(
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    over_hit_skill: bool,
    is_crit: bool,
    is_magic: bool,
    pre_attack: Option<(u32, u32, &[u8])>,
) -> i32 {
    let effective_attacker_id = state
        .npc_world
        .summons
        .get(&attacker_id)
        .map(|s| s.owner_char_id as u32)
        .unwrap_or(attacker_id);
    let effective_target_id = state
        .npc_world
        .summons
        .get(&target_id)
        .map(|s| s.owner_char_id as u32)
        .unwrap_or(target_id);
    if effective_attacker_id != effective_target_id
        && (!super::arena::check_arena_interaction(state, effective_attacker_id, effective_target_id).0
            || super::olympiad::check_olympiad_interaction(
                state,
                effective_attacker_id,
                effective_target_id,
            )
            .is_some_and(|(can_interact, _)| !can_interact))
    {
        return 0;
    }
    if super::arena::is_arena_opponent(state, target_id) {
        return super::arena::apply_damage_to_opponent_with_pre_attack(
            state,
            effective_attacker_id,
            target_id,
            damage,
            pre_attack,
            outbound,
        );
    }
    if super::siege::is_castle_door_id(state, target_id) {
        return super::siege::apply_damage_to_door_with_pre_attack(
            state,
            attacker_id,
            target_id,
            damage,
            pre_attack,
            outbound,
        );
    }
    if super::bots::is_bot_id(state, target_id) {
        return super::bots::apply_damage_to_bot(
            state, attacker_id, target_id, damage, now_ms, outbound, refresh, pre_attack,
        );
    }
    if state.npc_world.npcs.contains_key(&target_id) {
        return apply_damage_to_npc(
            state,
            attacker_id,
            target_id,
            damage,
            now_ms,
            outbound,
            refresh,
            over_hit_skill,
            Credit::Player,
            pre_attack,
        ).dealt;
    }
    apply_damage_to_player(
        refresh,
        state,
        attacker_id,
        target_id,
        PlayerDamage::Attack(damage),
        now_ms,
        is_crit,
        is_magic,
        pre_attack,
        outbound,
    )
}

/// `(acting player level, attacker level)` for a hit's drop context:
/// - direct player hit: the player's actor level is both fields;
/// - summon/pet hit: the owner's actor level (acting player) + summon template level;
/// - other NPC attacker: its template level.
pub(super) fn attacker_drop_levels(state: &WorldState, attacker_id: u32) -> (f64, f64) {
    let attacker_i64 = i64::from(attacker_id);
    if let Some(&conn_id) = state.char_to_conn.get(&attacker_i64) {
        let level = state
            .sessions
            .get(&conn_id)
            .and_then(|session| session.actor.as_ref())
            .map(|actor| f64::from(actor.level.max(1)))
            .unwrap_or(0.0);
        return (level, level);
    }
    if let Some(summon) = state.npc_world.summons.get(&attacker_id) {
        let acting = state
            .char_to_conn
            .get(&summon.owner_char_id)
            .and_then(|&conn_id| state.sessions.get(&conn_id))
            .and_then(|session| session.actor.as_ref())
            .map(|actor| f64::from(actor.level.max(1)))
            .or_else(||super::bots::bot_level_and_clan(&state.sim.living,summon.owner_char_id)
                .map(|(level,_)|f64::from(level.max(1))))
            .unwrap_or(0.0);
        let attacker = state
            .npc_world
            .npcs
            .get(&attacker_id)
            .map(|npc| f64::from(npc.template.level.max(1)))
            .unwrap_or(0.0);
        return (acting, attacker);
    }
    // Autonomous actors have no ConnSession. A zero level would silently
    // discard their damage contribution, including the first tank hit.
    if let Some((level, _)) = super::bots::bot_level_and_clan(&state.sim.living, attacker_i64) {
        let level = f64::from(level.max(1));
        return (level, level);
    }
    let level = state
        .npc_world
        .npcs
        .get(&attacker_id)
        .map(|npc| f64::from(npc.template.level.max(1)))
        .unwrap_or(0.0);
    (0.0, level)
}

/// A companion uses its player's reward hooks. An independent party
/// claims loot after combat returns. Both still use the same world store.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Credit {
    Player,
    #[cfg(feature = "bots")]
    Companion(u32),
    #[cfg(feature = "bots")]
    Autonomous,
}

#[derive(Default)]
pub(super) struct NpcHit {
    pub dealt: i32,
    #[cfg(feature = "bots")]
    pub epic_level: Option<i32>,
}

/// Use the same HP, aggro, over-hit and corpse path for all visible bots.
/// A player party uses the leader's normal reward hooks. A native party
/// consumes its own reward context in bots::hot_bot_combat::rewards.
#[cfg(feature = "bots")]
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_to_npc_from_bot(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_entity_id: u32,
    npc_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
    party_reward_owner: Option<u32>,
    over_hit_skill: bool,
    pre_attack:Option<(u32,u32,&[u8])>,
) -> NpcHit {
    let refresh = Some((world_data, store));
    apply_damage_to_npc(
        state,
        bot_entity_id,
        npc_id,
        damage,
        now_ms,
        outbound,
        refresh,
        over_hit_skill,
        party_reward_owner.map_or(Credit::Autonomous, Credit::Companion),
        pre_attack,
    )
}

/// C4 direct-damage hate scaling (`ATTACKED`): `damage * 100 / (npc_level + 7)`.
#[inline]
pub(super) fn scaled_direct_damage_hate(damage: i32, npc_level: i32) -> f64 {
    if damage <= 0 {
        return 0.0;
    }
    let denom = f64::from(npc_level.max(1).saturating_add(7));
    (f64::from(damage) * 100.0) / denom
}

/// C4 regular raid boss direct-damage hate scaling (`raid_boss_standard::ATTACKED`):
/// `damage * 20_000 / (npc_level + 7)`.
#[inline]
pub(super) fn scaled_raid_direct_damage_hate(damage: i32, npc_level: i32) -> f64 {
    if damage <= 0 {
        return 0.0;
    }
    let denom = f64::from(npc_level.max(1).saturating_add(7));
    (f64::from(damage) * 20_000.0) / denom
}

/// C4 social-assist hate scaling (`CLAN_ATTACKED`): `damage * 30 / (helper_level + 7)`.
#[inline]
pub(super) fn scaled_social_assist_hate(damage: i32, helper_level: i32) -> f64 {
    if damage <= 0 {
        return 0.0;
    }
    let denom = f64::from(helper_level.max(1).saturating_add(7));
    (f64::from(damage) * 30.0) / denom
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_to_npc(
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    over_hit_skill: bool,
    credit: Credit,
    pre_attack: Option<(u32, u32, &[u8])>,
) -> NpcHit {
    #[cfg(feature = "bots")]
    let party_reward_owner = match credit { Credit::Companion(owner) => Some(owner), _ => None };
    #[cfg(not(feature = "bots"))]
    let party_reward_owner = None::<u32>;
    // Keep the store even for actors without a player connection.
    let deps = refresh;
    #[cfg(feature = "bots")]
    let refresh = deps.filter(|_| credit != Credit::Autonomous);
    let (
        is_dead,
        is_killable,
        is_attackable,
        is_raid_boss,
        npc_level,
        corpse_time_ms,
        blueprint,
        npc_self_id,
        npc_spoil,
        summon_owner,
    ) = {
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            return NpcHit::default();
        };
        (
            npc.dead,
            npc.template.is_killable(),
            npc.template.is_attackable(),
            npc.template.raid_boss,
            npc.template.level.max(1),
            npc.template.corpse_time_ms,
            npc.blueprint.clone(),
            npc.template.self_id,
            npc.spoil,
            state
                .npc_world
                .summons
                .get(&npc_id)
                .map(|summon| summon.owner_char_id),
        )
    };
    if is_dead || !super::siege::targets::can_harm(state, attacker_id, npc_id) {
        return NpcHit::default();
    }
    if !l2_hot_combat_core::can_take_damage(&super::effects::npc_impairments(state, npc_id, now_ms)) {
        return NpcHit::default();
    }
    if is_raid_boss && credit == Credit::Player {
        if let Some((world_data, store)) = refresh {
            maybe_apply_raid_anti_strider_curse(
                world_data, store, state, attacker_id, npc_id, now_ms, outbound,
            );
        }
    }
    // `QuestService.onAttack` (kill-adjacent quest hook): deliver the hit with
    // its resolved damage before HP/death state changes, matching
    // `Npc/Generics/ReceivedHit.receivedHit`.
    if credit == Credit::Player && let Some((world_data, store)) = refresh {
        if let Some(conn_id) = super::quests::quest_session_for_attacker(state, attacker_id) {
            super::quests::on_npc_attacked(
                world_data,
                store,
                state,
                conn_id,
                npc_self_id,
                super::quest_adapters::QuestHookTarget {
                    npc_object_id: Some(npc_id),
                    source_id: Some(attacker_id),
                    damage,
                    skill_id: 0,
                    is_party_credit: false,
                },
                outbound,
            );
        }
    }
    // Record drop-context attacker levels before HP/death changes
    // (`Npc/Generics/ReceivedHit`: `dropLastAttackerLevel` + `dropAttackerLevels`).
    // Spoil rolls use the killer/attackers' levels at Sweep time, not the
    // later sweeper's level.
    let (acting_player_level, attacker_level) = attacker_drop_levels(state, party_reward_owner.unwrap_or(attacker_id));
    state
        .npc_world
        .record_drop_attacker_levels(npc_id, acting_player_level, attacker_level);
    let Some(snap) = state.hot_world.get_entity(npc_id) else {
        return NpcHit::default();
    };

    // A spoiled corpse with spoil loot stays sweepable for the extended C4
    // corpse time (`SpoilSweep.corpseTime`) and is flagged in `Die`.
    let sweepable = npc_spoil.is_some_and(|spoil| spoil.spoiled && !spoil.swept)
        && blueprint
            .as_ref()
            .is_some_and(|blueprint| blueprint.has_spoils);

    let min_hp = if is_killable { 0.0f32 } else { 1.0f32 };
    let dmg = damage.max(0) as f32;
    let new_hp = (snap.hp - dmg).max(min_hp);
    let hp_lost = (snap.hp - new_hp).max(0.0).round() as i32;

    #[cfg(feature = "bots")]
    if hp_lost > 0 && let Some(&key) = state.npc_world.siege_runtime.hq_by_object_id.get(&npc_id) {
        let epoch = state.epoch_now_ms();
        if let Some(hq) = state.npc_world.siege_runtime.hqs.get_mut(&key) {
            hq.hit_at = Some(epoch);
        }
    }

    // Record persistent pet damage contribution against attackable NPCs for `pet.damage_share`.
    if is_attackable && hp_lost > 0 {
        let contrib_level = if acting_player_level > 0.0 {
            acting_player_level
        } else {
            attacker_level
        };
        let contrib_owner = state
            .npc_world
            .summons
            .get(&attacker_id)
            .map(|s| s.owner_char_id as u32)
            .unwrap_or(attacker_id);
        #[cfg(feature = "bots")]
        super::bots::competition::accepted(refresh.map(|(w,_)|w),state,contrib_owner,npc_id);
        #[cfg(feature = "bots")]
        super::bots::shared_hunt::hit(state, npc_id, contrib_owner, snap.hp >= snap.max_hp);
        #[cfg(feature = "bots")]
        if is_raid_boss || state.npc_world.minion_leader_by_npc.contains_key(&npc_id) {
            super::bots::party_raid::record(state, contrib_owner, npc_id);
        }
        #[cfg(feature = "bots")]
        if new_hp <= 0. && !is_raid_boss && !state.npc_world.minion_leader_by_npc.contains_key(&npc_id) {
            super::bots::aid::memory::defeated(state,contrib_owner,npc_id);
        }
        state.npc_world.record_npc_damage_contrib(
            npc_id,
            contrib_owner,
            contrib_level,
            f64::from(hp_lost),
        );
    }
    if is_attackable
        && hp_lost > 0
        && state
            .npc_world
            .summons
            .get(&attacker_id)
            .is_some_and(|s| s.is_pet && !s.pet_dead)
    {
        *state
            .npc_world
            .npc_pet_damage
            .entry(npc_id)
            .or_default()
            .entry(attacker_id)
            .or_insert(0.0) += f64::from(hp_lost);
    }

    // `OverhitReward.capture`: remember the current hit as overhit-eligible when
    // the skill has `overHit` and the raw damage overkills the target's HP. Any
    // other hit replaces/clears the context, exactly like `capture` deleting the
    // previous `overhitContext` before evaluating the new hit.
    let overhit = l2_cold_world_core::rewards::capture_overhit(
        over_hit_skill,
        f64::from(dmg),
        f64::from(snap.hp),
        f64::from(snap.max_hp),
    );
    if overhit.eligible {
        state
            .npc_world
            .overhit_context
            .insert(npc_id, (party_reward_owner.unwrap_or(attacker_id), overhit));
    } else {
        state.npc_world.overhit_context.remove(&npc_id);
    }

    let _ = state.hot_world.set_vitals(
        npc_id,
        new_hp,
        snap.max_hp,
        snap.mp,
        snap.max_mp,
        snap.cp,
        snap.max_cp,
    );

    let status_pkt = build_vitals_status_update(
        npc_id as i32,
        f64::from(new_hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        0.0,
        0.0,
    );
    if hp_lost > 0 {
        emit_pre_attack(state, pre_attack, outbound);
    }
    broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &status_pkt, outbound);
    if new_hp > 0.0
        && state
            .npc_world
            .summons
            .get(&npc_id)
            .is_some_and(|s| s.is_pet)
    {
        super::summon::send_summon_status_to_owner(state, npc_id, now_ms, outbound);
    }

    if hp_lost > 0 && matches!(npc_self_id, 12001 | 12002 | 12052 | 12169 | 12173) {
        grand::hit(state, npc_self_id, npc_id, attacker_id, new_hp, snap.max_hp);
    }
    if new_hp > 0.0 {
        // Direct damage wakes a sleeping NPC; only DoT ticks keep it asleep.
        let show = state.npc_world.show_monster_level;
        super::effects::wake_npc_sleep(state, npc_id, now_ms, show, outbound);
    }

    if new_hp <= 0.0 {
        #[cfg(feature = "bots")]
        state.npc_world.hunt_claims.remove(npc_id);
        #[cfg(feature = "bots")]
        if is_raid_boss {
            super::bots::party_raid::defeated(state, npc_id);
        }
        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
            npc.dead = true;
            npc.state_attack = false;
            npc.state_run = false;
            npc.combat = None;
        }
        state.npc_world.npc_effects.remove(&npc_id);
        let is_persistent_pet = state
            .npc_world
            .summons
            .get(&npc_id)
            .is_some_and(|s| s.is_pet);
        if is_persistent_pet {
            // Keep persistent pet corpse in `summons` and `owner_to_summon` so
            // `corpse_pet` resurrection (skill 2179) can target and restore it.
            let (pet_level, pet_exp, owner_char_id) = state
                .npc_world
                .summons
                .get(&npc_id)
                .map(|s| (s.pet_level, s.pet_exp, s.owner_char_id))
                .unwrap_or((1, 0, 0));
            let peace_zone = refresh.is_some_and(|(world_data, _)| {
                world_data.zones.is_in_peace_zone(
                    f64::from(snap.x),
                    f64::from(snap.y),
                    Some(snap.z.round() as i32),
                )
            });
            let (clan_war, siege_battlefield) = super::death::pet_death_war_and_siege(
                state,
                npc_id,
                owner_char_id,
                attacker_id,
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
            );
            let quarter_flag = l2_c4_rules_core::pet_rules::pet_death_war_or_siege_applies(
                peace_zone,
                false,
                clan_war,
                siege_battlefield,
            );
            let death_out = refresh.and_then(|(world_data, _)| {
                let table = world_data.pet_catalog.exp_table(npc_self_id)?;
                l2_c4_rules_core::pet_rules::compute_pet_death_loss(
                    table,
                    l2_c4_rules_core::pet_rules::PetDeathLossInput {
                        level: i64::from(pet_level),
                        exp_before: pet_exp,
                        peace_zone,
                        pvp_flag: quarter_flag,
                        safe_cell: false,
                        recovery: 0.0,
                    },
                )
            });
            let mut leveled_down = false;
            let (new_level, new_exp, lost_exp) = match death_out {
                Some(out) => {
                    leveled_down = out.level_after as i32 != pet_level;
                    (out.level_after as i32, out.exp_after, out.lost_exp)
                }
                None => (pet_level, pet_exp, 0),
            };
            if let Some(s) = state.npc_world.summons.get_mut(&npc_id) {
                s.pet_dead = true;
                s.pending_resurrect = None;
                s.pet_level = new_level.max(1);
                s.pet_exp = new_exp.max(0);
                s.pet_lost_exp = lost_exp.max(0);
                if let Some((world_data, _)) = refresh {
                    let (et, en) =
                        super::summon::pet_exp_bounds(world_data, npc_self_id, new_level.max(1));
                    s.pet_exp_this = et;
                    s.pet_exp_next = en;
                }
            }
            if leveled_down {
                if let Some((world_data, _)) = refresh {
                    if let Some(stats) = world_data.pet_catalog.stats_for(npc_self_id, new_level) {
                        let collision = world_data.pet_catalog.collision_for(npc_self_id);
                        let inv_snapshot = state
                            .npc_world
                            .summons
                            .get(&npc_id)
                            .map(|s| s.pet_inventory.clone())
                            .unwrap_or_default();
                        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
                            let mut tmpl = (*npc.template).clone();
                            super::summon::apply_pet_stats_to_template(
                                &mut tmpl, stats, collision,
                            );
                            super::summon::apply_equipped_pet_gear_to_template(
                                &mut tmpl,
                                npc_self_id,
                                &inv_snapshot,
                            );
                            npc.template = Arc::new(tmpl);
                        }
                        let _ = state.hot_world.set_vitals(
                            npc_id,
                            0.0,
                            stats.max_hp.max(1.0) as f32,
                            snap.mp.min(stats.max_mp.max(0.0) as f32),
                            stats.max_mp.max(0.0) as f32,
                            0.0,
                            0.0,
                        );
                    }
                }
            }
            if let Some((world_data, store)) = refresh {
                let ssq_no_item_drop = world_data
                    .special_zones
                    .ssq_zone_at(f64::from(snap.x), f64::from(snap.y), f64::from(snap.z))
                    .is_some_and(|sz| !sz.item_drop);
                if ssq_no_item_drop {
                    super::summon::persist_pet_state(store, state, npc_id);
                } else {
                    match super::death::drop_pet_items_on_death(
                        world_data,
                        store,
                        state,
                        npc_id,
                        owner_char_id,
                        siege_battlefield,
                        f64::from(snap.x),
                        f64::from(snap.y),
                        f64::from(snap.z),
                        outbound,
                    ) {
                        Ok(0) => super::summon::persist_pet_state(store, state, npc_id),
                        Ok(_) => {}
                        Err(err) => {
                            eprintln!("drop_pet_items_on_death failed for pet {npc_id}: {err}");
                            super::summon::persist_pet_state(store, state, npc_id);
                        }
                    }
                }
            }
            if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) {
                if let Some(info) = super::summon::build_pet_info_packet(state, npc_id, now_ms, 0) {
                    queue_send(&mut state.sessions, owner_conn, &info, outbound);
                }
                if let Some(status) =
                    super::summon::build_pet_status_update_packet(state, npc_id, now_ms)
                {
                    queue_send(&mut state.sessions, owner_conn, &status, outbound);
                }
            }
            state.npc_world.drop_attacker_levels.remove(&npc_id);
            state.npc_world.npc_damage_contrib.remove(&npc_id);
        } else if let Some(s) = state.npc_world.summons.remove(&npc_id) {
            #[cfg(feature="bots")]
            if s.bot_servitor { super::bots::visible_servitors::died(state,s.owner_char_id,npc_id); }
            super::siege::unregister_siege_golem(state, npc_id);
            if state.npc_world.owner_to_summon.get(&s.owner_char_id).copied() == Some(npc_id) {
                state.npc_world.owner_to_summon.remove(&s.owner_char_id);
            }
            // Summons never carry spoil drop context; release it with the
            // summon record instead of waiting for corpse decay.
            state.npc_world.drop_attacker_levels.remove(&npc_id);
            state.npc_world.npc_damage_contrib.remove(&npc_id);
        }
        let _ = state
            .hot_world
            .set_flags(npc_id, snap.flags & !(FLAG_ALIVE | FLAG_COMBAT));
        super::siege::on_siege_npc_killed(state, npc_id, now_ms);

        // Clear active auto-attack/approach of any player targeting the slain NPC.
        for session in state.sessions.values_mut() {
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
        }

        let die_pkt = encode_die(npc_id as i32, sweepable, false, false, false);
        broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &die_pkt, outbound);
        // Non-grand-boss raid bosses despawn all surviving linked minions immediately on death.
        if is_raid_boss
            && l2_world_data::spawn::grand_boss_respawn_hours(npc_self_id).is_none()
        {
            super::npc_world::despawn_linked_minions_of_leader(state, npc_id, outbound);
        }

        // `QuestService.onSummonDeath`: a dying summon reports to its owner's
        // active quests (`NpcDied` handles summons before player kill rewards).
        if let (Some((world_data, store)), Some(owner_char_id)) = (refresh, summon_owner) {
            if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) {
                super::quests::on_summon_death(
                    world_data, store, state, owner_conn, npc_self_id, npc_id, outbound,
                );
            }
        }

        // Player-facing kill side effects: drop/Adena ground items and quest
        // kill credit first (JS Die -> SpawnItem/quest packets), then EXP/SP.
        if let Some((world_data, store)) = refresh {
            let reward_attacker = party_reward_owner.unwrap_or(attacker_id);
            super::kill_rewards::on_npc_killed(
                world_data, store, state, reward_attacker, npc_id, now_ms, outbound,
            );
            super::party_rewards::grant_party_kill_experience(
                world_data, store, state, reward_attacker, npc_id, now_ms, outbound,
            );
        }

        #[cfg(feature = "bots")]
        let epic_level = if credit == Credit::Autonomous
            && let Some((world, _)) = deps
            && world.grand_bosses.by_id.contains_key(&npc_self_id)
        {
            let level = state.npc_world.npcs[&npc_id].template.level;
            let (main, others) = grand::drop_context(state, npc_id, level, acting_player_level);
            Some(l2_cold_world_core::rates::deep_blue_highest_level(main, &others) as i32)
        } else {
            None
        };
        state.npc_world.npc_hate.remove(&npc_id);
        state.npc_world.npc_damage_contrib.remove(&npc_id);
        state.npc_world.npc_skill_cooldowns.remove(&npc_id);
        state.npc_world.npc_last_debuff_at_ms.remove(&npc_id);
        state.npc_world.npc_pathfind_fails.remove(&npc_id);
        state.npc_world.npc_next_randomize_hate_ms.remove(&npc_id);
        state.npc_world.npc_next_minion_timer_ms.remove(&npc_id);
        state.npc_world.npc_sight_history.remove(&npc_id);
        let respawn_delay_opt = blueprint
            .as_ref()
            .and_then(|bp| state.npc_world.compute_respawn_delay_for_npc(Some(npc_id), bp));
        let (base_corpse_ms, effective_sweepable) = if is_persistent_pet {
            (state.sim.config.general.pet_corpse_vanish_ms, false)
        } else {
            (corpse_time_ms, sweepable)
        };
        let death_schedule = l2_world_data::spawn::compute_npc_death_deadlines(
            now_ms,
            base_corpse_ms,
            effective_sweepable,
            respawn_delay_opt.unwrap_or(0),
        );
        if !super::siege::is_passive_siege_structure(state, npc_id) {
            state
                .npc_world
                .schedule_decay(npc_id, death_schedule.decay_at_ms);
        }
        if let (Some(bp), Some(_)) = (blueprint, respawn_delay_opt) {
            let boss_id = bp.template.self_id;
            state
                .npc_world
                .push_scheduled_respawn(Some(npc_id), bp, death_schedule.respawn_at_ms);
            // A live raid kill has one deadline, shared by the NPC queue, SQLite
            // and Observer. Linked guards have no independent world respawn.
            if (is_raid_boss || l2_world_data::spawn::grand_boss_respawn_hours(boss_id).is_some())
                && !state.npc_world.minion_leader_by_npc.contains_key(&npc_id)
            {
                if let Some((_, store)) = deps {
                    let epoch_now = state.epoch_now_ms();
                    let respawn_at_ms = state.sim.epoch_origin_ms.saturating_add(
                        death_schedule.respawn_at_ms.min(i64::MAX as u64) as i64,
                    );
                    if let Ok(st) = store.lock() {
                        if let Err(err) = st.save_raid_boss_respawn(boss_id, respawn_at_ms, epoch_now) {
                            eprintln!("l2-server: failed to persist raid_boss_state for {boss_id}: {err}");
                        }
                    }
                }
            }
        }
        return NpcHit {
            dealt: hp_lost,
            #[cfg(feature = "bots")]
            epic_level,
        };
    }

    if is_attackable && !super::siege::is_passive_siege_structure(state, npc_id) {
        let direct_hate = if is_raid_boss
            && l2_world_data::spawn::grand_boss_respawn_hours(npc_self_id).is_none()
        {
            scaled_raid_direct_damage_hate(hp_lost, npc_level)
        } else {
            scaled_direct_damage_hate(hp_lost, npc_level)
        };
        let best_target = state
            .npc_world
            .record_npc_hate(npc_id, attacker_id, direct_hate);
        if let Some(best) = best_target {
            if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = npc.combat.as_mut() {
                    if c.target_id != best {
                        c.target_id = best;
                        c.combat_active_at_ms = now_ms;
                        c.unreachable_since_ms = None;
                    } else if best == attacker_id {
                        c.combat_active_at_ms = now_ms;
                    }
                }
            }
        }
        // Hate was already recorded above; skip adding a duplicate +1.0 engage point.
        enter_npc_combat_impl(state, npc_id, attacker_id, now_ms, outbound, true, true);
        // Non-lethal hit: raid boss alerts its escort minions; minion alerts its boss + siblings.
        alert_raid_group(state, npc_id, attacker_id, now_ms, outbound);
        // Non-lethal hit: same-clan idle helpers inside `clan.helpRadius` join.
        notify_social_aggro_with_damage(state, npc_id, attacker_id, hp_lost, now_ms, outbound);
    }

    NpcHit { dealt: hp_lost, ..Default::default() }
}

enum PlayerDamage {
    Attack(i32),
    /// A fixed HP loss, or the full sacrifice at the Altar of Sacrifice.
    Trial(Option<u32>),
}

/// Quest 501 takes HP directly, even through CP or Transfer Pain. Keep
/// lethal outcomes on the normal player death and resurrection path.
pub(super) fn alliance_sacrifice_or_poison(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    player: u32,
    damage: Option<u32>,
    out: &mut Vec<OutboundCmd>,
) {
    let now = state.wall_clock.now_ms();
    apply_damage_to_player(
        Some((world, store)), state, player, player, PlayerDamage::Trial(damage),
        now, false, false, None, out,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_damage_to_player(
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    state: &mut WorldState,
    attacker_id: u32,
    player_id: u32,
    damage: PlayerDamage,
    now_ms: u64,
    is_crit: bool,
    is_magic: bool,
    pre_attack: Option<(u32, u32, &[u8])>,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    let Some(&target_conn) = state.char_to_conn.get(&i64::from(player_id)) else {
        return 0;
    };
    let Some(snap) = state.hot_world.get_entity(player_id) else {
        return 0;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        return 0;
    }
    let dmg = match damage {
        PlayerDamage::Trial(None) => snap.hp,
        PlayerDamage::Trial(Some(amount)) => amount as f32,
        PlayerDamage::Attack(amount) => {
            // Fake Death (EffectRestrictions.canAttack / Npc.js fakeDeath gate): a
            // fake-dead player takes no NPC hit even from an in-flight pending swing.
            if state
                .sessions
                .get(&target_conn)
                .is_some_and(super::toggle_skills::is_fake_dead)
            {
                return 0;
            }
            if state
                .sessions
                .get(&target_conn)
                .is_some_and(|s| !l2_hot_combat_core::can_take_damage(&super::effects::player_impairments(s, now_ms)))
            {
                return 0;
            }

            let raw_dmg = amount.max(0) as f32;
            super::summon::apply_transfer_pain(
                refresh,
                state,
                target_conn,
                player_id,
                attacker_id,
                raw_dmg,
                now_ms,
                outbound,
            )
        }
    };
    let attacker_playable = attacker_id != player_id
        && state
            .npc_world
            .npcs
            .get(&attacker_id)
            .is_none_or(|n| n.template.kind == "Summon" || n.template.kind == "Pet");
    let cp_absorbed = if attacker_playable && snap.cp > 0.0 {
        dmg.min(snap.cp)
    } else {
        0.0
    };
    let new_cp = (snap.cp - cp_absorbed).max(0.0);
    let hp_dmg = (dmg - cp_absorbed).max(0.0);
    let new_hp = (snap.hp - hp_dmg).max(0.0);
    let hp_lost = (snap.hp - new_hp).max(0.0).round() as i32;
    if hp_lost > 0 || cp_absorbed > 0.0 {
        let olympiad_attacker_id = state
            .npc_world
            .summons
            .get(&attacker_id)
            .map(|s| s.owner_char_id as u32)
            .unwrap_or(attacker_id);
        #[cfg(feature = "bots")]
        if attacker_playable && state.char_to_conn.contains_key(&i64::from(olympiad_attacker_id))
            && state.sessions.get(&target_conn).is_some_and(|c| c.party_id.is_some())
        {
            let at = state.epoch_now_ms().max(0) as u64;
            super::bots::bot_visibility::threats::hit(
                refresh.map(|(w, _)| w), state, player_id.into(), olympiad_attacker_id.into(), at,
            );
        }
        super::olympiad::on_player_damage(
            state,
            olympiad_attacker_id,
            player_id,
            (hp_dmg + cp_absorbed).round() as i32,
        );
    }
    let _ = state.hot_world.set_vitals(
        player_id,
        new_hp,
        snap.max_hp,
        snap.mp,
        snap.max_mp,
        new_cp,
        snap.max_cp,
    );

    let status_pkt = build_vitals_status_update(
        player_id as i32,
        f64::from(new_hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        f64::from(new_cp),
        f64::from(snap.max_cp),
    );
    if hp_lost > 0 || cp_absorbed > 0.0 {
        emit_pre_attack(state, pre_attack, outbound);
    }
    queue_send(&mut state.sessions, target_conn, &status_pkt, outbound);

    if new_hp > 0.0 && super::effects::wake_player_sleep(state, target_conn) {
        if let Some((world_data, store)) = refresh {
            super::effects::refresh_player_after_effect_change(
                world_data,
                store,
                state,
                target_conn,
                now_ms,
                false,
                outbound,
            );
        } else if let Some(s) = state.sessions.get_mut(&target_conn) {
            s.pending_death_effect_recompute = true;
        }
    }

    if new_hp <= 0.0 {
        let _ = state
            .hot_world
            .set_flags(player_id, snap.flags & !(FLAG_ALIVE | FLAG_COMBAT));
        let _ = state.hot_world.stop_movement(player_id);
        super::arena::on_player_death(state, player_id, attacker_id);
        super::olympiad::on_player_death(state, player_id, attacker_id);
        if let Some((world_data, store)) = refresh {
            let _ = super::death::on_player_died(
                world_data,
                store,
                state,
                target_conn,
                player_id,
                attacker_id,
                now_ms,
                outbound,
            );
        }
        let mut had_effects = false;
        let mut remaining_effects: Vec<super::effects::ActiveEffect> = Vec::new();
        let mut was_in_water = false;
        state.npc_world.saved_positions.remove(&player_id);
        if let Some(session) = state.sessions.get_mut(&target_conn) {
            session.player_approach = None;
            session.pending_resurrect = None;
            #[cfg(feature = "bots")]
            session.rescue_window.new_death();
            session.elemental_seeds.clear();
            session.combat.reset();
            if session.in_water {
                was_in_water = true;
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
            }
            let had_env_mods = (session.env_swamp_move_mul - 1.0).abs() > 1e-6
                || session.env_mother_tree.is_some();
            session.env_swamp_move_mul = 1.0;
            session.env_mother_tree = None;
            session.env_damage_next_ms.clear();
            session.env_poison_next_ms.clear();
            session.env_instant_skill_next_ms.clear();
            let (changed, preserved) =
                super::effects::clear_effects_on_death(&mut session.effects, now_ms);
            if changed {
                session.next_effect_expiry_ms = if preserved {
                    remaining_effects = session.effects.clone();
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
        if was_in_water {
            let gauge_pkt = l2_c4_protocol::game_responses::encode_skill_duration_bar(0, 2, 0);
            queue_send(&mut state.sessions, target_conn, &gauge_pkt, outbound);
        }
        if had_effects {
            let abn =
                super::effects::build_abnormal_status_update_packet(&remaining_effects, now_ms);
            let sb =
                super::effects::build_short_buff_status_update_packet(&remaining_effects, now_ms);
            queue_send(&mut state.sessions, target_conn, &abn, outbound);
            queue_send(&mut state.sessions, target_conn, &sb, outbound);
            super::party::broadcast_party_spelled_for_char(
                state,
                i64::from(player_id),
                now_ms,
                outbound,
            );
        }
        // Die.js `ChargeLifecycle.clear`: drop sonic/force charges on death.
        super::skill_requirements::clear_charges(state, target_conn, outbound);
        let victim_clan_id = state
            .sessions
            .get(&target_conn)
            .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
            .unwrap_or(0);
        let (can_restart_castle, _, _) = super::siege::can_restart_at_castle(
            state,
            victim_clan_id,
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
        );
        let can_restart_hq = super::siege::can_restart_at_hq(
            state,
            victim_clan_id,
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
        )
        .is_some();
        let playable_kill =
            super::death::is_playable_death_source(state, player_id, attacker_id);
        let die_pkt = encode_die(
            player_id as i32,
            false,
            false,
            can_restart_castle,
            can_restart_hq,
        );
        broadcast_to_player_and_viewers(state, target_conn, &die_pkt, outbound);
        super::summon::unsummon_for_owner_with_store(
            state,
            i64::from(player_id),
            refresh.map(|(_, st)| st),
            outbound,
        );
        if let Some((world_data, store)) = refresh {
            super::pvp::on_player_killed_by_player(
                world_data,
                store,
                state,
                attacker_id,
                target_conn,
                now_ms,
                outbound,
            );
            super::pvp::clear_pvp_flag_on_death(
                world_data,
                store,
                state,
                target_conn,
                playable_kill,
                outbound,
            );
        }
        return hp_lost;
    }

    if let Some((world_data, store)) = refresh {
        if (snap.hp - new_hp).abs() > f32::EPSILON {
            super::items::refresh_player_conditional_stats_after_hp_change(
                world_data,
                store,
                state,
                target_conn,
                super::items::HpRefreshChange {
                    old_hp: f64::from(snap.hp),
                    new_hp: f64::from(new_hp),
                    send_status_update: false,
                },
                outbound,
            );
        }
    }

    if attacker_id != player_id {
        if hp_lost > 0 {
            super::skills::maybe_interrupt_player_cast_on_damage(
                state,
                attacker_id,
                target_conn,
                hp_lost,
                is_crit,
                is_magic,
                outbound,
            );
        }
        enter_player_combat_stance(state, target_conn, now_ms, outbound);
    }
    hp_lost
}

/// Casts Raid Anti-Strider Slow (`4258:1`, `-50%` move speed, non-dispellable, 120s)
/// when a Strider-mounted player attacks a living Raid Boss.
pub(super) fn maybe_apply_raid_anti_strider_curse(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(boss_snap) = state.hot_world.get_entity(target_id) else {
        return false;
    };
    if (boss_snap.flags & FLAG_ALIVE) == 0 || (boss_snap.flags & FLAG_RAID_BOSS) == 0 {
        return false;
    }
    let Some(&conn_id) = state.char_to_conn.get(&i64::from(attacker_id)) else {
        return false;
    };
    let should_apply = state.sessions.get(&conn_id).is_some_and(|s| {
        super::summon::is_strider_npc_id(s.mount_npc_id.max(0) as u32)
            && !s.effects.iter().any(|e| {
                e.id == 4258 && e.expires_at_ms.is_none_or(|exp| exp > now_ms)
            })
    });
    if !should_apply {
        return false;
    }
    let sem = l2_skills_core::skill_rules::resolve_rule(
        4258,
        1,
        "Anti Strider Slow",
        0.0,
        0.0,
        false,
        1000.0,
    );
    let duration_ms = sem
        .duration_ms
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| d.round() as u64)
        .unwrap_or(120_000);
    let effect_stats: Vec<(String, f64)> = sem
        .stats
        .iter()
        .filter_map(|(k, v)| match v {
            l2_skills_core::skill_rules::StatValue::Num(n) => Some((k.clone(), *n)),
            _ => None,
        })
        .collect();
    let msu_pkt = encode_skill_started(
        target_id as i32,
        attacker_id as i32,
        4258,
        1,
        0,
        0,
        f64_to_i32(f64::from(boss_snap.x)),
        f64_to_i32(f64::from(boss_snap.y)),
        f64_to_i32(f64::from(boss_snap.z)),
    );
    broadcast_to_npc_viewers(state, target_id, Some(attacker_id), &msu_pkt, outbound);
    let effect = super::effects::ActiveEffect {
        key: sem.effect.unwrap_or_else(|| "anti_strider_slow".to_string()),
        id: 4258,
        level: 1,
        name: "Anti Strider Slow".to_string(),
        kind: l2_hot_combat_core::EffectKind::Debuff,
        category: sem.trait_name,
        stack_family: sem.stack_family,
        stack_order: sem.stack_order.unwrap_or(99.0),
        dispellable: sem.dispellable.unwrap_or(false),
        toggle: false,
        stats: effect_stats,
        conditional_stats: Vec::new(),
        bool_stats: Vec::new(),
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: target_id,
        source_playable: false,
        expires_at_ms: Some(now_ms.saturating_add(duration_ms)),
        sequence: 0,
    };
    super::effects::apply_direct_effect_to_player(
        world_data, store, state, attacker_id, effect, now_ms, outbound,
    )
}

/// Alerts all surviving linked minions when a non-grand-boss raid boss engages,
/// or alerts the living boss and sibling minions when one of its minions is hit.
#[inline]
fn is_regular_raid_boss(tmpl: &crate::data_loader::NpcTemplate) -> bool {
    tmpl.raid_boss && l2_world_data::spawn::grand_boss_respawn_hours(tmpl.self_id).is_none()
}

/// Issues a follow step toward a living raid boss leader (`PARTY_ATTACKED` / `NO_DESIRE` follow).
fn command_minion_follow_leader(
    state: &mut WorldState,
    minion_id: u32,
    leader_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let (Some(msnap), Some(lsnap), Some(run_spd)) = (
        state.hot_world.get_entity(minion_id),
        state.hot_world.get_entity(leader_id),
        state
            .npc_world
            .npcs
            .get(&minion_id)
            .filter(|n| !n.dead)
            .map(|n| n.template.run_spd as f32),
    ) else {
        return;
    };
    let (mx, my, mz) = (f64::from(msnap.x), f64::from(msnap.y), f64::from(msnap.z));
    let (lx, ly, lz) = (f64::from(lsnap.x), f64::from(lsnap.y), f64::from(lsnap.z));
    let dist = distance_2d(mx, my, lx, ly);
    if l2_hot_world_core::npc_ai::raid_minion_exceeds_leash(dist) {
        let head = state.npc_world.npcs.get(&minion_id).map(|n| n.head).unwrap_or(0);
        super::npc_world::teleport_npc_to(
            state,
            minion_id,
            f64_to_i32(lx) + 60,
            f64_to_i32(ly),
            f64_to_i32(lz),
            head,
            outbound,
        );
        return;
    }
    if dist <= 120.0 {
        return;
    }
    let (sx, sy, sz) = action_stop_coords(mx, my, mz, lx, ly, lz, 60.0, false);
    let _ = state
        .hot_world
        .set_destination(minion_id, sx as f32, sy as f32, sz as f32, run_spd);
    let walk_pkt = encode_walk_and_run(minion_id as i32, 1);
    broadcast_to_npc_viewers(state, minion_id, None, &walk_pkt, outbound);
    let mv = encode_move_to_pawn(
        minion_id as i32,
        leader_id as i32,
        60,
        f64_to_i32(mx),
        f64_to_i32(my),
        f64_to_i32(mz),
    );
    broadcast_to_npc_viewers(state, minion_id, None, &mv, outbound);
}

fn alert_raid_group(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let leader_opt = state
        .npc_world
        .minion_leader_by_npc
        .get(&npc_id)
        .copied()
        .or_else(|| {
            state
                .npc_world
                .npcs
                .get(&npc_id)
                .filter(|n| n.template.raid_boss)
                .map(|_| npc_id)
        });
    let Some(leader_id) = leader_opt else {
        return;
    };
    let Some(leader_tmpl_id) = state
        .npc_world
        .npcs
        .get(&leader_id)
        .filter(|n| !n.dead && n.template.raid_boss)
        .map(|n| n.template.self_id)
    else {
        return;
    };
    if l2_world_data::spawn::grand_boss_respawn_hours(leader_tmpl_id).is_some() {
        return;
    }
    if leader_id != npc_id
        && state
            .npc_world
            .npcs
            .get(&leader_id)
            .is_some_and(|n| !n.dead && n.combat.is_none())
    {
        enter_npc_combat_impl(state, leader_id, attacker_id, now_ms, outbound, true, false);
    }
    let siblings = state
        .npc_world
        .minions_by_leader
        .get(&leader_id)
        .cloned()
        .unwrap_or_default();
    for mid in siblings {
        if mid == npc_id {
            continue;
        }
        if state
            .npc_world
            .npcs
            .get(&mid)
            .is_some_and(|n| !n.dead && n.combat.is_none())
        {
            enter_npc_combat_impl(state, mid, attacker_id, now_ms, outbound, true, false);
            if state
                .npc_world
                .npcs
                .get(&mid)
                .is_some_and(|n| !n.dead && n.combat.is_none())
            {
                command_minion_follow_leader(state, mid, leader_id, outbound);
            }
        }
    }
}

#[cfg(test)]
pub(super) fn enter_npc_combat_for_siege_test(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    enter_npc_combat_impl(state, npc_id, attacker_id, now_ms, outbound, true, false);
}

pub(super) fn enter_npc_combat(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    enter_npc_combat_impl(state, npc_id, attacker_id, now_ms, outbound, true, false);
}

/// Engages an attackable NPC without adding the fallback +1.0 engage hate point
/// (caller already recorded skill hate).
pub(super) fn enter_npc_combat_skip_aggro(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    enter_npc_combat_impl(state, npc_id, attacker_id, now_ms, outbound, true, true);
}

/// Re-evaluates an NPC's active combat target from its hate table after a hate
/// add/reduce/remove skill. Switches target when a higher-hated valid actor exists,
/// or cleanly ends the fight when no valid target with positive hate remains.
pub(super) fn retarget_npc_after_aggro_change(
    state: &mut WorldState,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((passive_grand_boss, in_combat)) = state
        .npc_world
        .npcs
        .get(&npc_id)
        .filter(|n| !n.dead)
        .map(|n| (n.template.self_id == PASSIVE_GRAND_BOSS_SELF_ID, n.combat.is_some()))
    else {
        return;
    };
    let npc_siege_guard = state
        .hot_world
        .get_entity(npc_id)
        .is_some_and(|snap| (snap.flags & FLAG_SIEGE_GUARD) != 0);
    if !in_combat {
        return;
    }
    if let Some(best) = pick_engageable_hate_target(
        state,
        npc_id,
        None,
        npc_siege_guard,
        passive_grand_boss,
        false,
    ) {
        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = npc.combat.as_mut() {
                if c.target_id != best {
                    c.target_id = best;
                    c.combat_active_at_ms = now_ms;
                    c.pending_hit = None;
                    c.unreachable_since_ms = None;
                }
            }
        }
    } else {
        end_npc_fight(state, npc_id, outbound);
    }
}

/// Town-guard engagement for red-name players (`TownGuard.engageNearby`):
/// guards are `Guard` kind (not attackable monster templates) and enter combat
/// against a player with positive karma.
pub(super) fn enter_guard_combat(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    enter_npc_combat_impl(state, npc_id, attacker_id, now_ms, outbound, false, false);
}

fn enter_npc_combat_impl(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
    require_attackable: bool,
    skip_aggro: bool,
) {
    enter_npc_combat_with_hate(
        state,
        npc_id,
        attacker_id,
        now_ms,
        outbound,
        require_attackable,
        skip_aggro,
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
fn enter_npc_combat_with_hate(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
    require_attackable: bool,
    skip_aggro: bool,
    initial_hate: f64,
) {
    let attacker_state = match state.char_to_conn.get(&i64::from(attacker_id)) {
        Some(conn_id) => match state.sessions.get(conn_id) {
            None => AggroTargetState::Stale,
            Some(s) if super::toggle_skills::is_fake_dead(s) => AggroTargetState::FakeDead,
            Some(_) => {
                if state
                    .hot_world
                    .get_entity(attacker_id)
                    .is_some_and(|snap| (snap.flags & FLAG_ALIVE) == 0)
                {
                    AggroTargetState::Dead
                } else {
                    AggroTargetState::Alive
                }
            }
        },
        None => match state.hot_world.get_entity(attacker_id) {
            None => AggroTargetState::Offline,
            Some(snap) if (snap.flags & FLAG_ALIVE) == 0 => AggroTargetState::Dead,
            Some(_) => AggroTargetState::Alive,
        },
    };
    let attacker_class = if state.npc_world.summons.contains_key(&attacker_id) {
        AggroTargetClass::Summon
    } else {
        AggroTargetClass::Player
    };
    let npc_siege_guard = state
        .hot_world
        .get_entity(npc_id)
        .is_some_and(|snap| (snap.flags & FLAG_SIEGE_GUARD) != 0);
    let can_guard_attack = npc_siege_guard
        && super::siege::guards::may_hit(state, npc_id, attacker_id);
    let passive_siege_structure = super::siege::is_passive_siege_structure(state, npc_id);
    let already_in_combat = {
        let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) else {
            return;
        };
        let validity = evaluate_aggro_target_validity(&AggroTargetValidityInput {
            target_class: attacker_class,
            state: attacker_state,
            is_self: attacker_id == npc_id,
            siege_guard: npc_siege_guard,
            can_guard_attack,
            passive_grand_boss: npc.template.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
            non_guard_siege_type: passive_siege_structure,
        });
        if npc.dead || (require_attackable && !npc.template.is_attackable()) || !validity.can_engage
        {
            return;
        }
        if let Some(combat) = npc.combat.as_mut() {
            combat.combat_active_at_ms = now_ms;
            if combat.target_id == 0 {
                combat.target_id = attacker_id;
            }
            true
        } else {
            npc.state_run = true;
            npc.state_attack = true;
            npc.combat = Some(super::npc_world::NpcCombatState {
                target_id: attacker_id,
                combat_start_at_ms: now_ms.saturating_add(NPC_COMBAT_START_DELAY_MS),
                combat_active_at_ms: now_ms,
                swing_end_ms: 0,
                pending_hit: None,
                unreachable_since_ms: None,
            });
            false
        }
    };

    if already_in_combat {
        return;
    }

    if initial_hate > 0.0 {
        let _ = state
            .npc_world
            .record_npc_hate(npc_id, attacker_id, initial_hate);
    } else {
        let _ = state
            .npc_world
            .engage_npc_hate(npc_id, attacker_id, skip_aggro);
    }
    if let Some(snap) = state.hot_world.get_entity(npc_id) {
        let _ = state
            .hot_world
            .set_flags(npc_id, snap.flags | FLAG_COMBAT);
    }
    state.npc_world.register_combat_npc(npc_id);

    let walk_pkt = encode_walk_and_run(npc_id as i32, 1);
    let stance_pkt = encode_auto_attack_start(npc_id as i32);
    broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &walk_pkt, outbound);
    broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &stance_pkt, outbound);
    alert_raid_group(state, npc_id, attacker_id, now_ms, outbound);
}

pub(super) fn end_npc_fight(state: &mut WorldState, npc_id: u32, outbound: &mut Vec<OutboundCmd>) {
    let was_moving = state
        .hot_world
        .get_entity(npc_id)
        .is_some_and(|s| (s.flags & l2_hot_world_core::FLAG_MOVING) != 0);
    let _ = state.hot_world.stop_movement(npc_id);

    let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) else {
        return;
    };
    let head = npc.head;
    npc.combat = None;
    npc.state_attack = false;
    npc.state_run = false;

    if let Some(snap) = state.hot_world.get_entity(npc_id) {
        let _ = state
            .hot_world
            .set_flags(npc_id, snap.flags & !FLAG_COMBAT);
        if was_moving {
            let stop_pkt = encode_stop_move(
                npc_id as i32,
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
                head,
            );
            broadcast_to_npc_viewers(state, npc_id, None, &stop_pkt, outbound);
        }
    }

    state.npc_world.npc_pathfind_fails.remove(&npc_id);
    state.npc_world.npc_next_randomize_hate_ms.remove(&npc_id);
    state.npc_world.npc_next_minion_timer_ms.remove(&npc_id);
    state.npc_world.npc_sight_history.remove(&npc_id);
    let stop_stance_pkt = encode_auto_attack_stop(npc_id as i32);
    let walk_pkt = encode_walk_and_run(npc_id as i32, 0);
    broadcast_to_npc_viewers(state, npc_id, None, &stop_stance_pkt, outbound);
    broadcast_to_npc_viewers(state, npc_id, None, &walk_pkt, outbound);
    let follow_leader = state
        .npc_world
        .minion_leader_by_npc
        .get(&npc_id)
        .copied()
        .filter(|lid| {
            state
                .npc_world
                .npcs
                .get(&npc_id)
                .is_some_and(|n| !n.dead)
                && state
                    .npc_world
                    .npcs
                    .get(lid)
                    .is_some_and(|l| !l.dead && is_regular_raid_boss(&l.template))
        });
    let reset_raid = state
        .npc_world
        .npcs
        .get(&npc_id)
        .filter(|n| !n.dead && is_regular_raid_boss(&n.template))
        .and_then(|n| {
            let snap = state.hot_world.get_entity(npc_id)?;
            let away = distance_2d(
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(n.home_x),
                f64::from(n.home_y),
            );
            l2_hot_world_core::npc_ai::raid_boss_exceeds_leash(away).then_some(())
        })
        .is_some();
    if reset_raid {
        super::npc_world::raid_boss_leash_reset_home(state, npc_id, outbound);
    } else if let Some(leader_id) = follow_leader {
        command_minion_follow_leader(state, npc_id, leader_id, outbound);
    } else {
        super::npc_world::npc_return_home_step(state, npc_id, outbound);
    }
}

/// Ends every NPC fight targeting `target_id` (`Npc.abortCombatState` with
/// `preserveAggro: true`, called from `ToggleSkills.startFakeDeath`). Rust NPCs
/// keep no hate list yet, so ending the loop preserves re-engagement once Fake
/// Death is switched off.
pub(super) fn end_npc_fights_targeting(
    state: &mut WorldState,
    target_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    let npc_ids: Vec<u32> = state
        .npc_world
        .npcs
        .iter()
        .filter(|(_, npc)| {
            npc.combat
                .as_ref()
                .is_some_and(|combat| combat.target_id == target_id)
        })
        .map(|(&npc_id, _)| npc_id)
        .collect();
    let now_ms = state.wall_clock.now_ms();
    for &npc_id in &npc_ids {
        let npc_siege_guard = state
            .hot_world
            .get_entity(npc_id)
            .is_some_and(|s| (s.flags & FLAG_SIEGE_GUARD) != 0);
        let passive_grand_boss = state
            .npc_world
            .npcs
            .get(&npc_id)
            .is_some_and(|n| n.template.self_id == PASSIVE_GRAND_BOSS_SELF_ID);
        if let Some(next_target) = pick_engageable_hate_target(
            state,
            npc_id,
            Some(target_id),
            npc_siege_guard,
            passive_grand_boss,
            true,
        ) {
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = n.combat.as_mut() {
                    c.target_id = next_target;
                    c.combat_active_at_ms = now_ms;
                    c.pending_hit = None;
c.unreachable_since_ms = None;
                }
            }
            continue;
        }
        end_npc_fight(state, npc_id, outbound);
        state.npc_world.active_combat_set.remove(&npc_id);
        state
            .npc_world
            .active_combat_npcs
            .retain(|&active_id| active_id != npc_id);
    }
    npc_ids.len()
}

pub(super) fn enter_player_combat_stance(
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    let Some(actor_id) = session.actor.as_ref().map(|a| a.char_id as u32) else {
        return;
    };
    let already = session.combat.in_stance;
    session.combat.in_stance = true;
    session.combat.stance_expires_at_ms = now_ms.saturating_add(PLAYER_STANCE_IDLE_MS);
    if !already {
        if let Some(snap) = state.hot_world.get_entity(actor_id) {
            let _ = state
                .hot_world
                .set_flags(actor_id, snap.flags | FLAG_COMBAT);
        }
        let pkt = encode_auto_attack_start(actor_id as i32);
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    }
}

pub(super) fn cancel_player_attack_and_approach(
    state: &mut WorldState,
    conn_id: u64,
) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.player_approach = None;
        session.skill_approach = None;
        session.pickup_approach = None;
        session.combat.auto_target_id = None;
        session.combat.repeat_target_id = None;
        session.combat.queued_skill = None;
        session.combat.queued_move = None;
    }
}

impl GameRuntime {
    pub(super) fn on_attack_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        ctrl: bool,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        // Fake Death blocks ordinary attacks (EffectRestrictions.canAttack).
        if super::toggle_skills::reject_fake_dead_action(state, conn_id, outbound) {
            return;
        }
        let now_ms = state.wall_clock.now_ms();
        let Some((
            player_id,
            player_radius,
            attack_range,
            is_alive,
            is_seated,
            already_approaching_same,
            viewer_clan,
        )) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let pid = actor.char_id as u32;
                let snap = state.hot_world.get_entity(pid)?;
                let alive = (snap.flags & FLAG_ALIVE) != 0;
                let approaching_same = u32::try_from(target_id)
                    .ok()
                    .is_some_and(|tid| s.player_approach.is_some_and(|a| a.target_id == tid));
                Some((
                    pid,
                    actor.radius,
                    actor.combat.attack_range,
                    alive,
                    actor.seated,
                    approaching_same,
                    actor.clan_id,
                ))
            })
        else {
            return;
        };

        if !is_alive || is_seated {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // C4 Weight Penalty Lv3+ (skill 4270 physical/magic mute) blocks attacks,
        // matching EffectRestrictions.canAttack.
        if super::stat_sources::weight_penalty_blocks_combat_for(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        // C4 control blocks auto-attacks (Stun/Sleep/Paralyze/Fear); physical
        // mute deliberately does NOT, so a doomed monster/player keeps swinging
        // (TON14/L2Solo#193).
        let impairments = state
            .sessions
            .get(&conn_id)
            .map(|s| super::effects::player_impairments(s, now_ms))
            .unwrap_or_default();
        if !l2_hot_combat_core::can_attack(&impairments) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let Ok(target_u32) = u32::try_from(target_id) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        // Giran Arena and Olympiad combat isolation.
        if player_id != target_u32
            && (!super::arena::check_arena_interaction(state, player_id, target_u32).0
                || super::olympiad::check_olympiad_interaction(state, player_id, target_u32)
                    .is_some_and(|(can_interact, _)| !can_interact))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // Ephemeral arena duel opponent target.
        let target_is_arena_opp = super::arena::is_arena_opponent(state, target_u32);
        let target_is_door = !target_is_arena_opp && super::siege::is_castle_door_id(state, target_u32);
        // A visible hot bot target: neutral bots are only attackable with an
        // explicit Ctrl/force attack or when at karma/clan war (matching the
        // RelationChanged auto-attackable bit).
        let target_is_bot = !target_is_arena_opp
            && !target_is_door
            && state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.known_bots.contains(&i64::from(target_id)))
            && super::bots::is_bot_id(state, target_u32);
        let target_player_conn = if !target_is_arena_opp
            && !target_is_door
            && !target_is_bot
            && target_u32 != player_id
            && state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.known_actors.contains(&i64::from(target_id)))
        {
            state.char_to_conn.get(&i64::from(target_id)).copied()
        } else {
            None
        };
        let target_is_player = target_player_conn.is_some();
        let target_is_playable = target_is_bot || target_is_player;
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.mount_npc_id == l2_siege_core::rules::WYVERN_NPC_ID)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let target_karma = if let Some(tconn) = target_player_conn {
            state
                .sessions
                .get(&tconn)
                .and_then(|s| s.actor.as_ref().map(|a| a.karma))
                .unwrap_or(0)
        } else if target_is_bot {
            super::bots::bot_view_karma(state, i64::from(target_id))
        } else {
            0
        };
        // Validate target exists as a visible, living, attackable NPC, door, bot, player, or arena opponent.
        let target_info = if target_is_arena_opp {
            super::arena::opponent_attack_target(state, target_u32)
                .map(|(dead, radius, x, y, z)| (true, dead, radius, x, y, z))
        } else if target_is_door {
            let knows_door = state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.known_doors.contains(&target_u32));
            if knows_door {
                let attacker_pos = state
                    .hot_world
                    .get_entity(player_id)
                    .map(|ps| (f64::from(ps.x), f64::from(ps.y), f64::from(ps.z)));
                super::siege::door_attack_target_for_actor(
                    state,
                    target_u32,
                    viewer_clan,
                    attacker_pos,
                )
                .and_then(|(attackable, dead, radius, x, y, z)| {
                    if attackable {
                        Some((true, dead, radius, x, y, z))
                    } else {
                        None
                    }
                })
            } else {
                None
            }
        } else if target_is_bot {
            let attackable = ctrl
                || super::bots::bot_relation_attackable(
                    state,
                    viewer_clan,
                    i64::from(target_id),
                );
            super::bots::bot_attack_target(state, target_u32)
                .map(|(dead, radius, x, y, z)| (attackable, dead, radius, x, y, z))
        } else if let Some(tconn) = target_player_conn {
            (|| {
                let tactor = state.sessions.get(&tconn)?.actor.as_ref()?;
                let tsnap = state.hot_world.get_entity(target_u32)?;
                let dead = (tsnap.flags & FLAG_ALIVE) == 0;
                let attackable = ctrl
                    || super::pvp::is_player_auto_attackable(
                        &self.world_data,
                        state,
                        conn_id,
                        tconn,
                        now_ms,
                    );
                Some((
                    attackable,
                    dead,
                    tactor.radius,
                    f64::from(tsnap.x),
                    f64::from(tsnap.y),
                    f64::from(tsnap.z),
                ))
            })()
        } else {
            (|| {
                let session = state.sessions.get(&conn_id)?;
                if !session.known_npcs.contains(&target_u32) {
                    return None;
                }
                let npc = state.npc_world.npcs.get(&target_u32)?;
                if super::siege::siege_hq_attackable_by_clan(state, target_u32, viewer_clan)
                    == Some(false)
                {
                    return None;
                }
                let tsnap = state.hot_world.get_entity(target_u32)?;
                Some((
                    npc.template.is_attackable(),
                    npc.dead,
                    npc.template.radius,
                    f64::from(tsnap.x),
                    f64::from(tsnap.y),
                    f64::from(tsnap.z),
                ))
            })()
        };
        let Some((target_attackable, target_dead, target_radius, tx, ty, tz)) = target_info else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let talk_only = !target_is_playable && !target_attackable && !ctrl;
        if talk_only && !l2_hot_combat_core::can_use_basic_action(&impairments) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let required_range = if talk_only {
            npc_dialog::TALK_RANGE
        } else {
            attack_range
        };

        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            return;
        };
        let px = f64::from(psnap.x);
        let py = f64::from(psnap.y);
        let pz = f64::from(psnap.z);
        let in_range = is_within_range(px, py, player_radius, tx, ty, target_radius, required_range);
        let rooted = !l2_hot_combat_core::can_move(&impairments);
        let (has_active_cast, mid_swing) = state
            .sessions
            .get(&conn_id)
            .map(|s| (s.combat.active_cast.is_some(), s.combat.swing_end_ms > now_ms))
            .unwrap_or((false, false));
        // An active cast rejects repeat attack requests without interrupting or queueing.
        if has_active_cast && !target_dead && (!target_is_playable || target_attackable) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let decision = evaluate_attack_request(&AttackRequestGate {
            target_dead,
            can_attack: !target_is_playable || target_attackable,
            blocked: !talk_only && mid_swing,
            rooted,
            in_range,
            same_melee_target: already_approaching_same,
        });
        match decision {
            AttackRequestDecision::Ignore
            | AttackRequestDecision::Reject
            | AttackRequestDecision::ActionFailed => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            AttackRequestDecision::QueueAttack => {
                // C4 peace-zone refusal (`AttackExec.handleUser`): check before queueing.
                if target_is_playable
                    && target_attackable
                    && (super::pvp::refuse_same_cc_attack(
                        state,
                        conn_id,
                        i64::from(player_id),
                        i64::from(target_u32),
                        outbound,
                    ) || super::pvp::refuse_peace_zone_attack(
                        &self.world_data,
                        state,
                        conn_id,
                        player_id,
                        target_karma,
                        (px, py, pz),
                        (tx, ty, tz),
                        outbound,
                    ))
                {
                    return;
                }
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.combat.repeat_target_id = Some(target_u32);
                    session.combat.queued_move = None;
                }
                return;
            }
            AttackRequestDecision::AttackFromAuthoritativePosition
            | AttackRequestDecision::StopAutomationAndAttack => {
                // C4 peace-zone refusal (`AttackExec.handleUser`): a permitted attack on
                // a playable target is refused when either side stands in a peace zone.
                if target_is_playable
                    && target_attackable
                    && (super::pvp::refuse_same_cc_attack(
                        state,
                        conn_id,
                        i64::from(player_id),
                        i64::from(target_u32),
                        outbound,
                    ) || super::pvp::refuse_peace_zone_attack(
                        &self.world_data,
                        state,
                        conn_id,
                        player_id,
                        target_karma,
                        (px, py, pz),
                        (tx, ty, tz),
                        outbound,
                    ))
                {
                    return;
                }
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.player_approach = None;
                    session.skill_approach = None;
                    session.combat.queued_move = None;
                }
            }
        }

        if !in_range {
            begin_player_approach(
                state,
                conn_id,
                player_id,
                target_u32,
                required_range,
                talk_only,
                false,
                now_ms,
                outbound,
            );
            return;
        }

        let _ = state.hot_world.stop_movement(player_id);
        if talk_only {
            npc_dialog::on_npc_talk(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                target_u32,
                outbound,
            );
        } else {
            start_player_melee_swing(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                player_id,
                target_u32,
                now_ms,
                outbound,
            );
        }
    }
}

/// Whether an approach/arrival against `target_id` must satisfy geodata LOS.
/// Matches `start_player_melee_swing` by exempting talk, self, and siege doors
/// (whose anchors can sit on closed geodata cells).
#[inline]
fn approach_needs_los(state: &WorldState, player_id: u32, target_id: u32, talk: bool) -> bool {
    !talk
        && target_id != player_id
        && !state.npc_world.siege_runtime.doors.contains_key(&target_id)
}

/// Returns the next walkable corner waypoint around a geodata obstacle from
/// `from` toward `stop` (skipping `stop` when it lacks LOS to `target`, or
/// falling back to `target` when `stop` fails pathing).
fn next_approach_waypoint(
    geodata: &mut super::geodata::NativeGeodata,
    from: (i32, i32, i32),
    target: (i32, i32, i32),
    stop: (i32, i32, i32),
    stop_has_los: bool,
) -> Option<(i32, i32, i32)> {
    let px = f64::from(from.0);
    let py = f64::from(from.1);
    let from_cell = (from.0 >> 4, from.1 >> 4);
    let pick = |geo: &mut super::geodata::NativeGeodata, pts: Vec<(i32, i32, i32)>| {
        for wp in pts {
            // Skip only waypoints inside the caller's current cell so adjacent
            // corner-clearing cell centers (8..15.9u away from an off-center start)
            // are preserved instead of jumping diagonally into the obstacle corner.
            if (wp.0 >> 4, wp.1 >> 4) == from_cell {
                continue;
            }
            if geo.is_in_virtual_obstacle(wp.0, wp.1) {
                continue;
            }
            let (reached, clamped) = geo.walk_straight_end(from, wp);
            if reached {
                return Some(wp);
            }
            let step_dist = (f64::from(clamped.0) - px).hypot(f64::from(clamped.1) - py);
            if (clamped.0 >> 4, clamped.1 >> 4) != from_cell
                && step_dist >= 1.0
                && !geo.is_in_virtual_obstacle(clamped.0, clamped.1)
            {
                return Some(clamped);
            }
            return None;
        }
        None
    };
    const APPROACH_STOP_GOAL_RADIUS: f64 = 0.0;
    const APPROACH_GOAL_RADIUS: f64 = 48.0;
    const APPROACH_GOAL_Z_TOL: f64 = 64.0;
    // Path to `stop` with exact cell arrival so A* cannot terminate in a
    // blocked pocket up to 48u short and ping-pong against `target` fallback.
    if stop_has_los
        && geodata.is_walkable_stand_point(stop.0, stop.1, stop.2)
        && let Some(pts) = geodata.find_path_with_goal(
            from,
            stop,
            APPROACH_STOP_GOAL_RADIUS,
            APPROACH_GOAL_Z_TOL,
        )
        && let Some(wp) = pick(geodata, pts)
    {
        return Some(wp);
    }
    if (!stop_has_los || stop != target)
        && let Some(pts) =
            geodata.find_path_with_goal(from, target, APPROACH_GOAL_RADIUS, APPROACH_GOAL_Z_TOL)
    {
        return pick(geodata, pts);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn begin_player_approach(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    attack_range: f64,
    talk: bool,
    keep_current_leg: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.sim.vehicles.boat_id_for_char(i64::from(player_id)) != 0 {
        cancel_player_attack_and_approach(state, conn_id);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let (tx, ty, tz, target_radius) = if let Some(tsnap) = state.hot_world.get_entity(target_id) {
        let r = if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
            state
                .sessions
                .get(&tconn)
                .and_then(|s| s.actor.as_ref().map(|a| a.radius))
        } else {
            super::bots::approach_target_radius(state, target_id)
        };
        let Some(r) = r else {
            return;
        };
        (f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z), r)
    } else if let Some((_, _, r, x, y, z)) = super::siege::door_attack_target(state, target_id) {
        (x, y, z, r)
    } else {
        return;
    };
    let Some((player_radius, run_speed, walk_speed, walking, prev_head)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            s.actor
                .as_ref()
                .map(|a| (a.radius, a.run_speed, a.walk_speed, s.walking, a.head))
        })
    else {
        return;
    };

    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let pz = f64::from(psnap.z);

    let eff_range = l2_hot_combat_core::effective_range(player_radius, target_radius, attack_range);
    let move_radius = movement_stop_radius(eff_range);
    let (mut stop_x, mut stop_y, mut stop_z) =
        action_stop_coords(px, py, pz, tx, ty, tz, move_radius, true);

    let px_i = f64_to_i32(px);
    let py_i = f64_to_i32(py);
    let pz_i = f64_to_i32(pz);
    let mut clamped_to_wall = false;
    if state.geodata.has_region_for(px_i, py_i) {
        let tx_i = f64_to_i32(tx);
        let ty_i = f64_to_i32(ty);
        let tz_i = f64_to_i32(tz);
        let scz = state.geodata.floor_z(px_i, py_i, pz_i).unwrap_or(pz_i);
        let dcz = state.geodata.floor_z(stop_x, stop_y, stop_z).unwrap_or(stop_z);
        let tcz = state.geodata.floor_z(tx_i, ty_i, tz_i).unwrap_or(tz_i);
        let needs_los = approach_needs_los(state, player_id, target_id, talk);
        let (straight_ok, (cx, cy, cz)) =
            state.geodata.walk_straight_end((px_i, py_i, scz), (stop_x, stop_y, dcz));
        let stop_has_los =
            !needs_los || state.geodata.has_line_of_sight((stop_x, stop_y, dcz), (tx_i, ty_i, tcz));
        let reached = straight_ok && stop_has_los;
        if !reached {
            let was_moving = (psnap.flags & l2_hot_world_core::FLAG_MOVING) != 0;
            let dest_dist = (f64::from(psnap.dest_x) - px).hypot(f64::from(psnap.dest_y) - py);
            if keep_current_leg && was_moving && dest_dist > 24.0 {
                if let Some(session) = state.sessions.get_mut(&conn_id)
                    && let Some(app) = session.player_approach.as_mut()
                {
                    app.next_repath_ms = now_ms.saturating_add(APPROACH_REPATH_INTERVAL_MS);
                }
                return;
            }
            if let Some((wx, wy, wz)) = next_approach_waypoint(
                &mut state.geodata,
                (px_i, py_i, scz),
                (tx_i, ty_i, tcz),
                (stop_x, stop_y, dcz),
                stop_has_los,
            ) {
                stop_x = wx;
                stop_y = wy;
                stop_z = wz;
                clamped_to_wall = true;
            } else {
                let step_dist = (f64::from(cx) - px).hypot(f64::from(cy) - py);
                if !stop_has_los || step_dist < 16.0 || state.geodata.is_in_virtual_obstacle(cx, cy) {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        session.player_approach = None;
                        session.combat.auto_target_id = None;
                        session.combat.repeat_target_id = None;
                    }
                    let _ = state.hot_world.stop_movement(player_id);
                    if was_moving {
                        let stop = encode_stop_move(
                            player_id as i32,
                            px_i,
                            py_i,
                            pz_i,
                            prev_head,
                        );
                        broadcast_to_player_and_viewers(state, conn_id, &stop, outbound);
                    }
                    if !talk {
                        let msg = encode_console_text(SYSMSG_CANT_SEE_TARGET, &[]);
                        queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    }
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                stop_x = cx;
                stop_y = cy;
                stop_z = cz;
                clamped_to_wall = true;
            }
        }
    }

    let new_head = compute_l2_heading(tx - px, ty - py, prev_head);
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(actor) = session.actor.as_mut() {
            actor.head = new_head;
        }
        session.player_approach = Some(PlayerApproachState {
            target_id,
            attack_range,
            talk,
            next_repath_ms: now_ms.saturating_add(APPROACH_REPATH_INTERVAL_MS),
        });
    }

    let _ = state.hot_world.set_destination(
        player_id,
        stop_x as f32,
        stop_y as f32,
        stop_z as f32,
        if walking { walk_speed } else { run_speed } as f32,
    );

    let move_pkt = if clamped_to_wall {
        encode_move_to_location(
            player_id as i32,
            stop_x,
            stop_y,
            stop_z,
            px_i,
            py_i,
            pz_i,
        )
    } else {
        encode_move_to_pawn(
            player_id as i32,
            target_id as i32,
            f64_to_i32(move_radius),
            px_i,
            py_i,
            pz_i,
        )
    };
    broadcast_to_player_and_viewers(state, conn_id, &move_pkt, outbound);
}

/// Consumes `count` grade-matched arrows, prioritizing equipped arrow stacks
/// over unequipped ones (matching C4 bow auto-attacks and migrated slot-8 saves).
/// Returns the updated `ItemsList (0x1b)` packet on success.
pub(super) fn consume_bow_arrow_stack(
    store: &Arc<Mutex<WorldStore>>,
    player_id: u32,
    expected_arrow: u32,
    count: i64,
) -> Option<Vec<u8>> {
    if expected_arrow == 0 || count <= 0 {
        return None;
    }
    store.lock().ok().and_then(|mut st| {
        let char_id = i64::from(player_id);
        let ch = st.character_by_id(char_id)?;
        let available: i64 = ch
            .items
            .iter()
            .filter(|it| it.self_id == expected_arrow && it.amount > 0)
            .fold(0i64, |acc, it| acc.saturating_add(it.amount));
        if available < count {
            return None;
        }
        let mut candidates: Vec<(i64, bool, i64)> = ch
            .items
            .iter()
            .filter(|it| it.self_id == expected_arrow && it.amount > 0)
            .map(|it| (it.id, it.equipped, it.amount))
            .collect();
        candidates.sort_by_key(|&(_, equipped, _)| !equipped);
        let mut remaining = count;
        for (arrow_obj_id, _, avail) in candidates {
            if remaining <= 0 {
                break;
            }
            let take = remaining.min(avail);
            st.consume_item(char_id, arrow_obj_id, take, true).ok()?;
            remaining -= take;
        }
        if remaining != 0 {
            return None;
        }
        st.character_by_id(char_id)
            .map(|updated| build_items_list_sorted_packet(false, &updated.items))
    })
}

/// Consumes one grade-matched arrow and the bow shot MP cost (with Cheap Shot
/// SA roll once per normal bow attack, matching `BowResources.consume`).
/// Rejects without consuming arrows when MP is insufficient.
fn consume_bow_resources_or_reject(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    const CONSOLE_DEPLETED_MP: i32 = 24;
    const CONSOLE_DEPLETED_ARROWS: i32 = 112;
    let (expected_arrow, weapon_self_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|actor| {
            let rank = super::shots::actor_weapon_rank(world_data, actor);
            let wid = super::shots::equipped_weapon_self_id(actor).unwrap_or(0);
            (
                l2_hot_combat_core::shots::expected_arrow_item_id(rank.as_str()),
                wid,
            )
        })
        .unwrap_or((17, 0));
    let bow_mp = world_data
        .static_world
        .get_item(weapon_self_id)
        .map(|t| t.bow_mp)
        .unwrap_or(0.0);
    let cheap_shot = state
        .sim
        .weapon_sa_procs
        .cheap_shot
        .get(&weapon_self_id)
        .map(|c| (c.mp, c.chance));
    let mp_cost = if bow_mp > 0.0 {
        let normal_mp = i64::from(f64_to_i32(bow_mp).max(0));
        match cheap_shot {
            Some((cheap_mp, chance)) => {
                let roll = state.npc_world.rng.next_f64();
                l2_hot_combat_core::shots::roll_cheap_shot_mp(
                    normal_mp,
                    i64::from(f64_to_i32(cheap_mp).max(0)),
                    chance,
                    roll,
                )
            }
            None => normal_mp,
        }
    } else {
        0
    };
    let reject = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>, caption: i32| {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.auto_target_id = None;
            s.combat.repeat_target_id = None;
            s.player_approach = None;
        }
        let msg = l2_c4_protocol::game_responses::encode_console_text(caption, &[]);
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    };
    let has_arrow = store.lock().ok().is_some_and(|st| {
        st.character_by_id(i64::from(player_id)).is_some_and(|ch| {
            ch.items
                .iter()
                .any(|it| it.self_id == expected_arrow && it.amount > 0)
        })
    });
    if !has_arrow {
        reject(state, outbound, CONSOLE_DEPLETED_ARROWS);
        return false;
    }
    if mp_cost > 0 {
        let Some(snap) = state.hot_world.get_entity(player_id) else {
            reject(state, outbound, CONSOLE_DEPLETED_MP);
            return false;
        };
        if f64::from(snap.mp) < mp_cost as f64 {
            reject(state, outbound, CONSOLE_DEPLETED_MP);
            return false;
        }
    }
    let items_pkt = consume_bow_arrow_stack(store, player_id, expected_arrow, 1);
    let Some(pkt) = items_pkt else {
        reject(state, outbound, CONSOLE_DEPLETED_ARROWS);
        return false;
    };
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    if mp_cost > 0 {
        if let Some(snap) = state.hot_world.get_entity(player_id) {
            let cost_f = i32::try_from(mp_cost)
                .map(f64::from)
                .unwrap_or_else(|_| f64::from(snap.mp));
            #[allow(clippy::cast_possible_truncation)]
            let new_mp = (f64::from(snap.mp) - cost_f).max(0.0) as f32;
            let _ = state.hot_world.set_vitals(
                player_id,
                snap.hp,
                snap.max_hp,
                new_mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
            );
            let status = build_vitals_status_update(
                player_id as i32,
                f64::from(snap.hp),
                f64::from(snap.max_hp),
                f64::from(new_mp),
                f64::from(snap.max_mp),
                f64::from(snap.cp),
                f64::from(snap.max_cp),
            );
            queue_send(&mut state.sessions, conn_id, &status, outbound);
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn start_player_melee_swing(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    if let Some(door) = state.npc_world.siege_runtime.doors.get(&target_id) {
        let Some((combat_stats, prev_head, _weapon_self_id, viewer_clan)) =
            state.sessions.get(&conn_id).and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (a.combat, a.head, a.equipped_weapon_self_id(), a.clan_id))
            })
        else {
            return;
        };
        let px = f64::from(psnap.x);
        let py = f64::from(psnap.y);
        let pz = f64::from(psnap.z);
        let (attackable, dead, _, tx, ty, _tz) = match super::siege::door_attack_target_for_actor(
            state,
            target_id,
            viewer_clan,
            Some((px, py, pz)),
        ) {
            Some(v) => v,
            None => return,
        };
        if !attackable || dead || (psnap.flags & FLAG_ALIVE) == 0 {
            return;
        }
        let door_p_def = door.p_def;
        let weapon_self_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map(PlayerActorView::equipped_weapon_self_id)
            .unwrap_or(0);
        if combat_stats.weapon_kind.is_bow()
            && !consume_bow_resources_or_reject(
                world_data, store, state, conn_id, player_id, outbound,
            )
        {
            return;
        }
        let timing = attack_times(
            f64::from(combat_stats.atk_spd),
            combat_stats.weapon_kind.is_bow(),
            combat_stats.reuse_delay,
            if combat_stats.weapon_kind.is_bow() {
                combat_stats.atk_reuse_mul
            } else {
                1.0
            },
        );
        let raw_dmg = ((combat_stats.p_atk * 70.0) / f64::from(door_p_def.max(1)))
            .round()
            .max(1.0) as i32;
        let hit_at_ms = now_ms.saturating_add(
            u64::try_from(f64_to_i32(timing.draw_ms.round())).unwrap_or(0),
        );
        let (primary_dmg, door_extra_hits, door_extra_pending) =
            if combat_stats.weapon_kind.is_dual_hit() && raw_dmg >= 2 {
                let d1 = raw_dmg / 2;
                let d2 = raw_dmg - d1;
                (
                    d1,
                    vec![l2_c4_protocol::game_responses::AttackHit {
                        target_id: target_id as i32,
                        damage: d2,
                        flags: 0,
                    }],
                    vec![PlayerPendingHit {
                        target_id,
                        hit_at_ms,
                        damage: d2,
                        landed: true,
                        critical: false,
                        reflected: 0,
                        critical_anger_hp_cost: 0.0,
                        weapon_self_id,
                    }],
                )
            } else {
                (raw_dmg, Vec::new(), Vec::new())
            };
        let new_head = compute_l2_heading(tx - px, ty - py, prev_head);
        let swing_end_ms = now_ms.saturating_add(timing.cycle_ms.round() as u64);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            if let Some(a) = s.actor.as_mut() {
                a.head = new_head;
            }
            s.combat.swing_end_ms = swing_end_ms;
            s.combat.auto_target_id = Some(target_id);
            s.combat.pending_hit = Some(PlayerPendingHit {
                target_id,
                hit_at_ms,
                damage: primary_dmg,
                landed: true,
                critical: false,
                reflected: 0,
                critical_anger_hp_cost: 0.0,
                weapon_self_id,
            });
            s.combat.extra_hits = door_extra_pending;
        }
        let atk_pkt = encode_attack(
            player_id as i32,
            target_id as i32,
            primary_dmg,
            0,
            f64_to_i32(px),
            f64_to_i32(py),
            f64_to_i32(pz),
            &door_extra_hits,
        );
        broadcast_to_player_and_viewers(state, conn_id, &atk_pkt, outbound);
        return;
    }
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return;
    };
    let Some((combat_stats, prev_head, weapon_self_id, player_radius, viewer_clan, attacker_party_id)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            s.actor.as_ref().map(|a| {
                (
                    a.combat,
                    a.head,
                    a.equipped_weapon_self_id(),
                    a.radius,
                    a.clan_id,
                    s.party_id,
                )
            })
        })
    else {
        return;
    };
    // Resolve an ephemeral arena opponent, a bot target (real cached gear stats), or an NPC template.
    let target_def = if let Some((dead, head, p_def, evasion, dex)) =
        super::arena::opponent_melee_target(state, target_id)
    {
        (
            dead,
            head,
            MeleeDefender {
                p_def,
                evasion,
                shield_p_def: 0.0,
                shield_rate: 0.0,
                dex: dex as i32,
                max_hp: f64::from(tsnap.max_hp),
                reflect_pct: 0.0,
            },
        )
    } else if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        if target_id == player_id {
            return;
        }
        let Some(ta) = state.sessions.get(&tconn).and_then(|s| s.actor.as_ref()) else {
            return;
        };
        if super::pvp::is_peace_zone_blocked(
            world_data,
            (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
            (f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z)),
        ) {
            return;
        }
        (
            (tsnap.flags & FLAG_ALIVE) == 0,
            ta.head,
            MeleeDefender {
                p_def: ta.combat.p_def,
                evasion: ta.combat.evasion,
                shield_p_def: ta.combat.shield_p_def,
                shield_rate: ta.combat.shield_rate,
                dex: ta.combat.dex,
                max_hp: f64::from(tsnap.max_hp),
                reflect_pct: reflect_dam_for_entity(state, target_id, now_ms),
            },
        )
    } else if let Some(bot) = super::bots::bot_melee_target(state, target_id) {
        (
            bot.dead,
            bot.head,
            MeleeDefender {
                p_def: bot.p_def,
                evasion: bot.evasion,
                shield_p_def: bot.shield_p_def,
                shield_rate: bot.shield_rate,
                dex: bot.dex,
                max_hp: f64::from(tsnap.max_hp),
                reflect_pct: reflect_dam_for_entity(state, target_id, now_ms),
            },
        )
    } else if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        if super::siege::siege_hq_attackable_by_clan(state, target_id, viewer_clan) == Some(false) {
            return;
        }
        (
            npc.dead,
            npc.head,
            damage_modifiers::npc_defense(
                world_data, state, target_id, &npc.template, f64::from(tsnap.max_hp), now_ms,
            ).melee,
        )
    } else {
        return;
    };
    let (target_dead, target_head, defender) = target_def;

    if target_dead || (psnap.flags & FLAG_ALIVE) == 0 {
        return;
    }
    if target_id != player_id {
        let from_pos = (
            f64_to_i32(f64::from(psnap.x)),
            f64_to_i32(f64::from(psnap.y)),
            f64_to_i32(f64::from(psnap.z)),
        );
        let to_pos = (
            f64_to_i32(f64::from(tsnap.x)),
            f64_to_i32(f64::from(tsnap.y)),
            f64_to_i32(f64::from(tsnap.z)),
        );
        if !state.geodata.has_line_of_sight(from_pos, to_pos) {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.combat.auto_target_id = None;
                s.combat.repeat_target_id = None;
            }
            let msg = encode_console_text(SYSMSG_CANT_SEE_TARGET, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    }
    // C4 Raid Curse (4515 Petrification) when attacking a Raid Boss > 8 levels below.
    if let Some((boss_level, true)) = state
        .npc_world
        .npcs
        .get(&target_id)
        .map(|n| (n.template.level, n.template.raid_boss))
    {
        let attacker_level = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.level))
            .unwrap_or(0);
        if l2_c4_rules_core::raid_curse_applies(attacker_level, boss_level) {
            super::effects::apply_raid_curse(
                world_data,
                store,
                state,
                conn_id,
                target_id,
                false,
                now_ms,
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    }
    // Attack.hitModifier(attacker, target) * C4WeaponSA.pvpMultiplier(...):
    // the player's full stat snapshot supplies undead/race bonuses and PvP
    // stats; the target supplies weapon/element weaknesses, race and undead.
    let Some(target_terms) = damage_modifiers::target_hit_terms(state, target_id, now_ms) else {
        return;
    };
    if combat_stats.weapon_kind.is_bow()
        && !consume_bow_resources_or_reject(world_data, store, state, conn_id, player_id, outbound)
    {
        return;
    }
    let modifier = damage_modifiers::combined_damage_modifier(
        false,
        false,
        DamageTrait::None,
        combat_stats.weapon_kind,
        true,
        PvpDamageKind::Melee,
        &combat_stats.damage_modifiers,
        &target_terms,
    );

    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let pz = f64::from(psnap.z);
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let tz = f64::from(tsnap.z);

    let timing = attack_times(
        f64::from(combat_stats.atk_spd),
        combat_stats.weapon_kind.is_bow(),
        combat_stats.reuse_delay,
        if combat_stats.weapon_kind.is_bow() {
            combat_stats.atk_reuse_mul
        } else {
            1.0
        },
    );

    maybe_apply_raid_anti_strider_curse(
        world_data, store, state, player_id, target_id, now_ms, outbound,
    );
    let pos_ctx = position_context(
        px,
        py,
        tx,
        ty,
        target_head,
        super::stat_sources::is_game_night_for(state.npc_world.last_is_night),
    );
    let target_shield_angle = state
        .char_to_conn
        .get(&i64::from(target_id))
        .and_then(|tc| state.sessions.get(tc))
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.combat.shield_def_angle)
        .unwrap_or(l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE);
    let facing = is_facing(tx, ty, target_head, px, py, target_shield_angle);
    // `Attack.meleeHit`: an enabled auto soulshot reloads before the swing;
    // the loaded state is then captured as `swungWithSoulshot` (the miss still
    // discharges it at swing completion).
    super::shots::charge_soulshot_for_swing(
        world_data, store, state, conn_id, player_id, outbound,
    );
    let swung_with_soulshot = state
        .sessions
        .get(&conn_id)
        .is_some_and(|session| session.soulshot_loaded);
    let soulshot_grade_flag = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref())
        .map(|actor| super::shots::actor_weapon_grade_flag(world_data, actor))
        .unwrap_or(0);
    let (critical_anger, anger_hp_cost, _) =
        critical_anger_proc(weapon_self_id, f64::from(psnap.hp));
    let sit_pos = if pos_ctx.behind {
        "behind"
    } else if pos_ctx.front {
        "front"
    } else {
        "side"
    };
    let sit_mods = state
        .sessions
        .get(&conn_id)
        .map(|s| {
            super::effects::compute_situational_modifiers(
                world_data,
                &s.effects,
                now_ms,
                sit_pos,
                combat_stats.weapon_kind,
            )
        })
        .unwrap_or_default();
    let dual_split = combat_stats.weapon_kind.is_dual_hit();
    let attacker = MeleeAttacker {
        p_atk: if dual_split {
            combat_stats.p_atk * 0.5
        } else {
            combat_stats.p_atk
        },
        p_atk_rnd: combat_stats.p_atk_rnd,
        accur: combat_stats.accur,
        crit_rate: (combat_stats.crit_rate * sit_mods.p_crit_rate_mul)
            .clamp(0.0, f64::from(l2_c4_rules_core::MAX_CRIT_RATE)),
        crit_damage_mul: combat_stats.crit_damage_mul * sit_mods.p_crit_damage_mul,
        crit_damage_add: combat_stats.crit_damage_add + sit_mods.p_crit_damage_add,
        critical_anger,
        bow: combat_stats.weapon_kind.is_bow(),
        soulshot: swung_with_soulshot,
        soulshot_grade_flag,
    };
    let outcome = resolve_melee_hit(
        &attacker,
        &defender,
        pos_ctx,
        pz - tz,
        facing,
        modifier,
        &mut state.npc_world.rng,
    );

    let draw_ms = timing.draw_ms.round().max(1.0) as u64;
    let cycle_ms = timing.cycle_ms.round().max(1.0) as u64;
    let hit_at_ms = now_ms.saturating_add(draw_ms);

    let mut additional_hits: Vec<l2_c4_protocol::game_responses::AttackHit> = Vec::new();
    let mut extra_pending: Vec<PlayerPendingHit> = Vec::new();
    if dual_split {
        // C4 Dual Swords & Dual Fists execute 2 independent 50% P.Atk hits in one Attack (0x05).
        let outcome2 = resolve_melee_hit(
            &attacker,
            &defender,
            pos_ctx,
            pz - tz,
            facing,
            modifier,
            &mut state.npc_world.rng,
        );
        additional_hits.push(l2_c4_protocol::game_responses::AttackHit {
            target_id: target_id as i32,
            damage: outcome2.damage,
            flags: outcome2.flags,
        });
        extra_pending.push(PlayerPendingHit {
            target_id,
            hit_at_ms,
            damage: outcome2.damage,
            landed: outcome2.landed,
            critical: outcome2.critical,
            critical_anger_hp_cost: 0.0,
            reflected: if outcome2.landed {
                outcome2.reflected.max(0)
            } else {
                0
            },
            weapon_self_id,
        });
    } else if combat_stats.weapon_kind.is_polearm() && !combat_stats.hit_main_target {
        let angle_deg = world_data
            .weapon_sa
            .get(&weapon_self_id)
            .and_then(|sa| sa.attack_angle)
            .unwrap_or(l2_hot_combat_core::DEFAULT_ATTACK_ANGLE_DEG);
        let max_targets = (l2_hot_combat_core::BASE_POLEARM_MAX_TARGETS
            + combat_stats.atk_count_max_add.round() as i64)
            .max(1) as usize;
        let max_extras = max_targets.saturating_sub(1);
        if max_extras > 0 {
            let primary_deg = if (tx - px).hypot(ty - py) > 1e-6 {
                (ty - py).atan2(tx - px).to_degrees()
            } else {
                f64::from(prev_head) * 360.0 / 65536.0
            };
            // Allow generous collision-radius slack (covering large bosses/dragons) before exact edge-range filtering.
            let scan_r = (combat_stats.attack_range + player_radius + 250.0).max(300.0);
            let mut candidate_ids = state.hot_world.query_npcs_in_radius(px, py, scan_r);
            candidate_ids.extend(state.hot_world.query_actors_in_radius(px, py, scan_r));
            candidate_ids.sort_unstable();
            candidate_ids.dedup();
            let mut chosen: Vec<(f64, u32)> = Vec::new();
            for cand_id in candidate_ids {
                if cand_id == player_id || cand_id == target_id {
                    continue;
                }
                let Some(csnap) = state.hot_world.get_entity(cand_id) else {
                    continue;
                };
                if (csnap.flags & FLAG_ALIVE) == 0 {
                    continue;
                }
                let cx = f64::from(csnap.x);
                let cy = f64::from(csnap.y);
                let cz = f64::from(csnap.z);
                let cand_radius = if let Some(bot) =
                    super::bots::bot_melee_target(state, cand_id)
                {
                    if bot.dead
                        || !super::bots::bot_relation_attackable(
                            state,
                            viewer_clan,
                            i64::from(cand_id),
                        )
                        || super::pvp::is_peace_zone_blocked(
                            world_data,
                            (px, py, pz),
                            (cx, cy, cz),
                        )
                    {
                        continue;
                    }
                    super::bots::bot_skill_target(state, cand_id)
                        .map(|(_, _, _, r)| r)
                        .unwrap_or(10.0)
                } else if let Some(&tconn) = state.char_to_conn.get(&i64::from(cand_id)) {
                    let Some(ta) = state.sessions.get(&tconn).and_then(|ts| ts.actor.as_ref()) else {
                        continue;
                    };
                    if !super::pvp::is_aoe_player_target_hostile(
                        world_data,
                        state,
                        player_id,
                        Some(conn_id),
                        attacker_party_id,
                        cand_id,
                        tconn,
                        (px, py, pz),
                        (cx, cy, cz),
                        false,
                        now_ms,
                    ) {
                        continue;
                    }
                    ta.radius
                } else if let Some(npc) = state.npc_world.npcs.get(&cand_id) {
                    if npc.dead
                        || !super::siege::is_npc_attackable_by_clan(
                            state,
                            cand_id,
                            viewer_clan,
                            npc.template.is_attackable(),
                        )
                    {
                        continue;
                    }
                    npc.template.radius
                } else {
                    continue;
                };
                if !is_within_range(
                    px,
                    py,
                    player_radius,
                    cx,
                    cy,
                    cand_radius,
                    combat_stats.attack_range,
                ) {
                    continue;
                }
                let offset_deg = if (cx - px).hypot(cy - py) > 1e-6 {
                    (cy - py).atan2(cx - px).to_degrees() - primary_deg
                } else {
                    0.0
                };
                if !l2_hot_combat_core::attack_angle_facing(angle_deg, offset_deg) {
                    continue;
                }
                if !state.geodata.has_line_of_sight(
                    (f64_to_i32(px), f64_to_i32(py), f64_to_i32(pz)),
                    (f64_to_i32(cx), f64_to_i32(cy), f64_to_i32(cz)),
                ) {
                    continue;
                }
                let d2 = (cx - px) * (cx - px) + (cy - py) * (cy - py);
                chosen.push((d2, cand_id));
            }
            chosen.sort_by(|a, b| {
                a.0.partial_cmp(&b.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.cmp(&b.1))
            });
            chosen.truncate(max_extras);
            // Enforce Raid Boss level-gap curse (4515) on LOS-clear secondary cleave targets.
            let attacker_level = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.level))
                .unwrap_or(0);
            if let Some(&(_, boss_id)) = chosen.iter().find(|&&(_, cid)| {
                state.npc_world.npcs.get(&cid).is_some_and(|n| {
                    !n.dead
                        && n.template.raid_boss
                        && l2_c4_rules_core::raid_curse_applies(attacker_level, n.template.level)
                })
            }) {
                super::effects::apply_raid_curse(
                    world_data,
                    store,
                    state,
                    conn_id,
                    boss_id,
                    false,
                    now_ms,
                    outbound,
                );
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            for (_, cand_id) in chosen {
                let Some(csnap) = state.hot_world.get_entity(cand_id) else {
                    continue;
                };
                let (cand_head, cand_defender) = if let Some(bot) =
                    super::bots::bot_melee_target(state, cand_id)
                {
                    (
                        bot.head,
                        MeleeDefender {
                            p_def: bot.p_def,
                            evasion: bot.evasion,
                            shield_p_def: bot.shield_p_def,
                            shield_rate: bot.shield_rate,
                            dex: bot.dex,
                            max_hp: f64::from(csnap.max_hp),
                            reflect_pct: reflect_dam_for_entity(state, cand_id, now_ms),
                        },
                    )
                } else if let Some(&tconn) = state.char_to_conn.get(&i64::from(cand_id)) {
                    let Some(ta) = state.sessions.get(&tconn).and_then(|s| s.actor.as_ref()) else {
                        continue;
                    };
                    (
                        ta.head,
                        MeleeDefender {
                            p_def: ta.combat.p_def,
                            evasion: ta.combat.evasion,
                            shield_p_def: ta.combat.shield_p_def,
                            shield_rate: ta.combat.shield_rate,
                            dex: ta.combat.dex,
                            max_hp: f64::from(csnap.max_hp),
                            reflect_pct: reflect_dam_for_entity(state, cand_id, now_ms),
                        },
                    )
                } else if let Some(npc) = state.npc_world.npcs.get(&cand_id) {
                    (
                        npc.head,
                        damage_modifiers::npc_defense(
                            world_data, state, cand_id, &npc.template, f64::from(csnap.max_hp), now_ms,
                        ).melee,
                    )
                } else {
                    continue;
                };
                let Some(cand_terms) = damage_modifiers::target_hit_terms(state, cand_id, now_ms)
                else {
                    continue;
                };
                let cand_mod = damage_modifiers::combined_damage_modifier(
                    false,
                    false,
                    DamageTrait::None,
                    combat_stats.weapon_kind,
                    true,
                    PvpDamageKind::Melee,
                    &combat_stats.damage_modifiers,
                    &cand_terms,
                );
                let cx = f64::from(csnap.x);
                let cy = f64::from(csnap.y);
                let cz = f64::from(csnap.z);
                let cand_pos_ctx = position_context(
                    px,
                    py,
                    cx,
                    cy,
                    cand_head,
                    super::stat_sources::is_game_night_for(state.npc_world.last_is_night),
                );
                let cand_shield_angle = state
                    .char_to_conn
                    .get(&i64::from(cand_id))
                    .and_then(|tc| state.sessions.get(tc))
                    .and_then(|s| s.actor.as_ref())
                    .map(|a| a.combat.shield_def_angle)
                    .unwrap_or(l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE);
                let cand_facing = is_facing(cx, cy, cand_head, px, py, cand_shield_angle);
                let cand_outcome = resolve_melee_hit(
                    &attacker,
                    &cand_defender,
                    cand_pos_ctx,
                    pz - cz,
                    cand_facing,
                    cand_mod,
                    &mut state.npc_world.rng,
                );
                additional_hits.push(l2_c4_protocol::game_responses::AttackHit {
                    target_id: cand_id as i32,
                    damage: cand_outcome.damage,
                    flags: cand_outcome.flags,
                });
                extra_pending.push(PlayerPendingHit {
                    target_id: cand_id,
                    hit_at_ms,
                    damage: cand_outcome.damage,
                    landed: cand_outcome.landed,
                    critical: cand_outcome.critical,
                    critical_anger_hp_cost: 0.0,
                    reflected: if cand_outcome.landed {
                        cand_outcome.reflected.max(0)
                    } else {
                        0
                    },
                    weapon_self_id,
                });
            }
        }
    }

    let atk_pkt = encode_attack(
        player_id as i32,
        target_id as i32,
        outcome.damage,
        outcome.flags,
        f64_to_i32(px),
        f64_to_i32(py),
        f64_to_i32(pz),
        &additional_hits,
    );
    broadcast_to_player_and_viewers(state, conn_id, &atk_pkt, outbound);

    #[cfg(feature = "bots")]
    {
        super::bots::competition::accepted(Some(world_data),state,player_id,target_id);
        for extra in &extra_pending {
            super::bots::competition::accepted(Some(world_data),state,player_id,extra.target_id);
        }
    }
    let extra_playable_targets: Vec<u32> = extra_pending
        .iter()
        .map(|h| h.target_id)
        .filter(|&id| {
            id != target_id
                && (super::bots::is_bot_id(state, id)
                    || (id != player_id && state.char_to_conn.contains_key(&i64::from(id))))
        })
        .collect();
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.auto_target_id = Some(target_id);
        session.combat.repeat_target_id = None;
        session.combat.swing_end_ms = now_ms.saturating_add(cycle_ms);
        session.combat.pending_hit = Some(PlayerPendingHit {
            target_id,
            hit_at_ms,
            damage: outcome.damage,
            landed: outcome.landed,
            critical: outcome.critical,
            critical_anger_hp_cost: if outcome.landed && outcome.critical && anger_hp_cost > 0.0 {
                anger_hp_cost
            } else {
                0.0
            },
            reflected: if outcome.landed { outcome.reflected.max(0) } else { 0 },
            weapon_self_id,
        });
        session.combat.extra_hits = extra_pending;
        session.combat.swing_with_soulshot = swung_with_soulshot;
    }
    // C4 sets the PvP flag at the swing, before it is known to land
    // (`Attack.meleeHit` -> `PvpFlag.attack`).
    super::pvp::mark_attack_on_playable(
        world_data, store, state, conn_id, player_id, target_id, now_ms, outbound,
    );
    for playable_id in extra_playable_targets {
        super::pvp::mark_attack_on_playable(
            world_data, store, state, conn_id, player_id, playable_id, now_ms, outbound,
        );
    }
}

/// Whether `session`'s actor is hidden from ordinary monster aggro via a
/// `silentMoving` effect (Silent Move / Chameleon Rest / Dance of Shadow).
fn session_is_silent_moving(session: &ConnSession, now_ms: u64) -> bool {
    // Toggle skills (Silent Move, Rest of Chameleon) carry the flag both in
    // their toggle state and as a boolean effect stat; other stealth effects
    // (Dance of Shadow) may build `silentMoving` as a bool or numeric stat.
    super::toggle_skills::is_silent_moving(session)
        || session.effects.iter().any(|eff| {
            eff.expires_at_ms.is_none_or(|exp| exp > now_ms)
                && (eff
                    .bool_stats
                    .iter()
                    .any(|(key, value)| key == "silentMoving" && *value)
                    || eff
                        .stats
                        .iter()
                        .any(|(key, value)| key == "silentMoving" && *value != 0.0))
        })
}

/// 1 Hz C4 auto-aggro sweep (`NpcAggro.tickLiveActors`): live players pull
/// eligible hostile NPCs inside their C4 aggro range. Range, Z tolerance,
/// spawn grace, Silent Move/raid-boss, festival gating, town-guard exclusion,
/// and geodata LOS are evaluated by `HotWorldEngine::sweep_aggro_with_los_coords`;
/// the hot-world Silent Move flag is kept in sync with the player's active
/// effects before each sweep.
pub(super) fn tick_npc_aggro(state: &mut WorldState, now_ms: u64, outbound: &mut Vec<OutboundCmd>) {
    // LookNeighbor empty-region skip: when neither players nor summons are live, skip scan.
    if state.char_to_conn.is_empty() && state.npc_world.summons.is_empty() {
        return;
    }
    let silent_updates: Vec<(u32, bool)> = state
        .sessions
        .values()
        .filter_map(|session| {
            if session.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = session.actor.as_ref()?;
            let player_id = actor.char_id as u32;
            let base_silent = session_is_silent_moving(session, now_ms);
            let avoid_pct = super::effects::compute_modifiers(&session.effects, now_ms)
                .avoid_agro_pct;
            Some((player_id, base_silent || avoid_pct >= 100.0))
        })
        .collect();
    for (player_id, silent) in silent_updates {
        if let Some(snap) = state.hot_world.get_entity(player_id) {
            let is_silent = (snap.flags & FLAG_SILENT_MOVING) != 0;
            if is_silent != silent {
                let flags = if silent {
                    snap.flags | FLAG_SILENT_MOVING
                } else {
                    snap.flags & !FLAG_SILENT_MOVING
                };
                let _ = state.hot_world.set_flags(player_id, flags);
            }
        }
    }

    let geodata = &mut state.geodata;
    let pairs = l2_hot_world_core::HotWorldEngine::sweep_aggro_with_los_coords(
        &mut state.hot_world,
        now_ms,
        AGGRO_SCAN_RADIUS as f32,
        NORMAL_AGGRO_MAX_Z as f32,
        SILENT_SIEGE_GUARD_RADIUS as f32,
        |_actor_id, (ax, ay, az), _npc_id, (nx, ny, nz)| {
            geodata.has_line_of_sight(
                (nx.round() as i32, ny.round() as i32, nz.round() as i32),
                (ax.round() as i32, ay.round() as i32, az.round() as i32),
            )
        },
    );
    for (actor_id, npc_id) in pairs {
        let actor_i64 = i64::from(actor_id);
        let Some(&conn_id) = state.char_to_conn.get(&actor_i64) else {
            // Session-less hot bots are skipped here; live player summons carry
            // `FLAG_NPC` and are scanned separately below.
            continue;
        };
        let live = state.sessions.get(&conn_id).is_some_and(|session| {
            session.phase == ConnPhase::InWorld
                && session.pending_appear.is_none()
                && !super::toggle_skills::is_fake_dead(session)
                && session
                    .actor
                    .as_ref()
                    .is_some_and(|actor| actor.char_id == actor_i64)
        }) && state
            .hot_world
            .get_entity(actor_id)
            .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
        if !live {
            continue;
        }
        if let (Some(asnap), Some(nsnap)) = (
            state.hot_world.get_entity(actor_id),
            state.hot_world.get_entity(npc_id),
        ) {
            if (nsnap.flags & FLAG_SIEGE_GUARD) != 0
                && !super::siege::siege_guard_can_attack_target(state, npc_id, actor_id)
            {
                continue;
            }
            let festival_mob = (nsnap.flags & FLAG_FESTIVAL_MOB) != 0;
            let festival_swarm = (nsnap.flags & FLAG_FESTIVAL_SWARM) != 0;
            if festival_mob || festival_swarm {
                let dx = f64::from(nsnap.x) - f64::from(asnap.x);
                let dy = f64::from(nsnap.y) - f64::from(asnap.y);
                let dz = f64::from(nsnap.z) - f64::from(asnap.z);
                if !evaluate_festival_swarm_aggro(&AggroDetectionInput {
                    hostile: (nsnap.flags & FLAG_HOSTILE) != 0,
                    town_guard: (nsnap.flags & FLAG_TOWN_GUARD) != 0,
                    dead: (nsnap.flags & FLAG_ALIVE) == 0,
                    in_combat: (nsnap.flags & FLAG_COMBAT) != 0,
                    // `sweep_aggro_with_los_coords` already enforced `aggro_eligible_at_ms <= now_ms` and LOS.
                    eligible: true,
                    silent: (asnap.flags & FLAG_SILENT_MOVING) != 0,
                    raid_boss: (nsnap.flags & FLAG_RAID_BOSS) != 0,
                    siege_guard: (nsnap.flags & FLAG_SIEGE_GUARD) != 0,
                    festival_active: festival_mob,
                    festival_member: (asnap.flags & FLAG_FESTIVAL_MEMBER) != 0,
                    festival_swarm,
                    base_range: f64::from(nsnap.aggro_radius),
                    attack_range: None,
                    horizontal: dx.hypot(dy),
                    dz,
                    los: true,
                }) {
                    continue;
                }
            }
        }
        if let (Some(npc), Some(asnap)) = (
            state.npc_world.npcs.get(&npc_id),
            state.hot_world.get_entity(actor_id),
        ) {
            if !super::npc_world::target_in_npc_spawn_territory(
                npc,
                f64::from(asnap.x),
                f64::from(asnap.y),
                f64::from(asnap.z),
            ) {
                continue;
            }
        }
        enter_npc_combat(state, npc_id, actor_id, now_ms, outbound);
    }

    // Live player-owned summons/pets carry `FLAG_NPC` so `sweep_aggro_with_los_coords`
    // skips them; scan nearby idle hostile NPCs against live summons explicitly.
    if !state.npc_world.summons.is_empty() {
        let mut live_summons: Vec<(u32, f32, f32, f32, bool)> = state
            .npc_world
            .summons
            .iter()
            .filter_map(|(&summon_id, summon)| {
                if summon.pet_dead {
                    return None;
                }
                let owner_conn = state.char_to_conn.get(&summon.owner_char_id)?;
                let owner_sess = state.sessions.get(owner_conn)?;
                if owner_sess.phase != ConnPhase::InWorld {
                    return None;
                }
                let ssnap = state.hot_world.get_entity(summon_id)?;
                if (ssnap.flags & FLAG_ALIVE) == 0 {
                    return None;
                }
                let fest_member = (ssnap.flags & FLAG_FESTIVAL_MEMBER) != 0;
                Some((summon_id, ssnap.x, ssnap.y, ssnap.z, fest_member))
            })
            .collect();
        live_summons.sort_unstable_by_key(|&(id, _, _, _, _)| id);
        let mut summon_pairs: Vec<(u32, u32)> = Vec::new();
        for (summon_id, sx_f, sy_f, sz_f, fest_member) in live_summons {
            let sx = f64::from(sx_f);
            let sy = f64::from(sy_f);
            let sz = f64::from(sz_f);
            let mut candidates = state.aoi_grid.query_radius(sx, sy, AGGRO_SCAN_RADIUS);
            candidates.sort_unstable();
            for npc_id in candidates {
                if npc_id == summon_id {
                    continue;
                }
                let Some(nsnap) = state.hot_world.get_entity(npc_id) else {
                    continue;
                };
                if (nsnap.flags & (FLAG_ALIVE | FLAG_HOSTILE)) != (FLAG_ALIVE | FLAG_HOSTILE)
                    || (nsnap.flags & (FLAG_COMBAT | FLAG_TOWN_GUARD)) != 0
                    || state
                        .hot_world
                        .aggro_eligible_at_ms(npc_id)
                        .is_some_and(|at| at > now_ms)
                {
                    continue;
                }
                let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
                    continue;
                };
                if npc.dead || npc.combat.is_some() || !npc.template.is_attackable() {
                    continue;
                }
                let festival_mob = (nsnap.flags & FLAG_FESTIVAL_MOB) != 0;
                let festival_swarm = (nsnap.flags & FLAG_FESTIVAL_SWARM) != 0;
                let mut range = f64::from(nsnap.aggro_radius);
                if festival_mob {
                    if !fest_member {
                        continue;
                    }
                    if festival_swarm {
                        range = l2_hot_world_core::aggro_rules::FESTIVAL_SWARM_AGGRO_RANGE;
                    }
                }
                if range <= 0.0 {
                    continue;
                }
                let dx = f64::from(nsnap.x) - sx;
                let dy = f64::from(nsnap.y) - sy;
                let dz = f64::from(nsnap.z) - sz;
                let horiz_sq = dx * dx + dy * dy;
                let siege_guard = (nsnap.flags & FLAG_SIEGE_GUARD) != 0;
                if siege_guard {
                    if horiz_sq + dz * dz > range * range
                        || !super::siege::siege_guard_can_attack_target(state, npc_id, summon_id)
                    {
                        continue;
                    }
                } else if horiz_sq > range * range || dz.abs() > NORMAL_AGGRO_MAX_Z {
                    continue;
                }
                if !super::npc_world::target_in_npc_spawn_territory(npc, sx, sy, sz) {
                    continue;
                }
                if !state.geodata.has_line_of_sight(
                    (
                        nsnap.x.round() as i32,
                        nsnap.y.round() as i32,
                        nsnap.z.round() as i32,
                    ),
                    (sx_f.round() as i32, sy_f.round() as i32, sz_f.round() as i32),
                ) {
                    continue;
                }
                summon_pairs.push((summon_id, npc_id));
            }
        }
        for (summon_id, npc_id) in summon_pairs {
            enter_npc_combat(state, npc_id, summon_id, now_ms, outbound);
        }
    }

    // Town guards engage red-name players (`NpcAggro.engageGuards` ->
    // `TownGuard.engageNearby`): positive-karma actors within 1000u (2D, no Z
    // gate in the reference); guards already in combat or dead are skipped.
    let red_actors: Vec<(u32, i32)> = state
        .sessions
        .values()
        .filter_map(|session| {
            if session.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = session.actor.as_ref()?;
            ((actor.karma > 0) && !super::toggle_skills::is_fake_dead(session))
                .then_some((actor.char_id as u32, actor.karma))
        })
        .collect();
    for (actor_id, actor_karma) in red_actors {
        let Some(psnap) = state.hot_world.get_entity(actor_id) else {
            continue;
        };
        if (psnap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let px = f64::from(psnap.x);
        let py = f64::from(psnap.y);
        for guard_id in state
            .aoi_grid
            .query_radius(px, py, TOWN_GUARD_AGGRO_RADIUS)
        {
            let Some(npc) = state.npc_world.npcs.get(&guard_id) else {
                continue;
            };
            let Some(gsnap) = state.hot_world.get_entity(guard_id) else {
                continue;
            };
            let dx = f64::from(gsnap.x) - px;
            let dy = f64::from(gsnap.y) - py;
            if !town_guard_can_engage_flags(
                (gsnap.flags & FLAG_TOWN_GUARD) != 0,
                (gsnap.flags & FLAG_SIEGE_GUARD) != 0,
                actor_karma,
                dx * dx + dy * dy,
                npc.dead || (gsnap.flags & FLAG_ALIVE) == 0,
                npc.combat.is_some(),
                true,
            ) {
                continue;
            }
            if !state.geodata.has_line_of_sight(
                (
                    gsnap.x.round() as i32,
                    gsnap.y.round() as i32,
                    gsnap.z.round() as i32,
                ),
                (
                    psnap.x.round() as i32,
                    psnap.y.round() as i32,
                    psnap.z.round() as i32,
                ),
            ) {
                continue;
            }
            enter_guard_combat(state, guard_id, actor_id, now_ms, outbound);
        }
    }
}

/// Social aggro (`SocialAggro.notifyClan`): a non-lethal hit pulls idle
/// same-clan attackable NPCs inside the attacked NPC's C4 `clan.helpRadius`
/// (and within 600 units of Z) into the fight against the attacker.
pub(super) fn notify_social_aggro(
    state: &mut WorldState,
    attacked_npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    notify_social_aggro_with_damage(state, attacked_npc_id, attacker_id, 0, now_ms, outbound);
}

pub(super) fn notify_social_aggro_with_damage(
    state: &mut WorldState,
    attacked_npc_id: u32,
    attacker_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((attacked_clan, help_radius, ax, ay, az)) = ({
        let npc = state.npc_world.npcs.get(&attacked_npc_id);
        npc.and_then(|npc| {
            let bp = npc.blueprint.as_ref()?;
            if bp.clan_name.is_empty() || !bp.help_radius.is_finite() || bp.help_radius <= 0.0 {
                return None;
            }
            let snap = state.hot_world.get_entity(attacked_npc_id)?;
            Some((
                Arc::clone(&bp.clan_name),
                bp.help_radius,
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
            ))
        })
    }) else {
        return;
    };
    // A summon's hit credits its owner for player-facing NPC combat.
    let effective_attacker = state
        .npc_world
        .summons
        .get(&attacker_id)
        .map(|summon| summon.owner_char_id as u32)
        .unwrap_or(attacker_id);
    if effective_attacker == attacked_npc_id
        || !state.char_to_conn.contains_key(&i64::from(effective_attacker))
    {
        return;
    }
    // Fake Death removes the attacker from social-assist candidate selection.
    if state
        .char_to_conn
        .get(&i64::from(effective_attacker))
        .and_then(|conn_id| state.sessions.get(conn_id))
        .is_some_and(super::toggle_skills::is_fake_dead)
    {
        return;
    }

    let helper_ids = state.aoi_grid.query_radius(ax, ay, help_radius);
    for helper_id in helper_ids {
        let Some(helper) = state.npc_world.npcs.get(&helper_id) else {
            continue;
        };
        let Some(helper_blueprint) = helper.blueprint.as_ref() else {
            continue;
        };
        let Some(hsnap) = state.hot_world.get_entity(helper_id) else {
            continue;
        };
        if state
            .npc_world
            .social_assist_spawn_at_ms
            .get(&helper_id)
            .is_some_and(|&spawned_at| !social_assist_spawn_ready(now_ms, spawned_at))
        {
            continue;
        }
        let assist = can_social_assist(&SocialAssistInput {
            helper_id: i64::from(helper_id),
            attacked_id: i64::from(attacked_npc_id),
            helper_is_attacked: helper_id == attacked_npc_id,
            helper_attackable: helper.template.is_attackable(),
            helper_dead: helper.dead || (hsnap.flags & FLAG_ALIVE) == 0,
            helper_in_combat: helper.combat.is_some(),
            script_call: helper.template.self_id == SOCIAL_ASSIST_SCRIPT_SELF_ID,
            helper_clan: &helper_blueprint.clan_name,
            attacked_clan: &attacked_clan,
            helper_dest_id: helper
                .combat
                .map(|c| i64::from(c.target_id))
                .unwrap_or(0),
            attacker_id: i64::from(effective_attacker),
            dx: f64::from(hsnap.x) - ax,
            dy: f64::from(hsnap.y) - ay,
            dz: f64::from(hsnap.z) - az,
            radius: help_radius,
            los: true,
        });
        if !assist {
            continue;
        }
        if !state.geodata.has_line_of_sight(
            (
                hsnap.x.round() as i32,
                hsnap.y.round() as i32,
                hsnap.z.round() as i32,
            ),
            (
                ax.round() as i32,
                ay.round() as i32,
                az.round() as i32,
            ),
        ) {
            continue;
        }
        if grand::social(state, helper_id, attacked_npc_id, effective_attacker) { continue; }
        let social_hate = if damage > 0 {
            let helper_level = state
                .npc_world
                .npcs
                .get(&helper_id)
                .map(|n| n.template.level.max(1))
                .unwrap_or(1);
            scaled_social_assist_hate(damage, helper_level)
        } else {
            0.0
        };
        if social_hate > 0.0 {
            enter_npc_combat_with_hate(
                state,
                helper_id,
                effective_attacker,
                now_ms,
                outbound,
                true,
                true,
                social_hate,
            );
        } else {
            enter_npc_combat(state, helper_id, effective_attacker, now_ms, outbound);
        }
    }
}

/// Advances player melee approaches/swings/casts/stances and NPC retaliation combat at 32 Hz.
pub(super) fn tick_combat(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    super::pvp::tick_pvp_flag_expiries(world_data, store, state, now_ms, outbound);
    if now_ms >= state.npc_world.next_aggro_sweep_ms {
        state.npc_world.next_aggro_sweep_ms = now_ms.saturating_add(AGGRO_SWEEP_INTERVAL_MS);
        tick_npc_aggro(state, now_ms, outbound);
        super::siege::guards::acquire(state, now_ms, outbound);
    }

    state.scratch_combat_conns.clear();
    for (&conn_id, session) in &state.sessions {
        if session.phase == ConnPhase::InWorld
            && (session.player_approach.is_some()
                || session.skill_approach.is_some()
                || session.combat.is_active()
                || (!session.effects.is_empty() && {
                    let imp = super::effects::player_impairments(session, now_ms);
                    l2_hot_combat_core::can_fear_flee(&imp)
                        || (imp.confused
                            && (session.combat.auto_target_id.is_some()
                                || session.combat.repeat_target_id.is_some()
                                || session.combat.pending_hit.is_some()
                                || session.player_approach.is_some_and(|a| !a.talk)))
                }))
        {
            state.scratch_combat_conns.push(conn_id);
        }
    }

    let conn_count = state.scratch_combat_conns.len();
    for idx in 0..conn_count {
        let conn_id = state.scratch_combat_conns[idx];
        tick_player_combat(world_data, store, state, conn_id, now_ms, outbound);
    }

    grand::tick(world_data, store, state, now_ms, outbound);
    tick_npc_combat(world_data, store, state, now_ms, outbound);
}

fn tick_player_combat(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((player_id, player_radius, attack_range, approach_opt, pending_opt, swing_end_ms, in_stance, stance_exp)) =
        state.sessions.get(&conn_id).and_then(|s| {
            let a = s.actor.as_ref()?;
            Some((
                a.char_id as u32,
                a.radius,
                a.combat.attack_range,
                s.player_approach,
                s.combat.pending_hit,
                s.combat.swing_end_ms,
                s.combat.in_stance,
                s.combat.stance_expires_at_ms,
            ))
        })
    else {
        return;
    };
    let impairments = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::player_impairments(s, now_ms))
        .unwrap_or_default();

    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let player_alive = (psnap.flags & FLAG_ALIVE) != 0;

    // Feared player (`i_run_away` / `p_fear`): continuously flee away from the fear
    // source unless pinned by root, immobile, petrification, fake death, or hard control.
    if player_alive && l2_hot_combat_core::can_fear_flee(&impairments) {
        let (source_id, run_speed, was_moving) = state
            .sessions
            .get_mut(&conn_id)
            .map(|s| {
                s.player_approach = None;
                s.skill_approach = None;
                s.pickup_approach = None;
                s.combat.auto_target_id = None;
                s.combat.repeat_target_id = None;
                s.combat.swing_end_ms = 0;
                s.combat.clear_pending_hits();
                s.combat.queued_skill = None;
                s.combat.queued_move = None;
                s.combat.active_cast = None;
                let src = super::effects::player_fear_source_id(s, now_ms)
                    .filter(|&id| state.hot_world.get_entity(id).is_some())
                    .or_else(|| {
                        s.target_id
                            .and_then(|t| u32::try_from(t).ok())
                            .filter(|&id| state.hot_world.get_entity(id).is_some())
                    })
                    .unwrap_or(player_id);
                let spd = s
                    .actor
                    .as_ref()
                    .map(|a| a.combat.run_speed.max(1) as f32)
                    .unwrap_or(115.0);
                (src, spd, (psnap.flags & l2_hot_world_core::FLAG_MOVING) != 0)
            })
            .unwrap_or((player_id, 115.0, false));
        if !was_moving {
            let (sx, sy) = state
                .sessions
                .get(&conn_id)
                .and_then(|s| super::effects::player_fear_origin(state, s, player_id, now_ms))
                .or_else(|| {
                    state
                        .hot_world
                        .get_entity(source_id)
                        .map(|src| (f64::from(src.x), f64::from(src.y)))
                })
                .unwrap_or((f64::from(psnap.x), f64::from(psnap.y)));
            let px = f64::from(psnap.x);
            let py = f64::from(psnap.y);
            let pz = f64::from(psnap.z);
            let (raw_fx, raw_fy) = l2_hot_combat_core::fear_flee_destination(px, py, sx, sy, 350.0);
            let (start_x, start_y, start_z) = (f64_to_i32(px), f64_to_i32(py), f64_to_i32(pz));
            let (_, (cx, cy, cz)) = state.geodata.walk_straight_end(
                (start_x, start_y, start_z),
                (f64_to_i32(raw_fx), f64_to_i32(raw_fy), start_z),
            );
            let dx = i64::from(cx) - i64::from(start_x);
            let dy = i64::from(cy) - i64::from(start_y);
            if dx * dx + dy * dy >= 16 * 16 && !state.geodata.is_in_virtual_obstacle(cx, cy) {
                let _ = state.hot_world.set_destination(
                    player_id,
                    cx as f32,
                    cy as f32,
                    cz as f32,
                    run_speed,
                );
                let mv = l2_c4_protocol::game_responses::encode_move_to_location(
                    player_id as i32,
                    cx,
                    cy,
                    cz,
                    start_x,
                    start_y,
                    start_z,
                );
                broadcast_to_player_and_viewers(state, conn_id, &mv, outbound);
            } else {
                let _ = state.hot_world.stop_movement(player_id);
            }
        }
        return;
    }

    // Confused player (`i_confuse`): redirect only an active attack/auto-attack
    // lock on a non-NPC target onto a random nearby attackable NPC within 500u 3D.
    if player_alive && impairments.confused && !impairments.disabled {
        let cur_target = state.sessions.get(&conn_id).and_then(|s| {
            let actively_attacking = s.combat.auto_target_id.is_some()
                || s.combat.repeat_target_id.is_some()
                || s.combat.pending_hit.is_some()
                || s.player_approach.is_some_and(|a| !a.talk);
            if !actively_attacking {
                return None;
            }
            s.combat
                .auto_target_id
                .or(s.combat.repeat_target_id)
                .or_else(|| s.combat.pending_hit.map(|h| h.target_id))
                .or_else(|| s.player_approach.filter(|a| !a.talk).map(|a| a.target_id))
        });
        let targeting_non_npc = cur_target.is_some_and(|tid| {
            !state.npc_world.npcs.get(&tid).is_some_and(|n| {
                !n.dead
                    && super::siege::is_npc_attackable_by_actor(
                        state,
                        tid,
                        player_id,
                        n.template.is_attackable(),
                    )
            })
        });
        if targeting_non_npc {
            let new_tid = pick_random_nearby_npc_3d(
                state,
                None,
                player_id,
                f64::from(psnap.x),
                f64::from(psnap.y),
                f64::from(psnap.z),
                500.0,
            );
            let cleared_tid = cur_target.unwrap_or(0);
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.player_approach = None;
                s.combat.clear_pending_hits();
                if let Some(alt) = new_tid {
                    s.target_id = Some(alt as i32);
                    s.combat.auto_target_id = Some(alt);
                    s.combat.repeat_target_id = Some(alt);
                } else {
                    s.target_id = None;
                    s.combat.auto_target_id = None;
                    s.combat.repeat_target_id = None;
                }
            }
            if let Some(alt) = new_tid {
                let sel = l2_c4_protocol::game_responses::encode_dest_selected(alt as i32, 0);
                queue_send(&mut state.sessions, conn_id, &sel, outbound);
            } else if cleared_tid != 0 {
                let unsel = l2_c4_protocol::game_responses::encode_dest_deselected(
                    cleared_tid as i32,
                    f64_to_i32(f64::from(psnap.x)),
                    f64_to_i32(f64::from(psnap.y)),
                    f64_to_i32(f64::from(psnap.z)),
                );
                queue_send(&mut state.sessions, conn_id, &unsel, outbound);
            }
            return;
        }
    }

    // C4 Weight Penalty Lv3+ (skill 4270 physical/magic mute): a load change can
    // mute an actor that is already chasing or swinging. Stop the chase/swing
    // immediately; an in-flight cast still resolves, while new attacks/casts
    // and approaches are rejected at request time.
    if player_alive && super::stat_sources::weight_penalty_blocks_combat_for(state, conn_id) {
        let mut had_combat = false;
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            had_combat = session.player_approach.is_some()
                || session.skill_approach.is_some()
                || session.combat.pending_hit.is_some()
                || session.combat.swing_end_ms > 0
                || session.combat.auto_target_id.is_some()
                || session.combat.repeat_target_id.is_some();
            session.player_approach = None;
            session.skill_approach = None;
            session.pickup_approach = None;
            session.combat.auto_target_id = None;
            session.combat.repeat_target_id = None;
            session.combat.swing_end_ms = 0;
            session.combat.clear_pending_hits();
            session.combat.swing_with_soulshot = false;
            session.combat.queued_skill = None;
            session.combat.queued_move = None;
        }
        if had_combat {
            let _ = state.hot_world.stop_movement(player_id);
        }
        tick_player_skill_cast(
            world_data,
            store,
            state,
            conn_id,
            player_id,
            player_alive,
            now_ms,
            outbound,
        );
        return;
    }

    // 0. Skill approach and active cast progression
    tick_player_skill_approach(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        player_alive,
        now_ms,
        outbound,
    );
    tick_player_skill_cast(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        player_alive,
        now_ms,
        outbound,
    );

    // 1. Approach movement towards target
    if let Some(mut approach) = approach_opt {
        if !player_alive {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.player_approach = None;
            }
        } else if let Some((tx, ty, tz, t_dead, t_radius)) =
            super::arena::opponent_approach_info(state, approach.target_id)
                .or_else(|| {
                    let &tconn = state.char_to_conn.get(&i64::from(approach.target_id))?;
                    let actor = state.sessions.get(&tconn)?.actor.as_ref()?;
                    let snap = state.hot_world.get_entity(approach.target_id)?;
                    Some((snap, (snap.flags & FLAG_ALIVE) == 0, actor.radius))
                })
                .or_else(|| super::bots::approach_target_info(state, approach.target_id))
                .or_else(|| {
                    let viewer_clan = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                        .unwrap_or(0);
                    state.npc_world.npcs.get(&approach.target_id).and_then(|n| {
                        let hq_blocked = super::siege::siege_hq_attackable_by_clan(
                            state,
                            approach.target_id,
                            viewer_clan,
                        ) == Some(false);
                        Some((
                            state.hot_world.get_entity(approach.target_id)?,
                            n.dead || hq_blocked,
                            n.template.radius,
                        ))
                    })
                })
                .map(|(s, dead, r)| (f64::from(s.x), f64::from(s.y), f64::from(s.z), dead, r))
                .or_else(|| {
                    let viewer_clan = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                        .unwrap_or(0);
                    super::siege::door_attack_target_for_actor(
                        state,
                        approach.target_id,
                        viewer_clan,
                        Some((f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z))),
                    )
                    .map(|(attackable, dead, r, x, y, z)| (x, y, z, dead || !attackable, r))
                })
        {
            let target_is_live_player = approach.target_id != player_id
                && state.char_to_conn.contains_key(&i64::from(approach.target_id));
            if t_dead
                || (target_is_live_player
                    && !approach.talk
                    && super::pvp::is_peace_zone_blocked(
                        world_data,
                        (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
                        (tx, ty, tz),
                    ))
            {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.player_approach = None;
                }
                let _ = state.hot_world.stop_movement(player_id);
            } else {
                let dist = distance_2d(
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    tx,
                    ty,
                );
                if dist >= WORLD_CLIENT_VIEW_RADIUS {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.player_approach = None;
                    }
                    let _ = state.hot_world.stop_movement(player_id);
                } else if is_within_range(
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    player_radius,
                    tx,
                    ty,
                    t_radius,
                    approach.attack_range,
                ) && (!approach_needs_los(state, player_id, approach.target_id, approach.talk)
                    || state.geodata.has_line_of_sight(
                        (
                            f64_to_i32(f64::from(psnap.x)),
                            f64_to_i32(f64::from(psnap.y)),
                            f64_to_i32(f64::from(psnap.z)),
                        ),
                        (f64_to_i32(tx), f64_to_i32(ty), f64_to_i32(tz)),
                    )) {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.player_approach = None;
                    }
                    let _ = state.hot_world.stop_movement(player_id);
                    if !l2_hot_combat_core::can_attack(&impairments)
                        || (approach.talk && !l2_hot_combat_core::can_use_basic_action(&impairments))
                    {
                        // Control caught up with the approach; stay put.
                    } else if approach.talk {
                        npc_dialog::on_npc_talk(
                            world_data,
                            store,
                            state,
                            conn_id,
                            approach.target_id,
                            outbound,
                        );
                    } else {
                        start_player_melee_swing(
                            world_data,
                            store,
                            state,
                            conn_id,
                            player_id,
                            approach.target_id,
                            now_ms,
                            outbound,
                        );
                    }
                    return;
                } else if now_ms >= approach.next_repath_ms {
                    if l2_hot_combat_core::can_move(&impairments) {
                        approach.next_repath_ms =
                            now_ms.saturating_add(APPROACH_REPATH_INTERVAL_MS);
                        begin_player_approach(
                            state,
                            conn_id,
                            player_id,
                            approach.target_id,
                            approach.attack_range,
                            approach.talk,
                            true,
                            now_ms,
                            outbound,
                        );
                    } else {
                        if let Some(s) = state.sessions.get_mut(&conn_id) {
                            s.player_approach = None;
                        }
                        let _ = state.hot_world.stop_movement(player_id);
                    }
                }
            }
        } else {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.player_approach = None;
            }
            let _ = state.hot_world.stop_movement(player_id);
        }
    }

    // 2. Land pending swing damage at `draw_ms`
    if let Some(hit) = pending_opt {
        if now_ms >= hit.hit_at_ms {
            let extra_hits = if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.combat.pending_hit = None;
                std::mem::take(&mut s.combat.extra_hits)
            } else {
                Vec::new()
            };
            let mut hits = Vec::with_capacity(1 + extra_hits.len());
            hits.push(hit);
            hits.extend(extra_hits);
            for hit in hits {
                let cur_player_alive = state
                    .hot_world
                    .get_entity(player_id)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
                if !cur_player_alive {
                    break;
                }
                let target_is_arena_opp_hit = super::arena::is_arena_opponent(state, hit.target_id);
                let target_is_door_hit = super::siege::is_castle_door_id(state, hit.target_id);
                let target_is_bot_hit = super::bots::is_bot_id(state, hit.target_id);
                let target_ok = if target_is_door_hit {
                    let viewer_clan = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                        .unwrap_or(0);
                    super::siege::door_attack_target_for_actor(
                        state,
                        hit.target_id,
                        viewer_clan,
                        Some((f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z))),
                    )
                    .is_some_and(|(attackable, dead, _, tx, ty, _)| {
                        attackable
                            && !dead
                            && distance_2d(f64::from(psnap.x), f64::from(psnap.y), tx, ty)
                                < WORLD_CLIENT_VIEW_RADIUS
                    })
                } else {
                    state.hot_world.get_entity(hit.target_id).is_some_and(|ts| {
                        let d = distance_2d(
                            f64::from(psnap.x),
                            f64::from(psnap.y),
                            f64::from(ts.x),
                            f64::from(ts.y),
                        );
                        d < WORLD_CLIENT_VIEW_RADIUS
                            && if target_is_arena_opp_hit {
                                super::arena::opponent_alive(state, hit.target_id)
                            } else if target_is_bot_hit {
                                super::bots::bot_alive_for_combat(state, hit.target_id)
                            } else if hit.target_id != player_id
                                && state.char_to_conn.contains_key(&i64::from(hit.target_id))
                            {
                                (ts.flags & FLAG_ALIVE) != 0
                                    && !super::pvp::is_peace_zone_blocked(
                                        world_data,
                                        (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
                                        (f64::from(ts.x), f64::from(ts.y), f64::from(ts.z)),
                                    )
                            } else {
                                state.npc_world.npcs.get(&hit.target_id).is_some_and(|n| {
                                    !n.dead
                                        && super::siege::is_npc_attackable_by_actor(
                                            state,
                                            hit.target_id,
                                            player_id,
                                            true,
                                        )
                                })
                            }
                    })
                };
                if !(target_ok && l2_hot_combat_core::can_attack(&impairments)) {
                    continue;
                }
                if hit.landed && (hit.damage > 0 || hit.reflected > 0) {
                    let target_cp_before = state
                        .hot_world
                        .get_entity(hit.target_id)
                        .map(|s| s.cp)
                        .unwrap_or(0.0);
                    let dealt = if hit.damage > 0 {
                        apply_damage_with_stats_flags(
                            world_data,
                            store,
                            state,
                            player_id,
                            hit.target_id,
                            hit.damage,
                            now_ms,
                            hit.critical,
                            false,
                            outbound,
                        )
                    } else {
                        0
                    };
                    let cp_lost = state
                        .hot_world
                        .get_entity(hit.target_id)
                        .is_some_and(|s| s.cp < target_cp_before);
                    let damage_applied = dealt > 0 || cp_lost;
                    if hit.reflected > 0
                        && state
                            .hot_world
                            .get_entity(player_id)
                            .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
                    {
                        apply_damage_with_stats(
                            world_data,
                            store,
                            state,
                            hit.target_id,
                            player_id,
                            hit.reflected,
                            now_ms,
                            outbound,
                        );
                    }
                    if dealt > 0 {
                        enter_player_combat_stance(state, conn_id, now_ms, outbound);
                        if hit.critical_anger_hp_cost > 0.0 {
                            if let Some(cur_snap) = state.hot_world.get_entity(player_id) {
                                if (cur_snap.flags & FLAG_ALIVE) != 0
                                    && f64::from(cur_snap.hp) > hit.critical_anger_hp_cost
                                {
                                    let new_hp = (f64::from(cur_snap.hp) - hit.critical_anger_hp_cost)
                                        .max(1.0) as f32;
                                    if new_hp < cur_snap.hp {
                                        let _ = state.hot_world.set_vitals(
                                            player_id,
                                            new_hp,
                                            cur_snap.max_hp,
                                            cur_snap.mp,
                                            cur_snap.max_mp,
                                            cur_snap.cp,
                                            cur_snap.max_cp,
                                        );
                                        let status = build_vitals_status_update(
                                            player_id as i32,
                                            f64::from(new_hp),
                                            f64::from(cur_snap.max_hp),
                                            f64::from(cur_snap.mp),
                                            f64::from(cur_snap.max_mp),
                                            f64::from(cur_snap.cp),
                                            f64::from(cur_snap.max_cp),
                                        );
                                        queue_send(&mut state.sessions, conn_id, &status, outbound);
                                        super::items::refresh_player_conditional_stats_after_hp_change(
                                            world_data,
                                            store,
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
                                }
                            }
                        }
                        let absorb_cfg = if target_is_door_hit {
                            None
                        } else {
                            state.sessions.get(&conn_id).and_then(|s| {
                                let actor = s.actor.as_ref()?;
                                if actor.combat.weapon_kind.is_bow()
                                    || !(actor.combat.absorb_dam > 0.0)
                                {
                                    return None;
                                }
                                Some(actor.combat.absorb_dam)
                            })
                        };
                        if let Some(absorb_pct) = absorb_cfg {
                            if let Some(after_snap) = state.hot_world.get_entity(player_id) {
                                if (after_snap.flags & FLAG_ALIVE) != 0 {
                                    let heal = l2_cold_world_core::hit_rules::absorbed_hp(
                                        absorb_pct,
                                        f64::from(dealt),
                                        f64::from(after_snap.hp),
                                        f64::from(after_snap.max_hp),
                                    );
                                    if heal > 0.0 {
                                        let new_hp = (f64::from(after_snap.hp) + heal)
                                            .min(f64::from(after_snap.max_hp))
                                            as f32;
                                        if new_hp > after_snap.hp {
                                            let _ = state.hot_world.set_vitals(
                                                player_id,
                                                new_hp,
                                                after_snap.max_hp,
                                                after_snap.mp,
                                                after_snap.max_mp,
                                                after_snap.cp,
                                                after_snap.max_cp,
                                            );
                                            let status = build_vitals_status_update(
                                                player_id as i32,
                                                f64::from(new_hp),
                                                f64::from(after_snap.max_hp),
                                                f64::from(after_snap.mp),
                                                f64::from(after_snap.max_mp),
                                                f64::from(after_snap.cp),
                                                f64::from(after_snap.max_cp),
                                            );
                                            queue_send(&mut state.sessions, conn_id, &status, outbound);
                                            super::items::refresh_player_conditional_stats_after_hp_change(
                                                world_data,
                                                store,
                                                state,
                                                conn_id,
                                                super::items::HpRefreshChange {
                                                    old_hp: f64::from(after_snap.hp),
                                                    new_hp: f64::from(new_hp),
                                                    send_status_update: false,
                                                },
                                                outbound,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        // Critical Drain stays strictly gated on HP damage (`dealt > 0`).
                        if hit.landed
                            && hit.critical
                            && hit.weapon_self_id != 0
                            && !target_is_door_hit
                            && !l2_items_core::equipment_skills::is_weapon_sa_hp_drain(
                                hit.weapon_self_id,
                            )
                        {
                            let still_equipped = state
                                .sessions
                                .get(&conn_id)
                                .and_then(|s| s.actor.as_ref())
                                .and_then(super::shots::equipped_weapon_self_id)
                                == Some(hit.weapon_self_id);
                            let attacker_alive = state
                                .hot_world
                                .get_entity(player_id)
                                .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
                            if still_equipped
                                && attacker_alive
                                && let Some(drain_cap) = sa_critical_drain_cap(hit.weapon_self_id)
                                && let Some(after_snap) = state.hot_world.get_entity(player_id)
                                && let Some(heal) = sa_critical_drain_heal(
                                    f64::from(after_snap.hp),
                                    f64::from(after_snap.max_hp),
                                    f64::from(dealt),
                                    drain_cap,
                                )
                            {
                                #[allow(clippy::cast_possible_truncation)]
                                let new_hp = (f64::from(after_snap.hp) + heal)
                                    .min(f64::from(after_snap.max_hp))
                                    as f32;
                                if new_hp > after_snap.hp {
                                    let _ = state.hot_world.set_vitals(
                                        player_id,
                                        new_hp,
                                        after_snap.max_hp,
                                        after_snap.mp,
                                        after_snap.max_mp,
                                        after_snap.cp,
                                        after_snap.max_cp,
                                    );
                                    let status = build_vitals_status_update(
                                        player_id as i32,
                                        f64::from(new_hp),
                                        f64::from(after_snap.max_hp),
                                        f64::from(after_snap.mp),
                                        f64::from(after_snap.max_mp),
                                        f64::from(after_snap.cp),
                                        f64::from(after_snap.max_cp),
                                    );
                                    queue_send(&mut state.sessions, conn_id, &status, outbound);
                                    super::items::refresh_player_conditional_stats_after_hp_change(
                                        world_data,
                                        store,
                                        state,
                                        conn_id,
                                        super::items::HpRefreshChange {
                                            old_hp: f64::from(after_snap.hp),
                                            new_hp: f64::from(new_hp),
                                            send_status_update: false,
                                        },
                                        outbound,
                                    );
                                }
                            }
                        }
                    }
                    // Non-drain on-crit weapon SA debuff procs fire whenever a landed crit
                    // actually deals HP or CP damage (including CP-absorbed PvP crits), while
                    // still skipping blocked/0-damage, door, swapped-weapon, or dead states.
                    if damage_applied
                        && !target_is_door_hit
                        && hit.landed
                        && hit.critical
                        && hit.weapon_self_id != 0
                        && !l2_items_core::equipment_skills::is_weapon_sa_hp_drain(
                            hit.weapon_self_id,
                        )
                        && hit.weapon_self_id != l2_hot_combat_core::CRITICAL_ANGER_WEAPON_SELF_ID
                        && sa_critical_drain_cap(hit.weapon_self_id).is_none()
                    {
                        let still_equipped = state
                            .sessions
                            .get(&conn_id)
                            .and_then(|s| s.actor.as_ref())
                            .and_then(super::shots::equipped_weapon_self_id)
                            == Some(hit.weapon_self_id);
                        let attacker_alive = state
                            .hot_world
                            .get_entity(player_id)
                            .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
                        let target_alive = state
                            .hot_world
                            .get_entity(hit.target_id)
                            .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
                        if still_equipped
                            && attacker_alive
                            && target_alive
                            && let Some((trigger, proc_def)) = state
                                .sim
                                .weapon_sa_procs
                                .oncrit
                                .get(&hit.weapon_self_id)
                                .copied()
                                .and_then(|trigger| {
                                    let proc_def = state
                                        .sim
                                        .weapon_sa_procs
                                        .procs
                                        .get(&(trigger.skill_id, trigger.level))?
                                        .clone();
                                    Some((trigger, proc_def))
                                })
                        {
                            let roll = state.npc_world.rng.next_f64();
                            if sa_proc_triggered(trigger.chance, roll) == Some(true) {
                                if proc_def.semantic.skill_type == "cancel" {
                                    let _ = super::skills::apply_sa_cancel_proc(
                                        world_data,
                                        store,
                                        state,
                                        player_id,
                                        hit.target_id,
                                        proc_def.skill_id,
                                        proc_def.level,
                                        now_ms,
                                        outbound,
                                    );
                                } else if proc_def.skill_id == 3581 {
                                    let _ = apply_sa_distrust_proc(
                                        world_data,
                                        state,
                                        player_id,
                                        hit.target_id,
                                        &proc_def,
                                        now_ms,
                                        outbound,
                                    );
                                } else {
                                    let magic = proc_def
                                        .semantic
                                        .uses_magic_formula_effective(proc_def.spell);
                                    let magic_level = proc_def.semantic.magic_level.map(f64_to_i32);
                                    // C4 weapon SA procs never inherit armed soulshot/spiritshot land-rate boosts.
                                    let _ = super::effects::apply_semantic_effect_to_target(
                                        world_data,
                                        store,
                                        state,
                                        player_id,
                                        hit.target_id,
                                        proc_def.skill_id,
                                        proc_def.level,
                                        &proc_def.name,
                                        magic,
                                        proc_def.buff_time_ms as f64,
                                        magic_level,
                                        &proc_def.semantic,
                                        true,
                                        now_ms,
                                        state.npc_world.show_monster_level,
                                        outbound,
                                    );
                                }
                            }
                        }
                    }
                } else if target_is_bot_hit {
                    // A missed/0-dmg swing still pulls the bot into retaliation.
                    super::bots::notify_bot_attacked(state, hit.target_id, player_id);
                } else if state.npc_world.npcs.get(&hit.target_id).is_some_and(|n| {
                    !n.dead
                        && super::siege::is_npc_attackable_by_actor(
                            state,
                            hit.target_id,
                            player_id,
                            n.template.is_attackable(),
                        )
                }) {
                    // Even a 0-dmg/miss triggers NPC aggression (`NpcAttacked`).
                    enter_npc_combat(state, hit.target_id, player_id, now_ms, outbound);
                    notify_social_aggro(state, hit.target_id, player_id, now_ms, outbound);
                }
            }
        }
    }

    // 3. Complete swing cycle at `cycle_ms` and chain next auto-attack swing or queued action
    if swing_end_ms > 0 && now_ms >= swing_end_ms {
        let (queued_move, queued_skill, next_target_opt, swing_with_soulshot) = state
            .sessions
            .get_mut(&conn_id)
            .map(|s| {
                s.combat.swing_end_ms = 0;
                let swung = s.combat.swing_with_soulshot;
                s.combat.swing_with_soulshot = false;
                let qm = s.combat.queued_move.take();
                let qs = if qm.is_some() {
                    s.combat.queued_skill = None;
                    None
                } else {
                    s.combat.queued_skill.take()
                };
                let nt = if qm.is_some() || qs.is_some() {
                    s.combat.auto_target_id = None;
                    s.combat.repeat_target_id = None;
                    None
                } else {
                    s.combat.repeat_target_id.take().or(s.combat.auto_target_id)
                };
                (qm, qs, nt, swung)
            })
            .unwrap_or((None, None, None, false));
        // `Attack.meleeHit` swing completion: a swing started with a soulshot
        // clears the loaded flag even when the hit missed or was blocked.
        if swing_with_soulshot {
            super::shots::finish_melee_soulshot(state, conn_id, true);
        }
        if player_alive {
            if let Some((dst_x, dst_y, dst_z)) = queued_move {
                if l2_hot_combat_core::can_move(&impairments) {
                    super::movement::start_player_move_to(
                        state,
                        conn_id,
                        dst_x,
                        dst_y,
                        dst_z,
                        &world_data.water_zones,
                        outbound,
                    );
                }
            } else if let Some((next_skill_id, next_ctrl)) = queued_skill {
                handle_skill_use_request(
                    world_data,
                    store,
                    state,
                    conn_id,
                    next_skill_id,
                    next_ctrl,
                    outbound,
                );
            } else if let Some(next_target_id) = next_target_opt {
                let next_target_info = if super::arena::is_arena_opponent(state, next_target_id) {
                    super::arena::opponent_approach_info(state, next_target_id)
                        .map(|(s, d, r)| (f64::from(s.x), f64::from(s.y), d, r))
                } else if let Some(&tconn) = (next_target_id != player_id)
                    .then(|| state.char_to_conn.get(&i64::from(next_target_id)))
                    .flatten()
                {
                    state.sessions.get(&tconn).and_then(|s| {
                        let actor = s.actor.as_ref()?;
                        let ts = state.hot_world.get_entity(next_target_id)?;
                        let blocked = super::pvp::is_peace_zone_blocked(
                            world_data,
                            (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
                            (f64::from(ts.x), f64::from(ts.y), f64::from(ts.z)),
                        );
                        Some((
                            f64::from(ts.x),
                            f64::from(ts.y),
                            ((ts.flags & FLAG_ALIVE) == 0) || blocked,
                            actor.radius,
                        ))
                    })
                } else if super::bots::is_bot_id(state, next_target_id) {
                    super::bots::approach_target_info(state, next_target_id)
                        .map(|(s, d, r)| (f64::from(s.x), f64::from(s.y), d, r))
                } else if super::siege::is_castle_door_id(state, next_target_id) {
                    let viewer_clan = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                        .unwrap_or(0);
                    super::siege::door_attack_target_for_actor(
                        state,
                        next_target_id,
                        viewer_clan,
                        Some((f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z))),
                    )
                    .map(|(attackable, dead, r, x, y, _)| (x, y, dead || !attackable, r))
                } else {
                    state.npc_world.npcs.get(&next_target_id).and_then(|n| {
                        let s = state.hot_world.get_entity(next_target_id)?;
                        let hq_blocked = !super::siege::is_npc_attackable_by_actor(
                            state,
                            next_target_id,
                            player_id,
                            true,
                        );
                        Some((
                            f64::from(s.x),
                            f64::from(s.y),
                            n.dead || hq_blocked,
                            n.template.radius,
                        ))
                    })
                };
                if let Some((tx, ty, false, t_radius)) = next_target_info {
                    let cur_psnap = state.hot_world.get_entity(player_id).unwrap_or(psnap);
                    let px = f64::from(cur_psnap.x);
                    let py = f64::from(cur_psnap.y);
                    if distance_2d(px, py, tx, ty) < WORLD_CLIENT_VIEW_RADIUS {
                        if is_within_range(px, py, player_radius, tx, ty, t_radius, attack_range) {
                            if l2_hot_combat_core::can_attack(&impairments) {
                                start_player_melee_swing(
                                    world_data,
                                    store,
                                    state,
                                    conn_id,
                                    player_id,
                                    next_target_id,
                                    now_ms,
                                    outbound,
                                );
                            }
                        } else if l2_hot_combat_core::can_move(&impairments) {
                            begin_player_approach(
                                state,
                                conn_id,
                                player_id,
                                next_target_id,
                                attack_range,
                                false,
                                false,
                                now_ms,
                                outbound,
                            );
                        } else if let Some(s) = state.sessions.get_mut(&conn_id) {
                            s.combat.auto_target_id = None;
                        }
                    } else if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.combat.auto_target_id = None;
                    }
                } else if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.auto_target_id = None;
                }
            }
        } else if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.auto_target_id = None;
        }
    }

    // 4. Expire idle combat stance after 15 s
    if in_stance && now_ms >= stance_exp {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.in_stance = false;
        }
        if let Some(cur_psnap) = state.hot_world.get_entity(player_id) {
            let _ = state
                .hot_world
                .set_flags(player_id, cur_psnap.flags & !FLAG_COMBAT);
        }
        let stop_pkt = encode_auto_attack_stop(player_id as i32);
        broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
    }
}

fn absorb_npc_hit(
    state: &mut WorldState,
    id: u32,
    victim: u32,
    percent: f64,
    dealt: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(s) = state.hot_world.get_entity(id).filter(|s| s.flags & FLAG_ALIVE != 0 && s.hp > 0.)
    else {
        return;
    };
    let gain = l2_cold_world_core::hit_rules::absorbed_hp(
        percent, f64::from(dealt), s.hp.into(), s.max_hp.into(),
    );
    let hp = (s.hp + gain as f32).min(s.max_hp);
    if hp > s.hp && state.hot_world.set_vitals(id, hp, s.max_hp, s.mp, s.max_mp, s.cp, s.max_cp) {
        let status = encode_status_update(
            id as i32, &[9, 10], &[f64::from(hp.round()), f64::from(s.max_hp.round())],
        );
        broadcast_to_npc_viewers(state, id, Some(victim), &status, outbound);
    }
}

use l2_cold_world_core::npc_choice::parse_npc_ai_type;

/// Selects and executes an active NPC combat skill via
/// `l2_cold_world_core::npc_choice::{ai_type_for, select_skill}` and
/// `l2_cold_world_core::fight_loop::npc_skill_reuse_ms`.
/// Returns `true` when a skill was cast this tick (caller skips melee).
#[allow(clippy::too_many_arguments)]
fn try_cast_npc_combat_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    tmpl: &Arc<crate::data_loader::NpcTemplate>,
    target_id: u32,
    target_conn: Option<u64>,
    npc_impairments: &l2_hot_combat_core::EffectImpairments,
    nsnap: l2_hot_world_core::EntitySnapshot,
    dist_3d: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    use l2_cold_world_core::npc_choice::{ai_type_for, select_skill, TargetImpairments, DEBUFF_GAP_MS};
    use l2_world_data::{NPC_SKILL_FLAG_SPELL, SKILL_TARGET_SELF};

    let Some(skills) = world_data.npc_combat_skills.get(&tmpl.self_id) else {
        return false;
    };
    if skills.is_empty() {
        return false;
    }

    let (imp, target_m_def, target_p_def) = match target_conn {
        Some(conn) => {
            let Some(s) = state.sessions.get(&conn) else { return false; };
            let (m_def, p_def) = s.actor.as_ref()
                .map_or((100., 100.), |a| (a.combat.m_def, a.combat.p_def));
            (super::effects::compute_impairments(&s.effects, now_ms), m_def, p_def)
        }
        #[cfg(feature = "bots")]
        None => {
            let Some(d) = super::bots::aid::hostile::defense(state, target_id) else {
                return false;
            };
            d
        }
        #[cfg(not(feature = "bots"))]
        None => return false,
    };
    let target_imp = TargetImpairments {
        disabled: imp.disabled,
        rooted: imp.rooted,
        silenced: imp.silenced,
    };

    let ai_type = ai_type_for(
        parse_npc_ai_type(world_data.npc_ai_type(tmpl.self_id)),
        skills,
        f64::from(tmpl.atk_radius),
    );
    let last_debuff_at = state
        .npc_world
        .npc_last_debuff_at_ms
        .get(&npc_id)
        .copied()
        .unwrap_or(0);
    let debuff_ready = last_debuff_at == 0
        || (now_ms.saturating_sub(last_debuff_at) as f64) >= DEBUFF_GAP_MS;

    let cd_map = state.npc_world.npc_skill_cooldowns.get(&npc_id);
    let npc_effects = state.npc_world.npc_effects.get(&npc_id);
    let cur_mp = f64::from(nsnap.mp);
    let mob_hp = f64::from(nsnap.hp);
    let mob_max_hp = f64::from(nsnap.max_hp);
    // Raid healer minion AI: heal living leader (boss priority) or lowest-HP living
    // sibling minion/self strictly below 50% HP (`RAID_HEALER_HP_THRESHOLD`).
    if tmpl.self_id != 12003 && let Some(leader_id) = state.npc_world.minion_leader_by_npc.get(&npc_id).copied() {
        let mut eligible_leader: Option<(u32, f64)> = None;
        let mut eligible_allies: Vec<(u32, f64)> = Vec::new();
        let mut chosen_skill_by_ally: Vec<(u32, usize)> = Vec::new();
        let mut candidate_ids: Vec<(u32, bool)> = Vec::new();
        candidate_ids.push((leader_id, true));
        if let Some(siblings) = state.npc_world.minions_by_leader.get(&leader_id) {
            for &mid in siblings {
                candidate_ids.push((mid, false));
            }
        }
        if !candidate_ids.iter().any(|&(id, _)| id == npc_id) {
            candidate_ids.push((npc_id, false));
        }
        for (ally_id, is_leader) in candidate_ids {
            let (Some(ally_npc), Some(asnap)) = (
                state.npc_world.npcs.get(&ally_id),
                state.hot_world.get_entity(ally_id),
            ) else {
                continue;
            };
            if ally_npc.dead || (asnap.flags & FLAG_ALIVE) == 0 || asnap.max_hp <= 0.0 {
                continue;
            }
            if !l2_hot_world_core::npc_ai::raid_healer_should_heal(
                f64::from(asnap.hp),
                f64::from(asnap.max_hp),
            ) {
                continue;
            }
            let ratio = f64::from(asnap.hp) / f64::from(asnap.max_hp);
            let a_dist = if ally_id == npc_id {
                0.0
            } else {
                ((f64::from(asnap.x) - f64::from(nsnap.x)).powi(2)
                    + (f64::from(asnap.y) - f64::from(nsnap.y)).powi(2)
                    + (f64::from(asnap.z) - f64::from(nsnap.z)).powi(2))
                .sqrt()
            };
            let heal_idx = l2_cold_world_core::npc_choice::select_heal_skill(
                skills,
                ratio,
                l2_hot_world_core::npc_ai::RAID_HEALER_HP_THRESHOLD,
                |sk| {
                    let is_magic = (sk.flags & NPC_SKILL_FLAG_SPELL) != 0;
                    if !l2_hot_combat_core::can_cast(npc_impairments, is_magic) {
                        return false;
                    }
                    if cur_mp < sk.consumed_mp {
                        return false;
                    }
                    let ready_at = cd_map
                        .and_then(|m| m.get(&sk.self_id).copied())
                        .unwrap_or(0);
                    if now_ms < ready_at {
                        return false;
                    }
                    ally_id == npc_id
                        || l2_hot_world_core::npc_ai::npc_in_attack_range(
                            a_dist,
                            sk.distance.max(40.0),
                        )
                },
            );
            let Some(hidx) = heal_idx else {
                continue;
            };
            if ally_id != npc_id
                && !state.geodata.has_line_of_sight(
                    (
                        f64_to_i32(f64::from(nsnap.x)),
                        f64_to_i32(f64::from(nsnap.y)),
                        f64_to_i32(f64::from(nsnap.z)),
                    ),
                    (
                        f64_to_i32(f64::from(asnap.x)),
                        f64_to_i32(f64::from(asnap.y)),
                        f64_to_i32(f64::from(asnap.z)),
                    ),
                )
            {
                continue;
            }
            if is_leader {
                eligible_leader = Some((ally_id, ratio));
            } else {
                eligible_allies.push((ally_id, ratio));
            }
            chosen_skill_by_ally.push((ally_id, hidx));
        }
        if let Some(heal_target_id) = l2_cold_world_core::npc_choice::select_raid_healer_target(
            eligible_leader,
            &eligible_allies,
            l2_hot_world_core::npc_ai::RAID_HEALER_HP_THRESHOLD,
        ) {
            if let (Some(&(_, hidx)), Some(asnap)) = (
                chosen_skill_by_ally.iter().find(|&&(id, _)| id == heal_target_id),
                state.hot_world.get_entity(heal_target_id),
            ) {
                let sk = skills[hidx].clone();
                let new_mp = (nsnap.mp - sk.consumed_mp as f32).max(0.0);
                let _ = state.hot_world.set_vitals(
                    npc_id,
                    nsnap.hp,
                    nsnap.max_hp,
                    new_mp,
                    nsnap.max_mp,
                    nsnap.cp,
                    nsnap.max_cp,
                );
                let reuse_ms = l2_cold_world_core::fight_loop::npc_skill_reuse_ms(
                    sk.reuse_ms.round() as i64,
                )
                .max(4_000) as u64;
                state
                    .npc_world
                    .npc_skill_cooldowns
                    .entry(npc_id)
                    .or_default()
                    .insert(sk.self_id, now_ms.saturating_add(reuse_ms));
                let cast_ms = sk.hit_time_ms.round().max(500.0) as u64;
                let started_pkt = encode_skill_started(
                    npc_id as i32,
                    heal_target_id as i32,
                    sk.self_id as i32,
                    sk.level as i32,
                    cast_ms.min(i32::MAX as u64) as i32,
                    reuse_ms.min(i32::MAX as u64) as i32,
                    f64_to_i32(f64::from(nsnap.x)),
                    f64_to_i32(f64::from(nsnap.y)),
                    f64_to_i32(f64::from(nsnap.z)),
                );
                broadcast_to_npc_viewers(state, npc_id, Some(target_id), &started_pkt, outbound);
                let launched_pkt = encode_magic_skill_launched(
                    npc_id as i32,
                    sk.self_id as i32,
                    sk.level as i32,
                    &[heal_target_id as i32],
                );
                broadcast_to_npc_viewers(state, npc_id, Some(target_id), &launched_pkt, outbound);
                let healed_hp = (asnap.hp + sk.power.max(1.0) as f32).min(asnap.max_hp);
                let _ = state.hot_world.set_vitals(
                    heal_target_id,
                    healed_hp,
                    asnap.max_hp,
                    asnap.mp,
                    asnap.max_mp,
                    asnap.cp,
                    asnap.max_cp,
                );
                let su_pkt = encode_status_update(
                    heal_target_id as i32,
                    &[9, 10],
                    &[f64::from(healed_hp.round()), f64::from(asnap.max_hp.round())],
                );
                broadcast_to_npc_viewers(state, heal_target_id, Some(target_id), &su_pkt, outbound);
                if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                    if let Some(c) = n.combat.as_mut() {
                        c.combat_active_at_ms = now_ms;
                        c.swing_end_ms = now_ms.saturating_add(cast_ms);
                        c.pending_hit = None;
                    }
                }
                return true;
            }
        }
    }

    let mut rng = NpcSkillRng(&mut state.npc_world.rng);

    let picked = select_skill(
        skills,
        mob_hp,
        mob_max_hp,
        true,
        target_imp,
        ai_type,
        0,
        debuff_ready,
        |sk| {
            let is_magic = (sk.flags & NPC_SKILL_FLAG_SPELL) != 0;
            if !l2_hot_combat_core::can_cast(npc_impairments, is_magic) {
                return false;
            }
            if cur_mp < sk.consumed_mp {
                return false;
            }
            let ready_at = cd_map
                .and_then(|m| m.get(&sk.self_id).copied())
                .unwrap_or(0);
            if now_ms < ready_at {
                return false;
            }
            sk.target_kind == SKILL_TARGET_SELF
                || l2_hot_world_core::npc_ai::npc_in_attack_range(
                    dist_3d,
                    sk.distance.max(40.0),
                )
        },
        |eff_name| {
            !eff_name.is_empty()
                && npc_effects.is_some_and(|list| {
                    list.iter().any(|e| {
                        e.key == eff_name && e.expires_at_ms.is_none_or(|t| t > now_ms)
                    })
                })
        },
        &mut rng,
    );
    let Some((skill_idx, kind)) = picked else {
        return false;
    };
    let sk = skills[skill_idx].clone();
    execute_npc_combat_skill(
        world_data,
        store,
        state,
        npc_id,
        tmpl,
        target_id,
        target_conn,
        target_m_def,
        target_p_def,
        nsnap,
        &sk,
        kind,
        now_ms,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_npc_combat_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    tmpl: &Arc<crate::data_loader::NpcTemplate>,
    target_id: u32,
    target_conn: Option<u64>,
    target_m_def: f64,
    target_p_def: f64,
    nsnap: l2_hot_world_core::EntitySnapshot,
    sk: &l2_world_data::NpcCombatSkill,
    kind: l2_cold_world_core::npc_choice::SelectedActionKind,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    use l2_cold_world_core::npc_choice::SelectedActionKind;
    use l2_world_data::{
        NPC_SKILL_FLAG_DAMAGE_EFFECT, NPC_SKILL_FLAG_MAGIC_FORMULA, NPC_SKILL_FLAG_SPELL,
        SKILL_TARGET_SELF,
    };
    let uses_magic_formula = (sk.flags & (NPC_SKILL_FLAG_SPELL | NPC_SKILL_FLAG_MAGIC_FORMULA)) != 0;
    let skill_target_id = if sk.target_kind == SKILL_TARGET_SELF {
        npc_id
    } else {
        target_id
    };
    if sk.target_kind != SKILL_TARGET_SELF {
        let Some(tsnap) = state.hot_world.get_entity(target_id) else {
            return false;
        };
        if !state.geodata.has_line_of_sight(
            (
                f64_to_i32(f64::from(nsnap.x)),
                f64_to_i32(f64::from(nsnap.y)),
                f64_to_i32(f64::from(nsnap.z)),
            ),
            (
                f64_to_i32(f64::from(tsnap.x)),
                f64_to_i32(f64::from(tsnap.y)),
                f64_to_i32(f64::from(tsnap.z)),
            ),
        ) {
            return false;
        }
    }

    // Deduct MP (clamped >= 0.0) and record reuse via canonical floor helper.
    let new_mp = (nsnap.mp - sk.consumed_mp as f32).max(0.0);
    let _ = state.hot_world.set_vitals(
        npc_id,
        nsnap.hp,
        nsnap.max_hp,
        new_mp,
        nsnap.max_mp,
        nsnap.cp,
        nsnap.max_cp,
    );
    let reuse_ms = l2_cold_world_core::fight_loop::npc_skill_reuse_ms(
        sk.reuse_ms.round() as i64,
    )
    .max(0) as u64;
    state
        .npc_world
        .npc_skill_cooldowns
        .entry(npc_id)
        .or_default()
        .insert(sk.self_id, now_ms.saturating_add(reuse_ms));

    let cast_ms = sk.hit_time_ms.round().max(500.0) as u64;
    let started_pkt = encode_skill_started(
        npc_id as i32,
        skill_target_id as i32,
        sk.self_id as i32,
        sk.level as i32,
        cast_ms.min(i32::MAX as u64) as i32,
        reuse_ms.min(i32::MAX as u64) as i32,
        f64_to_i32(f64::from(nsnap.x)),
        f64_to_i32(f64::from(nsnap.y)),
        f64_to_i32(f64::from(nsnap.z)),
    );
    broadcast_to_npc_viewers(state, npc_id, Some(target_id), &started_pkt, outbound);

    if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
        if let Some(c) = n.combat.as_mut() {
            c.combat_active_at_ms = now_ms;
            c.swing_end_ms = now_ms.saturating_add(cast_ms);
            c.pending_hit = None;
        }
    }

    match kind {
        SelectedActionKind::Damage => {
            if !uses_magic_formula && (sk.flags & l2_world_data::NPC_SKILL_FLAG_BLOW) != 0 {
                npc_blow::release(
                    world_data, store, state, npc_id, tmpl, target_id, target_conn, target_p_def,
                    nsnap, npc_blow::Blow {
                        self_id: sk.self_id, level: sk.level, power: sk.power,
                        duration_ms: sk.duration_ms, raw_distance: sk.raw_distance,
                    }, now_ms, outbound,
                );
            } else {
                let is_dist_magic = matches!(sk.self_id, 4139 | 4289);
                let mut raw_dmg = if uses_magic_formula {
                    l2_hot_combat_core::calc_magic_damage(
                        tmpl.m_atk,
                        sk.power.max(1.0),
                        target_m_def,
                        false,
                        false,
                        false,
                    )
                } else {
                    let spread_roll = state.npc_world.rng.next_f64();
                    l2_hot_combat_core::c4_calc_melee_damage(
                        tmpl.p_atk,
                        tmpl.p_atk_rnd,
                        target_p_def,
                        false,
                        false,
                        sk.power.max(1.0),
                        1.0,
                        0.0,
                        spread_roll,
                    )
                };
                if is_dist_magic {
                    if let Some(tsnap) = state.hot_world.get_entity(target_id) {
                        let dx = f64::from(nsnap.x) - f64::from(tsnap.x);
                        let dy = f64::from(nsnap.y) - f64::from(tsnap.y);
                        let dz = f64::from(nsnap.z) - f64::from(tsnap.z);
                        let dist_3d = (dx * dx + dy * dy + dz * dz).sqrt();
                        let range = if sk.raw_distance > 0.0 {
                            sk.raw_distance
                        } else {
                            200.0
                        };
                        raw_dmg *= l2_hot_combat_core::magic_distance_damage_factor(dist_3d, range);
                    }
                }
                let dmg = raw_dmg.round().max(1.0).min(i32::MAX as f64) as i32;
                apply_damage_with_stats_flags(
                    world_data, store, state, npc_id, target_id, dmg, now_ms, false,
                    uses_magic_formula, outbound,
                );
                handle_post_npc_skill_deaths(state, npc_id, tmpl, target_id, now_ms, outbound);
            }
        }
        SelectedActionKind::Buff => {
            let show_lvl = state.npc_world.show_monster_level;
            let sem = l2_skills_core::skill_rules::resolve_rule(
                sk.self_id as i32,
                sk.level as i32,
                "",
                sk.power,
                sk.duration_ms,
                (sk.flags & NPC_SKILL_FLAG_SPELL) != 0,
                sk.raw_distance,
            );
            let mut buff_targets: Vec<u32> = vec![npc_id];
            if sem.source_target.as_deref() == Some("clan") {
                let radius = if sem.radius > 0.0 { sem.radius } else { 400.0 };
                let leader_opt = state
                    .npc_world
                    .minion_leader_by_npc
                    .get(&npc_id)
                    .copied()
                    .or_else(|| {
                        state
                            .npc_world
                            .minions_by_leader
                            .contains_key(&npc_id)
                            .then_some(npc_id)
                    });
                if let Some(leader_id) = leader_opt {
                    let mut group: Vec<u32> = vec![leader_id];
                    if let Some(siblings) = state.npc_world.minions_by_leader.get(&leader_id) {
                        group.extend(siblings.iter().copied());
                    }
                    for ally_id in group {
                        if ally_id == npc_id || buff_targets.contains(&ally_id) {
                            continue;
                        }
                        let (Some(ally_npc), Some(asnap)) = (
                            state.npc_world.npcs.get(&ally_id),
                            state.hot_world.get_entity(ally_id),
                        ) else {
                            continue;
                        };
                        if ally_npc.dead || (asnap.flags & FLAG_ALIVE) == 0 {
                            continue;
                        }
                        let dist = distance_2d(
                            f64::from(nsnap.x),
                            f64::from(nsnap.y),
                            f64::from(asnap.x),
                            f64::from(asnap.y),
                        );
                        let dz = (f64::from(nsnap.z) - f64::from(asnap.z)).abs();
                        if dist <= radius && dz <= 600.0 {
                            buff_targets.push(ally_id);
                        }
                    }
                }
                let wire_targets: Vec<i32> = buff_targets.iter().map(|&id| id as i32).collect();
                let launched_pkt = encode_magic_skill_launched(
                    npc_id as i32,
                    sk.self_id as i32,
                    sk.level as i32,
                    &wire_targets,
                );
                broadcast_to_npc_viewers(state, npc_id, Some(target_id), &launched_pkt, outbound);
            }
            for ally_id in buff_targets {
                let _ = super::effects::apply_skill_effect_to_target(
                    world_data,
                    store,
                    state,
                    npc_id,
                    ally_id,
                    sk.self_id,
                    sk.level as i32,
                    now_ms,
                    show_lvl,
                    outbound,
                );
            }
        }
        SelectedActionKind::HardControl
        | SelectedActionKind::Sleep
        | SelectedActionKind::Root
        | SelectedActionKind::Mute
        | SelectedActionKind::Debuff => {
            // Only `damageEffect` skills deal direct damage in addition to
            // rolling their effect; pure `effect` debuffs (Sleep/Hold/Poison/
            // Weaken/Decrease Speed) carry land/effect params in `power` and
            // must NOT deal direct damage.
            if (sk.flags & NPC_SKILL_FLAG_DAMAGE_EFFECT) != 0
                && sk.power > 0.0
                && sk.target_kind != SKILL_TARGET_SELF
            {
                let raw_dmg = if uses_magic_formula {
                    l2_hot_combat_core::calc_magic_damage(
                        tmpl.m_atk,
                        sk.power,
                        target_m_def,
                        false,
                        false,
                        false,
                    )
                } else {
                    let spread_roll = state.npc_world.rng.next_f64();
                    l2_hot_combat_core::c4_calc_melee_damage(
                        tmpl.p_atk,
                        tmpl.p_atk_rnd,
                        target_p_def,
                        false,
                        false,
                        sk.power,
                        1.0,
                        0.0,
                        spread_roll,
                    )
                };
                let dmg = raw_dmg.round().max(1.0).min(i32::MAX as f64) as i32;
                apply_damage_with_stats_flags(
                    world_data, store, state, npc_id, target_id, dmg, now_ms, false,
                    uses_magic_formula, outbound,
                );
                handle_post_npc_skill_deaths(state, npc_id, tmpl, target_id, now_ms, outbound);
            }
            let target_alive = state
                .hot_world
                .get_entity(target_id)
                .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
            if target_alive {
                let show_lvl = state.npc_world.show_monster_level;
                if super::effects::apply_skill_effect_to_target(
                    world_data,
                    store,
                    state,
                    npc_id,
                    target_id,
                    sk.self_id,
                    sk.level as i32,
                    now_ms,
                    show_lvl,
                    outbound,
                ) {
                    state.npc_world.npc_last_debuff_at_ms.insert(npc_id, now_ms);
                    if sk.target_kind != SKILL_TARGET_SELF
                        && target_id != npc_id
                        && l2_skills_core::lifecycle::is_fly_away_skill(sk.self_id)
                    {
                        let _ = super::skills::apply_fly_away_knockback(
                            state, npc_id, target_id, 250.0, outbound,
                        );
                    }
                }
            }
        }
    }
    true
}

/// Processes C4 `SEE_SPELL` reactions for nearby engaged regular raid bosses
/// and raid minions within `2000u`:
/// - Non-enemy spells with `effect_point > 0` add normalized hate against
///   engaged raid bosses (`3000 * ep / max_hp`) and raid minions
///   (`1500 * ep / max_hp`) when the speller is not already their top target.
/// - Engaged raid minions whose current target casts any spell roll the C4
///   `1/15` trigger to counter with a usable physical special skill.
#[allow(clippy::too_many_arguments)]
pub(super) fn notify_raid_see_spell(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    speller_id: u32,
    is_enemy_spell: bool,
    effect_point: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.active_combat_npcs.is_empty() {
        return;
    }
    let Some(ssnap) = state.hot_world.get_entity(speller_id) else {
        return;
    };
    if (ssnap.flags & FLAG_ALIVE) == 0 {
        return;
    }
    let sx = f64::from(ssnap.x);
    let sy = f64::from(ssnap.y);
    let sz = f64::from(ssnap.z);
    let mut nearby: Vec<(
        u32,
        bool,
        Option<l2_cold_world_core::npc_choice::RaidMinionRole>,
        u32,
        u64,
        f64,
        Arc<crate::data_loader::NpcTemplate>,
    )> = Vec::new();
    let candidate_ids: Vec<u32> = state.aoi_grid.query_radius(sx, sy, 2_000.0);
    for nid in candidate_ids {
        let Some(npc) = state.npc_world.npcs.get(&nid) else {
            continue;
        };
        if npc.dead {
            continue;
        }
        let Some(combat) = npc.combat else {
            continue;
        };
        let Some(nsnap) = state.hot_world.get_entity(nid) else {
            continue;
        };
        if (nsnap.flags & FLAG_ALIVE) == 0 || (f64::from(nsnap.z) - sz).abs() > 600.0 {
            continue;
        }
        let is_boss = is_regular_raid_boss(&npc.template);
        let minion_role = if !is_boss
            && state
                .npc_world
                .minion_leader_by_npc
                .get(&nid)
                .and_then(|lid| state.npc_world.npcs.get(lid))
                .is_some_and(|l| is_regular_raid_boss(&l.template))
        {
            let skills = world_data
                .npc_combat_skills
                .get(&npc.template.self_id)
                .map(|s| s.as_ref())
                .unwrap_or(&[]);
            let ai_type = l2_cold_world_core::npc_choice::ai_type_for(
                parse_npc_ai_type(world_data.npc_ai_type(npc.template.self_id)),
                skills,
                f64::from(npc.template.atk_radius),
            );
            Some(l2_cold_world_core::npc_choice::classify_raid_minion_role(
                ai_type, skills,
            ))
        } else {
            None
        };
        if !is_boss && minion_role.is_none() {
            continue;
        }
        if !state.geodata.has_line_of_sight(
            (
                f64_to_i32(f64::from(nsnap.x)),
                f64_to_i32(f64::from(nsnap.y)),
                f64_to_i32(f64::from(nsnap.z)),
            ),
            (f64_to_i32(sx), f64_to_i32(sy), f64_to_i32(sz)),
        ) {
            continue;
        }
        nearby.push((
            nid,
            is_boss,
            minion_role,
            combat.target_id,
            combat.swing_end_ms,
            f64::from(nsnap.max_hp),
            Arc::clone(&npc.template),
        ));
    }
    if nearby.is_empty() {
        return;
    }
    let target_conn_opt = state.char_to_conn.get(&i64::from(speller_id)).copied();
    let (target_m_def, target_p_def) = target_conn_opt
        .and_then(|tc| state.sessions.get(&tc))
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.combat.m_def, a.combat.p_def))
        .unwrap_or((100.0, 100.0));
    for (nid, is_boss, minion_role, combat_target_id, swing_end_ms, max_hp, tmpl) in nearby {
        // Raid healers override `SEE_SPELL` with an empty handler (0 hate, 0 counter).
        if minion_role == Some(l2_cold_world_core::npc_choice::RaidMinionRole::Healer) {
            continue;
        }
        let see_spell_ep = if !is_enemy_spell && effect_point > 0.0 {
            effect_point
        } else if is_enemy_spell && effect_point < 0.0 {
            // In C4 skill metadata, offensive spells carry negative EffectPoint
            // magnitudes which generate positive threat against the caster.
            -effect_point
        } else {
            0.0
        };
        if see_spell_ep > 0.0 && combat_target_id != speller_id {
            let hate =
                l2_cold_world_core::npc_choice::raid_see_spell_hate(see_spell_ep, max_hp, is_boss);
            if hate > 0.0 {
                let _ = state.npc_world.record_npc_hate(nid, speller_id, hate);
            }
        }
        if minion_role == Some(l2_cold_world_core::npc_choice::RaidMinionRole::Fighter)
            && combat_target_id == speller_id
            && now_ms >= swing_end_ms
        {
            let Some(target_conn) = target_conn_opt else {
                continue;
            };
            let Some(skills) = world_data.npc_combat_skills.get(&tmpl.self_id) else {
                continue;
            };
            let Some(nsnap) = state.hot_world.get_entity(nid) else {
                continue;
            };
            let npc_imp = super::effects::npc_impairments(state, nid, now_ms);
            let cd_map = state.npc_world.npc_skill_cooldowns.get(&nid);
            let cur_mp = f64::from(nsnap.mp);
            let dist_3d = ((sx - f64::from(nsnap.x)).powi(2)
                + (sy - f64::from(nsnap.y)).powi(2)
                + (sz - f64::from(nsnap.z)).powi(2))
            .sqrt();
            let chosen = l2_cold_world_core::npc_choice::select_physical_special_skill(
                skills,
                |sk| {
                    l2_hot_combat_core::can_cast(&npc_imp, false)
                        && cur_mp >= sk.consumed_mp
                        && now_ms >= cd_map.and_then(|m| m.get(&sk.self_id).copied()).unwrap_or(0)
                        && l2_hot_world_core::npc_ai::npc_in_attack_range(
                            dist_3d,
                            sk.distance.max(40.0),
                        )
                },
            );
            if let Some(idx) = chosen {
                let roll = state.npc_world.rng.next_f64();
                if l2_cold_world_core::npc_choice::should_raid_fighter_use_skill(roll) {
                    let sk = skills[idx].clone();
                    let _ = execute_npc_combat_skill(
                        world_data,
                        store,
                        state,
                        nid,
                        &tmpl,
                        speller_id,
                        Some(target_conn),
                        target_m_def,
                        target_p_def,
                        nsnap,
                        &sk,
                        l2_cold_world_core::npc_choice::SelectedActionKind::Damage,
                        now_ms,
                        outbound,
                    );
                }
            }
        }
    }
}

fn handle_post_npc_skill_deaths(
    state: &mut WorldState,
    npc_id: u32,
    tmpl: &Arc<crate::data_loader::NpcTemplate>,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let npc_dead = state
        .hot_world
        .get_entity(npc_id)
        .is_some_and(|s| (s.flags & FLAG_ALIVE) == 0);
    if npc_dead {
        end_npc_fight(state, npc_id, outbound);
        return;
    }
    let target_dead = state
        .hot_world
        .get_entity(target_id)
        .is_some_and(|s| (s.flags & FLAG_ALIVE) == 0);
    if target_dead {
        let npc_siege_guard = state
            .hot_world
            .get_entity(npc_id)
            .is_some_and(|s| (s.flags & FLAG_SIEGE_GUARD) != 0);
        if let Some(next_target) = pick_engageable_hate_target(
            state,
            npc_id,
            Some(target_id),
            npc_siege_guard,
            tmpl.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
            false,
        ) {
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = n.combat.as_mut() {
                    c.target_id = next_target;
                    c.combat_active_at_ms = now_ms;
                    c.pending_hit = None;
c.unreachable_since_ms = None;
                    return;
                }
            }
        }
        end_npc_fight(state, npc_id, outbound);
    }
}

struct NpcSkillRng<'a>(&'a mut l2_hot_combat_core::CombatRng);

impl l2_cold_world_core::rng::ColdRng for NpcSkillRng<'_> {
    fn next_f64(&mut self) -> f64 {
        self.0.next_f64()
    }
}

fn tick_npc_combat(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.active_combat_npcs.is_empty() {
        return;
    }

    let mut i = 0;
    while i < state.npc_world.active_combat_npcs.len() {
        let npc_id = state.npc_world.active_combat_npcs[i];
        let keep = tick_single_npc_combat(world_data, store, state, npc_id, now_ms, outbound);
        if keep {
            i += 1;
        } else {
            state.npc_world.active_combat_set.remove(&npc_id);
            state.npc_world.active_combat_npcs.swap_remove(i);
        }
    }
}

fn pick_engageable_hate_target(
    state: &mut WorldState,
    npc_id: u32,
    drop_target: Option<u32>,
    npc_siege_guard: bool,
    passive_grand_boss: bool,
    preserve_dropped: bool,
) -> Option<u32> {
    if let Some(tid) = drop_target {
        if !preserve_dropped {
            let _ = state.npc_world.remove_npc_hate_target(npc_id, tid);
        }
    }
    let mut skipped_fake_dead: Vec<u32> = Vec::new();
    loop {
        let mut candidates: Vec<(u32, f64)> = state
            .npc_world
            .npc_hate
            .get(&npc_id)?
            .iter()
            .filter(|(_, h)| h.is_finite() && *h > 0.0)
            .filter_map(|(id, h)| id.parse::<u32>().ok().map(|u| (u, *h)))
            .collect();
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let Some((cand, _)) = candidates.into_iter().find(|(id, _)| {
            !(preserve_dropped && drop_target == Some(*id)) && !skipped_fake_dead.contains(id)
        }) else {
            return None;
        };
        let is_summon_cand = state.npc_world.summons.contains_key(&cand);
        let is_npc_cand = !is_summon_cand && state.npc_world.npcs.contains_key(&cand);
        let t_state = match state.char_to_conn.get(&i64::from(cand)).copied() {
            None if is_summon_cand => match (
                state.npc_world.npcs.get(&cand),
                state.hot_world.get_entity(cand),
            ) {
                (Some(sn), Some(ts))
                    if !sn.dead
                        && (ts.flags & FLAG_ALIVE) != 0
                        && state
                            .npc_world
                            .summons
                            .get(&cand)
                            .is_some_and(|s| !s.pet_dead) =>
                {
                    AggroTargetState::Alive
                }
                (Some(_), Some(_)) => AggroTargetState::Dead,
                _ => AggroTargetState::Offline,
            },
            None if npc_siege_guard && state.npc_world.siege_runtime.hq_by_object_id.contains_key(&cand) => {
                AggroTargetState::Alive
            }
            None if super::bots::is_bot_id(state, cand) => {
                if super::bots::bot_alive_for_combat(state, cand) {
                    AggroTargetState::Alive
                } else {
                    AggroTargetState::Dead
                }
            }
            None if is_npc_cand => match (
                state.npc_world.npcs.get(&cand),
                state.hot_world.get_entity(cand),
            ) {
                (Some(n), Some(ts))
                    if !n.dead && n.template.is_attackable() && (ts.flags & FLAG_ALIVE) != 0 =>
                {
                    AggroTargetState::Alive
                }
                _ => AggroTargetState::Dead,
            },
            None => AggroTargetState::Offline,
            Some(tc) => match state.sessions.get(&tc) {
                None => AggroTargetState::Stale,
                Some(s) if super::toggle_skills::is_fake_dead(s) => AggroTargetState::FakeDead,
                Some(s) => match (s.actor.as_ref(), state.hot_world.get_entity(cand)) {
                    (Some(_), Some(ts)) if (ts.flags & FLAG_ALIVE) != 0 => AggroTargetState::Alive,
                    (Some(_), Some(_)) => AggroTargetState::Dead,
                    _ => AggroTargetState::Stale,
                },
            },
        };
        let valid = evaluate_aggro_target_validity(&AggroTargetValidityInput {
            target_class: if is_summon_cand {
                AggroTargetClass::Summon
            } else if is_npc_cand {
                AggroTargetClass::ConfusionNpc
            } else {
                AggroTargetClass::Player
            },
            state: t_state,
            is_self: cand == npc_id,
            siege_guard: npc_siege_guard,
            can_guard_attack: npc_siege_guard && super::siege::guards::may_hit(state, npc_id, cand),
            passive_grand_boss,
            non_guard_siege_type: super::siege::is_passive_siege_structure(state, npc_id),
        });
        if valid.can_engage || (is_npc_cand && valid.valid) {
            return Some(cand);
        }
        if t_state == AggroTargetState::FakeDead {
            skipped_fake_dead.push(cand);
            continue;
        }
        let _ = state.npc_world.remove_npc_hate_target(npc_id, cand);
    }
}

/// Picks a random living attackable NPC within `radius` 3D units of `(ox, oy, oz)`
/// using the spatial AOI grid and sorted IDs for deterministic simulation RNG.
fn pick_random_nearby_npc_3d(
    state: &mut WorldState,
    exclude_npc_id: Option<u32>,
    attacker_id: u32,
    ox: f64,
    oy: f64,
    oz: f64,
    radius: f64,
) -> Option<u32> {
    let radius_sq = radius * radius;
    let mut candidates: Vec<u32> = state
        .aoi_grid
        .query_radius(ox, oy, radius)
        .into_iter()
        .filter(|&oid| {
            exclude_npc_id != Some(oid)
                && state.npc_world.npcs.get(&oid).is_some_and(|n| {
                    !n.dead
                        && super::siege::is_npc_attackable_by_actor(
                            state,
                            oid,
                            attacker_id,
                            n.template.is_attackable(),
                        )
                })
        })
        .filter(|&oid| {
            state.hot_world.get_entity(oid).is_some_and(|s| {
                if (s.flags & FLAG_ALIVE) == 0 {
                    return false;
                }
                let dx = f64::from(s.x) - ox;
                let dy = f64::from(s.y) - oy;
                let dz = f64::from(s.z) - oz;
                dx * dx + dy * dy + dz * dz <= radius_sq
            })
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_unstable();
    let idx = (state.npc_world.rng.next_f64().clamp(0.0, 0.999_999_9) * candidates.len() as f64)
        as usize;
    candidates.get(idx).copied()
}

/// Dispatches Infinity Axe Critical Discord (`6613 -> 3581-1`) gated by
/// `effects::roll_effect_land` so confusion trait resistance, `debuffVuln`,
/// `levelDepend`, and `magicLevel` are honored before switching NPC hate.
fn apply_sa_distrust_proc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    proc_def: &WeaponSaProcDef,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let magic = proc_def
        .semantic
        .uses_magic_formula_effective(proc_def.spell);
    let magic_level = proc_def.semantic.magic_level.map(f64_to_i32);
    if !super::effects::roll_effect_land(
        world_data,
        state,
        caster_id,
        target_id,
        proc_def.skill_id as i32,
        proc_def.level,
        magic,
        &proc_def.semantic,
        magic_level,
        true,
        now_ms,
        outbound,
    ) {
        return false;
    }
    apply_npc_distrust(state, caster_id, target_id, 20.0, now_ms, outbound)
}

/// Applies `i_distrust` (Curse Discord 1163 / Infinity Axe proc 3581): picks a random
/// living attackable NPC within 500u 3D of `target_npc_id` and forces `target_npc_id`
/// to switch hate/target onto that nearby monster.
pub(super) fn apply_npc_distrust(
    state: &mut WorldState,
    caster_id: u32,
    target_npc_id: u32,
    hate_bonus: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let is_valid_npc = state
        .npc_world
        .npcs
        .get(&target_npc_id)
        .is_some_and(|n| !n.dead && n.template.is_attackable());
    if !is_valid_npc {
        return false;
    }
    let Some(tsnap) = state.hot_world.get_entity(target_npc_id) else {
        return false;
    };
    let Some(chosen_npc) = pick_random_nearby_npc_3d(
        state,
        Some(target_npc_id),
        target_npc_id,
        f64::from(tsnap.x),
        f64::from(tsnap.y),
        f64::from(tsnap.z),
        500.0,
    ) else {
        let _ = caster_id;
        return false;
    };
    let top_hate = state
        .npc_world
        .npc_hate
        .get(&target_npc_id)
        .map(|entries| {
            entries
                .iter()
                .map(|(_, h)| if h.is_finite() { *h } else { 0.0 })
                .fold(0.0f64, f64::max)
        })
        .unwrap_or(0.0);
    let bump = top_hate + hate_bonus.max(20.0);
    let _ = state.npc_world.record_npc_hate(target_npc_id, chosen_npc, bump);
    enter_npc_combat_skip_aggro(state, target_npc_id, chosen_npc, now_ms, outbound);
    if let Some(n) = state.npc_world.npcs.get_mut(&target_npc_id) {
        if let Some(c) = n.combat.as_mut() {
            c.target_id = chosen_npc;
            c.pending_hit = None;
            c.combat_active_at_ms = now_ms;
        }
    }
    true
}

/// Applies `i_randomize_hate` (Confusion 2 / Switch 12 / Scroll of Critical Escape 2074):
/// Fisher-Yates shuffles hate amounts across existing entries in `npc_hate[target_npc_id]`
/// and retargets the NPC to the new highest-hate attacker.
pub(super) fn randomize_npc_hate(
    state: &mut WorldState,
    target_npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let entry_count = state
        .npc_world
        .npc_hate
        .get(&target_npc_id)
        .map(Vec::len)
        .unwrap_or(0);
    if entry_count < 2 {
        return false;
    }
    let mut values: Vec<f64> = state.npc_world.npc_hate[&target_npc_id]
        .iter()
        .map(|(_, h)| *h)
        .collect();
    for i in (1..values.len()).rev() {
        let j = (state.npc_world.rng.next_f64().clamp(0.0, 0.999_999_9) * (i + 1) as f64) as usize;
        values.swap(i, j);
    }
    if let Some(entries) = state.npc_world.npc_hate.get_mut(&target_npc_id) {
        for ((_, h), new_h) in entries.iter_mut().zip(values.into_iter()) {
            *h = new_h;
        }
    }
    retarget_npc_after_aggro_change(state, target_npc_id, now_ms, outbound);
    true
}

fn tick_single_npc_combat(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if state.npc_world.grand.casting(npc_id) {
        return true;
    }
    let Some((dead, tmpl, combat)) = state
        .npc_world
        .npcs
        .get(&npc_id)
        .and_then(|n| Some((n.dead, Arc::clone(&n.template), n.combat?)))
    else {
        return false;
    };
    if dead {
        return false;
    }
    let Some(nsnap) = state.hot_world.get_entity(npc_id) else {
        return false;
    };

    if now_ms < combat.combat_start_at_ms {
        return true;
    }

    let target_id = combat.target_id;
    let npc_siege_guard = (nsnap.flags & FLAG_SIEGE_GUARD) != 0;
    let target_conn_opt = state.char_to_conn.get(&i64::from(target_id)).copied();
    let is_summon_target =
        target_conn_opt.is_none() && state.npc_world.summons.contains_key(&target_id);
    let is_bot_target = target_conn_opt.is_none()
        && !is_summon_target
        && super::bots::is_bot_id(state, target_id);
    let is_npc_target = target_conn_opt.is_none()
        && !is_summon_target
        && !is_bot_target
        && state.npc_world.npcs.contains_key(&target_id);
    let target_state = match target_conn_opt {
        None if is_summon_target => match (
            state.npc_world.npcs.get(&target_id),
            state.hot_world.get_entity(target_id),
        ) {
            (Some(sn), Some(ts))
                if !sn.dead
                    && (ts.flags & FLAG_ALIVE) != 0
                    && state
                        .npc_world
                        .summons
                        .get(&target_id)
                        .is_some_and(|s| !s.pet_dead) =>
            {
                AggroTargetState::Alive
            }
            (Some(_), Some(_)) => AggroTargetState::Dead,
            _ => AggroTargetState::Offline,
        },
        None if is_bot_target => {
            if super::bots::bot_alive_for_combat(state, target_id) {
                AggroTargetState::Alive
            } else {
                AggroTargetState::Dead
            }
        }
        None if is_npc_target => match state.npc_world.npcs.get(&target_id) {
            Some(tn) if !tn.dead => AggroTargetState::Alive,
            _ => AggroTargetState::Dead,
        },
        None => AggroTargetState::Offline,
        Some(tc) => match state.sessions.get(&tc) {
            None => AggroTargetState::Stale,
            Some(s) if super::toggle_skills::is_fake_dead(s) => AggroTargetState::FakeDead,
            Some(s) => match (s.actor.as_ref(), state.hot_world.get_entity(target_id)) {
                (Some(_), Some(ts)) => {
                    if (ts.flags & FLAG_ALIVE) == 0 {
                        AggroTargetState::Dead
                    } else {
                        AggroTargetState::Alive
                    }
                }
                _ => AggroTargetState::Stale,
            },
        },
    };
    let target_validity = evaluate_aggro_target_validity(&AggroTargetValidityInput {
        target_class: if is_summon_target {
            AggroTargetClass::Summon
        } else {
            AggroTargetClass::Player
        },
        state: target_state,
        is_self: target_id == npc_id,
        siege_guard: npc_siege_guard,
        can_guard_attack: npc_siege_guard
            && super::siege::guards::may_hit(state, npc_id, target_id),
        passive_grand_boss: tmpl.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
        non_guard_siege_type: super::siege::is_passive_siege_structure(state, npc_id),
    });
    if !target_validity.can_engage {
        let is_fake_dead = target_state == AggroTargetState::FakeDead;
        let suspend = l2_hot_combat_core::control_suspend_transition(is_fake_dead, false, false);
        if suspend.action == "end_fight_preserve_aggro" && suspend.preserve_aggro {
            // Preserve the fake-dead target in hate; switch to another valid
            // hated target if one exists, otherwise end the fight.
            if let Some(next_target) = pick_engageable_hate_target(
                state,
                npc_id,
                Some(target_id),
                npc_siege_guard,
                tmpl.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
                true,
            ) {
                if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                    if let Some(c) = n.combat.as_mut() {
                        c.target_id = next_target;
                        c.combat_active_at_ms = now_ms;
                        c.pending_hit = None;
c.unreachable_since_ms = None;
                        return true;
                    }
                }
            }
            end_npc_fight(state, npc_id, outbound);
            return false;
        }
        if let Some(next_target) = pick_engageable_hate_target(
            state,
            npc_id,
            Some(target_id),
            npc_siege_guard,
            tmpl.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
            false,
        ) {
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = n.combat.as_mut() {
                    c.target_id = next_target;
                    c.combat_active_at_ms = now_ms;
                    c.pending_hit = None;
c.unreachable_since_ms = None;
                    return true;
                }
            }
        }
        end_npc_fight(state, npc_id, outbound);
        return false;
    }
    let Some((tsnap, player_p_def, player_evasion, player_shield_p_def, player_shield_rate, player_dex, player_radius, player_head)) =
        (if let Some(target_conn) = target_conn_opt {
            state.sessions.get(&target_conn).and_then(|s| {
                let a = s.actor.as_ref()?;
                let ts = state.hot_world.get_entity(target_id)?;
                Some((
                    ts,
                    a.combat.p_def,
                    a.combat.evasion,
                    a.combat.shield_p_def,
                    a.combat.shield_rate,
                    a.combat.dex,
                    a.radius,
                    a.head,
                ))
            })
        } else if is_summon_target {
            state.npc_world.npcs.get(&target_id).and_then(|sn| {
                if sn.dead {
                    return None;
                }
                let ts = state.hot_world.get_entity(target_id)?;
                let d = super::damage_modifiers::npc_defense(
                    world_data, state, target_id, &sn.template, ts.max_hp.into(), now_ms,
                ).melee;
                Some((
                    ts,
                    d.p_def,
                    d.evasion,
                    d.shield_p_def,
                    d.shield_rate,
                    d.dex,
                    sn.template.radius.max(0.0),
                    sn.head,
                ))
            })
        } else if is_bot_target {
            super::bots::bot_melee_target(state, target_id).and_then(|b| {
                if b.dead {
                    return None;
                }
                let ts = state.hot_world.get_entity(target_id)?;
                Some((
                    ts,
                    b.p_def,
                    b.evasion,
                    b.shield_p_def,
                    b.shield_rate,
                    b.dex,
                    9.0,
                    b.head,
                ))
            })
        } else if is_npc_target {
            state.npc_world.npcs.get(&target_id).and_then(|tn| {
                if tn.dead {
                    return None;
                }
                let ts = state.hot_world.get_entity(target_id)?;
                let d = super::damage_modifiers::npc_defense(
                    world_data, state, target_id, &tn.template, ts.max_hp.into(), now_ms,
                ).melee;
                Some((
                    ts,
                    d.p_def,
                    d.evasion,
                    d.shield_p_def,
                    d.shield_rate,
                    d.dex,
                    tn.template.radius,
                    tn.head,
                ))
            })
        } else {
            None
        })
    else {
        end_npc_fight(state, npc_id, outbound);
        return false;
    };

    // C4 control (Stun/Sleep/Paralyze/Fear) suspends the combat loop while
    // keeping its target/hate: the NPC stops moving and takes no actions until
    // the effect expires. Root/immobile stops only travel; an in-range swing
    // still lands. Physical mute never reaches here (it does not block AI).
    let npc_impairments = super::effects::npc_impairments(state, npc_id, now_ms);
    let npc_can_move = l2_hot_combat_core::can_move(&npc_impairments);
    let npc_moving = (nsnap.flags & l2_hot_world_core::FLAG_MOVING) != 0;
    if !npc_can_move && npc_moving {
        let _ = state.hot_world.stop_movement(npc_id);
        let head = state.npc_world.npcs.get(&npc_id).map(|n| n.head).unwrap_or(0);
        let stop = encode_stop_move(
            npc_id as i32,
            f64_to_i32(f64::from(nsnap.x)),
            f64_to_i32(f64::from(nsnap.y)),
            f64_to_i32(f64::from(nsnap.z)),
            head,
        );
        broadcast_to_npc_viewers(state, npc_id, Some(target_id), &stop, outbound);
    }
    if npc_impairments.afraid {
        if !l2_hot_combat_core::can_fear_flee(&npc_impairments) {
            return true;
        }
        let source_id = super::effects::npc_fear_source_id(state, npc_id, now_ms)
            .filter(|&id| state.hot_world.get_entity(id).is_some())
            .unwrap_or(target_id);
        let origin_xy = super::effects::npc_fear_origin(state, npc_id, now_ms).or_else(|| {
            state
                .hot_world
                .get_entity(source_id)
                .map(|src_snap| (f64::from(src_snap.x), f64::from(src_snap.y)))
        });
        if let Some((sx, sy)) = origin_xy {
            let nx = f64::from(nsnap.x);
            let ny = f64::from(nsnap.y);
            let nz = f64::from(nsnap.z);
            if (nsnap.flags & l2_hot_world_core::FLAG_MOVING) == 0 {
                let (fx, fy) = l2_hot_combat_core::fear_flee_destination(
                    nx,
                    ny,
                    sx,
                    sy,
                    350.0,
                );
                let _ = state.hot_world.set_destination(
                    npc_id,
                    fx as f32,
                    fy as f32,
                    nz as f32,
                    tmpl.run_spd as f32,
                );
                let mv = l2_c4_protocol::game_responses::encode_move_to_location(
                    npc_id as i32,
                    f64_to_i32(fx),
                    f64_to_i32(fy),
                    f64_to_i32(nz),
                    f64_to_i32(nx),
                    f64_to_i32(ny),
                    f64_to_i32(nz),
                );
                broadcast_to_npc_viewers(state, npc_id, Some(source_id), &mv, outbound);
            }
        }
        return true;
    }
    if !l2_hot_combat_core::can_attack(&npc_impairments) {
        return true;
    }
    if npc_impairments.confused && !is_npc_target {
        let alt_npc = pick_random_nearby_npc_3d(
            state,
            Some(npc_id),
            npc_id,
            f64::from(nsnap.x),
            f64::from(nsnap.y),
            f64::from(nsnap.z),
            500.0,
        );
        if let Some(new_tid) = alt_npc {
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = n.combat.as_mut() {
                    c.target_id = new_tid;
                    c.pending_hit = None;
                    c.combat_active_at_ms = now_ms;
                }
            }
            // Stop this tick so the next tick resolves target snapshot/stats
            // from the newly selected NPC instead of the previous player.
            return true;
        } else {
            end_npc_fight(state, npc_id, outbound);
            return false;
        }
    }

    let nx = f64::from(nsnap.x);
    let ny = f64::from(nsnap.y);
    let nz = f64::from(nsnap.z);
    state
        .npc_world
        .npc_sight_history
        .entry(npc_id)
        .or_default()
        .push((f64_to_i32(nx), f64_to_i32(ny), f64_to_i32(nz)));
    if (nsnap.flags & l2_hot_world_core::FLAG_MOVING) != 0 {
        state.aoi_grid.upsert(npc_id, nx, ny);
    }
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let tz = f64::from(tsnap.z);
    let dist = distance_2d(nx, ny, tx, ty);
    let dz_target = nz - tz;
    let dist_3d = ((tx - nx).powi(2) + (ty - ny).powi(2) + dz_target.powi(2)).sqrt();

    // Periodic `RandomizeAttackDesire`:
    // - Regular raid boss: every 60s, 20% chance (`Rand(5) < 1`).
    // - Regular raid minion: every 2s, 1/3 chance (`Rand(3) < 1`).
    let is_regular_boss_now = is_regular_raid_boss(&tmpl);
    let is_regular_minion_now = !is_regular_boss_now
        && state
            .npc_world
            .minion_leader_by_npc
            .get(&npc_id)
            .and_then(|lid| state.npc_world.npcs.get(lid))
            .is_some_and(|l| !l.dead && is_regular_raid_boss(&l.template));
    if is_regular_boss_now {
        let next_at = state
            .npc_world
            .npc_next_randomize_hate_ms
            .entry(npc_id)
            .or_insert_with(|| {
                now_ms.saturating_add(l2_hot_world_core::npc_ai::RAID_BOSS_RANDOMIZE_INTERVAL_MS)
            });
        if now_ms >= *next_at {
            *next_at =
                now_ms.saturating_add(l2_hot_world_core::npc_ai::RAID_BOSS_RANDOMIZE_INTERVAL_MS);
            if state.npc_world.rng.next_f64()
                < l2_hot_world_core::npc_ai::RAID_BOSS_RANDOMIZE_CHANCE
                && randomize_npc_hate(state, npc_id, now_ms, outbound)
            {
                let still_same = state
                    .npc_world
                    .npcs
                    .get(&npc_id)
                    .and_then(|n| n.combat.as_ref())
                    .is_some_and(|c| c.target_id == target_id);
                if !still_same {
                    return state
                        .npc_world
                        .npcs
                        .get(&npc_id)
                        .is_some_and(|n| n.combat.is_some());
                }
            }
        }
    } else if is_regular_minion_now {
        let next_at = state
            .npc_world
            .npc_next_minion_timer_ms
            .entry(npc_id)
            .or_insert_with(|| {
                now_ms.saturating_add(l2_hot_world_core::npc_ai::RAID_MINION_TIMER_INTERVAL_MS)
            });
        if now_ms >= *next_at {
            *next_at =
                now_ms.saturating_add(l2_hot_world_core::npc_ai::RAID_MINION_TIMER_INTERVAL_MS);
            if state.npc_world.rng.next_f64()
                < l2_hot_world_core::npc_ai::RAID_MINION_RANDOMIZE_CHANCE
                && randomize_npc_hate(state, npc_id, now_ms, outbound)
            {
                let still_same = state
                    .npc_world
                    .npcs
                    .get(&npc_id)
                    .and_then(|n| n.combat.as_ref())
                    .is_some_and(|c| c.target_id == target_id);
                if !still_same {
                    return state
                        .npc_world
                        .npcs
                        .get(&npc_id)
                        .is_some_and(|n| n.combat.is_some());
                }
            }
        }
    }

    // 500u minion leash: teleport raid-boss minion back near its living leader if drifted > 500u.
    if let Some(leader_id) = state.npc_world.minion_leader_by_npc.get(&npc_id).copied() {
        if let (Some(leader_npc), Some(lsnap)) = (
            state.npc_world.npcs.get(&leader_id),
            state.hot_world.get_entity(leader_id),
        ) {
            if !leader_npc.dead && is_regular_raid_boss(&leader_npc.template) && (lsnap.flags & FLAG_ALIVE) != 0 {
                let lx = f64::from(lsnap.x);
                let ly = f64::from(lsnap.y);
                let lz = f64::from(lsnap.z);
                if l2_hot_world_core::npc_ai::raid_minion_exceeds_leash(distance_2d(nx, ny, lx, ly)) {
                    let rx = f64_to_i32(lx) + 60;
                    let ry = f64_to_i32(ly);
                    let rz = f64_to_i32(lz);
                    let m_head = state.npc_world.npcs.get(&npc_id).map(|n| n.head).unwrap_or(0);
                    super::npc_world::teleport_npc_to(state, npc_id, rx, ry, rz, m_head, outbound);
                    let target_far = l2_hot_world_core::npc_ai::raid_minion_exceeds_leash(
                        distance_2d(tx, ty, lx, ly),
                    );
                    if target_far {
                        let leash = l2_hot_world_core::npc_ai::RAID_MINION_LEASH_RANGE;
                        let next_target = state.npc_world.remove_npc_hate_if(
                            npc_id,
                            super::npc_world::HateClearCondition::BeyondDistSq {
                                origin: (lx, ly, lz),
                                max_dist_sq: leash * leash,
                            },
                            |id| {
                                state
                                    .hot_world
                                    .get_entity(id)
                                    .filter(|s| (s.flags & FLAG_ALIVE) != 0)
                                    .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)))
                            },
                        );
                        if let Some(new_target) = next_target {
                            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                                if let Some(c) = n.combat.as_mut() {
                                    c.target_id = new_target;
                                    c.combat_active_at_ms = now_ms;
                                    c.pending_hit = None;
                                }
                            }
                            return true;
                        }
                        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                            n.combat = None;
                            n.state_attack = false;
                            n.state_run = false;
                        }
                        if let Some(snap) = state.hot_world.get_entity(npc_id) {
                            let _ = state.hot_world.set_flags(npc_id, snap.flags & !FLAG_COMBAT);
                        }
                        state.npc_world.npc_pathfind_fails.remove(&npc_id);
                        state.npc_world.npc_next_randomize_hate_ms.remove(&npc_id);
                        state.npc_world.npc_next_minion_timer_ms.remove(&npc_id);
                        state.npc_world.npc_sight_history.remove(&npc_id);
                        return false;
                    }
                    if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                        if let Some(c) = n.combat.as_mut() {
                            c.combat_active_at_ms = now_ms;
                            c.pending_hit = None;
                        }
                    }
                    return true;
                }
            }
        }
    }

    // Regular raid boss peace-zone reset, 1500u spawn-home leash, and unreachable-target teleport home.
    // Grand Bosses (Queen Ant, Core, Orfen, etc.) use dedicated lair geometry and are excluded.
    let mut raid_target_blocked = false;
    if is_regular_raid_boss(&tmpl) {
        let (home_x, home_y) = state
            .npc_world
            .npcs
            .get(&npc_id)
            .map(|n| (f64::from(n.home_x), f64::from(n.home_y)))
            .unwrap_or((nx, ny));
        let in_peace = world_data
            .zones
            .is_in_peace_zone(tx, ty, Some(tz.round() as i32))
            || world_data
                .zones
                .is_in_peace_zone(nx, ny, Some(nz.round() as i32));
        let boss_over_leash =
            l2_hot_world_core::npc_ai::raid_boss_exceeds_leash(distance_2d(nx, ny, home_x, home_y));
        let has_los = state.geodata.has_line_of_sight(
            (f64_to_i32(nx), f64_to_i32(ny), f64_to_i32(nz)),
            (f64_to_i32(tx), f64_to_i32(ty), f64_to_i32(tz)),
        );
        let dz = nz - tz;
        let blocked = !has_los || dz.abs() > l2_hot_world_core::npc_ai::RAID_UNREACHABLE_MAX_DZ;
        raid_target_blocked = blocked;
        let unreach_elapsed = if blocked {
            let since = combat.unreachable_since_ms.unwrap_or(now_ms);
            if combat.unreachable_since_ms.is_none() {
                if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                    if let Some(c) = n.combat.as_mut() {
                        c.unreachable_since_ms = Some(since);
                    }
                }
            }
            now_ms.saturating_sub(since)
        } else {
            if combat.unreachable_since_ms.is_some() {
                if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                    if let Some(c) = n.combat.as_mut() {
                        c.unreachable_since_ms = None;
                    }
                }
            }
            0
        };
        let target_unreachable =
            l2_hot_world_core::npc_ai::raid_target_unreachable(has_los, dz, unreach_elapsed);
        if in_peace || boss_over_leash || target_unreachable {
            super::npc_world::raid_boss_leash_reset_home(state, npc_id, outbound);
            return false;
        }
        if blocked && npc_moving {
            let _ = state.hot_world.stop_movement(npc_id);
            let head = state.npc_world.npcs.get(&npc_id).map(|n| n.head).unwrap_or(0);
            let stop = encode_stop_move(
                npc_id as i32,
                f64_to_i32(nx),
                f64_to_i32(ny),
                f64_to_i32(nz),
                head,
            );
            broadcast_to_npc_viewers(state, npc_id, Some(target_id), &stop, outbound);
        }
    }

    let combat_action = l2_hot_world_core::npc_ai::decide_npc_combat_action(
        &l2_hot_world_core::npc_ai::NpcCombatLoopInput {
            target_valid: true,
            target_dead: false,
            target_fake_dead: false,
            distance_2d: (!raid_target_blocked).then_some(dist_3d),
            elapsed_ms: Some(now_ms.saturating_sub(combat.combat_active_at_ms)),
            impaired: false,
            sees: None,
            in_range: None,
            straight_walk: None,
        },
    );
    if combat_action.0 == "forget_target_retarget"
        || (!raid_target_blocked
            && l2_hot_world_core::npc_ai::npc_should_forget_target_3d(dist_3d, dz_target))
    {
        if let Some(next_target) = pick_engageable_hate_target(
            state,
            npc_id,
            Some(target_id),
            npc_siege_guard,
            tmpl.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
            false,
        ) {
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = n.combat.as_mut() {
                    c.target_id = next_target;
                    c.combat_active_at_ms = now_ms;
                    c.pending_hit = None;
c.unreachable_since_ms = None;
                    return true;
                }
            }
        }
        end_npc_fight(state, npc_id, outbound);
        return false;
    }

    // Apply pending NPC melee hit if due
    if let Some(hit) = combat.pending_hit {
        if now_ms >= hit.hit_at_ms {
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = n.combat.as_mut() {
                    c.pending_hit = None;
                }
            }
            if hit.landed && (hit.damage > 0 || hit.reflected > 0) && dist < WORLD_CLIENT_VIEW_RADIUS
                && (!npc_siege_guard || (hit.target_id == target_id
                    && super::siege::guards::can_see(state, nsnap, tsnap)))
            {
                if hit.damage > 0 {
                    let dealt = apply_damage_with_stats_flags(
                        world_data,
                        store,
                        state,
                        npc_id,
                        hit.target_id,
                        hit.damage,
                        now_ms,
                        hit.critical,
                        false,
                        outbound,
                    );
                    let absorb = world_data.npc_effect_traits.combat(tmpl.self_id).absorb;
                    if dealt > 0 && absorb > 0.
                        && !damage_modifiers::npc_weapon_kind(world_data, &tmpl).is_bow()
                    {
                        absorb_npc_hit(state, npc_id, hit.target_id, absorb, dealt, outbound);
                    }
                }
                if hit.reflected > 0
                    && state
                        .hot_world
                        .get_entity(npc_id)
                        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
                {
                    apply_damage_with_stats(
                        world_data,
                        store,
                        state,
                        hit.target_id,
                        npc_id,
                        hit.reflected,
                        now_ms,
                        outbound,
                    );
                }
                // Stop immediately if the NPC died (from reflection), or retarget
                // if only the current target died while other attackers remain.
                let npc_dead = state
                    .hot_world
                    .get_entity(npc_id)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) == 0);
                let target_dead = state
                    .hot_world
                    .get_entity(target_id)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) == 0);
                if npc_dead {
                    end_npc_fight(state, npc_id, outbound);
                    return false;
                }
                if target_dead {
                    if let Some(next_target) = pick_engageable_hate_target(
                        state,
                        npc_id,
                        Some(target_id),
                        npc_siege_guard,
                        tmpl.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
                        false,
                    ) {
                        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                            if let Some(c) = n.combat.as_mut() {
                                c.target_id = next_target;
                                c.combat_active_at_ms = now_ms;
                                c.pending_hit = None;
c.unreachable_since_ms = None;
                                return true;
                            }
                        }
                    }
                    end_npc_fight(state, npc_id, outbound);
                    return false;
                }
            }
        }
    }

    if now_ms < combat.swing_end_ms {
        return true;
    }

    let atk_range = if npc_siege_guard {
        l2_hot_combat_core::effective_range(tmpl.radius, player_radius, f64::from(tmpl.atk_radius))
    } else {
        f64::from(tmpl.atk_radius.max(0)).max(player_radius)
    };

    // While a regular raid boss's target is blocked (no LOS or |dZ| > 250u),
    // hold position without casting or swinging through walls until the 5s reset fires.
    if raid_target_blocked {
        return true;
    }

    // A visible bot has a real combat view and no player connection.
    if (target_conn_opt.is_some() || is_bot_target)
        && dist < WORLD_CLIENT_VIEW_RADIUS
        && try_cast_npc_combat_skill(
            world_data, store, state, npc_id, &tmpl, target_id, target_conn_opt,
            &npc_impairments, nsnap, dist_3d, now_ms, outbound,
        )
    {
        #[cfg(feature = "bots")]
        if is_bot_target {
            state.sim.living.work.hot_npc_spells += 1;
        }
        return true;
    }

    if l2_hot_world_core::npc_ai::npc_in_attack_range(dist_3d, atk_range) {
        state.npc_world.npc_pathfind_fails.remove(&npc_id);
        if npc_siege_guard && !super::siege::guards::can_see(state, nsnap, tsnap) {
            end_npc_fight(state, npc_id, outbound);
            return false;
        }
        let _ = state.hot_world.stop_movement(npc_id);
        let new_head = compute_l2_heading(tx - nx, ty - ny, tmpl.level);
        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
            n.head = new_head;
        }
        let pos_ctx = position_context(
            nx,
            ny,
            tx,
            ty,
            player_head,
            super::stat_sources::is_game_night_for(state.npc_world.last_is_night),
        );
        let player_shield_angle = state
            .char_to_conn
            .get(&i64::from(target_id))
            .and_then(|tc| state.sessions.get(tc))
            .and_then(|s| s.actor.as_ref())
            .map(|a| a.combat.shield_def_angle)
            .unwrap_or(l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE);
        let facing = is_facing(tx, ty, player_head, nx, ny, player_shield_angle);
        // Attack.prepareNpcMeleeHit reads the NPC's accumulated pCritDamageMul/
        // Add (active effects on the NPC) and passes no Critical Anger bonus.
        let npc_mods = state
            .npc_world
            .npc_effects
            .get(&npc_id)
            .map(|effects| super::effects::compute_modifiers(effects, now_ms))
            .unwrap_or_default();
        // Attack.prepareNpcMeleeHit: NPC attackers apply hitModifier(src, dst)
        // and never a PvP multiplier (NPCs are not playable actors). Attacker
        // target bonuses come from its passive + active effect snapshot; the
        // player target's weakness stats come from its full stat snapshot.
        let Some(target_terms) = damage_modifiers::target_hit_terms(state, target_id, now_ms) else {
            return true;
        };
        let mut attacker_mods = tmpl.passive_damage_modifiers;
        attacker_mods.merge(&l2_hot_combat_core::DamageModifierStats::from_modifiers(&npc_mods));
        let attacker_weapon = damage_modifiers::npc_weapon_kind(world_data, &tmpl);
        let bow = attacker_weapon.is_bow();
        let timing = attack_times(
            (f64::from(tmpl.atk_spd) * npc_mods.p_atk_spd_mul).max(1.), bow, 1500., 1.,
        );
        let modifier = damage_modifiers::combined_damage_modifier(
            false,
            false,
            DamageTrait::None,
            attacker_weapon,
            false,
            PvpDamageKind::Melee,
            &attacker_mods,
            &target_terms,
        );
        let attacker = MeleeAttacker {
            p_atk: (tmpl.p_atk * npc_mods.p_atk_mul + npc_mods.p_atk_add).max(1.),
            p_atk_rnd: tmpl.p_atk_rnd,
            accur: (tmpl.combat_accuracy() + npc_mods.p_accuracy_combat_add).max(1.),
            crit_rate: (tmpl.crit * npc_mods.p_crit_rate_mul + npc_mods.p_crit_rate_add).max(0.),
            crit_damage_mul: world_data.npc_effect_traits.combat(tmpl.self_id).crit_damage
                * npc_mods.p_crit_damage_mul,
            crit_damage_add: npc_mods.p_crit_damage_add,
            critical_anger: 0.0,
            bow,
            soulshot: false,
            soulshot_grade_flag: 0,
        };
        let defender = MeleeDefender {
            p_def: player_p_def,
            evasion: player_evasion,
            shield_p_def: player_shield_p_def,
            shield_rate: player_shield_rate,
            dex: player_dex,
            max_hp: f64::from(tsnap.max_hp),
            reflect_pct: reflect_dam_for_entity(state, target_id, now_ms),
        };
        let outcome = resolve_melee_hit(
            &attacker,
            &defender,
            pos_ctx,
            nz - tz,
            facing,
            modifier,
            &mut state.npc_world.rng,
        );

        let atk_pkt = encode_attack(
            npc_id as i32,
            target_id as i32,
            outcome.damage,
            outcome.flags,
            f64_to_i32(nx),
            f64_to_i32(ny),
            f64_to_i32(nz),
            &[],
        );
        broadcast_to_npc_viewers(state, npc_id, Some(target_id), &atk_pkt, outbound);

        let draw_ms = timing.draw_ms.round().max(1.0) as u64;
        let cycle_ms = timing.cycle_ms.round().max(1.0) as u64;
        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = n.combat.as_mut() {
                c.combat_active_at_ms = now_ms;
                c.swing_end_ms = now_ms.saturating_add(cycle_ms);
                c.pending_hit = Some(super::npc_world::NpcPendingHit {
                    target_id,
                    hit_at_ms: now_ms.saturating_add(draw_ms),
                    damage: outcome.damage,
                    landed: outcome.landed,
                    critical: outcome.critical,
                    reflected: if outcome.landed { outcome.reflected.max(0) } else { 0 },
                });
            }
        }
    } else if (nsnap.flags & l2_hot_world_core::FLAG_MOVING) == 0
        && npc_can_move
        && !raid_target_blocked
    {
        // Approach player via straight walk, 10-slot sight ring, or bounded 1k-node A*.
        let from_pt = (f64_to_i32(nx), f64_to_i32(ny), f64_to_i32(nz));
        let to_pt = (f64_to_i32(tx), f64_to_i32(ty), f64_to_i32(tz));
        let geo_loaded =
            state.geodata.has_region_for(from_pt.0, from_pt.1)
                && state.geodata.has_region_for(to_pt.0, to_pt.1);
        let mut stepping_stone = false;
        let (stop_x, stop_y, stop_z) = if geo_loaded
            && !state.geodata.can_walk_straight(from_pt, to_pt)
        {
            let ring = state
                .npc_world
                .npc_sight_history
                .get(&npc_id)
                .copied()
                .unwrap_or_default();
            if let Some((wx, wy, wz)) = state.geodata.find_passing_pos_on_sight(from_pt, to_pt, &ring)
            {
                state.npc_world.npc_pathfind_fails.remove(&npc_id);
                stepping_stone = (wx, wy, wz) != to_pt;
                (wx, wy, wz)
            } else {
                let fails = state
                    .npc_world
                    .npc_pathfind_fails
                    .entry(npc_id)
                    .or_insert(0);
                *fails = fails.saturating_add(1);
                let fail_count = *fails;
                if is_regular_boss_now
                    && l2_hot_world_core::npc_ai::raid_boss_should_anti_glitch_teleport(
                        fail_count, dist_3d,
                    )
                {
                    let head = state.npc_world.npcs.get(&npc_id).map(|n| n.head).unwrap_or(0);
                    state.npc_world.npc_pathfind_fails.remove(&npc_id);
                    super::npc_world::teleport_npc_to(
                        state, npc_id, to_pt.0, to_pt.1, to_pt.2, head, outbound,
                    );
                    return true;
                }
                if !is_regular_boss_now
                    && l2_hot_world_core::npc_ai::npc_pathfind_failed_out(fail_count)
                {
                    state.npc_world.npc_pathfind_fails.remove(&npc_id);
                    if let Some(next_target) = pick_engageable_hate_target(
                        state,
                        npc_id,
                        Some(target_id),
                        npc_siege_guard,
                        tmpl.self_id == PASSIVE_GRAND_BOSS_SELF_ID,
                        false,
                    ) {
                        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                            if let Some(c) = n.combat.as_mut() {
                                c.target_id = next_target;
                                c.combat_active_at_ms = now_ms;
                                c.pending_hit = None;
                                c.unreachable_since_ms = None;
                                return true;
                            }
                        }
                    }
                    end_npc_fight(state, npc_id, outbound);
                    return false;
                }
                return true;
            }
        } else {
            state.npc_world.npc_pathfind_fails.remove(&npc_id);
            action_stop_coords(nx, ny, nz, tx, ty, tz, atk_range, false)
        };
        let _ = state.hot_world.set_destination(
            npc_id,
            stop_x as f32,
            stop_y as f32,
            stop_z as f32,
            tmpl.run_spd as f32,
        );
        let move_pkt = if stepping_stone {
            l2_c4_protocol::game_responses::encode_move_to_location(
                npc_id as i32,
                stop_x,
                stop_y,
                stop_z,
                f64_to_i32(nx),
                f64_to_i32(ny),
                f64_to_i32(nz),
            )
        } else {
            encode_move_to_pawn(
                npc_id as i32,
                target_id as i32,
                atk_range.round() as i32,
                f64_to_i32(nx),
                f64_to_i32(ny),
                f64_to_i32(nz),
            )
        };
        broadcast_to_npc_viewers(state, npc_id, Some(target_id), &move_pkt, outbound);
    }

    true
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::data_loader::{
        NpcSpawnCoord, NpcSpawnDef, NpcTemplate, NpcTerritoryBound, SkillDef, SkillLevelDef,
        SkillTreeEntry, SkillTreeLevel, SpawnPeriod,
    };
    use crate::persistence::{NewCharacterSpec, WorldStore};
    use std::collections::BTreeMap;
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use std::sync::atomic::AtomicU64;
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_TEMP_DB: AtomicU64 = AtomicU64::new(0);

    fn test_world_state(
        gremlin_hp: f64,
    ) -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32, u32, u32) {
        test_world_state_seeded(gremlin_hp, 1, 0, 0, 78)
    }

    fn test_world_state_seeded(
        gremlin_hp: f64,
        player_level: i32,
        player_exp: i64,
        player_sp: i64,
        max_level: u32,
    ) -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32, u32, u32) {
        let mut world_data = LoadedWorldData::minimal_builtin();
        let gremlin = NpcTemplate {
            self_id: 5198,
            display_id: None,
            kind: "Monster".to_string(),
            name: "Gremlin".to_string(),
            title: String::new(),
            level: 1,
            hostile: false,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 9.0,
            p_atk_rnd: 30.0,
            p_def: 39.0,
            m_atk: 3.0,
            m_def: 32.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 278,
            cast_spd: 253,
            atk_radius: 40,
            walk_spd: 22,
            run_spd: 55,
            max_hp: gremlin_hp,
            max_mp: 44.0,
            rev_hp: 3.16,
            rev_mp: 0.91,
            corpse_time_ms: 500,
            radius: 10.0,
            size: 15.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp: 29.0,
            sp: 2,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
            passive_abnormal_mods: Default::default(),
        };
        let town_npc = NpcTemplate {
            self_id: 7009,
            kind: "Npc".to_string(),
            name: "Newbie Helper".to_string(),
            max_hp: 100.0,
            ..gremlin.clone()
        };
        let stakato = NpcTemplate {
            self_id: 794,
            name: "Blade Stakato".to_string(),
            level: 41,
            max_hp: 100.0,
            exp: 1.251041046996,
            sp: 137,
            ..gremlin.clone()
        };
        world_data.add_test_npc(
            gremlin,
            crate::data_loader::NpcSpawnArea {
                self_id: "test_gremlin".to_string(),
                bounds: vec![NpcTerritoryBound {
                    loc_x: -71300,
                    loc_y: 258271,
                    min_z: -3148,
                    max_z: -3104,
                }],
                spawns: vec![NpcSpawnDef {
                    self_id: 5198,
                    name: "Gremlin".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: -71300,
                        loc_y: 258271,
                        loc_z: -3104,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 1,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );
        world_data.add_test_npc(
            town_npc,
            crate::data_loader::NpcSpawnArea {
                self_id: "test_helper".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: 7009,
                    name: "Newbie Helper".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: -71280,
                        loc_y: 258271,
                        loc_z: -3104,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 1,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );

        world_data.add_test_npc(
            stakato,
            crate::data_loader::NpcSpawnArea {
                self_id: "test_stakato".to_string(),
                bounds: vec![NpcTerritoryBound {
                    loc_x: -71320,
                    loc_y: 258271,
                    min_z: -3148,
                    max_z: -3104,
                }],
                spawns: vec![NpcSpawnDef {
                    self_id: 794,
                    name: "Blade Stakato".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: -71320,
                        loc_y: 258271,
                        loc_z: -3104,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 1,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(7);
        let spawned = spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert_eq!(spawned, 3);

        let gremlin_id = npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 5198)
            .unwrap()
            .id;
        let helper_id = npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 7009)
            .unwrap()
            .id;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!(
            "l2_combat_exp_{}_{}_{nanos}.sqlite",
            std::process::id(),
            NEXT_TEMP_DB.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ));
        let _ = std::fs::remove_file(&db_path);
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.ensure_account("headless_1", "test").unwrap();
        let (vhp, vmp, vcp) = if player_level == 1 {
            (126.0, 38.0, 50.0)
        } else {
            world_data.vitals_for(0, player_level.max(1) as u32)
        };
        let created = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "Fighter".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: player_level,
                hp: vhp,
                max_hp: vhp,
                mp: vmp,
                max_mp: vmp,
                cp: vcp,
                max_cp: vcp,
                loc_x: -71338,
                loc_y: 258271,
                loc_z: -3104,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let player_id = created.id as u32;
        if player_exp != 0 || player_sp != 0 {
            store
                .record_experience(created.id, player_level, player_exp, player_sp, true)
                .unwrap();
        }
        let ch = store.character_by_id(created.id).unwrap();
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);

        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: vhp as f32,
                max_hp: vhp as f32,
                mp: vmp as f32,
                max_mp: vmp as f32,
                cp: vcp as f32,
                max_cp: vcp as f32,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -71338.0,
                y: 258271.0,
                z: -3104.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, -71338.0, 258271.0);

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_npcs.insert(gremlin_id);
        session.known_npcs.insert(helper_id);
        session.combat.auto_target_id = Some(gremlin_id);

        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(i64::from(player_id), 1u64);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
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
        state.sim.config.general.max_level = max_level;
        let store = Arc::new(Mutex::new(store));
        (world_data, store, state, player_id, gremlin_id, helper_id)
    }

    fn opcodes_of(outbound: &[OutboundCmd]) -> Vec<u8> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => l2_c4_protocol::unframe_body(frame)
                    .ok()
                    .and_then(|b| b.first().copied()),
                _ => None,
            })
            .collect()
    }

    fn outgoing_bodies(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .collect()
    }

    // Parses a ConsoleText (0x64) carrying only numeric (kind 1) params.
    fn console_text_numbers(body: &[u8]) -> Option<(i32, Vec<i32>)> {
        if body.first().copied() != Some(0x64) {
            return None;
        }
        let mut r = PacketReader::new(body);
        let text_id = r.read_d().ok()?;
        let count = r.read_d().ok()?;
        let mut params = Vec::new();
        for _ in 0..count.max(0) {
            if r.read_d().ok()? != 1 {
                return None;
            }
            params.push(r.read_d().ok()?);
        }
        Some((text_id, params))
    }

    fn console_texts(outbound: &[OutboundCmd]) -> Vec<(i32, Vec<i32>)> {
        outgoing_bodies(outbound)
            .iter()
            .filter_map(|body| console_text_numbers(body))
            .collect()
    }

    // Returns (level, exp, sp, max_hp, hp, max_mp, mp) from a UserInfo (0x04) body.
    fn user_info_state(
        body: &[u8],
        expected_actor: i32,
    ) -> Option<(i32, i32, i32, i32, i32, i32, i32)> {
        if body.first().copied() != Some(0x04) || body.len() < 21 {
            return None;
        }
        let actor_id = i32::from_le_bytes([body[17], body[18], body[19], body[20]]);
        if actor_id != expected_actor {
            return None;
        }
        let mut r = PacketReader::new(body);
        for _ in 0..5 {
            r.read_d().ok()?;
        }
        r.read_s().ok()?;
        let _race = r.read_d().ok()?;
        let _sex = r.read_d().ok()?;
        let _class_id = r.read_d().ok()?;
        let level = r.read_d().ok()?;
        let exp = r.read_d().ok()?;
        for _ in 0..6 {
            r.read_d().ok()?;
        }
        let max_hp = r.read_d().ok()?;
        let hp = r.read_d().ok()?;
        let max_mp = r.read_d().ok()?;
        let mp = r.read_d().ok()?;
        let sp = r.read_d().ok()?;
        Some((level, exp, sp, max_hp, hp, max_mp, mp))
    }

    fn player_user_info_states(
        outbound: &[OutboundCmd],
        actor_id: i32,
    ) -> Vec<(i32, i32, i32, i32, i32, i32, i32)> {
        outgoing_bodies(outbound)
            .iter()
            .filter_map(|body| user_info_state(body, actor_id))
            .collect()
    }

    fn status_update_attrs(body: &[u8]) -> Option<(i32, Vec<(i32, i32)>)> {
        if body.first().copied() != Some(0x0e) {
            return None;
        }
        let mut r = PacketReader::new(body);
        let object_id = r.read_d().ok()?;
        let count = r.read_d().ok()?;
        let mut attrs = Vec::new();
        for _ in 0..count.max(0) {
            let id = r.read_d().ok()?;
            let value = r.read_d().ok()?;
            attrs.push((id, value));
        }
        Some((object_id, attrs))
    }

    fn player_status_updates(outbound: &[OutboundCmd], actor_id: i32) -> Vec<Vec<(i32, i32)>> {
        outgoing_bodies(outbound)
            .iter()
            .filter_map(|body| status_update_attrs(body))
            .filter(|(id, _)| *id == actor_id)
            .map(|(_, attrs)| attrs)
            .collect()
    }

    fn attr(attrs: &[(i32, i32)], id: i32) -> Option<i32> {
        attrs
            .iter()
            .find(|&&(key, _)| key == id)
            .map(|&(_, value)| value)
    }

    fn arm_hostile_aggro(
        state: &mut WorldState,
        npc_id: u32,
        aggro_radius: f32,
        eligible_at_ms: u64,
        extra_flags: u32,
    ) {
        let snap = state.hot_world.get_entity(npc_id).expect("npc snapshot");
        let _ = state.hot_world.set_flags(
            npc_id,
            snap.flags | l2_hot_world_core::FLAG_HOSTILE | extra_flags,
        );
        assert!(state
            .hot_world
            .set_aggro_state(npc_id, aggro_radius, eligible_at_ms));
    }

    fn set_npc_clan(state: &mut WorldState, npc_id: u32, clan: &str, help_radius: f64) {
        let npc = state.npc_world.npcs.get_mut(&npc_id).expect("npc instance");
        let blueprint = npc.blueprint.as_mut().expect("spawned npc blueprint");
        let blueprint = Arc::get_mut(blueprint).expect("unique spawn blueprint");
        blueprint.clan_name = Arc::from(clan);
        blueprint.help_radius = help_radius;
    }

    fn silent_move_effect() -> super::super::effects::ActiveEffect {
        super::super::effects::ActiveEffect {
            key: "silent_move".to_string(),
            id: 221,
            level: 1,
            name: "Silent Move".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: String::new(),
            stack_family: None,
            stack_order: 0.0,
            dispellable: true,
            toggle: true,
            stats: vec![("silentMoving".to_string(), 1.0)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: None,
            sequence: 0,
        }
    }

    // Aggro: hostile NPC auto-aggros a nearby live player after the 10 s spawn
    // grace, with a 1 Hz sweep cadence like `NpcAggro.tickLiveActors`.
    #[test]
    fn social_aggro_respects_spawn_grace() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        set_npc_clan(&mut state, gremlin_id, "Goblin", 300.0);
        let mut passive_tmpl = (*state.npc_world.npcs.get(&gremlin_id).unwrap().template).clone();
        passive_tmpl.hostile = false;
        let gsnap = state.hot_world.get_entity(gremlin_id).expect("gremlin snap");
        let bp = Arc::new(super::super::npc_world::SpawnBlueprint {
            template: Arc::new(passive_tmpl),
            fixed_coord: Some(crate::data_loader::NpcSpawnCoord {
                loc_x: gsnap.x.round() as i32 + 50,
                loc_y: gsnap.y.round() as i32,
                loc_z: gsnap.z.round() as i32,
                head: 0,
            }),
            bounds: Arc::from([]),
            respawn_sec: 15,
            bias_sec: 0,
            period: crate::data_loader::SpawnPeriod::Always,
            aggro_radius: 0.0,
            clan_name: Arc::from("Goblin"),
            help_radius: 300.0,
            has_spoils: false,
        });
        state.npc_world.aggro_spawn_at_ms = 0;
        let (helper_id, _, _, _) =
            super::super::npc_world::spawn_instance_from_blueprint_with_geodata(
                &mut state.npc_world,
                &mut state.hot_world,
                &mut state.aoi_grid,
                &bp,
                None,
            )
            .expect("spawn passive clan helper");
        state
            .npc_world
            .social_assist_spawn_at_ms
            .insert(helper_id, 0);
        assert!(
            !state.npc_world.npcs.get(&helper_id).unwrap().template.hostile,
            "helper must be passive (!hostile)"
        );
        let mut out = Vec::new();
        // Negative control: passive clan helper still within 7s CLAN_ATTACKED spawn grace must not assist.
        apply_damage(&mut state, player_id, gremlin_id, 10, 6_999, &mut out);
        assert!(
            state.npc_world.npcs.get(&helper_id).unwrap().combat.is_none(),
            "passive clan helper inside 7s CLAN_ATTACKED spawn grace must not answer CLAN_ATTACKED"
        );
        // Positive control: once 7s CLAN_ATTACKED spawn grace expires, passive same-clan helper joins.
        notify_social_aggro(&mut state, gremlin_id, player_id, 7_000, &mut out);
        assert_eq!(
            state
                .npc_world
                .npcs
                .get(&helper_id)
                .and_then(|n| n.combat)
                .map(|c| c.target_id),
            Some(player_id),
            "positive control: passive clan helper past spawn grace must answer CLAN_ATTACKED"
        );
    }

    #[test]
    fn retarget_after_aggro_change_does_not_engage_idle_npc() {
        let (_wd, _store, mut st, player_id, npc_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        st.npc_world.record_npc_hate(npc_id, player_id, 250.0);
        assert!(st.npc_world.npcs.get(&npc_id).unwrap().combat.is_none());
        let mut out = Vec::new();
        retarget_npc_after_aggro_change(&mut st, npc_id, 1_000, &mut out);
        assert!(
            st.npc_world.npcs.get(&npc_id).unwrap().combat.is_none(),
            "de-aggro retarget must never pull an idle NPC into combat"
        );
    }

    #[test]
    fn raid_boss_dz_600_holds_for_5s_then_resets_home() {
        let (wd, store, mut st, player_id, npc_id, _helper) = test_world_state(1000.0);
        let (hx, hy, hz) = (1000, 1000, 0);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.self_id = 10375;
            t.raid_boss = true;
            n.template = Arc::new(t);
            n.home_x = hx;
            n.home_y = hy;
            n.home_z = hz;
        }
        let _ = st.hot_world.set_position(npc_id, (hx + 400) as f32, hy as f32, hz as f32);
        let _ = st.hot_world.set_position(player_id, (hx + 400) as f32, hy as f32, (hz + 600) as f32);
        let _ = st.hot_world.set_vitals(npc_id, 300.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        let mut out = Vec::new();
        enter_npc_combat_impl(&mut st, npc_id, player_id, 100, &mut out, true, false);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = n.combat.as_mut() {
                c.combat_start_at_ms = 0;
                c.swing_end_ms = 0;
            }
        }
        out.clear();
        // Tick 1 at |dZ|=600 (>500): must hold for unreachable timer instead of end_npc_fight.
        assert!(
            tick_single_npc_combat(&wd, &store, &mut st, npc_id, 1_000, &mut out),
            "regular raid boss at |dZ|=600 must stay in combat waiting for 5s unreachable reset"
        );
        // After 5s: must call raid_boss_leash_reset_home (teleports home and restores full HP).
        assert!(!tick_single_npc_combat(&wd, &store, &mut st, npc_id, 6_000, &mut out));
        let snap = st.hot_world.get_entity(npc_id).unwrap();
        assert_eq!((snap.x.round() as i32, snap.y.round() as i32), (hx, hy));
        assert_eq!(snap.hp, snap.max_hp, "raid boss reset must restore HP");
    }

    #[test]
    fn aggro_sweep_gates_by_spawn_territory_polygon() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let poly = Arc::from([
            crate::data_loader::NpcTerritoryBound { loc_x: 0, loc_y: 0, min_z: -500, max_z: 500 },
            crate::data_loader::NpcTerritoryBound { loc_x: 500, loc_y: 0, min_z: -500, max_z: 500 },
            crate::data_loader::NpcTerritoryBound { loc_x: 500, loc_y: 500, min_z: -500, max_z: 500 },
            crate::data_loader::NpcTerritoryBound { loc_x: 0, loc_y: 500, min_z: -500, max_z: 500 },
        ]);
        let tmpl = Arc::clone(&state.npc_world.npcs.get(&gremlin_id).unwrap().template);
        let bp = Arc::new(super::super::npc_world::SpawnBlueprint {
            template: tmpl,
            fixed_coord: None,
            bounds: poly,
            respawn_sec: 15,
            bias_sec: 0,
            period: crate::data_loader::SpawnPeriod::Always,
            aggro_radius: 500.0,
            clan_name: Arc::from(""),
            help_radius: 0.0,
            has_spoils: false,
        });
        let _ = state.hot_world.set_position(gremlin_id, 100.0, 100.0, 0.0);
        state.aoi_grid.upsert(gremlin_id, 100.0, 100.0);
        {
            let npc = state.npc_world.npcs.get_mut(&gremlin_id).unwrap();
            npc.blueprint = Some(bp);
            npc.home_x = 100;
            npc.home_y = 100;
            npc.home_z = 0;
        }
        arm_hostile_aggro(&mut state, gremlin_id, 500.0, 10_000, 0);
        state.npc_world.next_aggro_sweep_ms = 0;
        // Player at (-50, 100, 0) is only 150u away (< 500 aggro radius) but outside polygon.
        let _ = state.hot_world.set_position(player_id, -50.0, 100.0, 0.0);
        state.aoi_grid.upsert(player_id, -50.0, 100.0);
        let mut out = Vec::new();
        tick_npc_aggro(&mut state, 20_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none(),
            "outside spawn territory must block auto-aggro even inside aggro radius"
        );
        // Positive control: step inside polygon at (200, 100, 0) -> auto-aggros.
        let _ = state.hot_world.set_position(player_id, 200.0, 100.0, 0.0);
        state.aoi_grid.upsert(player_id, 200.0, 100.0);
        tick_npc_aggro(&mut state, 21_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_some(),
            "positive control: inside spawn territory must auto-aggro"
        );
    }

    #[test]
    fn chase_loop_uses_3d_4000_range_and_500_z_gate() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let _ = state.hot_world.set_position(gremlin_id, 100.0, 0.0, 0.0);
        let mut out = Vec::new();
        let now = state.wall_clock.now_ms();
        // 1800u horizontal, dZ=0: previously dropped at 1500, must now keep chasing.
        enter_npc_combat(&mut state, gremlin_id, player_id, now, &mut out);
        if let Some(c) = state.npc_world.npcs.get_mut(&gremlin_id).and_then(|n| n.combat.as_mut()) {
            c.combat_start_at_ms = 0;
            c.combat_active_at_ms = now;
        }
        let _ = state.hot_world.set_position(player_id, 1900.0, 0.0, 0.0);
        assert!(
            tick_single_npc_combat(&world_data, &store, &mut state, gremlin_id, now + 100, &mut out),
            "mob must keep chasing at 1800u (< 4000u) with dZ=0"
        );
        // |dZ| = 501 at close horizontal distance -> must drop target.
        let _ = state.hot_world.set_position(player_id, 150.0, 0.0, 501.0);
        assert!(
            !tick_single_npc_combat(&world_data, &store, &mut state, gremlin_id, now + 200, &mut out),
            "mob must drop target when |dZ| > 500"
        );
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none());
        // True 3D diagonal: dx=3980, dz=450 -> d3=4005.36 >= 4000 (while |dz| <= 500) -> drop.
        enter_npc_combat(&mut state, gremlin_id, player_id, now + 300, &mut out);
        if let Some(c) = state.npc_world.npcs.get_mut(&gremlin_id).and_then(|n| n.combat.as_mut()) {
            c.combat_start_at_ms = 0;
            c.combat_active_at_ms = now + 300;
        }
        let _ = state.hot_world.set_position(player_id, 4080.0, 0.0, 450.0);
        assert!(
            !tick_single_npc_combat(&world_data, &store, &mut state, gremlin_id, now + 400, &mut out),
            "mob must drop target when 3D distance >= 4000 even if 2D < 4000 and |dZ| <= 500"
        );
    }

    #[test]
    fn aggro_sweep_engages_hostile_npc_after_spawn_grace() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        arm_hostile_aggro(&mut state, gremlin_id, 500.0, 10_000, 0);
        state.npc_world.next_aggro_sweep_ms = 0;

        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 9_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none(),
            "negative control: spawn grace must block aggro before 10 s"
        );
        assert!(!state.npc_world.active_combat_npcs.contains(&gremlin_id));

        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 10_000, &mut out);
        let combat = state
            .npc_world
            .npcs
            .get(&gremlin_id)
            .and_then(|n| n.combat)
            .expect("hostile NPC must enter combat after spawn grace");
        assert_eq!(combat.target_id, player_id);
        assert!(state.npc_world.active_combat_npcs.contains(&gremlin_id));
        let ops = opcodes_of(&out);
        assert!(ops.contains(&0x2b), "AutoAttackStart broadcast to player: {ops:?}");
        assert!(ops.contains(&0x2e), "WalkAndRun broadcast to player: {ops:?}");
    }

    #[test]
    fn aggro_sweep_respects_range_height_hostility_and_town_guard() {
        // Range: player at -71338, NPC moved to 600 units away (range 500).
        let (world_data, store, mut state, _player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        arm_hostile_aggro(&mut state, gremlin_id, 500.0, 10_000, 0);
        assert!(state
            .hot_world
            .set_position(gremlin_id, -71338.0 + 600.0, 258271.0, -3104.0));
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 10_000, &mut out);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none());

        // Height: 500 units above the player exceeds MAX_AGGRO_Z_DIFFERENCE (400).
        let (world_data, store, mut state, _player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        arm_hostile_aggro(&mut state, gremlin_id, 500.0, 10_000, 0);
        assert!(state
            .hot_world
            .set_position(gremlin_id, -71300.0, 258271.0, -3104.0 + 500.0));
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 10_000, &mut out);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none());

        // Non-hostile NPC (attackable but not hostile) never auto-aggros.
        let (world_data, store, mut state, _player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        assert!(state.hot_world.set_aggro_state(gremlin_id, 500.0, 0));
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 10_000, &mut out);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none());

        // Town guard (FLAG_TOWN_GUARD) is excluded from the generic sweep.
        let (world_data, store, mut state, _player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        arm_hostile_aggro(
            &mut state,
            gremlin_id,
            500.0,
            10_000,
            l2_hot_world_core::FLAG_TOWN_GUARD,
        );
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 10_000, &mut out);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none());

        // Configured C4 aggro range is honored: 150-unit range ignores 200u.
        let (world_data, store, mut state, _player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        arm_hostile_aggro(&mut state, gremlin_id, 150.0, 10_000, 0);
        assert!(state
            .hot_world
            .set_position(gremlin_id, -71338.0 + 200.0, 258271.0, -3104.0));
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 10_000, &mut out);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none());
    }

    #[test]
    fn aggro_sweep_respects_silent_move_but_raid_bosses_see_through_it() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        arm_hostile_aggro(&mut state, gremlin_id, 500.0, 10_000, 0);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .effects
            .push(silent_move_effect());
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 10_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none(),
            "Silent Move must hide the player from ordinary hostile NPCs"
        );
        let player_snap = state.hot_world.get_entity(player_id).unwrap();
        assert_ne!(
            player_snap.flags & l2_hot_world_core::FLAG_SILENT_MOVING,
            0,
            "sweep must publish the player's Silent Move flag to the hot world"
        );

        // Raid bosses ignore Silent Move (`NpcAggro.engages`).
        let snap = state.hot_world.get_entity(gremlin_id).unwrap();
        let _ = state
            .hot_world
            .set_flags(gremlin_id, snap.flags | l2_hot_world_core::FLAG_RAID_BOSS);
        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 11_000, &mut out);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_some());
    }

    #[test]
    fn social_aggro_pulls_same_clan_helpers_with_negative_controls() {
        // Positive: idle same-clan helper within helpRadius joins the fight.
        let (_world_data, _store, mut state, player_id, gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .expect("stakato")
            .id;
        set_npc_clan(&mut state, gremlin_id, "Goblin", 300.0);
        set_npc_clan(&mut state, stakato_id, "Goblin", 300.0);
        set_npc_clan(&mut state, helper_id, "Goblin", 300.0);
        let mut out = Vec::new();
        apply_damage(&mut state, player_id, gremlin_id, 10, 10_000, &mut out);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_some());
        assert_eq!(
            state
                .npc_world
                .npcs
                .get(&stakato_id)
                .and_then(|n| n.combat)
                .map(|c| c.target_id),
            Some(player_id),
            "same-clan helper must join"
        );
        assert!(
            state.npc_world.npcs.get(&helper_id).unwrap().combat.is_none(),
            "non-attackable NPC must never be pulled into combat"
        );

        // Negative: different clan does not assist.
        let (_world_data, _store, mut state, player_id, gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .unwrap()
            .id;
        set_npc_clan(&mut state, gremlin_id, "Goblin", 300.0);
        set_npc_clan(&mut state, stakato_id, "Orc", 300.0);
        let _ = helper_id;
        let mut out = Vec::new();
        apply_damage(&mut state, player_id, gremlin_id, 10, 1_000, &mut out);
        assert!(state.npc_world.npcs.get(&stakato_id).unwrap().combat.is_none());

        // Negative: helper outside helpRadius does not assist.
        let (_world_data, _store, mut state, player_id, gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .unwrap()
            .id;
        set_npc_clan(&mut state, gremlin_id, "Goblin", 5.0);
        set_npc_clan(&mut state, stakato_id, "Goblin", 5.0);
        let _ = helper_id;
        let mut out = Vec::new();
        apply_damage(&mut state, player_id, gremlin_id, 10, 1_000, &mut out);
        assert!(state.npc_world.npcs.get(&stakato_id).unwrap().combat.is_none());

        // Negative: helper above the 600-unit Z tolerance does not assist.
        let (_world_data, _store, mut state, player_id, gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .unwrap()
            .id;
        set_npc_clan(&mut state, gremlin_id, "Goblin", 300.0);
        set_npc_clan(&mut state, stakato_id, "Goblin", 300.0);
        let _ = helper_id;
        // Gremlin Z is -3104; move Stakato 601 units above the attacked NPC.
        assert!(state
            .hot_world
            .set_position(stakato_id, -71320.0, 258271.0, -3104.0 + 601.0));
        let mut out = Vec::new();
        apply_damage(&mut state, player_id, gremlin_id, 10, 1_000, &mut out);
        assert!(state.npc_world.npcs.get(&stakato_id).unwrap().combat.is_none());
    }

    /// Town guards engage red-name (karma > 0) players within the C4 1000-unit
    /// guard radius; neutral players and guards outside 1000u are not engaged.
    #[test]
    fn town_guards_engage_red_name_players_within_1000_units() {
        // Positive: karma 240 player, guard 18u away -> guard enters combat and
        // broadcasts AutoAttackStart + WalkAndRun.
        let (world_data, store, mut state, player_id, _gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        {
            let snap = state.hot_world.get_entity(helper_id).unwrap();
            let _ = state
                .hot_world
                .set_flags(helper_id, snap.flags | l2_hot_world_core::FLAG_TOWN_GUARD);
            assert!(state.hot_world.set_position(helper_id, -71320.0, 258271.0, -3104.0));
            state.aoi_grid.upsert(helper_id, -71320.0, 258271.0);
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 240;
        }
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 1_000, &mut out);
        let guard = state.npc_world.npcs.get(&helper_id).unwrap();
        assert_eq!(
            guard.combat.map(|c| c.target_id),
            Some(player_id),
            "red player within 1000u must pull the town guard"
        );
        assert!(state.npc_world.active_combat_npcs.contains(&helper_id));
        let ops = opcodes_of(&out);
        assert!(
            ops.contains(&0x2b) && ops.contains(&0x2e),
            "guard AutoAttackStart + WalkAndRun expected: {ops:?}"
        );
        // Guard's combat loop starts its swing after the 1 s combat start delay.
        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 2_100, &mut out);
        let guard_combat = state
            .npc_world
            .npcs
            .get(&helper_id)
            .and_then(|n| n.combat)
            .expect("guard combat state");
        assert!(
            guard_combat.swing_end_ms > 0 || guard_combat.pending_hit.is_some(),
            "guard should begin an attack swing on the red player"
        );

        // Negative control: neutral (karma 0) player is never guard-engaged.
        let (world_data, store, mut state, _player_id, _gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        {
            let snap = state.hot_world.get_entity(helper_id).unwrap();
            let _ = state
                .hot_world
                .set_flags(helper_id, snap.flags | l2_hot_world_core::FLAG_TOWN_GUARD);
            assert!(state.hot_world.set_position(helper_id, -71320.0, 258271.0, -3104.0));
            state.aoi_grid.upsert(helper_id, -71320.0, 258271.0);
        }
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 1_000, &mut out);
        assert!(state.npc_world.npcs.get(&helper_id).unwrap().combat.is_none());

        // Negative control: red player with the guard 1200u away is not engaged.
        let (world_data, store, mut state, _player_id, _gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        {
            let snap = state.hot_world.get_entity(helper_id).unwrap();
            let _ = state
                .hot_world
                .set_flags(helper_id, snap.flags | l2_hot_world_core::FLAG_TOWN_GUARD);
            assert!(state
                .hot_world
                .set_position(helper_id, -71338.0 + 1200.0, 258271.0, -3104.0));
            state
                .aoi_grid
                .upsert(helper_id, -71338.0 + 1200.0, 258271.0);
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 240;
        }
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 1_000, &mut out);
        assert!(state.npc_world.npcs.get(&helper_id).unwrap().combat.is_none());

        // Negative control: a non-guard NPC is not pulled by the karma path.
        let (world_data, store, mut state, _player_id, _gremlin_id, helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let t0 = state.wall_clock.now_ms();
        {
            assert!(state.hot_world.set_position(helper_id, -71320.0, 258271.0, -3104.0));
            state.aoi_grid.upsert(helper_id, -71320.0, 258271.0);
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 240;
        }
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, t0 + 1_000, &mut out);
        assert!(state.npc_world.npcs.get(&helper_id).unwrap().combat.is_none());
    }

    #[test]
    fn passive_grand_boss_12002_refuses_combat_while_normal_npc_engages() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let mut out = Vec::new();
        // Positive control: normal attackable NPC enters combat.
        enter_npc_combat(&mut state, gremlin_id, player_id, 1_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_some(),
            "normal attackable NPC must engage"
        );

        // Negative: passive Grand Boss template 12002 refuses engagement.
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        {
            let npc = state.npc_world.npcs.get_mut(&gremlin_id).unwrap();
            let mut tmpl = (*npc.template).clone();
            tmpl.self_id = PASSIVE_GRAND_BOSS_SELF_ID;
            npc.template = Arc::new(tmpl);
        }
        let mut out = Vec::new();
        enter_npc_combat(&mut state, gremlin_id, player_id, 1_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none(),
            "passive Grand Boss 12002 must never enter combat"
        );
        // Negative: offline attacker absent from sessions and hot_world refuses combat.
        let (_world_data, _store, mut state, _player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let mut out = Vec::new();
        enter_npc_combat(&mut state, gremlin_id, 999_999, 1_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none(),
            "offline attacker absent from sessions and hot_world must never pull an NPC"
        );
    }

    #[test]
    fn social_assist_respects_in_combat_and_script_12173_override() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .unwrap()
            .id;
        set_npc_clan(&mut state, gremlin_id, "Goblin", 300.0);
        set_npc_clan(&mut state, stakato_id, "Goblin", 300.0);
        // Helper already in combat against the attacker: non-script helper is skipped.
        let mut out = Vec::new();
        enter_npc_combat(&mut state, stakato_id, player_id, 500, &mut out);
        assert_eq!(
            state
                .npc_world
                .npcs
                .get(&stakato_id)
                .unwrap()
                .combat
                .unwrap()
                .combat_active_at_ms,
            500
        );
        notify_social_aggro(&mut state, gremlin_id, player_id, 12_000, &mut out);
        assert_eq!(
            state
                .npc_world
                .npcs
                .get(&stakato_id)
                .unwrap()
                .combat
                .unwrap()
                .combat_active_at_ms,
            500,
            "non-script helper already targeting attacker must not be re-entered"
        );

        // Positive control: scripted helper 12173 overrides both in-combat and dest check.
        {
            let npc = state.npc_world.npcs.get_mut(&stakato_id).unwrap();
            let mut tmpl = (*npc.template).clone();
            tmpl.self_id = SOCIAL_ASSIST_SCRIPT_SELF_ID;
            npc.template = Arc::new(tmpl);
        }
        notify_social_aggro(&mut state, gremlin_id, player_id, 12_500, &mut out);
        assert_eq!(
            state
                .npc_world
                .npcs
                .get(&stakato_id)
                .unwrap()
                .combat
                .unwrap()
                .combat_active_at_ms,
            12_500,
            "scripted helper 12173 must assist even when already in combat targeting attacker"
        );
    }

    #[test]
    fn social_assist_enforces_7s_post_spawn_delay() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .unwrap()
            .id;
        set_npc_clan(&mut state, gremlin_id, "Goblin", 300.0);
        set_npc_clan(&mut state, stakato_id, "Goblin", 300.0);
        state
            .npc_world
            .social_assist_spawn_at_ms
            .insert(stakato_id, 10_000);
        let mut out = Vec::new();
        // Negative control: 6999 ms after spawn must NOT assist.
        apply_damage(&mut state, player_id, gremlin_id, 10, 16_999, &mut out);
        assert!(
            state.npc_world.npcs.get(&stakato_id).unwrap().combat.is_none(),
            "helper inside 7s CLAN_ATTACKED spawn delay must not assist"
        );
        // Positive control: 7000 ms after spawn MUST assist.
        apply_damage(&mut state, player_id, gremlin_id, 10, 17_000, &mut out);
        assert_eq!(
            state
                .npc_world
                .npcs
                .get(&stakato_id)
                .and_then(|n| n.combat)
                .map(|c| c.target_id),
            Some(player_id),
            "helper at >= 7s after spawn must assist same-clan target"
        );
    }

    // Quest hooks: the damage path must dispatch `QuestService.onAttack` (with the
    // resolved damage) and a dying summon must dispatch `onSummonDeath` to its
    // owner's active quests.
    #[test]
    fn damage_path_dispatches_on_attack_and_summon_death_quest_hooks() {
        use crate::game_server::summon::{SummonControlMode, SummonState};
        use crate::persistence::CharacterQuestRecord;
        let _guard = super::super::quests::test_hooks::lock();
        super::super::quests::test_hooks::reset();
        let (world_data, store, mut state, player_id, _gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .expect("stakato")
            .id;
        let t0 = state.wall_clock.now_ms();
        let mut out = Vec::new();

        // Negative control: quest not started -> handler is not invoked.
        apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            stakato_id,
            10,
            t0,
            &mut out,
        );
        assert_eq!(super::super::quests::test_hooks::attack_calls(), 0);

        // Start the test hook quest and hit again: damage + npc id are delivered.
        {
            let session = state.sessions.get_mut(&1).unwrap();
            session.quest_states.push(CharacterQuestRecord {
                quest_id: super::super::quests::test_hooks::TEST_QUEST_ID,
                state: "started".to_string(),
                variables: BTreeMap::new(),
            });
            session.quest_states_loaded = true;
        }
        out.clear();
        apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            stakato_id,
            7,
            t0 + 100,
            &mut out,
        );
        assert_eq!(super::super::quests::test_hooks::attack_calls(), 1);
        assert_eq!(super::super::quests::test_hooks::attack_npc(), 794);
        assert_eq!(super::super::quests::test_hooks::attack_damage(), 7);

        // Fake summon owned by the player; killing it dispatches onSummonDeath.
        let summon_self_id = 12006u32;
        let mut summon_tmpl = (*state.npc_world.npcs.get(&stakato_id).unwrap().template).clone();
        summon_tmpl.self_id = summon_self_id;
        summon_tmpl.kind = "Summon".to_string();
        summon_tmpl.max_hp = 100.0;
        let summon_id = state.npc_world.allocate_id();
        let owner_char_id = i64::from(player_id);
        state.npc_world.npcs.insert(
            summon_id,
            super::super::npc_world::NpcInstance {
                id: summon_id,
                template: Arc::new(summon_tmpl),
                blueprint: None,
                head: 0,
                dead: false,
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
            summon_id,
            SummonState::new_servitor(
                owner_char_id,
                0,
                SummonControlMode::Follow,
                true,
                60_000,
                60_000,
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
        state.npc_world.owner_to_summon.insert(owner_char_id, summon_id);
        let p_pos = state.hot_world.get_entity(player_id).unwrap();
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: summon_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 100.0,
                max_hp: 100.0,
                mp: 10.0,
                max_mp: 10.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: p_pos.x,
                y: p_pos.y,
                z: p_pos.z,
                move_speed: 100.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(summon_id, f64::from(p_pos.x), f64::from(p_pos.y));
        out.clear();
        apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            summon_id,
            500,
            t0 + 200,
            &mut out,
        );
        assert!(state.npc_world.npcs.get(&summon_id).unwrap().dead);
        assert_eq!(super::super::quests::test_hooks::summon_death_calls(), 1);
        assert_eq!(super::super::quests::test_hooks::pet_self_id(), 12006);
        // The summon's death does not fire onAttack for its non-matching id.
        assert_eq!(super::super::quests::test_hooks::attack_calls(), 1);
    }

    fn skill_id_present_in_skills_list(body: &[u8], skill_id: i32) -> bool {
        if body.first().copied() != Some(0x58) || body.len() < 5 {
            return false;
        }
        let count = i32::from_le_bytes([body[1], body[2], body[3], body[4]]).max(0) as usize;
        (0..count).any(|i| {
            let off = 5 + i * 12 + 8;
            off + 4 <= body.len()
                && i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
                    == skill_id
        })
    }

    #[test]
    fn apply_damage_handles_retaliation_immortal_floor_death_decay_and_respawn() {
        let (_world_data, _store, mut state, player_id, gremlin_id, helper_id) =
            test_world_state(62.0);
        let t0 = 10_000u64;

        // 1. Non-lethal hit on Gremlin reduces HP, emits StatusUpdate + WalkAndRun + AutoAttackStart
        let mut out = Vec::new();
        let dealt = apply_damage(&mut state, player_id, gremlin_id, 20, t0, &mut out);
        assert_eq!(dealt, 20);
        assert_eq!(state.hot_world.get_entity(gremlin_id).unwrap().hp, 42.0);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_some());
        let ops = opcodes_of(&out);
        assert!(ops.contains(&0x0e)); // StatusUpdate
        assert!(ops.contains(&0x2b)); // AutoAttackStart for NPC

        // 2. Negative control: immortal town NPC clamps at 1 HP and never dies
        out.clear();
        let helper_dealt = apply_damage(&mut state, player_id, helper_id, 500, t0, &mut out);
        assert_eq!(helper_dealt, 99);
        assert_eq!(state.hot_world.get_entity(helper_id).unwrap().hp, 1.0);
        assert!(!state.npc_world.npcs.get(&helper_id).unwrap().dead);
        assert!(!opcodes_of(&out).contains(&0x06));

        // 3. Lethal hit on Gremlin emits Die (0x06), clears player auto_target, schedules decay+respawn.
        // Dead NPC stays in AOI known_npcs until decay (M4).
        out.clear();
        let lethal = apply_damage(&mut state, player_id, gremlin_id, 100, t0 + 100, &mut out);
        assert_eq!(lethal, 42);
        assert_eq!(state.hot_world.get_entity(gremlin_id).unwrap().hp, 0.0);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().dead);
        assert_eq!(state.sessions.get(&1).unwrap().combat.auto_target_id, None);
        assert!(opcodes_of(&out).contains(&0x06));

        out.clear();
        refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        assert!(
            !opcodes_of(&out).contains(&0x12),
            "dead corpse must stay in AOI without DeleteObject before decay"
        );
        assert!(state.sessions.get(&1).unwrap().known_npcs.contains(&gremlin_id));

        // 4. Further damage to a dead corpse is a no-op
        out.clear();
        assert_eq!(apply_damage(&mut state, player_id, gremlin_id, 10, t0 + 150, &mut out), 0);
        assert!(out.is_empty());

        // 5. Decay at t0 + 600 removes corpse and sends DeleteObject (0x12)
        out.clear();
        tick_npc_lifecycle(&mut state, t0 + 600, 3200.0, true, &mut out);
        assert!(!state.npc_world.npcs.contains_key(&gremlin_id));
        assert!(opcodes_of(&out).contains(&0x12));

        // 6. Respawn at t0 + 1200 spawns a fresh Gremlin and sends NpcInfo (0x16)
        out.clear();
        tick_npc_lifecycle(&mut state, t0 + 1200, 3200.0, true, &mut out);
        assert!(state
            .npc_world
            .npcs
            .values()
            .any(|n| n.template.self_id == 5198 && n.id != gremlin_id && !n.dead));
        assert!(opcodes_of(&out).contains(&0x16));
    }

    #[test]
    fn player_cp_absorbs_playable_damage_first_while_monster_hits_bypass_cp() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _) = test_world_state(62.0);
        let t0 = 10_000u64;
        let other_player_id = player_id + 1;

        // Monster hit bypasses CP (50.0) and reduces HP (126.0 -> 106.0).
        let mut out = Vec::new();
        let mob_hp_lost = apply_damage(&mut state, gremlin_id, player_id, 20, t0, &mut out);
        assert_eq!(mob_hp_lost, 20);
        let snap = state.hot_world.get_entity(player_id).unwrap();
        assert_eq!(snap.cp, 50.0);
        assert_eq!(snap.hp, 106.0);

        // Playable attacker hit drains CP first (50.0 -> 20.0), leaving HP untouched (106.0).
        out.clear();
        let pvp_absorbed = apply_damage(&mut state, other_player_id, player_id, 30, t0, &mut out);
        assert_eq!(pvp_absorbed, 0);
        let snap = state.hot_world.get_entity(player_id).unwrap();
        assert_eq!(snap.cp, 20.0);
        assert_eq!(snap.hp, 106.0);

        // Overflow damage drains remaining CP (20.0 -> 0.0) and applies remainder to HP (106.0 -> 91.0).
        out.clear();
        let pvp_overflow = apply_damage(&mut state, other_player_id, player_id, 35, t0, &mut out);
        assert_eq!(pvp_overflow, 15);
        let snap = state.hot_world.get_entity(player_id).unwrap();
        assert_eq!(snap.cp, 0.0);
        assert_eq!(snap.hp, 91.0);
    }

    // Chronicle 4 level-20 threshold (data/Templates/Experience/experience.json index 19).
    const LEVEL_20_EXP: i64 = 835_854;

    #[test]
    fn kill_grants_exp_sp_emits_parity_packets_and_persists() {
        let (world_data, store, mut state, player_id, gremlin_id, helper_id) = test_world_state(62.0);
        let actor = player_id as i32;
        let t0 = 10_000u64;

        // Negative control 1: a non-lethal hit must not award EXP/SP or refresh progression packets.
        let mut out = Vec::new();
        let dealt = apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 20, t0, &mut out,
        );
        assert_eq!(dealt, 20);
        assert!(
            console_texts(&out).iter().all(|(id, _)| *id != 95),
            "non-lethal hit must not announce earned EXP/SP"
        );
        assert!(player_user_info_states(&out, actor).is_empty());
        assert!(player_status_updates(&out, actor).is_empty());
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!((ch.level, ch.exp, ch.sp), (1, 0, 0));
        }

        // Negative control 2: an immortal non-killable NPC never dies and grants nothing.
        out.clear();
        let helper_dealt = apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, helper_id, 500, t0 + 10, &mut out,
        );
        assert_eq!(helper_dealt, 99);
        assert!(!state.npc_world.npcs.get(&helper_id).unwrap().dead);
        assert!(console_texts(&out).iter().all(|(id, _)| *id != 95));
        assert!(player_user_info_states(&out, actor).is_empty());
        {
            let st = store.lock().unwrap();
            assert_eq!(st.character_by_id(i64::from(player_id)).unwrap().exp, 0);
        }

        // Positive: lethal hit on Gremlin (level 1, 29 EXP / 2 SP at x1).
        out.clear();
        let lethal = apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, t0 + 100, &mut out,
        );
        assert_eq!(lethal, 42);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().dead);

        let bodies = outgoing_bodies(&out);
        let texts = console_texts(&out);
        assert_eq!(
            texts,
            vec![(95, vec![29, 2])],
            "expected exactly ConsoleText 95 [29, 2], got {texts:?}"
        );
        let uis = player_user_info_states(&out, actor);
        assert_eq!(uis.len(), 1, "expected exactly one player UserInfo after kill");
        assert_eq!(
            (uis[0].0, uis[0].1, uis[0].2),
            (1, 29, 2),
            "UserInfo must show level 1 / exp 29 / sp 2"
        );
        let statuses = player_status_updates(&out, actor);
        assert_eq!(
            statuses.len(),
            1,
            "expected exactly one full player StatusUpdate after kill"
        );
        let attrs = &statuses[0];
        assert_eq!(attr(attrs, 0x01), Some(1), "StatusUpdate level");
        assert_eq!(attr(attrs, 0x02), Some(29), "StatusUpdate exp");
        assert_eq!(attr(attrs, 0x0d), Some(2), "StatusUpdate sp");
        assert_eq!(
            attr(attrs, 0x09),
            attr(attrs, 0x0a),
            "StatusUpdate hp/maxHp present"
        );

        let die_idx = bodies.iter().position(|b| b[0] == 0x06).expect("Die");
        let text95_idx = bodies
            .iter()
            .position(|b| console_text_numbers(b).is_some_and(|(id, _)| id == 95))
            .expect("ConsoleText 95");
        let ui_idx = bodies
            .iter()
            .position(|b| user_info_state(b, actor).is_some())
            .expect("UserInfo");
        let status_idx = bodies
            .iter()
            .position(|b| status_update_attrs(b).is_some_and(|(id, _)| id == actor))
            .expect("player StatusUpdate");
        assert!(
            die_idx < text95_idx,
            "Die must precede earned EXP/SP message"
        );
        assert!(
            text95_idx < ui_idx,
            "earned EXP/SP message must precede UserInfo"
        );
        assert!(
            ui_idx < status_idx,
            "UserInfo must precede the full player StatusUpdate"
        );

        // Persistence: SQLite characters row was durably updated.
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!(
                (ch.level, ch.exp, ch.sp),
                (1, 29, 2),
                "characters row must persist level/exp/sp"
            );
        }

        // Negative control 3: hitting the dead corpse again must not grant duplicate rewards.
        out.clear();
        assert_eq!(
            apply_damage_with_stats(
                &world_data, &store, &mut state, player_id, gremlin_id, 10, t0 + 150, &mut out,
            ),
            0
        );
        assert!(out.is_empty(), "dead corpse must not emit packets or rewards");
        {
            let st = store.lock().unwrap();
            assert_eq!(
                st.character_by_id(i64::from(player_id)).unwrap().exp,
                29
            );
        }
    }

    #[test]
    fn kill_level_up_refreshes_vitals_awards_skills_and_emits_levelup_packets() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper) =
            test_world_state_seeded(62.0, 1, 50, 0, 78);
        // This test specifically verifies the autoLearnSkills=true level-up skill grant path.
        state.sim.config.general.auto_learn_skills = true;
        let actor = player_id as i32;
        let mut out = Vec::new();
        let lethal = apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
        );
        assert_eq!(lethal, 62);

        let bodies = outgoing_bodies(&out);
        let texts = console_texts(&out);
        assert_eq!(
            texts,
            vec![(95, vec![29, 2]), (96, vec![])],
            "expected earned EXP/SP then level-up caption"
        );
        let social: Vec<(i32, i32)> = bodies
            .iter()
            .filter(|b| b[0] == 0x2d)
            .map(|b| {
                let mut r = PacketReader::new(b);
                (r.read_d().unwrap(), r.read_d().unwrap())
            })
            .collect();
        assert_eq!(social, vec![(actor, 15)], "expected SocialAction(15) on level-up");
        let uis = player_user_info_states(&out, actor);
        assert_eq!(uis.len(), 1);
        let (level, exp, sp, max_hp, hp, max_mp, mp) = uis[0];
        assert_eq!((level, exp, sp), (2, 79, 2));
        assert_eq!(hp, max_hp, "level-up must fill HP to maxHp");
        assert_eq!(mp, max_mp, "level-up must fill MP to maxMp");
        assert!(
            max_hp > 126,
            "level-up maxHp should exceed level-1 maxHp, got {max_hp}"
        );
        assert!(
            max_mp > 38,
            "level-up maxMp should exceed level-1 maxMp, got {max_mp}"
        );

        let statuses = player_status_updates(&out, actor);
        assert_eq!(statuses.len(), 1);
        let attrs = &statuses[0];
        assert_eq!(attr(attrs, 0x01), Some(2));
        assert_eq!(attr(attrs, 0x02), Some(79));
        assert_eq!(attr(attrs, 0x0d), Some(2));
        assert!(
            (attr(attrs, 0x0a).unwrap() - max_hp).abs() <= 1,
            "StatusUpdate maxHp matches UserInfo"
        );
        assert!(
            (attr(attrs, 0x09).unwrap() - max_hp).abs() <= 1,
            "StatusUpdate hp filled to maxHp"
        );

        let skills_idx = bodies
            .iter()
            .position(|b| b[0] == 0x58)
            .expect("SkillsList on level-up");
        let ex_storage_idx = bodies
            .iter()
            .position(|b| b[0] == 0xfe)
            .expect("ExStorageMaxCount on level-up");
        let social_idx = bodies
            .iter()
            .position(|b| b[0] == 0x2d)
            .expect("SocialAction");
        let text95_idx = bodies
            .iter()
            .position(|b| console_text_numbers(b).is_some_and(|(id, _)| id == 95))
            .unwrap();
        let text96_idx = bodies
            .iter()
            .position(|b| console_text_numbers(b).is_some_and(|(id, _)| id == 96))
            .unwrap();
        let ui_idx = bodies
            .iter()
            .position(|b| user_info_state(b, actor).is_some())
            .unwrap();
        let status_idx = bodies
            .iter()
            .position(|b| status_update_attrs(b).is_some_and(|(id, _)| id == actor))
            .unwrap();
        assert!(
            text95_idx < social_idx && social_idx < text96_idx,
            "95 < SocialAction < 96"
        );
        assert!(text96_idx < ui_idx, "96 < UserInfo");
        assert!(ui_idx < skills_idx, "UserInfo < SkillsList");
        assert!(
            skills_idx < ex_storage_idx,
            "SkillsList < ExStorageMaxCount"
        );
        assert!(
            ex_storage_idx < status_idx,
            "ExStorageMaxCount < full StatusUpdate"
        );

        // Class-0 base skill-tree entries (Lucky 194, Common Craft 1322) were awarded on level-up.
        let skills_body = &bodies[skills_idx];
        assert!(skill_id_present_in_skills_list(skills_body, 194));
        assert!(skill_id_present_in_skills_list(skills_body, 1322));

        // Persistence and in-memory actor/hot_world state agree with the packets.
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!((ch.level, ch.exp, ch.sp), (2, 79, 2));
            assert!(
                (ch.hp - ch.max_hp).abs() < 1e-9,
                "persisted hp must equal maxHp after level-up"
            );
            assert!(
                (ch.mp - ch.max_mp).abs() < 1e-9,
                "persisted mp must equal maxMp after level-up"
            );
            let owned: Vec<i32> = st
                .skills_for_character(i64::from(player_id))
                .into_iter()
                .map(|(id, _, _)| id)
                .collect();
            assert!(
                owned.contains(&194) && owned.contains(&1322),
                "level-up skills persisted, got {owned:?}"
            );
        }
        let session = state.sessions.get(&1).unwrap();
        assert_eq!(session.actor.as_ref().unwrap().level, 2);
        let snap = state.hot_world.get_entity(player_id).unwrap();
        assert!((snap.hp - snap.max_hp).abs() < 0.01);
        assert!((snap.mp - snap.max_mp).abs() < 0.01);
    }

    #[test]
    fn kill_rewards_apply_preset_and_rates_with_js_rounding_order() {
        // progressionPreset x50 * expRate 2.0 = x100: Gremlin 29/2 -> 2900/200 and L1 -> L5.
        let (world_data, store, mut state, player_id, gremlin_id, _helper) = test_world_state(62.0);
        state.sim.config.general.progression_preset = "x50".to_string();
        state.sim.config.general.exp_rate = 2.0;
        state.sim.config.general.sp_rate = 2.0;
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
        );
        assert_eq!(console_texts(&out), vec![(95, vec![2900, 200]), (96, vec![])]);
        let ui = player_user_info_states(&out, player_id as i32);
        assert_eq!(
            (ui[0].0, ui[0].1, ui[0].2),
            (5, 2900, 200),
            "2900 EXP crosses levels 2..5"
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!((ch.level, ch.exp, ch.sp), (5, 2900, 200));
        }

        // Level-20 killer vs level-1 Gremlin: gapFactor (5/6)^14 is fractional (29 * 0.0778 = 2.258).
        // JS rounds the solo share first (2 EXP, 0 SP), then multiplies by the rate and rounds again:
        // x1 -> 2 EXP, x100 -> 200 EXP (not round(2.258 * 100) = 226).
        for (label, effective_rate, expected_gain) in [("x1", 1.0, 2), ("x100", 100.0, 200)] {
            let (world_data, store, mut state, player_id, gremlin_id, _helper) =
                test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
            if effective_rate != 1.0 {
                state.sim.config.general.progression_preset = "x50".to_string();
                state.sim.config.general.exp_rate = effective_rate / 50.0;
                state.sim.config.general.sp_rate = effective_rate / 50.0;
            }
            let mut out = Vec::new();
            apply_damage_with_stats(
                &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
            );
            assert_eq!(
                console_texts(&out),
                vec![(95, vec![expected_gain, 0])],
                "{label}: expected ConsoleText 95 [{expected_gain}, 0]"
            );
            let ui = player_user_info_states(&out, player_id as i32);
            assert_eq!(
                (ui[0].0, ui[0].1, ui[0].2),
                (20, (LEVEL_20_EXP + i64::from(expected_gain)) as i32, 0),
                "{label}: UserInfo level 20 and accumulated EXP"
            );
        }
    }

    #[test]
    fn kill_experience_is_capped_at_maximum_allowed_for_max_level() {
        // maxLevel 3 -> maximum allowed EXP = experience[3] - 1 = 1168 - 1 = 1167.
        let (world_data, store, mut state, player_id, gremlin_id, _helper) =
            test_world_state_seeded(62.0, 3, 1160, 0, 3);
        let actor = player_id as i32;
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
        );
        let texts = console_texts(&out);
        assert_eq!(
            texts,
            vec![(95, vec![7, 2])],
            "only the accepted EXP is announced after the cap"
        );
        let uis = player_user_info_states(&out, actor);
        assert_eq!(
            (uis[0].0, uis[0].1, uis[0].2),
            (3, 1167, 2),
            "level stays at cap 3 and EXP clamps to 1167"
        );
        assert!(
            !outgoing_bodies(&out).iter().any(|b| b[0] == 0x2d),
            "no level-up SocialAction at max level"
        );
        let statuses = player_status_updates(&out, actor);
        assert_eq!(attr(&statuses[0], 0x01), Some(3));
        assert_eq!(attr(&statuses[0], 0x02), Some(1167));
        assert_eq!(attr(&statuses[0], 0x0d), Some(2));
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!((ch.level, ch.exp, ch.sp), (3, 1167, 2));
        }
    }

    #[test]
    fn npc_killer_does_not_grant_player_exp() {
        let (world_data, store, mut state, player_id, gremlin_id, helper_id) = test_world_state(62.0);
        let mut out = Vec::new();
        let dealt = apply_damage_with_stats(
            &world_data, &store, &mut state, helper_id, gremlin_id, 500, 10_000, &mut out,
        );
        assert_eq!(dealt, 62);
        assert!(state.npc_world.npcs.get(&gremlin_id).unwrap().dead);
        assert!(
            outgoing_bodies(&out).iter().any(|b| b[0] == 0x06),
            "Die still broadcast when an NPC lands the killing blow"
        );
        assert!(
            console_texts(&out).iter().all(|(id, _)| *id != 95),
            "no player reward for an NPC killer"
        );
        assert!(player_user_info_states(&out, player_id as i32).is_empty());
        let st = store.lock().unwrap();
        assert_eq!(st.character_by_id(i64::from(player_id)).unwrap().exp, 0);
    }

    #[test]
    fn kill_rewards_use_level_squared_acquired_exp_for_higher_level_mobs() {
        // Blade Stakato (794): level 41 with reward coefficient 1.251041046996.
        // Formulas.calcAcquiredExp = 41^2 * 1.251... = 2103 base EXP, not raw 1.25.
        let (world_data, store, mut state, player_id, _gremlin, _helper) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .map(|n| n.id)
            .expect("fixture must spawn Blade Stakato (794)");
        let actor = player_id as i32;
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, stakato_id, 100, 10_000, &mut out,
        );
        assert!(state.npc_world.npcs.get(&stakato_id).unwrap().dead);
        assert_eq!(
            console_texts(&out),
            vec![(95, vec![2103, 137])],
            "level-41 Stakato must grant 41^2 * 1.251... = 2103 EXP and raw 137 SP"
        );
        let uis = player_user_info_states(&out, actor);
        assert_eq!(
            (uis[0].0, uis[0].1, uis[0].2),
            (20, (LEVEL_20_EXP + 2103) as i32, 137)
        );
        let statuses = player_status_updates(&out, actor);
        assert_eq!(
            attr(&statuses[0], 0x02),
            Some((LEVEL_20_EXP + 2103) as i32)
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!(
                (ch.level, ch.exp, ch.sp),
                (20, LEVEL_20_EXP + 2103, 137)
            );
        }
    }

    #[test]
    fn kill_rewards_apply_strong_type_max_hp_mul_to_stakato_exp_and_sp() {
        // Blade Stakato (794) has permanent Strong Type 4303 (`maxHpMul` 2.0).
        // `Npc.fetchAcquiredExp`/`fetchRewardSp` scale the template base before
        // the level-gap factor: 2103/137 -> 4206/274.
        let (world_data, store, mut state, player_id, _gremlin, _helper) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .map(|n| n.id)
            .expect("fixture must spawn Blade Stakato (794)");
        let mut strong_template =
            (*state.npc_world.npcs.get(&stakato_id).unwrap().template).clone();
        strong_template.strong_type_max_hp_mul = 2.0;
        state.npc_world.npcs.get_mut(&stakato_id).unwrap().template = Arc::new(strong_template);
        let actor = player_id as i32;
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, stakato_id, 100, 10_000, &mut out,
        );
        assert!(state.npc_world.npcs.get(&stakato_id).unwrap().dead);
        assert_eq!(
            console_texts(&out),
            vec![(95, vec![4206, 274])],
            "Strong Type maxHpMul 2.0 must double base 2103/137 to 4206/274"
        );
        let uis = player_user_info_states(&out, actor);
        assert_eq!(
            (uis[0].0, uis[0].1, uis[0].2),
            (20, (LEVEL_20_EXP + 4206) as i32, 274)
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!(
                (ch.level, ch.exp, ch.sp),
                (20, LEVEL_20_EXP + 4206, 274)
            );
        }
    }

    fn real_npc_template(self_id: u32) -> NpcTemplate {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        world
            .npc_templates
            .get(&self_id)
            .unwrap_or_else(|| panic!("real NPC template {self_id}"))
            .as_ref()
            .clone()
    }

    fn override_spawned_stakato_template(state: &mut WorldState, template: NpcTemplate) -> u32 {
        let npc_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .map(|n| n.id)
            .expect("fixture must spawn Blade Stakato (794)");
        state.npc_world.npcs.get_mut(&npc_id).unwrap().template = Arc::new(template);
        npc_id
    }

    #[test]
    fn kill_rewards_use_real_loader_strong_type_for_water_giant_798() {
        // Real data: 798 lv45, reward 1.28987654321 EXP / 181 SP, Strong Type
        // 4303 => maxHpMul 2.0; non-positive level gap keeps full base 5224/362.
        let template = real_npc_template(798);
        assert_eq!(template.level, 45);
        assert_eq!(template.sp, 181);
        assert_eq!(template.strong_type_max_hp_mul, 2.0);
        let (world_data, store, mut state, player_id, _gremlin, _helper) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        let npc_id = override_spawned_stakato_template(&mut state, template);
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            npc_id,
            10_000_000,
            10_000,
            &mut out,
        );
        assert!(state.npc_world.npcs.get(&npc_id).unwrap().dead);
        assert_eq!(
            console_texts(&out),
            vec![(95, vec![5224, 362])],
            "Water Giant 798 real loader Strong Type must grant 5224 EXP / 362 SP"
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!(
                (ch.level, ch.exp, ch.sp),
                (20, LEVEL_20_EXP + 5224, 362)
            );
        }
    }

    #[test]
    fn kill_rewards_use_real_loader_half_strong_type_for_quest_npc_919() {
        // Real data: 919 Maille Lizardman lv20, reward 1.6025 EXP / 28 SP,
        // Strong Type 4311 from data/Pets/c4-quest-npcs.json => 0.5.
        // 20^2 * 1.6025 * 0.5 = 320.5 -> Math.round => 321 EXP; SP 28*0.5=14.
        let template = real_npc_template(919);
        assert_eq!(template.level, 20);
        assert_eq!(template.sp, 28);
        assert_eq!(template.strong_type_max_hp_mul, 0.5);
        let (world_data, store, mut state, player_id, _gremlin, _helper) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        let npc_id = override_spawned_stakato_template(&mut state, template);
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            npc_id,
            10_000_000,
            10_000,
            &mut out,
        );
        assert!(state.npc_world.npcs.get(&npc_id).unwrap().dead);
        assert_eq!(
            console_texts(&out),
            vec![(95, vec![321, 14])],
            "quest NPC 919 Strong Type 0.5 must grant half-scaled 321 EXP / 14 SP"
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!(
                (ch.level, ch.exp, ch.sp),
                (20, LEVEL_20_EXP + 321, 14)
            );
        }
    }

    #[test]
    fn grand_boss_overlay_spawn_uses_overlay_hp_and_raid_flags() {
        // Real loader templates: the overlay base max HP with Strong Type 1.0
        // fills the hot entity snapshot; the three bosses carry FLAG_RAID_BOSS
        // and overlay hostile flags, while minions keep only their own flags.
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real_world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        let (_world_data, _store, mut state, _player_id, _gremlin, _helper) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        for (index, (self_id, expected_hp, expected_raid, expected_hostile)) in [
            (12001_u32, 229898.0_f32, true, false),
            (12052, 162561.0, true, false),
            (12169, 325124.0, true, true),
            (12004, 6861.0, false, true),
            (12054, 21830.0, false, true),
        ]
        .into_iter()
        .enumerate()
        {
            let template = real_world
                .npc_templates
                .get(&self_id)
                .unwrap_or_else(|| panic!("real NPC template {self_id}"))
                .as_ref()
                .clone();
            assert_eq!(template.strong_type_max_hp_mul, 1.0);
            assert_eq!(template.effective_max_hp(), f64::from(expected_hp));
            let blueprint = Arc::new(super::super::npc_world::SpawnBlueprint {
                template: Arc::new(template),
                fixed_coord: Some(NpcSpawnCoord {
                    loc_x: -71320 + (index as i32) * 80,
                    loc_y: 258271,
                    loc_z: -3104,
                    head: 0,
                }),
                bounds: Arc::from(Vec::<NpcTerritoryBound>::new()),
                respawn_sec: 1,
                bias_sec: 0,
                period: SpawnPeriod::Always,
                aggro_radius: 0.0,
                clan_name: Arc::from(""),
                help_radius: 0.0,
                has_spoils: false,
            });
            let (npc_id, _, _, _) = super::super::npc_world::spawn_instance_from_blueprint(
                &mut state.npc_world,
                &mut state.hot_world,
                &mut state.aoi_grid,
                &blueprint,
            )
            .unwrap_or_else(|| panic!("spawn overlay NPC {self_id}"));
            let snap = state.hot_world.get_entity(npc_id).expect("spawned snapshot");
            assert_eq!(
                (snap.hp, snap.max_hp),
                (expected_hp, expected_hp),
                "overlay {self_id} hot snapshot HP"
            );
            assert_eq!(
                snap.flags & l2_hot_world_core::FLAG_RAID_BOSS != 0,
                expected_raid,
                "overlay {self_id} raid-boss flag"
            );
            assert_eq!(
                snap.flags & l2_hot_world_core::FLAG_HOSTILE != 0,
                expected_hostile,
                "overlay {self_id} hostile flag"
            );
        }
    }

    #[test]
    fn grand_boss_overlay_kill_rewards_use_overlay_exp_and_sp_without_double_scale() {
        // Overlay 12001: level 40, EXP coefficient 1362.209375 (Lisvus full EXP
        // 2,179,535 / 40^2), SP 140,740. Overlay 12052/12169: level 50,
        // 816.5628 (2,041,407 / 50^2), SP 153,786. No Strong Type binding and
        // no RaidBossBalance 0.75 scale applies to these reward coefficients.
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real_world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        for (self_id, level, expected_exp, expected_sp) in [
            (12001_u32, 40_i32, 2_179_535_i32, 140_740_i32),
            (12052, 50, 2_041_407, 153_786),
            (12169, 50, 2_041_407, 153_786),
        ] {
            let template = real_world
                .npc_templates
                .get(&self_id)
                .unwrap_or_else(|| panic!("real NPC template {self_id}"))
                .as_ref()
                .clone();
            assert_eq!(template.level, level, "{self_id} level");
            assert_eq!(
                template.strong_type_max_hp_mul, 1.0,
                "{self_id} Strong Type must stay 1.0"
            );
            let (world_data, store, mut state, player_id, _gremlin, _helper) =
                test_world_state_seeded(62.0, level, 0, 0, 78);
            let npc_id = override_spawned_stakato_template(&mut state, template);
            let mut out = Vec::new();
            apply_damage_with_stats(
                &world_data,
                &store,
                &mut state,
                player_id,
                npc_id,
                10_000_000,
                10_000,
                &mut out,
            );
            assert!(state.npc_world.npcs.get(&npc_id).unwrap().dead, "{self_id} must die");
            let texts = console_texts(&out);
            assert!(
                texts.contains(&(95, vec![expected_exp, expected_sp])),
                "{self_id} must grant overlay EXP/SP {expected_exp}/{expected_sp}, got {texts:?}"
            );
            {
                let st = store.lock().unwrap();
                let ch = st.character_by_id(i64::from(player_id)).unwrap();
                assert_eq!(ch.sp, i64::from(expected_sp), "{self_id} SP must not be Strong Type scaled");
                assert!(ch.level >= level, "{self_id} killer must not lose level");
            }
        }
    }

    #[test]
    fn solo_strong_type_multiplier_applies_before_level_gap_factor() {
        // Pre-cutover JS order for a level-20 killer vs a level-1 Gremlin with
        // Strong Type 2.0: fetchAcquiredExp = 29*2 = 58; MobExperience gap
        // factor is (5/6)^(20-1-5) = (5/6)^14; solo share round(58*factor) = 5
        // EXP and round(2*2*factor) = 0 SP. Applying the multiplier after the
        // share rounding would yield 4 EXP, so this pins multiplier-before-gap.
        let (world_data, store, mut state, player_id, gremlin_id, _helper) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        let mut strong = (*state.npc_world.npcs.get(&gremlin_id).unwrap().template).clone();
        strong.strong_type_max_hp_mul = 2.0;
        state.npc_world.npcs.get_mut(&gremlin_id).unwrap().template = Arc::new(strong);
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
        );
        assert_eq!(
            console_texts(&out),
            vec![(95, vec![5, 0])],
            "Strong Type must scale before the level-gap factor and solo share rounding"
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!((ch.level, ch.exp, ch.sp), (20, LEVEL_20_EXP + 5, 0));
        }

        // Negative control: the same gap without Strong Type keeps round(29*f)=2.
        let (world_data2, store2, mut state2, player_id2, gremlin_id2, _helper2) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        let mut out2 = Vec::new();
        apply_damage_with_stats(
            &world_data2, &store2, &mut state2, player_id2, gremlin_id2, 100, 10_000, &mut out2,
        );
        assert_eq!(
            console_texts(&out2),
            vec![(95, vec![2, 0])],
            "non-strong level-gap control must keep 2 EXP"
        );
    }

    #[test]
    fn kill_level_up_learning_expertise_emits_etc_status_update() {
        // Class 1 (Warrior) learns Expertise (239) at level 20. Start at level 19
        // with a D-grade weapon (penalty active) and level up through one kill.
        let (mut world_data, store, mut state, player_id, gremlin_id, _helper) =
            test_world_state_seeded(62.0, 19, 0, 0, 78);
        // The minimal test world has no skill trees; register Expertise (239) for
        // class 1 at level 20 so the shared level-up award path can teach it.
        world_data.add_test_skill(SkillDef {
            self_id: 239,
            name: "Expertise".to_string(),
            passive: true,
            spell: false,
            distance: 0,
            hit_time: 0,
            reuse: 0,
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
            level_defs: vec![SkillLevelDef {
                level: 1,
                power: 1.0,
                mp: 0.0,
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
        world_data.skill_trees.insert(
            1,
            vec![SkillTreeEntry {
                self_id: 239,
                name: "Expertise".to_string(),
                levels: vec![SkillTreeLevel {
                    level: 1,
                    p_level: 20,
                    sp: 0,
                }],
            }],
        );
        let char_id = i64::from(player_id);
        let exp_before_level_20 = (world_data.static_world.experience().levels[19] - 1) as i64;
        let (vhp, vmp, vcp) = world_data.vitals_for(1, 19);
        {
            let mut st = store.lock().unwrap();
            st.update_class_and_vitals(char_id, 1, vhp, vhp, vmp, vmp)
                .unwrap();
            st.record_experience(char_id, 19, exp_before_level_20, 0, true)
                .unwrap();
            let added = st
                .add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 69,
                        name: "Bastard Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            st.set_item_equip_state(char_id, added[0].id, true, 7)
                .unwrap();
        }
        let _ = state
            .hot_world
            .set_vitals(player_id, vhp as f32, vhp as f32, vmp as f32, vmp as f32, vcp as f32, vcp as f32);
        // The live grade penalty is 1 before Expertise is learned.
        // This test specifically exercises the autoLearnSkills=true level-up path.
        state.sim.config.general.auto_learn_skills = true;
        state.sessions.get_mut(&1).unwrap().expertise_penalty = 1;

        // Turn the gremlin into a level-19 high-EXP mob so a single kill levels up.
        {
            let npc = state.npc_world.npcs.get_mut(&gremlin_id).unwrap();
            let mut tmpl = (*npc.template).clone();
            tmpl.level = 19;
            // One kill awards ~36k EXP: enough to cross 835854 -> level 20, but
            // not the 187921 gap to level 21.
            tmpl.exp = 100.0;
            tmpl.sp = 2;
            npc.template = Arc::new(tmpl);
        }

        let mut out = Vec::new();
        let lethal = apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
        );
        assert_eq!(lethal, 62);
        let bodies = outgoing_bodies(&out);
        let etc = bodies
            .iter()
            .find(|b| b[0] == 0xf3)
            .expect("kill level-up teaching Expertise must emit EtcStatusUpdate");
        let mut r = PacketReader::new(etc);
        assert_eq!(r.opcode(), Some(0xf3));
        for _ in 0..4 {
            r.read_d().unwrap();
        }
        assert_eq!(r.read_d().unwrap(), 0, "Expertise learned clears the grade penalty");
        assert_eq!(state.sessions[&1].expertise_penalty, 0);
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(ch.level, 20);
        assert!(
            ch.passive_skills.iter().any(|&(self_id, _)| self_id == 239),
            "level 20 Warrior must have learned Expertise (239)"
        );
    }

    #[test]
    fn kill_experience_respects_content_cap_below_max_level() {
        // General.maxLevel 50 with Progression.contentCap 3: the effective cap 3
        // must drive kill EXP/level exactly like the old max-level-only cap.
        let (world_data, store, mut state, player_id, gremlin_id, _helper) =
            test_world_state_seeded(62.0, 3, 1160, 0, 50);
        state.sim.config.progression.content_cap = Some(3);
        let actor = player_id as i32;
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
        );
        let texts = console_texts(&out);
        assert_eq!(
            texts,
            vec![(95, vec![7, 2])],
            "only the accepted EXP is announced after the contentCap"
        );
        let uis = player_user_info_states(&out, actor);
        assert_eq!(
            (uis[0].0, uis[0].1, uis[0].2),
            (3, 1167, 2),
            "level stays at contentCap 3 and EXP clamps to levels[3] - 1"
        );
        assert!(
            !outgoing_bodies(&out).iter().any(|b| b[0] == 0x2d),
            "no level-up SocialAction at the content cap"
        );
        let statuses = player_status_updates(&out, actor);
        assert_eq!(attr(&statuses[0], 0x01), Some(3));
        assert_eq!(attr(&statuses[0], 0x02), Some(1167));
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!((ch.level, ch.exp, ch.sp), (3, 1167, 2));
    }

    #[test]
    fn kill_experience_does_not_downgrade_over_cap_character() {
        // Legacy over-cap save: level 3 with 2000 EXP while maximumAllowed is 1167.
        // An award must keep both the level and the existing EXP, accepting 0 EXP.
        let (world_data, store, mut state, player_id, gremlin_id, _helper) =
            test_world_state_seeded(62.0, 3, 2000, 0, 3);
        let actor = player_id as i32;
        let mut out = Vec::new();
        apply_damage_with_stats(
            &world_data, &store, &mut state, player_id, gremlin_id, 100, 10_000, &mut out,
        );
        let texts = console_texts(&out);
        assert_eq!(
            texts,
            vec![(95, vec![0, 2])],
            "over-cap character accepts 0 EXP but still earns SP"
        );
        let uis = player_user_info_states(&out, actor);
        assert_eq!(
            (uis[0].0, uis[0].1, uis[0].2),
            (3, 2000, 2),
            "over-cap level and existing EXP must be preserved"
        );
        assert!(
            !outgoing_bodies(&out).iter().any(|b| b[0] == 0x2d),
            "no level-up SocialAction when the cap is already exceeded"
        );
        let statuses = player_status_updates(&out, actor);
        assert_eq!(attr(&statuses[0], 0x01), Some(3));
        assert_eq!(attr(&statuses[0], 0x02), Some(2000));
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!((ch.level, ch.exp, ch.sp), (3, 2000, 2));
    }

    #[test]
    fn underground_npc_is_not_visible_to_surface_player() {
        let (_world_data, _store, mut state, _player_id, gremlin_id, helper_id) =
            test_world_state(62.0);
        let npc_info_ids = |out: &[OutboundCmd]| -> Vec<i32> {
            outgoing_bodies(out)
                .iter()
                .filter(|body| body.first().copied() == Some(0x16))
                .filter_map(|body| PacketReader::new(body).read_d().ok())
                .collect()
        };

        // Catacomb monster ~2,300u below the surface at the same X/Y.
        state
            .hot_world
            .set_position(gremlin_id, -71300.0, 258271.0, -5404.0);
        state.sessions.get_mut(&1).unwrap().known_npcs.clear();
        let mut out = Vec::new();
        refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        let known = &state.sessions.get(&1).unwrap().known_npcs;
        assert!(known.contains(&helper_id), "surface NPC stays visible");
        assert!(!known.contains(&gremlin_id), "underground NPC must be filtered by |dz|");
        assert!(!npc_info_ids(&out).contains(&(gremlin_id as i32)));

        // Positive control: moving the same monster to surface Z makes it visible.
        state
            .hot_world
            .set_position(gremlin_id, -71300.0, 258271.0, -3104.0);
        state.sessions.get_mut(&1).unwrap().known_npcs.remove(&gremlin_id);
        out.clear();
        refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        assert!(state.sessions.get(&1).unwrap().known_npcs.contains(&gremlin_id));
        assert!(npc_info_ids(&out).contains(&(gremlin_id as i32)));
    }

    #[test]
    fn overhit_on_strong_type_npc_uses_scaled_max_hp() {
        // Real Blade Stakato 794: base max HP 1593, Strong Type 4303 = 2x ->
        // 3186; base EXP 41^2 * 1.251041046996 = 2103.000000000276 -> 4206.
        // A 3300 hit overkills by 114; the overhit denominator is the scaled
        // max HP (ratio 114/3186), so bonus = round(4206 * 114/3186) = 150 and
        // solo EXP = 4356 / SP = 274. Raw 1593 HP would cap the ratio at 1/4.
        let (world_data, store, mut state, player_id, _gremlin, _helper) =
            test_world_state_seeded(62.0, 20, LEVEL_20_EXP, 0, 78);
        let template = real_npc_template(794);
        assert_eq!(template.max_hp, 1593.0);
        assert_eq!(template.strong_type_max_hp_mul, 2.0);
        let blueprint = Arc::new(super::super::npc_world::SpawnBlueprint {
            template: Arc::new(template),
            fixed_coord: Some(NpcSpawnCoord {
                loc_x: -71320,
                loc_y: 258271,
                loc_z: -3104,
                head: 0,
            }),
            bounds: Arc::from(Vec::<NpcTerritoryBound>::new()),
            respawn_sec: 1,
            bias_sec: 0,
            period: SpawnPeriod::Always,
            aggro_radius: 0.0,
            clan_name: Arc::from(""),
            help_radius: 0.0,
            has_spoils: false,
        });
        let (npc_id, _, _, _) = super::super::npc_world::spawn_instance_from_blueprint(
            &mut state.npc_world,
            &mut state.hot_world,
            &mut state.aoi_grid,
            &blueprint,
        )
        .expect("spawn real Blade Stakato 794");
        let snap = state.hot_world.get_entity(npc_id).expect("stakato snapshot");
        assert_eq!((snap.hp, snap.max_hp), (3186.0, 3186.0));

        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let dealt = apply_damage_with_stats_overhit(
            &world_data,
            &store,
            &mut state,
            player_id,
            npc_id,
            3300,
            t0,
            true,
            &mut out,
        );
        assert_eq!(dealt, 3186);
        assert!(state.npc_world.npcs.get(&npc_id).unwrap().dead);
        assert!(
            state.npc_world.overhit_context.is_empty(),
            "kill reward must consume the overhit context"
        );
        let texts = console_texts(&out);
        assert!(
            texts.contains(&(361, vec![])),
            "eligible overhit must emit SystemMessage/ConsoleText 361: {texts:?}"
        );
        let earned = texts
            .iter()
            .find(|(id, _)| *id == 95)
            .unwrap_or_else(|| panic!("missing ConsoleText 95 in {texts:?}"));
        assert_eq!(
            earned.1,
            vec![4356, 274],
            "overhit bonus must use scaled max HP 3186 (4206 + 150 = 4356 EXP, 274 SP)"
        );
        let uis = player_user_info_states(&out, player_id as i32);
        assert_eq!(
            (uis[0].0, uis[0].1, uis[0].2),
            (20, (LEVEL_20_EXP + 4356) as i32, 274)
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!(
                (ch.level, ch.exp, ch.sp),
                (20, LEVEL_20_EXP + 4356, 274)
            );
        }
    }

    #[test]
fn skill_overhit_kill_grants_bonus_exp_system_message_and_consumes_context() {
        // Positive: Gremlin max HP 10, skill damage 50 -> overhit 40, target max
        // HP 10 -> bonus ratio capped 0.25. Base EXP 29 -> bonus round(29*0.25)=7
        // -> adjusted 36 -> granted 36 EXP / 2 SP (x1).
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(10.0);
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let dealt = apply_damage_with_stats_overhit(
            &world_data,
            &store,
            &mut state,
            player_id,
            gremlin_id,
            50,
            t0,
            true,
            &mut out,
        );
        assert_eq!(dealt, 10);
        let texts = console_texts(&out);
        assert!(
            texts.contains(&(361, vec![])),
            "eligible overhit must emit SystemMessage/ConsoleText 361: {texts:?}"
        );
        let earned = texts
            .iter()
            .find(|(id, _)| *id == 95)
            .unwrap_or_else(|| panic!("missing ConsoleText 95 in {texts:?}"));
        assert_eq!(earned.1, vec![36, 2], "overhit EXP bonus applies before rates");
        let uis = player_user_info_states(&out, player_id as i32);
        assert_eq!((uis[0].0, uis[0].1), (1, 36));
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!((ch.level, ch.exp, ch.sp), (1, 36, 2));
        }
        assert!(
            state.npc_world.overhit_context.is_empty(),
            "kill reward must consume the overhit context"
        );

        // Negative control: the same killing blow from a non-overHit skill gives
        // base EXP only and never emits 361.
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(10.0);
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let dealt = apply_damage_with_stats_overhit(
            &world_data,
            &store,
            &mut state,
            player_id,
            gremlin_id,
            50,
            t0,
            false,
            &mut out,
        );
        assert_eq!(dealt, 10);
        let texts = console_texts(&out);
        assert!(!texts.iter().any(|(id, _)| *id == 361));
        assert_eq!(
            texts.iter().find(|(id, _)| *id == 95).map(|(_, p)| p.clone()),
            Some(vec![29, 2])
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!(ch.exp, 29);
    }

    #[test]
    fn non_overhit_hit_clears_stale_overhit_context_before_kill() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(10.0);
        // Seed a stale eligible context, then land a plain hit that kills the NPC:
        // the non-overhit hit must replace/clear it (OverhitReward.capture deletes
        // the previous context first) so no bonus is granted.
        state.npc_world.overhit_context.insert(
            gremlin_id,
            (
                player_id,
                l2_cold_world_core::rewards::OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 10.0,
                },
            ),
        );
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        // Melee damage goes through the non-overhit wrapper.
        let dealt = apply_damage(&mut state, player_id, gremlin_id, 50, t0, &mut out);
        assert_eq!(dealt, 10);
        assert!(state.npc_world.overhit_context.is_empty());
        assert!(
            !outgoing_bodies(&out)
                .iter()
                .filter_map(|b| console_text_numbers(b))
                .any(|(id, _)| id == 361),
            "stale overhit context must not leak to a non-overhit kill"
        );
    }

    #[test]
    fn kill_exp_karma_wash_persists_and_updates_actor_karma() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(10.0);
        {
            let mut st = store.lock().unwrap();
            st.update_character_pvp_pk_karma(i64::from(player_id), 0, 0, 500)
                .unwrap();
        }
        state.sim.config.general.exp_rate = 10.0;
        state.sim.config.general.sp_rate = 10.0;
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let dealt = apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            gremlin_id,
            50,
            t0,
            &mut out,
        );
        assert_eq!(dealt, 10);
        // Base 29 * 10 = 290 EXP; 2 * 10 = 20 SP (levels 1 -> 2).
        // Post-level-up lv 2 karma wash = floor(290 / 2.069377971 / 15) = 9.
        let texts = console_texts(&out);
        assert_eq!(
            texts.iter().find(|(id, _)| *id == 95).map(|(_, p)| p.clone()),
            Some(vec![290, 20])
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!(ch.exp, 290);
            assert_eq!(ch.karma, 491, "lv 2 karma washed 9 from 290 accepted EXP");
            let uis = player_user_info_states(&out, player_id as i32);
            assert!(uis
                .iter()
                .any(|ui| ui.0 == ch.level && ui.1 == ch.exp as i32));
        }
        let actor_karma = state
            .sessions
            .get(&1)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .karma;
        assert_eq!(actor_karma, 491, "session actor karma refreshed");

        // Negative control: no karma means no wash.
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(10.0);
        state.sim.config.general.exp_rate = 10.0;
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let _ = apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            player_id,
            gremlin_id,
            50,
            t0,
            &mut out,
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!(ch.karma, 0);
        assert_eq!(ch.exp, 290);
    }

    #[test]
    fn player_death_applies_c4_bracket_penalty_and_persists_pending_restoration() {
        let (world_data, store, mut state, player_id, _gremlin_id, _helper_id) =
            test_world_state(10.0);
        {
            let mut st = store.lock().unwrap();
            // Level 10 threshold is levels[9] = 48229; the level-10 interval is 22972; 10% = 2297.
            // 55000 - 2297 = 52703 stays at level 10.
            st.record_experience(i64::from(player_id), 10, 55_000, 0, true)
                .unwrap();
        }
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let dealt = apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            1_000_000,
            player_id,
            9999,
            t0,
            &mut out,
        );
        assert!(dealt > 0);
        let bodies = outgoing_bodies(&out);
        assert!(bodies.iter().any(|b| b[0] == 0x06), "Die (0x06) packet");
        let uis = player_user_info_states(&out, player_id as i32);
        assert!(
            uis.iter().any(|ui| ui.0 == 10 && ui.1 == 52_962),
            "UserInfo must show the penalized level/EXP: {uis:?}"
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 52_962));
        assert_eq!(ch.hp, 0.0);
        let row = st
            .fetch_character_death_experience(i64::from(player_id))
            .unwrap()
            .expect("pending death entitlement row");
        assert_eq!(row.death_sequence, 1);
        assert_eq!(row.exp_before_death, 55_000);
        assert_eq!(row.exp_lost, 2_038);
        assert_eq!(row.exp_after_death, 52_962);
        assert!(row.pending_restoration);
        assert_eq!(row.resolution_reason, "");
        assert!(row.death_context.contains("\"killerPlayable\":false"));
    }

    #[test]
    fn player_death_respects_lucky_protection_but_penalizes_without_it() {
        // Lucky (skill 194) protects levels 1-4: no EXP loss, no pending row.
        let (world_data, store, mut state, player_id, _gremlin_id, _helper_id) =
            test_world_state(10.0);
        {
            let mut st = store.lock().unwrap();
            st.record_experience(i64::from(player_id), 4, 2_884, 0, true)
                .unwrap();
        }
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_skills
            .insert(194, (1, true));
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let _ = apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            1_000_000,
            player_id,
            9999,
            t0,
            &mut out,
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            assert_eq!((ch.level, ch.exp), (4, 2_884), "Lucky prevents any loss");
            assert!(
                st.fetch_character_death_experience(i64::from(player_id))
                    .unwrap()
                    .is_none(),
                "an exempt death writes no pending entitlement"
            );
        }

        // Positive control: the same level-4 death without Lucky loses C4 v2.1 ramp
        // 9.625% (half_bps 1925) of interval 1716 -> floor(1716 * 1925 / 20000) = 165.
        let (world_data, store, mut state, player_id, _gremlin_id, _helper_id) =
            test_world_state(10.0);
        {
            let mut st = store.lock().unwrap();
            st.record_experience(i64::from(player_id), 4, 2_884, 0, true)
                .unwrap();
        }
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let _ = apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            1_000_000,
            player_id,
            9999,
            t0,
            &mut out,
        );
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!((ch.level, ch.exp), (4, 2_719));
        let row = st
            .fetch_character_death_experience(i64::from(player_id))
            .unwrap()
            .expect("pending death row");
        assert_eq!(row.exp_lost, 165);
        assert_eq!(row.exp_after_death, 2_719);
    }

    #[test]
    fn pk_death_drop_moves_eligible_items_to_ground_and_keeps_excluded_items() {
        use l2_cold_world_core::pk_drop::{roll_pk_drop_plan_for_karma, PkDropCandidate};
        use l2_cold_world_core::rng::FnRng;

        let (world_data, store, mut state, player_id, _gremlin_id, _helper_id) =
            test_world_state(10.0);
        {
            let mut st = store.lock().unwrap();
            for (self_id, name, amount, stackable) in [
                (1060u32, "Lesser Healing Potion", 2i64, true),
                (1835, "Soulshot: No Grade", 1, true),
                (1146, "Squire's Shirt", 1, false), // starter -> never drops
                (57, "Adena", 100, true),           // excluded id -> never drops
                (5789, "Soulshot: No Grade for Beginners", 10, true), // restricted
            ] {
                st.add_item(
                    i64::from(player_id),
                    crate::persistence::AddItemSpec {
                        self_id,
                        name: name.to_string(),
                        amount,
                        enchant: 0,
                        slot: 0,
                        stackable,
                    },
                )
                .unwrap();
            }
            st.update_character_pvp_pk_karma(i64::from(player_id), 0, 6, 240)
                .unwrap();
        }
        state.sim.config.general.pk_death_drop_chance = 1.0;
        // Eligible inventory order is item id order: 1060 then 1835 (both bag, 1% at karma=240).
        let candidates = [
            PkDropCandidate {
                equipped: false,
                is_weapon: false,
            },
            PkDropCandidate {
                equipped: false,
                is_weapon: false,
            },
        ];
        let (seed, expected_picks) = (1u64..10_000)
            .find_map(|s| {
                let mut probe = l2_hot_combat_core::CombatRng::new(s);
                let mut rng = FnRng(|| probe.next_f64());
                let picks = roll_pk_drop_plan_for_karma(&candidates, 240, false, 1.0, &mut rng);
                (!picks.is_empty()).then_some((s, picks))
            })
            .expect("find seed dropping at karma=240");
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);

        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let _ = apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            1_000_000,
            player_id,
            9999,
            t0,
            &mut out,
        );
        assert_eq!(state.ground_items.len(), expected_picks.len());
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        let left: Vec<u32> = ch.items.iter().map(|item| item.self_id).collect();
        for (i, self_id) in [1060u32, 1835].into_iter().enumerate() {
            if expected_picks.contains(&i) {
                assert!(!left.contains(&self_id), "item {self_id} must be dropped");
            } else {
                assert!(left.contains(&self_id), "item {self_id} must stay");
            }
        }
        assert!(left.contains(&1146), "starter gear must never drop");
        assert!(left.contains(&57), "Adena must never drop");
        assert!(left.contains(&5789), "beginner shots must never drop");

        // Negative control: below 6 PKs the drop roll is skipped entirely even at
        // 100% drop chance, leaving the inventory untouched.
        let (world_data, store, mut state, player_id, _gremlin_id, _helper_id) =
            test_world_state(10.0);
        {
            let mut st = store.lock().unwrap();
            st.add_item(
                i64::from(player_id),
                crate::persistence::AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.update_character_pvp_pk_karma(i64::from(player_id), 0, 5, 240)
                .unwrap();
        }
        state.sim.config.general.pk_death_drop_chance = 1.0;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();
        let _ = apply_damage_with_stats(
            &world_data,
            &store,
            &mut state,
            1_000_000,
            player_id,
            9999,
            t0,
            &mut out,
        );
        assert_eq!(state.ground_items.len(), 0, "PK < 6 must not drop items");
        let st = store.lock().unwrap();
        let ch = st.character_by_id(i64::from(player_id)).unwrap();
        assert!(ch.items.iter().any(|item| item.self_id == 1060));
    }

    #[test]
    fn weapon_sa_proc_catalog_and_helpers_cover_all_categories() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let cat = load_weapon_sa_proc_catalog(&data_dir);
        // 3022-7 does not exist in C4 656; S-grade HP Drain weapons use 3022-6 (77 procs total).
        assert_eq!(cat.procs.len(), 77);
        assert!(cat.procs.contains_key(&(3022, 6)));
        assert!(!cat.procs.contains_key(&(3022, 7)));
        // 5602 (Elysian - Health) has no Critical Bleed proc in C4 656; canonical count is 59 incl. 1660/4681/5604/Hero Infinity.
        assert_eq!(cat.oncrit.len(), 59);
        // Includes canonical 5606 -> 3049 lv1 (30%, power 8.39), 4904/4905, and 6614/6616 Hero magic_skill bindings.
        assert_eq!(cat.oncast.len(), 60);
        assert_eq!(cat.oncast.get(&5606).map(|b| (b.skill_id, b.level, b.chance)), Some((3049, 1, 30.0)));
        assert_eq!(cat.procs.get(&(3049, 1)).and_then(|p| p.power), Some(8.39));
        // Every newly added C4 weapon SA proc must resolve to real executable stats/control/DoT or a dispatched handler.
        let has_num = |p: &WeaponSaProcDef, k: &str, v: f64| {
            p.semantic.stats.iter().any(|(ek, ev)| ek == k && *ev == l2_skills_core::skill_rules::StatValue::Num(v))
        };
        let has_bool = |p: &WeaponSaProcDef, k: &str, v: bool| {
            p.semantic.stats.iter().any(|(ek, ev)| ek == k && *ev == l2_skills_core::skill_rules::StatValue::Bool(v))
        };
        assert!(has_num(cat.procs.get(&(1164, 14)).expect("1164-14"), "pAtkMul", 0.77));
        assert!(has_num(cat.procs.get(&(1222, 10)).expect("1222-10"), "pAccuracyCombatAdd", -13.0));
        assert!(cat.procs.get(&(3005, 1)).expect("3005-1").semantic.dot.is_some());
        assert_eq!(cat.procs.get(&(3025, 1)).expect("3025-1").semantic.skill_type, "damage");
        assert_eq!(cat.procs.get(&(3059, 2)).expect("3059-2").semantic.skill_type, "drain");
        assert!(has_num(cat.procs.get(&(3579, 1)).expect("3579-1"), "pDefMul", 0.77));
        assert_eq!(cat.procs.get(&(3581, 1)).expect("3581-1").semantic.trait_name, "confusion");
        assert_eq!(cat.procs.get(&(3584, 1)).expect("3584-1").semantic.effect.as_deref(), Some("stun"));
        let p3586 = cat.procs.get(&(3586, 1)).expect("3586-1");
        assert!(has_bool(p3586, "physicalMute", true));
        let mut mute_imp = l2_hot_combat_core::EffectImpairments::default();
        mute_imp.absorb_control("physical_mute", "mute");
        assert!(mute_imp.physical_muted, "physical_mute control key must set physical_muted");
        assert_eq!(cat.procs.get(&(3588, 1)).expect("3588-1").semantic.effect.as_deref(), Some("stun"));
        assert_eq!(cat.procs.get(&(3590, 1)).expect("3590-1").semantic.effect.as_deref(), Some("silence"));
        assert_eq!(cat.procs.get(&(3592, 1)).expect("3592-1").semantic.skill_type, "cancel");
        assert_eq!(
            l2_skills_core::skill_rules::resolve_rule(3592, 1, "", 0.0, 0.0, false, -1.0).magic_level,
            Some(80.0)
        );
        assert_eq!(
            l2_skills_core::skill_rules::resolve_rule(4029, 2, "", 0.0, 1_200_000.0, false, -1.0).stack_order,
            Some(2.0)
        );
        assert_eq!(
            l2_skills_core::skill_rules::resolve_rule(4031, 3, "", 0.0, 1_200_000.0, true, 400.0).stack_order,
            Some(3.0)
        );
        assert_eq!(
            l2_hot_combat_core::effects::resolve_effect_stack_order(None, Some("pDef"), &[("pDefMul", 1.15)], 3),
            3.0
        );
        assert_eq!(
            l2_hot_combat_core::effects::resolve_effect_stack_order(None, Some("MagicDefUp"), &[("mDefMul", 1.3)], 3),
            3.0
        );
        assert_eq!(
            l2_hot_combat_core::effects::resolve_effect_stack_order(None, Some("DmgShield"), &[("reflectDam", 20.0)], 3),
            3.0
        );
        assert!(has_num(cat.procs.get(&(3594, 1)).expect("3594-1"), "runSpdMul", 0.5));
        for sid in [3596_u32, 3598] {
            let p = cat.procs.get(&(sid, 1)).expect("hero heal proc");
            assert_eq!(p.semantic.skill_type, "healPercent");
            assert_eq!(p.power, Some(100.0));
        }
        assert_eq!(cat.cheap_shot.len(), 6);
        assert_eq!(cat.miser.len(), 5);
        // Club of Nature - Magic Mental Shield (7711 -> 1035 lv3) merges base rule effect/stats
        let ms = cat.procs.get(&(1035, 3)).expect("1035-3 proc");
        assert_eq!(ms.semantic.effect.as_deref(), Some("mental_shield"));
        assert_eq!(ms.semantic.effect_type.as_deref(), Some("buff"));
        assert!(!ms.semantic.stats.is_empty());
        // Canonical C4 Magic Paralyze semantic and weapon bindings (3075 L1-2, 3079 L1-6)
        for (sid, lv, mlev) in [
            (3075, 1, 64.0),
            (3075, 2, 67.0),
            (3079, 1, 46.0),
            (3079, 2, 49.0),
            (3079, 3, 52.0),
            (3079, 4, 55.0),
            (3079, 5, 28.0),
            (3079, 6, 61.0),
        ] {
            let p = cat.procs.get(&(sid, lv)).expect("paralyze proc");
            assert_eq!(p.semantic.effect.as_deref(), Some("paralyze"));
            assert_eq!(p.semantic.effect_type.as_deref(), Some("debuff"));
            assert_eq!(p.semantic.duration_ms, Some(120_000.0));
            assert_eq!(p.semantic.base_land_rate, Some(20.0));
            assert_eq!(p.semantic.level_depend, Some(1.0));
            assert_eq!(p.semantic.magic_level, Some(mlev));
        }
        assert_eq!(cat.oncast.get(&5639).map(|b| (b.skill_id, b.level, b.chance)), Some((3075, 1, 5.0)));
        assert_eq!(cat.oncast.get(&6315).map(|b| (b.skill_id, b.level, b.chance)), Some((3079, 3, 5.0)));
        assert_eq!(cat.oncast.get(&7718).map(|b| (b.skill_id, b.level, b.chance)), Some((3079, 3, 5.0)));
        // Conformance-tested shot helpers
        assert_eq!(l2_hot_combat_core::shots::roll_cheap_shot_mp(7, 2, 46.0, 0.10), 2);
        assert_eq!(l2_hot_combat_core::shots::roll_cheap_shot_mp(7, 2, 46.0, 0.90), 7);
        assert_eq!(l2_hot_combat_core::shots::roll_miser_shots(3, 2, 30.0, 0.10), 2);
        assert_eq!(l2_hot_combat_core::shots::roll_miser_shots(3, 2, 30.0, 0.90), 3);
        assert_eq!(sa_critical_drain_cap(4694), Some(9.0));
        assert_eq!(sa_critical_drain_cap(6584), None);
        // Overwrite reflectSkillMagic/Physic semantics inside EffectStatModifiers
        let mut mods = l2_hot_combat_core::EffectStatModifiers::default();
        mods.apply_stat("reflectSkillMagic", 30.0);
        mods.apply_stat("reflectSkillMagic", 20.0);
        assert_eq!(mods.reflect_skill_magic, 20.0);
        mods.apply_stat("reflectSkillPhysic", 30.0);
        mods.apply_stat("reflectSkillPhysic", 20.0);
        assert_eq!(mods.reflect_skill_physic, 20.0);
    }

    #[test]
    fn reflect_dam_effect_is_read_and_pending_hit_applies_reflected_damage() {
        let make_effect = |now: u64, pct: f64| super::super::effects::ActiveEffect {
            key: "reflect_damage".to_string(),
            id: 86,
            level: 3,
            name: "Reflect Damage".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: Some("reflect_damage".to_string()),
            stack_order: 3.0,
            dispellable: true,
            toggle: false,
            stats: vec![("reflectDam".to_string(), pct)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: 1,
        };

        // Positive control: live NPC swing against player with 50% reflectDam splits
        // damage via resolve_melee_hit and applies reflected damage back to the NPC.
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(200.0);
        let now = state.wall_clock.now_ms();
        assert_eq!(reflect_dam_for_entity(&state, player_id, now), 0.0);
        state.sessions.get_mut(&1).unwrap().effects.push(make_effect(now, 50.0));
        assert!((reflect_dam_for_entity(&state, player_id, now) - 50.0).abs() < 1e-9);
        let _ = state.hot_world.set_vitals(gremlin_id, 2000.0, 2000.0, 0.0, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(player_id, 2000.0, 2000.0, 0.0, 0.0, 0.0, 0.0);
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.combat.p_def = 10.0;
            a.combat.evasion = 0.0;
            a.combat.shield_rate = 0.0;
        }
        if let Some(npc) = state.npc_world.npcs.get_mut(&gremlin_id) {
            let tmpl = Arc::make_mut(&mut npc.template);
            tmpl.p_atk = 100.0;
            tmpl.p_atk_rnd = 0.0;
            tmpl.accur = 200.0;
            tmpl.atk_radius = 200;
        }
        let mut out = Vec::new();
        enter_npc_combat(&mut state, gremlin_id, player_id, now, &mut out);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(7);
        tick_combat(&world_data, &store, &mut state, now + 1_500, &mut out);
        let pending = state
            .npc_world
            .npcs
            .get(&gremlin_id)
            .and_then(|n| n.combat.as_ref())
            .and_then(|c| c.pending_hit)
            .expect("NPC swing queued pending_hit");
        assert!(pending.landed && pending.damage > 0 && pending.reflected > 0, "got {pending:?}");
        tick_combat(&world_data, &store, &mut state, pending.hit_at_ms + 50, &mut out);
        let p_hp = state.hot_world.get_entity(player_id).unwrap().hp;
        let n_hp = state.hot_world.get_entity(gremlin_id).unwrap().hp;
        assert!((p_hp - (2000.0 - pending.damage as f32)).abs() < 0.01, "player hp {p_hp}");
        assert!((n_hp - (2000.0 - pending.reflected as f32)).abs() < 0.01, "npc hp {n_hp}");

        // Negative control: same setup with reflectDam = 0% leaves NPC HP untouched.
        let (wd2, st2, mut state2, pid2, gid2, _) = test_world_state(2000.0);
        let now2 = state2.wall_clock.now_ms();
        let _ = state2.hot_world.set_vitals(gid2, 2000.0, 2000.0, 0.0, 0.0, 0.0, 0.0);
        let _ = state2.hot_world.set_vitals(pid2, 2000.0, 2000.0, 0.0, 0.0, 0.0, 0.0);
        if let Some(a) = state2.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.combat.p_def = 10.0;
            a.combat.evasion = 0.0;
            a.combat.shield_rate = 0.0;
        }
        if let Some(npc) = state2.npc_world.npcs.get_mut(&gid2) {
            let tmpl = Arc::make_mut(&mut npc.template);
            tmpl.p_atk = 100.0;
            tmpl.p_atk_rnd = 0.0;
            tmpl.accur = 200.0;
            tmpl.atk_radius = 200;
        }
        let mut out2 = Vec::new();
        enter_npc_combat(&mut state2, gid2, pid2, now2, &mut out2);
        state2.npc_world.rng = l2_hot_combat_core::CombatRng::new(7);
        tick_combat(&wd2, &st2, &mut state2, now2 + 1_500, &mut out2);
        let pending2 = state2
            .npc_world
            .npcs
            .get(&gid2)
            .and_then(|n| n.combat.as_ref())
            .and_then(|c| c.pending_hit)
            .expect("neg NPC swing queued pending_hit");
        assert!(pending2.landed && pending2.damage > 0 && pending2.reflected == 0, "got {pending2:?}");
        tick_combat(&wd2, &st2, &mut state2, pending2.hit_at_ms + 50, &mut out2);
        let n_hp2 = state2.hot_world.get_entity(gid2).unwrap().hp;
        assert!((n_hp2 - 2000.0).abs() < 0.01, "npc hp must stay 2000 (got {n_hp2})");
        // Additive C4 Damage Shield: target takes full raw damage while attacker takes reflected.
        assert_eq!(
            pending.damage,
            pending2.damage,
            "additive damage shield must not reduce target damage"
        );
        assert_eq!(
            pending.reflected,
            (pending2.damage as f64 * 0.5).floor() as i32,
            "50% reflectDam must match floor(raw * 0.5)"
        );
    }

    pub(in crate::game_server) fn test_active_cast(target_id: u32) -> super::super::skills::PlayerActiveCast {
        super::super::skills::PlayerActiveCast {
            skill_id: 1177,
            skill_level: 1,
            target_id,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power: 10.0,
            base_crit_rate: 0.0,
            magic_level: 0.0,
            level_depend: 0.0,
            rolls_magic_level: true,
            is_enemy_target: true,
            is_damage_skill: true,
            is_effect_skill: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            unlock_door_chance: 0.0,
            landing_kind: super::super::skills::CastLandingKind::None,
            area_radius: 0.0,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: super::super::skills::RecallWhere::Town,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_seed_skill: false,
            is_resurrect_skill: false,
            resurrect_percent: 0.0,
            effect_range: 0.0,
            lethal: None,
            is_summon_skill: false,
            absorb_part: 0.0,
            absorb_abs: 0.0,
            consume_item_id: 0,
            consume_item_count: 0,
            summon_npc_template_id: 0,
            summon_item_id: 0,
            summon_item_count: 0,
            is_corpse_target: false,
            launch_at_ms: None,
            launched: true,
            land_at_ms: 0,
            cool_end_ms: 0,
            is_aura: false,
            force: false,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        }
    }

    #[test]
    fn cast_break_interrupts_active_cast_and_respects_cancel_add_and_idle_controls() {
        let (_world_data, _store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(500.0);
        let t0 = state.wall_clock.now_ms() + 10;
        let _ = state
            .hot_world
            .set_vitals(player_id, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
        {
            let sess = state.sessions.get_mut(&1).unwrap();
            let actor = sess.actor.as_mut().unwrap();
            actor.combat.men = 25;
            actor.combat.cancel_add = 0.0;
            sess.combat.active_cast = Some(test_active_cast(gremlin_id));
        }
        // Choose a deterministic roll guaranteed to fall in [1%, 99%) (~0.50).
        let seed_for_mid_roll = (1u64..1000)
            .find(|&s| {
                let mut r = l2_hot_combat_core::CombatRng::new(s);
                let v = r.next_f64();
                (0.05..0.50).contains(&v)
            })
            .expect("mid roll seed");
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed_for_mid_roll);

        // Positive control: high HP damage (200) against MEN 25 / cancelAdd 0 breaks cast.
        let mut out = Vec::new();
        let dealt = apply_damage(&mut state, gremlin_id, player_id, 200, t0, &mut out);
        assert_eq!(dealt, 200);
        assert!(
            state.sessions[&1].combat.active_cast.is_none(),
            "active cast should be interrupted on cast-break roll"
        );
        assert!(
            outgoing_bodies(&out).iter().any(|b| b.first() == Some(&0x49)),
            "MagicSkillCanceld (0x49) must be broadcast"
        );

        // Negative control 1: identical seed & damage with cancelAdd = -200 (reduces
        // effective damage to 0, leaving 5% floor chance) does not break on mid roll.
        let _ = state
            .hot_world
            .set_vitals(player_id, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
        {
            let sess = state.sessions.get_mut(&1).unwrap();
            sess.actor.as_mut().unwrap().combat.cancel_add = -200.0;
            sess.combat.active_cast = Some(test_active_cast(gremlin_id));
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed_for_mid_roll);
        out.clear();
        let dealt2 = apply_damage(&mut state, gremlin_id, player_id, 200, t0 + 100, &mut out);
        assert_eq!(dealt2, 200);
        assert!(
            state.sessions[&1].combat.active_cast.is_some(),
            "cancelAdd=-200 clamps effective damage to 0 (5% floor) and must not break on mid roll"
        );
        assert!(
            !outgoing_bodies(&out).iter().any(|b| b.first() == Some(&0x49)),
            "no MagicSkillCanceld when cast holds"
        );

        // Negative control 2: physical cast (`magic_skill = false`) and post-cast
        // cool-time (`landed = true`) never roll cast-break or emit 0x49.
        for (magic_skill, landed) in [(false, false), (true, true)] {
            let _ = state
                .hot_world
                .set_vitals(player_id, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
            let mut cast = test_active_cast(gremlin_id);
            cast.magic_skill = magic_skill;
            cast.landed = landed;
            {
                let sess = state.sessions.get_mut(&1).unwrap();
                sess.actor.as_mut().unwrap().combat.cancel_add = 0.0;
                sess.combat.active_cast = Some(cast);
            }
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed_for_mid_roll);
            let mut expected_rng = l2_hot_combat_core::CombatRng::new(seed_for_mid_roll);
            out.clear();
            let dealt_skip = apply_damage(&mut state, gremlin_id, player_id, 200, t0 + 150, &mut out);
            assert_eq!(dealt_skip, 200);
            assert!(
                state.sessions[&1].combat.active_cast.is_some(),
                "cast (magic={magic_skill}, landed={landed}) must not be interrupted"
            );
            assert!(!outgoing_bodies(&out).iter().any(|b| b.first() == Some(&0x49)));
            assert_eq!(state.npc_world.rng.next_f64(), expected_rng.next_f64());
        }

        // Negative control 3: non-casting player receives no MagicSkillCanceld and consumes no RNG.
        state.sessions.get_mut(&1).unwrap().combat.active_cast = None;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed_for_mid_roll);
        let mut expected_rng = l2_hot_combat_core::CombatRng::new(seed_for_mid_roll);
        out.clear();
        let _ = apply_damage(&mut state, gremlin_id, player_id, 50, t0 + 200, &mut out);
        assert!(!outgoing_bodies(&out).iter().any(|b| b.first() == Some(&0x49)));
        assert_eq!(state.npc_world.rng.next_f64(), expected_rng.next_f64());
    }

    #[test]
    fn death_clears_pvp_flag_only_on_playable_kill() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(100.0);
        let t0 = state.wall_clock.now_ms() + 10;
        let mut out = Vec::new();

        // Negative controls: NPC, zero, self, and unregistered attacker ids keep the PvP flag.
        let unregistered_id = player_id + 1000;
        for (label, killer_id) in [
            ("NPC", gremlin_id),
            ("none", 0),
            ("self", player_id),
            ("unregistered", unregistered_id),
        ] {
            let snap = state.hot_world.get_entity(player_id).unwrap();
            let _ = state.hot_world.set_flags(player_id, snap.flags | FLAG_ALIVE);
            let _ = state.hot_world.set_vitals(
                player_id,
                100.0,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                0.0,
                snap.max_cp,
            );
            state.sessions.get_mut(&1).unwrap().pvp_flag_until_ms = t0 + 15_000;
            out.clear();
            let _ = apply_damage_to_player(
                Some((&world_data, &store)),
                &mut state,
                killer_id,
                player_id,
                PlayerDamage::Attack(5_000),
                t0,
                false,
                false,
                None,
                &mut out,
            );
            assert_eq!(
                state.sessions[&1].pvp_flag_until_ms,
                t0 + 15_000,
                "{label} death must not clear victim PvP flag"
            );
        }

        // Positive control: registered online playable attacker clears the victim PvP flag.
        let killer_id = player_id + 2000;
        let mut killer_actor = state.sessions[&1].actor.clone().expect("victim actor");
        killer_actor.char_id = i64::from(killer_id);
        killer_actor.name = "headless_char2".to_string();
        let mut killer_session = ConnSession::new([0u8; 8]);
        killer_session.phase = ConnPhase::InWorld;
        killer_session.actor = Some(killer_actor);
        state.sessions.insert(2, killer_session);
        state.char_to_conn.insert(i64::from(killer_id), 2);
        let snap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_flags(player_id, snap.flags | FLAG_ALIVE);
        let _ = state.hot_world.set_vitals(
            player_id,
            100.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            0.0,
            snap.max_cp,
        );
        state.sessions.get_mut(&1).unwrap().pvp_flag_until_ms = t0 + 15_000;
        out.clear();
        let _ = apply_damage_to_player(
            Some((&world_data, &store)),
            &mut state,
            killer_id,
            player_id,
            PlayerDamage::Attack(5_000),
            t0 + 100,
            false,
            false,
            None,
            &mut out,
        );
        assert_eq!(
            state.sessions[&1].pvp_flag_until_ms,
            0,
            "playable kill must clear victim PvP flag"
        );
    }

    #[test]
    fn polearm_cleave_respects_attack_angle_cap_and_non_polearm() {
        let (mut world_data, store, mut state, player_id, primary_id, _) =
            test_world_state(5_000.0);
        // Register custom Wide Blow polearm SA (180° cone) matching weapon_sa.json id 4842.
        world_data.weapon_sa.insert(
            4842,
            crate::data_loader::WeaponSaDef {
                name: "Body Slasher - Wide Blow".to_string(),
                attack_angle: Some(180.0),
                ..Default::default()
            },
        );
        let psnap = state.hot_world.get_entity(player_id).unwrap();
        let (px, py, pz) = (psnap.x, psnap.y, psnap.z);
        let stale_npcs: Vec<u32> = state
            .npc_world
            .npcs
            .keys()
            .copied()
            .filter(|&id| id != primary_id)
            .collect();
        for id in stale_npcs {
            state.npc_world.npcs.remove(&id);
            let _ = state.hot_world.remove_entity(id);
        }
        let base_template = Arc::clone(&state.npc_world.npcs[&primary_id].template);
        let _ = state.hot_world.set_position(primary_id, px + 60.0, py, pz);
        let mut next_id = 200_000u32;
        let mut spawn_at = |dx: f32, dy: f32| -> u32 {
            let id = next_id;
            next_id += 1;
            let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 5_000.0,
                max_hp: 5_000.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: px + dx,
                y: py + dy,
                z: pz,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            state.npc_world.npcs.insert(
                id,
                super::npc_world::NpcInstance {
                    id,
                    template: Arc::clone(&base_template),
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
            id
        };
        let side_90 = spawn_at(0.0, 60.0); // 90° offset: inside 180°, outside 120°
        let front_20a = spawn_at(56.0, 20.0);
        let front_20b = spawn_at(56.0, -20.0);
        let front_30 = spawn_at(52.0, 30.0);
        let behind = spawn_at(-60.0, 0.0);

        let parse_attack_extras = |out: &[OutboundCmd]| -> Vec<u32> {
            out.iter()
                .find_map(|cmd| {
                    let OutboundCmd::Send(_, frame) = cmd else {
                        return None;
                    };
                    let body = &frame[2..];
                    if body.first() != Some(&0x05) || body.len() < 30 {
                        return None;
                    }
                    let count = u16::from_le_bytes([body[26], body[27]]) as usize;
                    let mut ids = Vec::with_capacity(count);
                    for i in 0..count {
                        let off = 28 + i * 9;
                        if off + 4 <= body.len() {
                            ids.push(u32::from_le_bytes([
                                body[off],
                                body[off + 1],
                                body[off + 2],
                                body[off + 3],
                            ]));
                        }
                    }
                    Some(ids)
                })
                .expect("Attack packet must be emitted")
        };

        // 1. Default 120° polearm: hits primary + 3 closest inside 120° (cap 4); skips 90° and behind.
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.weapon_kind = l2_hot_combat_core::WeaponKind::Pole;
            a.combat.attack_range = 80.0;
            a.combat.atk_count_max_add = 0.0;
            a.paperdoll[7].self_id = 299;
        }
        let mut out = Vec::new();
        let now_ms = state.wall_clock.now_ms() + 10;
        start_player_melee_swing(&world_data, &store, &mut state, 1, player_id, primary_id, now_ms, &mut out);
        let extras_120 = parse_attack_extras(&out);
        assert_eq!(extras_120.len(), 3, "base polearm cap is 4 total (primary + 3 extras)");
        assert!(!extras_120.contains(&side_90), "90° target must be outside default 120° cone");
        assert!(!extras_120.contains(&behind), "behind target must be outside cone");
        assert!(extras_120.contains(&front_20a) && extras_120.contains(&front_20b) && extras_120.contains(&front_30));

        // 2. Wide Blow SA (180° cone) + Polearm Mastery (+5 targets): hits side_90 too; still skips behind.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.combat.reset();
            let a = s.actor.as_mut().unwrap();
            a.paperdoll[7].self_id = 4842;
            a.combat.atk_count_max_add = 5.0;
            a.combat.accur = 200.0;
            a.combat.p_atk = 500.0;
        }
        out.clear();
        start_player_melee_swing(&world_data, &store, &mut state, 1, player_id, primary_id, now_ms, &mut out);
        let extras_180 = parse_attack_extras(&out);
        assert!(extras_180.contains(&side_90), "90° target must be inside Wide Blow 180° cone");
        assert!(!extras_180.contains(&behind), "behind target must stay outside 180° cone");
        let draw_ms = state.sessions[&1].combat.pending_hit.unwrap().hit_at_ms;
        out.clear();
        tick_player_combat(&world_data, &store, &mut state, 1, draw_ms, &mut out);
        assert!(
            state.hot_world.get_entity(side_90).unwrap().hp < 5_000.0,
            "swept target inside 180° cone must take damage at draw_ms"
        );
        assert_eq!(
            state.hot_world.get_entity(behind).unwrap().hp,
            5_000.0,
            "target outside 180° cone must take zero damage"
        );

        // 3. Non-polearm (Sword): strictly single-target.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.combat.reset();
            let a = s.actor.as_mut().unwrap();
            a.combat.weapon_kind = l2_hot_combat_core::WeaponKind::Sword;
        }
        out.clear();
        start_player_melee_swing(&world_data, &store, &mut state, 1, player_id, primary_id, now_ms, &mut out);
        let extras_sword = parse_attack_extras(&out);
        assert!(extras_sword.is_empty(), "non-polearm must remain single-target");

        // 4. Player polearm cleave shares pvp::is_aoe_player_target_hostile (CC, party group, open arena, mutual war, Olympiad).
        let p2 = player_id + 50;
        let p2_conn = 50u64;
        let mut p2_actor = state.sessions.get(&1).unwrap().actor.clone().unwrap();
        p2_actor.char_id = i64::from(p2);
        p2_actor.name = "CleaveTarget".to_string();
        p2_actor.clan_id = 0;
        p2_actor.clan_ally_id = 0;
        let mut p2_sess = ConnSession::new([0u8; 8]);
        p2_sess.actor = Some(p2_actor);
        p2_sess.phase = ConnPhase::InWorld;
        state.sessions.insert(p2_conn, p2_sess);
        state.char_to_conn.insert(i64::from(p2), p2_conn);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: p2,
            flags: FLAG_ALIVE,
            hp: 5_000.0,
            max_hp: 5_000.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 100_020.0,
            y: 100_010.0,
            z: -3500.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(primary_id, 100_030.0, 100_000.0, -3500.0);
        let run_cleave = |st: &mut WorldState| -> Vec<u32> {
            let s = st.sessions.get_mut(&1).unwrap();
            s.combat.reset();
            let a = s.actor.as_mut().unwrap();
            a.combat.weapon_kind = l2_hot_combat_core::WeaponKind::Pole;
            a.combat.attack_range = 80.0;
            a.combat.atk_count_max_add = 5.0;
            a.paperdoll[7].self_id = 4842;
            let mut o = Vec::new();
            start_player_melee_swing(&world_data, &store, st, 1, player_id, primary_id, now_ms, &mut o);
            parse_attack_extras(&o)
        };
        // Flagged non-CC bystander -> cleaved.
        state.sessions.get_mut(&p2_conn).unwrap().pvp_flag_until_ms = now_ms + 30_000;
        assert!(run_cleave(&mut state).contains(&p2), "flagged hostile player must be cleaved");
        // Flagged same-CC mate -> protected.
        state.sim.parties = super::party::PartyRegistry::default();
        state.sim.parties.insert_test_party(i64::from(player_id), 0, &[(i64::from(player_id), "c1a"), (i64::from(player_id + 60), "c1b")]);
        state.sim.parties.insert_test_party(i64::from(p2), 0, &[(i64::from(p2), "c2a"), (i64::from(player_id + 61), "c2b")]);
        assert!(state.sim.parties.create_command_channel(i64::from(player_id), true, 5).is_ok());
        assert!(state.sim.parties.add_party_to_command_channel(i64::from(player_id), i64::from(p2)).is_ok());
        assert!(!run_cleave(&mut state).contains(&p2), "same-CC flagged player must NOT be cleaved");
        // Same-party via PartyRegistry only (party_id = None) -> protected.
        state.sim.parties = super::party::PartyRegistry::default();
        state.sim.parties.insert_test_party(i64::from(player_id), 0, &[(i64::from(player_id), "c1a"), (i64::from(p2), "c2a")]);
        assert!(!run_cleave(&mut state).contains(&p2), "same PartyRegistry party player must NOT be cleaved");
        state.sim.parties = super::party::PartyRegistry::default();
        // Mutual war white player -> cleaved; one-sided -> protected.
        state.sessions.get_mut(&p2_conn).unwrap().pvp_flag_until_ms = 0;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 9301;
        state.sessions.get_mut(&p2_conn).unwrap().actor.as_mut().unwrap().clan_id = 9302;
        state.sim.player_clan_wars.insert((9301, 9302));
        assert!(!run_cleave(&mut state).contains(&p2), "one-sided clan war player must NOT be cleaved");
        state.sim.player_clan_wars.insert((9302, 9301));
        assert!(run_cleave(&mut state).contains(&p2), "mutual clan war player must be cleaved");
        state.sim.player_clan_wars.clear();
        // Open Giran Arena white same-clan opponent -> cleaved.
        let _ = state.hot_world.set_position(player_id, 73_000.0, 142_620.0, -3_700.0);
        let _ = state.hot_world.set_position(p2, 73_020.0, 142_630.0, -3_700.0);
        let _ = state.hot_world.set_position(primary_id, 73_030.0, 142_620.0, -3_700.0);
        state.sessions.get_mut(&p2_conn).unwrap().actor.as_mut().unwrap().clan_id = 9301;
        assert!(run_cleave(&mut state).contains(&p2), "open Giran Arena white same-clan opponent must be cleaved");
        // Active Olympiad Fighting same-party/same-clan opponent -> cleaved.
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(p2, 100_020.0, 100_010.0, -3500.0);
        let _ = state.hot_world.set_position(primary_id, 100_030.0, 100_000.0, -3500.0);
        state.sim.parties.insert_test_party(i64::from(player_id), 0, &[(i64::from(player_id), "c1a"), (i64::from(p2), "c2a")]);
        state.sim.olympiad.matches.push(super::olympiad::OlympiadMatch {
            id: 991,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 0,
            char_a_id: i64::from(player_id),
            char_b_id: i64::from(p2),
            return_a: (100_000, 100_000, -3500, 0),
            return_b: (100_020, 100_010, -3500, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: now_ms,
            started_epoch_ms: 0,
            phase: super::olympiad::OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        });
        assert!(run_cleave(&mut state).contains(&p2), "active Olympiad same-party/same-clan opponent must be cleaved");
    }

    #[test]
    fn polearm_cleave_filters_players_by_pvp_and_arena_rules() {
        let (world_data, store, mut state, player_id, primary_id, _) =
            test_world_state(5_000.0);
        let psnap = state.hot_world.get_entity(player_id).unwrap();
        let (px, py, pz) = (psnap.x, psnap.y, psnap.z);
        let stale_npcs: Vec<u32> = state
            .npc_world
            .npcs
            .keys()
            .copied()
            .filter(|&id| id != primary_id)
            .collect();
        for id in stale_npcs {
            state.npc_world.npcs.remove(&id);
            let _ = state.hot_world.remove_entity(id);
        }
        let _ = state.hot_world.set_position(primary_id, px + 60.0, py, pz);
        let now_ms = state.wall_clock.now_ms() + 10;

        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.clan_id = 1;
            a.combat.weapon_kind = l2_hot_combat_core::WeaponKind::Pole;
            a.combat.attack_range = 80.0;
            a.combat.atk_count_max_add = 4.0;
            a.paperdoll[7].self_id = 294;
        }

        let base_actor = state.sessions[&1].actor.clone().unwrap();
        let mut spawn_player =
            |conn: u64, id: u32, name: &str, dx: f32, dy: f32, clan_id: i64, flagged: bool| {
                let mut actor = base_actor.clone();
                actor.char_id = i64::from(id);
                actor.name = name.to_string();
                actor.clan_id = clan_id;
                let mut sess = ConnSession::new([0u8; 8]);
                sess.phase = ConnPhase::InWorld;
                sess.actor = Some(actor);
                if flagged {
                    sess.pvp_flag_until_ms = now_ms + 30_000;
                }
                state.sessions.insert(conn, sess);
                state.char_to_conn.insert(i64::from(id), conn);
                let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                    entity_id: id,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 5_000.0,
                    max_hp: 5_000.0,
                    mp: 1_000.0,
                    max_mp: 1_000.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
                    cp_regen: 0.0,
                    x: px + dx,
                    y: py + dy,
                    z: pz,
                    move_speed: 0.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                });
                state.aoi_grid.upsert(id, f64::from(px + dx), f64::from(py + dy));
            };

        let enemy_flagged = player_id + 1001;
        let innocent_unflagged = player_id + 1002;
        let same_clan_flagged = player_id + 1003;
        let same_party_flagged = player_id + 1004;
        spawn_player(2, enemy_flagged, "HeadlessEnemy", 52.0, 20.0, 10, true);
        spawn_player(3, innocent_unflagged, "HeadlessInnocent", 52.0, -20.0, 20, false);
        spawn_player(4, same_clan_flagged, "HeadlessClan", 56.0, 10.0, 1, true);
        spawn_player(5, same_party_flagged, "HeadlessParty", 56.0, -10.0, 30, true);
        state.sim.parties.insert_test_party(
            i64::from(player_id),
            0,
            &[
                (i64::from(player_id), "Fighter"),
                (i64::from(same_party_flagged), "HeadlessParty"),
            ],
        );

        let parse_attack_extras = |out: &[OutboundCmd]| -> Vec<u32> {
            out.iter()
                .find_map(|cmd| {
                    let OutboundCmd::Send(_, frame) = cmd else {
                        return None;
                    };
                    let body = &frame[2..];
                    if body.first() != Some(&0x05) || body.len() < 30 {
                        return None;
                    }
                    let count = u16::from_le_bytes([body[26], body[27]]) as usize;
                    let mut ids = Vec::with_capacity(count);
                    for i in 0..count {
                        let off = 28 + i * 9;
                        if off + 4 <= body.len() {
                            ids.push(u32::from_le_bytes([
                                body[off],
                                body[off + 1],
                                body[off + 2],
                                body[off + 3],
                            ]));
                        }
                    }
                    Some(ids)
                })
                .expect("Attack packet must be emitted")
        };

        let mut out = Vec::new();
        start_player_melee_swing(
            &world_data, &store, &mut state, 1, player_id, primary_id, now_ms, &mut out,
        );
        let extras = parse_attack_extras(&out);
        assert!(extras.contains(&enemy_flagged), "flagged hostile enemy player must be cleaved: {extras:?}");
        assert!(!extras.contains(&innocent_unflagged), "unflagged bystander must not be cleaved: {extras:?}");
        assert!(!extras.contains(&same_clan_flagged), "same-clan flagged player must not be cleaved: {extras:?}");
        assert!(!extras.contains(&same_party_flagged), "same-party flagged player must not be cleaved: {extras:?}");

        // Arena isolation: active duel with another opponent excludes enemy_flagged too.
        state.sessions.get_mut(&1).unwrap().combat.reset();
        state.arena_duel = Some(super::arena::ActiveArenaDuel {
            state: l2_hot_world_core::arena::ArenaDuelState::Fighting,
            player_id,
            char_id: i64::from(player_id),
            opponent_id: 999_999,
            opponent_name: "DuelBot".to_string(),
            opponent_level: 52,
            opponent_class_id: 0,
            opponent_race: 0,
            opponent_sex: 0,
            opponent_max_hp: 5_000.0,
            opponent_max_mp: 1_000.0,
            opponent_max_cp: 500.0,
            opponent_cp: 500.0,
            entered_arena: true,
            prepared_at_ms: now_ms,
            buff_mode: super::arena::ArenaBuffMode::None,
            arena_death: false,
            return_pos: None,
        });
        out.clear();
        start_player_melee_swing(
            &world_data, &store, &mut state, 1, player_id, primary_id, now_ms + 100, &mut out,
        );
        let extras_arena = parse_attack_extras(&out);
        assert!(!extras_arena.contains(&enemy_flagged), "arena-isolated player must not be cleaved: {extras_arena:?}");
    }

    #[test]
    fn geodata_los_gates_hostile_aggro_town_guard_and_social_assist() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let stakato_id = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 794)
            .unwrap()
            .id;

        // Region (20, 18) covers (0..32768, 0..32768) with floor z = -200 and a
        // wall block covering x in [256, 384), y in [0, 128) raised to z = 200.
        let (idx, bytes) =
            super::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        state.geodata.register_test_region(20, 18, idx, bytes).unwrap();

        // 1. Hostile auto-aggro blocked by wall, then engages with clear LOS.
        state.hot_world.set_position(player_id, 100.0, 100.0, -200.0);
        state.hot_world.set_position(gremlin_id, 500.0, 100.0, -200.0);
        state.aoi_grid.upsert(gremlin_id, 500.0, 100.0);
        arm_hostile_aggro(&mut state, gremlin_id, 500.0, 10_000, 0);
        let t0 = state.wall_clock.now_ms();
        let mut out = Vec::new();
        tick_npc_aggro(&mut state, t0 + 10_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_none(),
            "wall-blocked hostile NPC must not auto-aggro"
        );
        // Move both to unobstructed row y = 400 (positive control).
        state.hot_world.set_position(player_id, 100.0, 400.0, -200.0);
        state.hot_world.set_position(gremlin_id, 500.0, 400.0, -200.0);
        state.aoi_grid.upsert(gremlin_id, 500.0, 400.0);
        tick_npc_aggro(&mut state, t0 + 11_000, &mut out);
        assert!(
            state.npc_world.npcs.get(&gremlin_id).unwrap().combat.is_some(),
            "clear-LOS hostile NPC must auto-aggro"
        );

        // 2. Town guard vs red-name player blocked by wall, then engages with clear LOS.
        let (world_data2, store2, mut state2, player_id2, guard_id, _) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let _ = (world_data2, store2, world_data, store);
        let (idx2, bytes2) =
            super::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        state2
            .geodata
            .register_test_region(20, 18, idx2, bytes2)
            .unwrap();
        state2.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 500;
        let gflags = state2.hot_world.get_entity(guard_id).unwrap().flags;
        state2
            .hot_world
            .set_flags(guard_id, (gflags | FLAG_TOWN_GUARD) & !FLAG_COMBAT);
        state2.hot_world.set_position(player_id2, 100.0, 100.0, -200.0);
        state2.hot_world.set_position(guard_id, 500.0, 100.0, -200.0);
        state2.aoi_grid.upsert(guard_id, 500.0, 100.0);
        let mut out2 = Vec::new();
        tick_npc_aggro(&mut state2, 10_000, &mut out2);
        assert!(
            state2.npc_world.npcs.get(&guard_id).unwrap().combat.is_none(),
            "wall-blocked town guard must not engage red-name player"
        );
        state2.hot_world.set_position(player_id2, 100.0, 400.0, -200.0);
        state2.hot_world.set_position(guard_id, 500.0, 400.0, -200.0);
        state2.aoi_grid.upsert(guard_id, 500.0, 400.0);
        tick_npc_aggro(&mut state2, 11_000, &mut out2);
        assert!(
            state2.npc_world.npcs.get(&guard_id).unwrap().combat.is_some(),
            "clear-LOS town guard must engage red-name player"
        );

        // 3. Social assist blocked by wall, then assists with clear LOS.
        state.npc_world.npcs.get_mut(&gremlin_id).unwrap().combat = None;
        state.npc_world.npcs.get_mut(&stakato_id).unwrap().combat = None;
        set_npc_clan(&mut state, gremlin_id, "Goblin", 600.0);
        set_npc_clan(&mut state, stakato_id, "Goblin", 600.0);
        state.hot_world.set_position(gremlin_id, 100.0, 100.0, -200.0);
        state.aoi_grid.upsert(gremlin_id, 100.0, 100.0);
        state.hot_world.set_position(stakato_id, 500.0, 100.0, -200.0);
        state.aoi_grid.upsert(stakato_id, 500.0, 100.0);
        let mut out3 = Vec::new();
        notify_social_aggro(&mut state, gremlin_id, player_id, 12_000, &mut out3);
        assert!(
            state.npc_world.npcs.get(&stakato_id).unwrap().combat.is_none(),
            "wall-blocked clan helper must not socially assist"
        );
        state.hot_world.set_position(gremlin_id, 100.0, 400.0, -200.0);
        state.aoi_grid.upsert(gremlin_id, 100.0, 400.0);
        state.hot_world.set_position(stakato_id, 500.0, 400.0, -200.0);
        state.aoi_grid.upsert(stakato_id, 500.0, 400.0);
        notify_social_aggro(&mut state, gremlin_id, player_id, 13_000, &mut out3);
        assert!(
            state.npc_world.npcs.get(&stakato_id).unwrap().combat.is_some(),
            "clear-LOS clan helper must socially assist"
        );
    }

    #[test]
    fn hot_npc_casts_active_skill_respects_mp_reuse_and_silence() {
        use l2_world_data::{
            NpcCombatSkill, NPC_SKILL_FLAG_SPELL, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY,
        };
        let (mut world_data, store, mut state, player_id, npc_id, _helper_id) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let tmpl = Arc::clone(&state.npc_world.npcs.get(&npc_id).unwrap().template);
        let tmpl_id = tmpl.self_id;
        // Inject a high-distance magic damage skill so ai_type_for classifies this NPC as Mage.
        let test_skill = NpcCombatSkill {
            self_id: 4001,
            level: 1,
            target_kind: SKILL_TARGET_ENEMY,
            category: SKILL_CAT_DAMAGE,
            flags: NPC_SKILL_FLAG_SPELL,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp: 20.0,
            power: 50.0,
            hit_time_ms: 800.0,
            reuse_ms: 5000.0,
            distance: 600.0,
            raw_distance: 600.0,
            duration_ms: 0.0,
            magic_level: 10.0,
            level_depend: 0.0,
            eff_level_depend: 0.0,
            base_land_rate: 100.0,
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            effect_name: String::new(),
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        };
        world_data
            .npc_combat_skills
            .insert(tmpl_id, Arc::from(vec![test_skill]));
        // Ensure deterministic roll <= 25% / 35% (force seed loop until one cast fires within 15 tries).
        state.hot_world.set_position(player_id, 100.0, 100.0, 0.0);
        state.hot_world.set_position(npc_id, 200.0, 100.0, 0.0);
        state.hot_world.set_vitals(npc_id, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
        state.hot_world.set_vitals(player_id, 1000.0, 1000.0, 100.0, 100.0, 100.0, 100.0);
        let nsnap = state.hot_world.get_entity(npc_id).unwrap();
        let no_imp = l2_hot_combat_core::EffectImpairments::default();
        let now_ms = 10_000;

        // 1. Negative control: silenced NPC cannot cast magic skill.
        let silenced = l2_hot_combat_core::EffectImpairments {
            silenced: true,
            ..Default::default()
        };
        let mut out_sil = Vec::new();
        for _ in 0..20 {
            assert!(!try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &tmpl, player_id, Some(1),
                &silenced, nsnap, 100.0, now_ms, &mut out_sil,
            ));
        }
        assert!(out_sil.is_empty(), "silenced NPC must not broadcast MagicSkillUse");

        // 2. Negative control: insufficient MP skips cast.
        let low_mp_snap = {
            state.hot_world.set_vitals(npc_id, 500.0, 500.0, 5.0, 100.0, 0.0, 0.0);
            state.hot_world.get_entity(npc_id).unwrap()
        };
        let mut out_mp = Vec::new();
        for _ in 0..20 {
            assert!(!try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &tmpl, player_id, Some(1),
                &no_imp, low_mp_snap, 100.0, now_ms, &mut out_mp,
            ));
        }
        assert!(out_mp.is_empty(), "low-MP NPC must not broadcast MagicSkillUse");

        // 3. Positive control: full MP, unsilenced, off cooldown broadcasts 0x48, deducts MP, sets reuse.
        assert_eq!(
            l2_cold_world_core::npc_choice::ai_type_for(
                l2_world_data::CHOICE_AI_NONE,
                world_data.npc_combat_skills.get(&tmpl_id).unwrap(),
                f64::from(tmpl.atk_radius),
            ),
            l2_world_data::CHOICE_AI_MAGE,
            "high-distance spell NPC must auto-classify as CHOICE_AI_MAGE"
        );
        state.hot_world.set_vitals(npc_id, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
        let ready_snap = state.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(ready_snap.mp, 100.0, "npc MP setup");
        let mut out_ok = Vec::new();
        let mut cast_fired = false;
        for _ in 0..40 {
            if try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &tmpl, player_id, Some(1),
                &no_imp, ready_snap, 100.0, now_ms, &mut out_ok,
            ) {
                cast_fired = true;
                break;
            }
        }
        assert!(cast_fired, "eligible Mage NPC must cast its active magic skill");
        assert!(
            out_ok.iter().any(|cmd| match cmd {
                OutboundCmd::Send(1, framed) => {
                    l2_c4_protocol::unframe_body(framed)
                        .ok()
                        .and_then(|b| b.first().copied())
                        == Some(0x48)
                }
                _ => false,
            }),
            "cast must emit MagicSkillUse (0x48)"
        );
        let post_snap = state.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(post_snap.mp, 80.0, "MP must decrease by consumed_mp (20.0)");
        assert!(
            state.hot_world.get_entity(player_id).unwrap().hp < 1000.0,
            "damage skill must reduce target HP"
        );
        assert!(
            state
                .npc_world
                .npc_skill_cooldowns
                .get(&npc_id)
                .and_then(|m| m.get(&4001))
                .copied()
                .unwrap_or(0)
                >= now_ms + 5000,
            "skill reuse cooldown must be recorded"
        );

        // 4. Negative control: while on reuse cooldown, NPC must skip casting.
        let mut out_cd = Vec::new();
        for _ in 0..20 {
            assert!(!try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &tmpl, player_id, Some(1),
                &no_imp, post_snap, 100.0, now_ms + 1000, &mut out_cd,
            ));
        }
        assert!(out_cd.is_empty(), "NPC on reuse cooldown must not re-cast");
    }

    #[test]
    fn npc_ai_types_override_skill_and_radius_classification() {
        use l2_world_data::{
            NpcCombatSkill, CHOICE_AI_ARCHER, CHOICE_AI_BALANCED, CHOICE_AI_FIGHTER,
            CHOICE_AI_MAGE, CHOICE_AI_NONE, NPC_SKILL_FLAG_SPELL, SKILL_CAT_DAMAGE,
            SKILL_TARGET_ENEMY,
        };

        assert_eq!(parse_npc_ai_type(None), CHOICE_AI_NONE);
        assert_eq!(parse_npc_ai_type(Some("")), CHOICE_AI_NONE);
        assert_eq!(parse_npc_ai_type(Some("unknown")), CHOICE_AI_NONE);
        assert_eq!(parse_npc_ai_type(Some("FIGHTER")), CHOICE_AI_FIGHTER);
        assert_eq!(parse_npc_ai_type(Some(" mage ")), CHOICE_AI_MAGE);
        assert_eq!(parse_npc_ai_type(Some("BALANCED")), CHOICE_AI_BALANCED);
        assert_eq!(parse_npc_ai_type(Some("CORPSE")), CHOICE_AI_BALANCED);
        assert_eq!(parse_npc_ai_type(Some("Healer")), CHOICE_AI_BALANCED);
        assert_eq!(parse_npc_ai_type(Some("archer")), CHOICE_AI_ARCHER);

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        assert_eq!(parse_npc_ai_type(real.npc_ai_type(44)), CHOICE_AI_BALANCED);
        assert_eq!(parse_npc_ai_type(real.npc_ai_type(576)), CHOICE_AI_MAGE);
        assert_eq!(parse_npc_ai_type(real.npc_ai_type(66)), CHOICE_AI_FIGHTER);
        assert_eq!(parse_npc_ai_type(real.npc_ai_type(301)), CHOICE_AI_ARCHER);
        assert_eq!(parse_npc_ai_type(real.npc_ai_type(12789)), CHOICE_AI_BALANCED);
        for (nid, expected_enemy_ids) in [(44u32, vec![4151u32, 4160]), (576u32, vec![4151, 4160])] {
            let mut enemy_ids: Vec<u32> = real
                .npc_combat_skills
                .get(&nid)
                .expect("expected real combat skills")
                .iter()
                .filter(|s| s.target_kind == SKILL_TARGET_ENEMY)
                .map(|s| s.self_id)
                .collect();
            enemy_ids.sort_unstable();
            assert_eq!(enemy_ids, expected_enemy_ids, "npc {nid} enemy skill set");
        }

        // Behavioral check: identical ranged spell skill (auto-classifies as MAGE = 25% cast
        // chance at dist=600) must cast far less often when ai.json marks the NPC BALANCED (5%)
        // or FIGHTER (3%) than when it is marked MAGE (25%).
        let run_trials = |label: Option<&str>| -> usize {
            let (mut world_data, store, mut state, player_id, npc_id, _helper_id) =
                test_world_state_seeded(100.0, 1, 0, 0, 78);
            let tmpl = Arc::clone(&state.npc_world.npcs.get(&npc_id).unwrap().template);
            let tmpl_id = tmpl.self_id;
            let ranged_spell = NpcCombatSkill {
                self_id: 4001,
                level: 1,
                target_kind: SKILL_TARGET_ENEMY,
                category: SKILL_CAT_DAMAGE,
                flags: NPC_SKILL_FLAG_SPELL,
                vuln_idx: 0,
                resist_stat_code: 0,
                consumed_mp: 10.0,
                power: 50.0,
                hit_time_ms: 800.0,
                reuse_ms: 1000.0,
                distance: 600.0,
                raw_distance: 600.0,
                duration_ms: 0.0,
                magic_level: 10.0,
                level_depend: 0.0,
                eff_level_depend: 0.0,
                base_land_rate: 100.0,
                dot_count: 0,
                dot_interval_ms: 0.0,
                dot_damage: 0.0,
                effect_name: String::new(),
                resist_stat_name: String::new(),
                vuln_stat_name: String::new(),
                buff_muls: [1.0; 7],
                buff_adds: [0.0; 3],
            };
            world_data
                .npc_combat_skills
                .insert(tmpl_id, Arc::from(vec![ranged_spell]));
            if let Some(l) = label {
                world_data.npc_ai_types.insert(tmpl_id, l.to_string());
            }
            state.hot_world.set_position(player_id, 100.0, 100.0, 0.0);
            state.hot_world.set_position(npc_id, 200.0, 100.0, 0.0);
            let no_imp = l2_hot_combat_core::EffectImpairments::default();
            let mut casts = 0usize;
            let mut out = Vec::new();
            for i in 0..1_000u64 {
                state.hot_world.set_vitals(npc_id, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
                state.hot_world.set_vitals(player_id, 1000.0, 1000.0, 100.0, 100.0, 100.0, 100.0);
                state.npc_world.npc_skill_cooldowns.remove(&npc_id);
                let nsnap = state.hot_world.get_entity(npc_id).unwrap();
                out.clear();
                if try_cast_npc_combat_skill(
                    &world_data,
                    &store,
                    &mut state,
                    npc_id,
                    &tmpl,
                    player_id,
                    Some(1),
                    &no_imp,
                    nsnap,
                    100.0,
                    10_000 + i * 10_000,
                    &mut out,
                ) {
                    casts += 1;
                }
            }
            casts
        };

        let mage_casts = run_trials(Some("MAGE"));
        let bal_casts = run_trials(Some("BALANCED"));
        let ftr_casts = run_trials(Some("FIGHTER"));
        let corpse_casts = run_trials(Some("CORPSE"));
        assert!(
            mage_casts >= 190 && mage_casts <= 310,
            "MAGE ranged spell rate expected ~250/1000, got {mage_casts}"
        );
        assert!(
            bal_casts >= 20 && bal_casts <= 90,
            "BALANCED override rate expected ~50/1000, got {bal_casts}"
        );
        assert!(
            corpse_casts >= 20 && corpse_casts <= 90,
            "CORPSE override (balanced) rate expected ~50/1000, got {corpse_casts}"
        );
        assert!(
            ftr_casts >= 10 && ftr_casts <= 70,
            "FIGHTER override rate expected ~30/1000, got {ftr_casts}"
        );
        assert!(bal_casts < mage_casts / 2 && ftr_casts < mage_casts / 2);
    }

    #[test]
    fn real_npc_combat_skills_loader_classifies_attacks_dedups_self_buffs_and_checks_npc_land_stats() {
        use l2_world_data::{
            NpcCombatSkill, NPC_SKILL_FLAG_BUFF_EFFECT, NPC_SKILL_FLAG_HAS_EFFECT,
            SKILL_CAT_DAMAGE, SKILL_CAT_DEBUFF, SKILL_TARGET_ENEMY, SKILL_TARGET_SELF,
        };
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        assert!(
            !real.npc_combat_skills.is_empty(),
            "real data must bind active NPC combat skills"
        );
        let find_skill = |id: u32| {
            real.npc_combat_skills
                .values()
                .flat_map(|list| list.iter())
                .find(|s| s.self_id == id)
                .cloned()
        };
        for atk_id in [4001u32, 4032, 4040] {
            let sk = find_skill(atk_id)
                .unwrap_or_else(|| panic!("NPC attack skill {atk_id} must be loaded"));
            assert_eq!(
                sk.target_kind, SKILL_TARGET_ENEMY,
                "NPC attack skill {atk_id} must target enemy, not self"
            );
            assert_eq!(
                sk.category, SKILL_CAT_DAMAGE,
                "NPC attack skill {atk_id} must classify as SKILL_CAT_DAMAGE"
            );
        }
        for pure_debuff_id in [4037u32, 4046, 4047] {
            if let Some(sk) = find_skill(pure_debuff_id) {
                assert_eq!(
                    sk.flags & l2_world_data::NPC_SKILL_FLAG_DAMAGE_EFFECT,
                    0,
                    "pure debuff {pure_debuff_id} must not set NPC_SKILL_FLAG_DAMAGE_EFFECT"
                );
            }
        }
        if let Some(dmg_eff) = find_skill(4018) {
            assert_ne!(
                dmg_eff.flags & l2_world_data::NPC_SKILL_FLAG_DAMAGE_EFFECT,
                0,
                "damageEffect skill 4018 must set NPC_SKILL_FLAG_DAMAGE_EFFECT"
            );
        }

        // Self-buff dedup compares ActiveEffect.key (normalized effect key), not display name.
        let (mut world_data, store, mut state, player_id, npc_id, _helper_id) =
            test_world_state_seeded(500.0, 10, 0, 0, 78);
        let tmpl = Arc::clone(&state.npc_world.npcs.get(&npc_id).unwrap().template);
        let buff_skill = NpcCombatSkill {
            self_id: 4999,
            level: 1,
            target_kind: SKILL_TARGET_SELF,
            category: SKILL_CAT_DEBUFF,
            flags: NPC_SKILL_FLAG_HAS_EFFECT | NPC_SKILL_FLAG_BUFF_EFFECT,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp: 10.0,
            power: 0.0,
            hit_time_ms: 500.0,
            reuse_ms: 1000.0,
            distance: 0.0,
            raw_distance: 0.0,
            duration_ms: 60_000.0,
            magic_level: 10.0,
            level_depend: 0.0,
            eff_level_depend: 0.0,
            base_land_rate: 100.0,
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            effect_name: "might".to_string(),
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        };
        world_data
            .npc_combat_skills
            .insert(tmpl.self_id, Arc::from(vec![buff_skill]));
        state.hot_world.set_vitals(npc_id, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
        let nsnap = state.hot_world.get_entity(npc_id).unwrap();
        let no_imp = l2_hot_combat_core::EffectImpairments::default();
        let active = super::effects::ActiveEffect {
            key: "might".to_string(),
            id: 4999,
            level: 1,
            name: "Might".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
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
            source_id: npc_id,
            source_playable: false,
            expires_at_ms: Some(99_000),
            sequence: 1,
        };
        state.npc_world.npc_effects.insert(npc_id, vec![active]);
        let mut out = Vec::new();
        assert!(
            !try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &tmpl, player_id, Some(1),
                &no_imp, nsnap, 100.0, 10_000, &mut out,
            ),
            "NPC with active self-buff matching e.key must not re-cast it"
        );
        // After expiry, NPC casts the self-buff.
        assert!(
            try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &tmpl, player_id, Some(1),
                &no_imp, nsnap, 100.0, 100_000, &mut out,
            ),
            "NPC must re-cast self-buff after expiry"
        );

        // NPC caster land stats resolve from NPC template rather than returning None (100% land).
        assert!(
            super::effects::caster_land_stats_for_test(&state, npc_id).is_some(),
            "NPC caster must supply (level, m_atk) for effect land rolls"
        );
        assert!(
            super::effects::caster_land_stats_for_test(&state, 999_999_999).is_none(),
            "unknown caster returns None"
        );
    }

    fn give_item(
        store: &std::sync::Arc<std::sync::Mutex<crate::persistence::WorldStore>>,
        player_id: u32,
        self_id: u32,
        amount: i64,
        slot: i32,
        stackable: bool,
    ) -> i64 {
        let recs = store
            .lock()
            .unwrap()
            .add_item(
                player_id as i64,
                crate::persistence::AddItemSpec {
                    self_id,
                    name: format!("test_{self_id}"),
                    amount,
                    enchant: 0,
                    slot,
                    stackable,
                },
            )
            .unwrap();
        recs[0].id
    }

    #[test]
    fn bow_mp_cheap_shot_miser_and_quick_recovery_runtime() {
        let (_, store, mut state, player_id, _mob_id, _) = test_world_state(5_000.0);
        let world_data = LoadedWorldData::load_from_dir(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")).expect("load real data");
        let bow_obj = give_item(&store, player_id, 4818, 1, 14, false);
        let arrow_obj = give_item(&store, player_id, 1342, 10, 0, true);
        store.lock().unwrap().set_item_equip_state(player_id as i64, bow_obj, true, 14).unwrap();
        let mut out = Vec::new();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        let _ = state.hot_world.set_vitals(player_id, 500.0, 500.0, 20.0, 100.0, 0.0, 0.0);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(1);
        std::sync::Arc::make_mut(&mut state.sim.weapon_sa_procs).cheap_shot.insert(
            4818,
            WeaponSaCheapShot { mp: 2.0, chance: 100.0 },
        );
        out.clear();
        assert!(consume_bow_resources_or_reject(&world_data, &store, &mut state, 1, player_id, &mut out));
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().mp, 18.0, "100% cheap shot deducts 2 MP");
        let arrows_after_cheap = store
            .lock()
            .unwrap()
            .character_by_id(player_id as i64)
            .unwrap()
            .items
            .iter()
            .find(|i| i.id == arrow_obj)
            .unwrap()
            .amount;
        assert_eq!(arrows_after_cheap, 9);

        std::sync::Arc::make_mut(&mut state.sim.weapon_sa_procs).cheap_shot.insert(
            4818,
            WeaponSaCheapShot { mp: 2.0, chance: 0.0 },
        );
        out.clear();
        assert!(consume_bow_resources_or_reject(&world_data, &store, &mut state, 1, player_id, &mut out));
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().mp, 11.0, "0% cheap shot deducts full 7 MP");

        let _ = state.hot_world.set_vitals(player_id, 500.0, 500.0, 3.0, 100.0, 0.0, 0.0);
        out.clear();
        assert!(!consume_bow_resources_or_reject(&world_data, &store, &mut state, 1, player_id, &mut out));
        assert!(out.iter().any(|c| match c {
            OutboundCmd::Send(_, packet) => {
                let body = if packet.len() >= 2 && usize::from(u16::from_le_bytes([packet[0], packet[1]])) == packet.len() {
                    &packet[2..]
                } else {
                    packet.as_slice()
                };
                body.first() == Some(&0x64)
                    && body.len() >= 5
                    && i32::from_le_bytes([body[1], body[2], body[3], body[4]]) == 24
            }
            _ => false,
        }), "insufficient MP must emit SystemMessage 24");
        let arrows_after_reject = store
            .lock()
            .unwrap()
            .character_by_id(player_id as i64)
            .unwrap()
            .items
            .iter()
            .find(|i| i.id == arrow_obj)
            .unwrap()
            .amount;
        assert_eq!(arrows_after_reject, 8, "rejected bow shot must not consume arrow");

        let _ = give_item(&store, player_id, 1464, 20, 0, true);
        std::sync::Arc::make_mut(&mut state.sim.weapon_sa_procs).miser.insert(
            4818,
            WeaponSaMiser { count: 2, chance: 100.0 },
        );
        out.clear();
        let outcome = super::shots::try_load_shot(&world_data, &store, &mut state, 1, 1464, &mut out)
            .expect("soulshot load outcome");
        assert!(outcome.charged);
        assert_eq!(outcome.consumed, 2, "100% Miser consumes reduced shot count 2");
        super::shots::finish_melee_soulshot(&mut state, 1, true);
        std::sync::Arc::make_mut(&mut state.sim.weapon_sa_procs).miser.insert(
            4818,
            WeaponSaMiser { count: 2, chance: 0.0 },
        );
        let outcome_full = super::shots::try_load_shot(&world_data, &store, &mut state, 1, 1464, &mut out)
            .expect("full soulshot load outcome");
        assert!(outcome_full.charged);
        assert_eq!(outcome_full.consumed, 8, "0% Miser consumes full weapon shot count 8");

        let _ = give_item(&store, player_id, 2511, 20, 0, true);
        std::sync::Arc::make_mut(&mut state.sim.weapon_sa_procs).miser.insert(
            4818,
            WeaponSaMiser { count: 1, chance: 100.0 },
        );
        let sps = super::shots::try_load_shot(&world_data, &store, &mut state, 1, 2511, &mut out)
            .expect("spiritshot load outcome");
        assert!(sps.charged);
        assert_eq!(sps.consumed, 2, "Miser must not alter spiritshot cost");

        store.lock().unwrap().set_item_equip_state(player_id as i64, bow_obj, false, 0).unwrap();
        let qr_obj = give_item(&store, player_id, 4815, 1, 14, false);
        store.lock().unwrap().set_item_equip_state(player_id as i64, qr_obj, true, 14).unwrap();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        let qr_combat = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat.clone();
        assert!((qr_combat.atk_reuse_mul - 0.8).abs() < 1e-9);
        let t_base = attack_times(f64::from(qr_combat.atk_spd), true, qr_combat.reuse_delay, 1.0);
        let t_qr = attack_times(f64::from(qr_combat.atk_spd), true, qr_combat.reuse_delay, qr_combat.atk_reuse_mul);
        assert!(t_qr.cycle_ms < t_base.cycle_ms, "Quick Recovery must reduce bow cycle_ms");
    }

    #[test]
    fn oncrit_drain_swap_guard_and_bleed_proc_runtime() {
        let (world_data, store, mut state, player_id, mob_id, _) = test_world_state(5_000.0);
        let drain_obj = give_item(&store, player_id, 5604, 1, 7, false);
        let sword_obj = give_item(&store, player_id, 164, 1, 7, false);
        store.lock().unwrap().set_item_equip_state(player_id as i64, drain_obj, true, 7).unwrap();
        let mut out = Vec::new();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        let _ = state.hot_world.set_vitals(player_id, 50.0, 126.0, 40.0, 40.0, 0.0, 0.0);
        let now = state.wall_clock.now_ms();
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id: mob_id,
            hit_at_ms: now,
            damage: 100,
            landed: true,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 5604,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 69.0, "5604 heals 19 HP on crit");

        store.lock().unwrap().set_item_equip_state(player_id as i64, drain_obj, false, 0).unwrap();
        store.lock().unwrap().set_item_equip_state(player_id as i64, sword_obj, true, 7).unwrap();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id: mob_id,
            hit_at_ms: now + 10,
            damage: 100,
            landed: true,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 5604,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now + 10, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 69.0, "weapon swap blocks old crit drain");

        store.lock().unwrap().set_item_equip_state(player_id as i64, sword_obj, false, 0).unwrap();
        store.lock().unwrap().set_item_equip_state(player_id as i64, drain_obj, true, 7).unwrap();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        let _ = state.hot_world.set_vitals(player_id, 50.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id: mob_id,
            hit_at_ms: now + 20,
            damage: 100,
            landed: true,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 200,
            weapon_self_id: 5604,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now + 20, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().flags & FLAG_ALIVE, 0, "reflect kills attacker");
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 0.0, "drain cannot revive dead attacker");

        let snap = state.hot_world.get_entity(player_id).unwrap();
        state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: player_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
            hp: 500.0, max_hp: 1000.0, mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: snap.x, y: snap.y, z: snap.z, move_speed: 0.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        store.lock().unwrap().set_item_equip_state(player_id as i64, drain_obj, false, 0).unwrap();
        let dagger_obj = give_item(&store, player_id, 5616, 1, 7, false);
        store.lock().unwrap().set_item_equip_state(player_id as i64, dagger_obj, true, 7).unwrap();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        {
            let cat = std::sync::Arc::make_mut(&mut state.sim.weapon_sa_procs);
            cat.oncrit.insert(5616, WeaponSaProcTrigger { skill_id: 3021, level: 5, chance: 100.0 });
            let mut semantic = l2_skills_core::skill_rules::resolve_rule(
                3021, 5, "Special Ability: Critical Bleed", 100.0, 35_000.0, false, 0.0,
            );
            semantic.skill_type = "effect".to_string();
            semantic.target = "enemy".to_string();
            semantic.effect = Some("bleed".to_string());
            semantic.effect_type = Some("debuff".to_string());
            semantic.trait_name = "bleed".to_string();
            semantic.effect_trait = Some("bleed".to_string());
            semantic.is_magic = Some(false);
            semantic.base_land_rate = Some(100.0);
            semantic.level_depend = Some(1.0);
            semantic.duration_ms = Some(35_000.0);
            semantic.dot = Some(l2_skills_core::skill_rules::ResolvedTick {
                count: 7, interval_ms: 5000, amount: Some(31.0), amount_by_level: &[],
            });
            cat.procs.entry((3021, 5)).or_insert_with(|| WeaponSaProcDef {
                skill_id: 3021, level: 5, name: "Special Ability: Critical Bleed".to_string(),
                spell: false, power: Some(100.0), buff_time_ms: 35_000, semantic,
            });
        }
        if let Some(m) = state.npc_world.npcs.get_mut(&mob_id) {
            let mut tmpl = (*m.template).clone();
            tmpl.level = 1;
            tmpl.base_con = 1;
            m.template = std::sync::Arc::new(tmpl);
        }
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id: mob_id,
            hit_at_ms: now + 30,
            damage: 100,
            landed: true,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 5616,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now + 30, &mut out);
        assert!(
            state.npc_world.npc_effects.get(&mob_id).is_some_and(|es| es.iter().any(|e| e.id == 3021)),
            "landed crit with 5616 must apply Critical Bleed (3021) debuff"
        );
    }

    #[test]
    fn oncrit_debuff_fires_on_cp_absorbed_pvp_crit_but_not_drain_or_blocked_hit() {
        let (world_data, store, mut state, player_id, _mob_id, _) = test_world_state(5_000.0);
        let psnap = state.hot_world.get_entity(player_id).unwrap();
        let target_id = player_id + 2001;
        let mut target_actor = state.sessions[&1].actor.clone().unwrap();
        target_actor.char_id = i64::from(target_id);
        target_actor.name = "HeadlessCpTarget".to_string();
        target_actor.level = 1;
        let mut target_sess = ConnSession::new([0u8; 8]);
        target_sess.phase = ConnPhase::InWorld;
        target_sess.actor = Some(target_actor);
        target_sess.pvp_flag_until_ms = state.wall_clock.now_ms() + 60_000;
        state.sessions.insert(2, target_sess);
        state.char_to_conn.insert(i64::from(target_id), 2);
        state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: target_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 500.0,
            max_cp: 500.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: psnap.x + 35.0,
            y: psnap.y,
            z: psnap.z,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        let drain_obj = give_item(&store, player_id, 5604, 1, 7, false);
        let dagger_obj = give_item(&store, player_id, 5616, 1, 7, false);
        store.lock().unwrap().set_item_equip_state(player_id as i64, drain_obj, true, 7).unwrap();
        let mut out = Vec::new();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        let _ = state.hot_world.set_vitals(player_id, 50.0, 126.4, 40.0, 40.0, 0.0, 0.0);
        let now = state.wall_clock.now_ms();
        // Negative control 1: Critical Drain (5604) must NOT heal when CP absorbs 100% of crit (`dealt == 0`).
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id,
            hit_at_ms: now,
            damage: 100,
            landed: true,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 5604,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now, &mut out);
        assert_eq!(state.hot_world.get_entity(target_id).unwrap().cp, 400.0);
        assert_eq!(state.hot_world.get_entity(target_id).unwrap().hp, 1000.0);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 50.0, "Critical Drain must stay gated on HP damage");

        // Positive control: Bloody Orchid Critical Bleed (5616 -> 3021) MUST fire on CP-absorbed PvP crit.
        store.lock().unwrap().set_item_equip_state(player_id as i64, drain_obj, false, 0).unwrap();
        store.lock().unwrap().set_item_equip_state(player_id as i64, dagger_obj, true, 7).unwrap();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        {
            let cat = std::sync::Arc::make_mut(&mut state.sim.weapon_sa_procs);
            cat.oncrit.insert(5616, WeaponSaProcTrigger { skill_id: 3021, level: 5, chance: 100.0 });
            let mut semantic = l2_skills_core::skill_rules::resolve_rule(
                3021, 5, "Special Ability: Critical Bleed", 100.0, 35_000.0, false, 0.0,
            );
            semantic.skill_type = "effect".to_string();
            semantic.target = "enemy".to_string();
            semantic.effect = Some("bleed".to_string());
            semantic.effect_type = Some("debuff".to_string());
            semantic.trait_name = "bleed".to_string();
            semantic.effect_trait = Some("bleed".to_string());
            semantic.is_magic = Some(false);
            semantic.base_land_rate = Some(100.0);
            semantic.level_depend = Some(1.0);
            semantic.duration_ms = Some(35_000.0);
            semantic.dot = Some(l2_skills_core::skill_rules::ResolvedTick {
                count: 7, interval_ms: 5000, amount: Some(31.0), amount_by_level: &[],
            });
            cat.procs.entry((3021, 5)).or_insert_with(|| WeaponSaProcDef {
                skill_id: 3021, level: 5, name: "Special Ability: Critical Bleed".to_string(),
                spell: false, power: Some(100.0), buff_time_ms: 35_000, semantic,
            });
        }
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id,
            hit_at_ms: now + 10,
            damage: 100,
            landed: true,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 5616,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now + 10, &mut out);
        assert_eq!(state.hot_world.get_entity(target_id).unwrap().cp, 300.0);
        assert_eq!(state.hot_world.get_entity(target_id).unwrap().hp, 1000.0);
        assert!(
            state.sessions[&2].effects.iter().any(|e| e.id == 3021),
            "CP-absorbed PvP crit with 5616 must apply Critical Bleed (3021)"
        );

        // Negative control 2: arena-blocked 0-damage crit must NOT apply 3021.
        state.sessions.get_mut(&2).unwrap().effects.clear();
        state.arena_duel = Some(super::arena::ActiveArenaDuel {
            state: l2_hot_world_core::arena::ArenaDuelState::Fighting,
            player_id,
            char_id: i64::from(player_id),
            opponent_id: 999_999,
            opponent_name: "DuelBot".to_string(),
            opponent_level: 52,
            opponent_class_id: 0,
            opponent_race: 0,
            opponent_sex: 0,
            opponent_max_hp: 5_000.0,
            opponent_max_mp: 1_000.0,
            opponent_max_cp: 500.0,
            opponent_cp: 500.0,
            entered_arena: true,
            prepared_at_ms: now,
            buff_mode: super::arena::ArenaBuffMode::None,
            arena_death: false,
            return_pos: None,
        });
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id,
            hit_at_ms: now + 20,
            damage: 100,
            landed: true,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 5616,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now + 20, &mut out);
        assert_eq!(state.hot_world.get_entity(target_id).unwrap().cp, 300.0);
        assert!(
            state.sessions[&2].effects.is_empty(),
            "arena-blocked 0-damage crit must not apply Critical Bleed (3021)"
        );

        // Negative control 3: unlanded crit must NOT apply 3021.
        state.arena_duel = None;
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id,
            hit_at_ms: now + 30,
            damage: 100,
            landed: false,
            critical: true,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 5616,
        });
        tick_player_combat(&world_data, &store, &mut state, 1, now + 30, &mut out);
        assert!(
            state.sessions[&2].effects.is_empty(),
            "missed/unlanded crit must not apply Critical Bleed (3021)"
        );
    }

    #[test]
    fn armor_set_gain_hp_mul_and_trait_vuln_flow_through_runtime() {
        let (world_data, store, mut state, player_id, _, _) = test_world_state(5_000.0);
        let mut out = Vec::new();
        for (sid, slot) in [(365u32, 10), (388, 11), (512, 6), (5765, 9), (5777, 12)] {
            let oid = give_item(&store, player_id, sid, 1, slot, false);
            store.lock().unwrap().set_item_equip_state(player_id as i64, oid, true, slot).unwrap();
        }
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        assert!((state.sessions.get(&1).unwrap().actor.as_ref().unwrap().gear_stats.gain_hp_mul - 1.04).abs() < 1e-9);
        let now = state.wall_clock.now_ms();
        state.sessions.get_mut(&1).unwrap().effects.push(super::effects::ActiveEffect {
            key: "disease_test".to_string(),
            id: 1269,
            level: 1,
            name: "Disease".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "disease".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![("gainHpMul".to_string(), 0.5)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: player_id,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: 1,
        });
        assert!((super::skills::target_gain_hp_mul_for_test(&state, player_id, now) - 0.52).abs() < 1e-9);

        let worn_ids: Vec<i64> = store
            .lock()
            .unwrap()
            .character_by_id(player_id as i64)
            .unwrap()
            .items
            .into_iter()
            .filter(|it| it.equipped)
            .map(|it| it.id)
            .collect();
        for id in worn_ids {
            store.lock().unwrap().set_item_equip_state(player_id as i64, id, false, 0).unwrap();
        }
        for (sid, slot) in [(6373u32, 10), (6374, 11), (6378, 6), (6375, 9), (6376, 12), (6377, 8)] {
            let oid = give_item(&store, player_id, sid, 1, slot, false);
            store.lock().unwrap().set_item_equip_state(player_id as i64, oid, true, slot).unwrap();
        }
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        let gs = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().gear_stats;
        assert!((gs.trait_mods.trait_vuln_mul("poisonvuln") - 0.2).abs() < 1e-9);
        assert!((gs.trait_mods.trait_vuln_mul("bleedvuln") - 0.2).abs() < 1e-9);
        assert!((gs.trait_mods.trait_vuln_mul("sleepvuln") - 0.3).abs() < 1e-9);
        assert!((gs.trait_mods.trait_vuln_mul("rootvuln") - 0.3).abs() < 1e-9);
        let eff_mod = super::effects::trait_resist_modifier_for_test(&state, player_id, "poison", now);
        assert!((eff_mod - 0.2).abs() < 1e-9, "poison vuln 0.2 must lower trait resist modifier to 0.2");
    }

    #[test]
    fn dual_and_dualfist_split_swing_into_two_independent_hits() {
        let (world_data, store, mut state, player_id, mob_id, _) = test_world_state(5_000.0);
        let now = state.wall_clock.now_ms();
        for kind in [
            l2_hot_combat_core::WeaponKind::Dual,
            l2_hot_combat_core::WeaponKind::DualFist,
        ] {
            let mut out = Vec::new();
            if let Some(a) = state.sessions.get_mut(&1).unwrap().actor.as_mut() {
                a.combat.weapon_kind = kind;
                a.combat.p_atk = 200.0;
                a.combat.p_atk_rnd = 5.0;
                a.combat.attack_range = 40.0;
            }
            state.sessions.get_mut(&1).unwrap().combat.swing_end_ms = 0;
            start_player_melee_swing(&world_data, &store, &mut state, 1, player_id, mob_id, now, &mut out);
            let extras = &state.sessions.get(&1).unwrap().combat.extra_hits;
            assert_eq!(extras.len(), 1, "{kind:?} must produce exactly 1 additional hit");
            assert_eq!(extras[0].target_id, mob_id, "{kind:?} second hit must target primary target");
            assert!(out.iter().any(|c| match c {
                OutboundCmd::Send(1, pkt) if pkt.len() >= 30 && pkt[2] == 0x05 => {
                    i16::from_le_bytes([pkt[28], pkt[29]]) == 1
                        && i32::from_le_bytes([pkt[30], pkt[31], pkt[32], pkt[33]]) == mob_id as i32
                }
                _ => false,
            }), "{kind:?} Attack(0x05) packet must carry additional hit for same target");
        }
        let mut out = Vec::new();
        if let Some(a) = state.sessions.get_mut(&1).unwrap().actor.as_mut() {
            a.combat.weapon_kind = l2_hot_combat_core::WeaponKind::Sword;
        }
        state.sessions.get_mut(&1).unwrap().combat.swing_end_ms = 0;
        start_player_melee_swing(&world_data, &store, &mut state, 1, player_id, mob_id, now + 5000, &mut out);
        assert!(state.sessions.get(&1).unwrap().combat.extra_hits.is_empty(), "Sword must remain single-hit");
    }

    #[test]
    fn transfer_pain_enforces_1000_unit_range_and_debuff_vuln_reads_combat_stats() {
        let (world_data, store, mut state, player_id, gremlin_id, _helper_id) =
            test_world_state(100.0);
        let conn_id = *state.char_to_conn.get(&i64::from(player_id)).unwrap();
        let owner_char_id = i64::from(player_id);
        let p_pos = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_vitals(player_id, 1000.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            if let Some(a) = s.actor.as_mut() {
                a.combat.trans_dam_pct = 50.0;
                a.combat.debuff_vuln_mul = 0.25;
            }
            s.effects.push(super::effects::ActiveEffect {
                key: "transfer_pain".to_string(),
                id: 1262,
                level: 5,
                name: "Transfer Pain".to_string(),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: None,
                stack_order: 0.0,
                dispellable: false,
                toggle: true,
                stats: vec![("transDam".to_string(), 50.0)],
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: player_id,
                source_playable: false,
                expires_at_ms: None,
                sequence: 1,
            });
        }
        // Passive/gear debuff_vuln_mul on actor.combat must be honored even with empty session.effects.
        let land_info = super::effects::effect_target_land_info_for_test(
            &world_data,
            &state,
            player_id,
            1_000,
        )
        .expect("player land info");
        assert!((land_info - 0.25).abs() < 1e-6);

        let summon_id = state.npc_world.allocate_id();
        let mut summon_tmpl = (*state.npc_world.npcs.get(&gremlin_id).unwrap().template).clone();
        summon_tmpl.self_id = 12006;
        summon_tmpl.kind = "Summon".to_string();
        summon_tmpl.max_hp = 500.0;
        state.npc_world.npcs.insert(
            summon_id,
            super::super::npc_world::NpcInstance {
                id: summon_id,
                template: std::sync::Arc::new(summon_tmpl),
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
        state.npc_world.summons.insert(
            summon_id,
            SummonState::new_servitor(
                owner_char_id, 0, SummonControlMode::Follow, true,
                60_000, 60_000, 0, 0, 0, 0, 0, 0, 0, 0,
            ),
        );
        state.npc_world.owner_to_summon.insert(owner_char_id, summon_id);
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: summon_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 500.0,
            max_hp: 500.0,
            mp: 10.0,
            max_mp: 10.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: p_pos.x + 1200.0,
            y: p_pos.y,
            z: p_pos.z,
            move_speed: 100.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();

        let mut out = Vec::new();
        // Negative control 1: servitor 1200u away (> 1000u C4 3D range) absorbs 0 damage.
        let _ = apply_damage_with_stats(&world_data, &store, &mut state, gremlin_id, player_id, 200, 1_000, &mut out);
        assert_eq!(state.hot_world.get_entity(summon_id).unwrap().hp, 500.0);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 800.0);

        // Negative control 2: 2D distance 900u <= 1000u but 3D distance sqrt(900^2 + 500^2) > 1000u absorbs 0.
        let _ = state.hot_world.set_position(summon_id, p_pos.x + 900.0, p_pos.y, p_pos.z + 500.0);
        let _ = apply_damage_with_stats(&world_data, &store, &mut state, gremlin_id, player_id, 200, 1_050, &mut out);
        assert_eq!(state.hot_world.get_entity(summon_id).unwrap().hp, 500.0);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 600.0);

        // Negative control 3: self-damage (attacker_id == player_id) redirects 0 even within range.
        let _ = state.hot_world.set_position(summon_id, p_pos.x + 500.0, p_pos.y, p_pos.z);
        let _ = apply_damage_with_stats(&world_data, &store, &mut state, player_id, player_id, 100, 1_075, &mut out);
        assert_eq!(state.hot_world.get_entity(summon_id).unwrap().hp, 500.0);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 500.0);

        // Positive control: servitor 500u away with BOTH 1262 in session.effects AND trans_dam_pct=50.0
        // redirects EXACTLY 50% (100 of 200) in a single pass — never 75% (150).
        let _ = apply_damage_with_stats(&world_data, &store, &mut state, gremlin_id, player_id, 200, 1_100, &mut out);
        assert_eq!(state.hot_world.get_entity(summon_id).unwrap().hp, 400.0);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 400.0);
    }

    #[test]
    fn confused_npc_retargets_nearby_npc_and_engages_without_stale_snapshot() {
        let (world_data, store, mut state, player_id, npc_a, _helper_id) = test_world_state(5_000.0);
        let now_ms = state.wall_clock.now_ms() + 100;
        let base_tmpl = Arc::clone(&state.npc_world.npcs[&npc_a].template);
        let a_snap = state.hot_world.get_entity(npc_a).unwrap();
        // Isolate npc_a so only our spawned npc_b is a valid living attackable neighbor.
        for (&oid, n) in state.npc_world.npcs.iter_mut() {
            if oid != npc_a {
                n.dead = true;
            }
        }
        let npc_b = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: npc_b,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 5_000.0,
            max_hp: 5_000.0,
            mp: 0.0,
            max_mp: 0.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: a_snap.x + 25.0,
            y: a_snap.y,
            z: a_snap.z,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.npc_world.npcs.insert(
            npc_b,
            super::npc_world::NpcInstance {
                id: npc_b,
                template: Arc::clone(&base_tmpl),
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
        state.aoi_grid.upsert(npc_b, f64::from(a_snap.x + 25.0), f64::from(a_snap.y));
        // Apply confusion debuff to npc_a while it is targeting player_id.
        let mut out = Vec::new();
        enter_npc_combat(&mut state, npc_a, player_id, now_ms, &mut out);
        state.npc_world.npc_effects.entry(npc_a).or_default().push(
            super::effects::ActiveEffect {
                key: "confusion".to_string(),
                id: 1105,
                level: 1,
                name: "Madness".to_string(),
                kind: l2_hot_combat_core::effects::EffectKind::Debuff,
                category: "confusion".to_string(),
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
                source_id: player_id,
                source_playable: false,
                expires_at_ms: Some(now_ms + 30_000),
                sequence: 1,
            },
        );
        out.clear();
        assert!(tick_single_npc_combat(&world_data, &store, &mut state, npc_a, now_ms + 2_000, &mut out));
        assert_eq!(
            state.npc_world.npcs[&npc_a].combat.unwrap().target_id,
            npc_b,
            "confused NPC must switch from player to nearby NPC"
        );
        assert!(out.is_empty(), "switch tick must return immediately without attacking using stale player snapshot");
        // Next tick resolves npc_b directly and emits Attack (0x05) targeting npc_b.
        out.clear();
        assert!(tick_single_npc_combat(&world_data, &store, &mut state, npc_a, now_ms + 2_100, &mut out));
        let attacked_b = out.iter().any(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return false; };
            frame.len() >= 11 && frame[2] == 0x05
                && i32::from_le_bytes([frame[3], frame[4], frame[5], frame[6]]) == npc_a as i32
                && i32::from_le_bytes([frame[7], frame[8], frame[9], frame[10]]) == npc_b as i32
        });
        assert!(attacked_b, "confused NPC must attack retargeted NPC on following tick");

        // Negative control: when no other living NPC is within 600, disengage cleanly.
        state.npc_world.npcs.get_mut(&npc_b).unwrap().dead = true;
        if let Some(c) = state.npc_world.npcs.get_mut(&npc_a).unwrap().combat.as_mut() {
            c.target_id = player_id;
            c.pending_hit = None;
        }
        out.clear();
        assert!(!tick_single_npc_combat(&world_data, &store, &mut state, npc_a, now_ms + 2_500, &mut out));
        assert!(state.npc_world.npcs[&npc_a].combat.is_none());
    }

    #[test]
    fn player_attack_checks_geodata_los_and_applies_raid_curse_4515() {
        let (world_data, store, mut state, player_id, npc_id, _) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let (idx, bytes) =
            super::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
        let now_ms = state.wall_clock.now_ms();

        // 1. Blocked LOS across wall rejects attack with SysMsg 181 + ActionFailed (0x25), no Attack (0x05).
        state.hot_world.set_position(player_id, 100.0, 100.0, -200.0);
        state.hot_world.set_position(npc_id, 500.0, 100.0, -200.0);
        let mut out_blocked = Vec::new();
        start_player_melee_swing(
            &world_data, &store, &mut state, 1, player_id, npc_id, now_ms, &mut out_blocked,
        );
        let ops_blocked = out_blocked
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            ops_blocked.contains(&0x64) && ops_blocked.contains(&0x25) && !ops_blocked.contains(&0x05),
            "LOS-blocked attack must emit SysMsg 181 + ActionFailed and no Attack, got {ops_blocked:?}"
        );
        let saw_181 = out_blocked.iter().any(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return false };
            l2_c4_protocol::unframe_body(frame).ok().is_some_and(|b| {
                b.len() >= 5 && b[0] == 0x64 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 181
            })
        });
        assert!(saw_181, "LOS-blocked attack must emit SystemMessage 181");

        // Positive control: clear LOS on y=400 emits Attack (0x05).
        state.hot_world.set_position(player_id, 100.0, 400.0, -200.0);
        state.hot_world.set_position(npc_id, 500.0, 400.0, -200.0);
        let mut out_clear = Vec::new();
        start_player_melee_swing(
            &world_data, &store, &mut state, 1, player_id, npc_id, now_ms + 1000, &mut out_clear,
        );
        let saw_atk = out_clear.iter().any(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return false };
            l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x05)
        });
        assert!(saw_atk, "clear-LOS attack must emit Attack (0x05)");

        // 2. Raid boss curse 4515: == +8 level gap succeeds; +9 applies 4515 Petrification and blocks Attack.
        let mut tmpl = (*state.npc_world.npcs.get(&npc_id).unwrap().template).clone();
        tmpl.raid_boss = true;
        tmpl.level = 25;
        state.npc_world.npcs.get_mut(&npc_id).unwrap().template = Arc::new(tmpl);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 33; // +8
        let mut out_eq8 = Vec::new();
        start_player_melee_swing(
            &world_data, &store, &mut state, 1, player_id, npc_id, now_ms + 2000, &mut out_eq8,
        );
        assert!(
            !state
                .sessions
                .get(&1)
                .unwrap()
                .effects
                .iter()
                .any(|e| e.id == super::effects::RAID_PETRIFICATION_SKILL_ID),
            "level gap == 8 must not apply 4515"
        );
        assert!(
            out_eq8.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x05)
            }),
            "level gap == 8 must emit Attack (0x05)"
        );

        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 34; // +9
        let mut out_gt8 = Vec::new();
        start_player_melee_swing(
            &world_data, &store, &mut state, 1, player_id, npc_id, now_ms + 3000, &mut out_gt8,
        );
        assert!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .effects
                .iter()
                .any(|e| e.id == super::effects::RAID_PETRIFICATION_SKILL_ID),
            "level gap > 8 must apply 4515 Petrification"
        );
        assert!(
            !out_gt8.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x05)
            }),
            "cursed attack must not emit Attack (0x05)"
        );

        // 3. Auto-approach across geodata wall clamps before x=256 instead of MoveToPawn through wall.
        state.sessions.get_mut(&1).unwrap().effects.clear();
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 25;
        state.hot_world.set_position(player_id, 100.0, 100.0, -200.0);
        state.hot_world.set_position(npc_id, 500.0, 100.0, -200.0);
        let mut out_appr = Vec::new();
        begin_player_approach(
            &mut state, 1, player_id, npc_id, 40.0, false, false, now_ms + 4000, &mut out_appr,
        );
        let appr_snap = state.hot_world.get_entity(player_id).unwrap();
        let dx_i = f64_to_i32(f64::from(appr_snap.dest_x));
        let dy_i = f64_to_i32(f64::from(appr_snap.dest_y));
        let dz_i = f64_to_i32(f64::from(appr_snap.dest_z));
        let inside_wall_block = (256..384).contains(&dx_i) && (0..128).contains(&dy_i);
        assert!(
            !inside_wall_block
                && (dx_i < 256 || dy_i < 0 || dy_i >= 128)
                && state.geodata.can_walk_straight((100, 100, -200), (dx_i, dy_i, dz_i)),
            "begin_player_approach must route cleanly outside wall block (256..384, 0..128), got ({dx_i}, {dy_i}, {dz_i})"
        );
        assert!(
            !out_appr.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x60)
            }),
            "wall-clamped approach must not emit MoveToPawn (0x60) through wall"
        );
    }

    #[test]
    fn player_approach_routes_around_obstacle_and_rejects_sealed_wall() {
        let (_world_data, _store, mut state, player_id, npc_id, _) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let now_ms = state.wall_clock.now_ms();

        // Build a synthetic region with a raised central plinth blocking straight walk
        // (mirroring Talking Island Starter Hall) plus a sealed wall box negative control.
        let blocks = 256 * 256;
        let mut index = vec![0i32; blocks];
        let fz = (-3104i16).to_le_bytes();
        let pz = (-3072i16).to_le_bytes();
        let rz = (-2544i16).to_le_bytes();
        let _ = (pz, rz);
        // Build properly encoded multilayer block (type 2, 64 cells, each 2 layers).
        let mut multi = vec![0u8, fz[0], fz[1]];
        let plinth_off = multi.len() as i32;
        multi.push(2u8);
        // Encoded L2J cell: ((z * 2) & 0xFFF0) | nswe
        let enc_cell = |z: i16, nswe: u8| -> [u8; 2] {
            let v = (((z << 1) as u16) & 0xFFF0) | u16::from(nswe);
            v.to_le_bytes()
        };
        for _ in 0..64 {
            multi.push(2u8);
            multi.extend_from_slice(&enc_cell(-3072, 0));
            multi.extend_from_slice(&enc_cell(-2544, 15));
        }
        let sealed_off = multi.len() as i32;
        multi.push(1u8);
        for _ in 0..64 {
            multi.extend_from_slice(&enc_cell(-3104, 0));
        }
        // Put plinth block at (256..383, 128..255) in region (20, 18).
        index[((256 >> 7) << 8) + (128 >> 7)] = plinth_off;
        // Surround (1024..1151, 1024..1151) with sealed nswe=0 ring on all 8 neighbor blocks.
        for bx in 7usize..=9 {
            for by in 7usize..=9 {
                if bx == 8 && by == 8 {
                    continue;
                }
                index[(bx << 8) + by] = sealed_off;
            }
        }
        state.geodata.register_test_region(20, 18, index, multi).unwrap();

        // 1. Positive control: target behind raised multi-layer plinth routes around via
        //    MoveToLocation (0x01), never MoveToPawn (0x60) and never SysMsg 181 / ActionFailed.
        state.hot_world.set_position(player_id, 192.0, 192.0, -3104.0);
        state.hot_world.set_position(npc_id, 448.0, 192.0, -3104.0);
        let mut out_plinth = Vec::new();
        begin_player_approach(
            &mut state, 1, player_id, npc_id, 40.0, false, false, now_ms, &mut out_plinth,
        );
        let ops_plinth: Vec<u8> = out_plinth
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            })
            .collect();
        assert!(
            ops_plinth.contains(&0x01)
                && !ops_plinth.contains(&0x60)
                && !ops_plinth.contains(&0x64)
                && !ops_plinth.contains(&0x25),
            "plinth detour must emit MoveToLocation (0x01) without MoveToPawn/181/ActionFailed, got {ops_plinth:?}"
        );
        assert!(
            state.sessions.get(&1).unwrap().player_approach.is_some(),
            "plinth detour must keep player_approach active"
        );
        let snap1 = state.hot_world.get_entity(player_id).unwrap();
        let d1x = f64_to_i32(f64::from(snap1.dest_x));
        let d1y = f64_to_i32(f64::from(snap1.dest_y));
        let d1z = f64_to_i32(f64::from(snap1.dest_z));
        assert!(
            !(256..384).contains(&d1x) || !(128..256).contains(&d1y),
            "detour waypoint must lie outside plinth bounds (256..384, 128..256), got ({d1x}, {d1y})"
        );
        assert!(
            d1y < 128 || d1y >= 256,
            "detour waypoint must step off the blocked row around the plinth, got ({d1x}, {d1y})"
        );
        assert!(
            state.geodata.can_walk_straight((192, 192, -3104), (d1x, d1y, d1z)),
            "detour leg must be walk_straight-clear from start, got ({d1x}, {d1y}, {d1z})"
        );

        // 2. Active-leg throttle: repath_tick while moving keeps current leg without spamming.
        let mut out_keep = Vec::new();
        begin_player_approach(
            &mut state,
            1,
            player_id,
            npc_id,
            40.0,
            false,
            true,
            now_ms + 300,
            &mut out_keep,
        );
        assert!(out_keep.is_empty(), "keep_current_leg must not re-emit packets mid-leg");
        assert_eq!(
            state.sessions.get(&1).unwrap().player_approach.unwrap().next_repath_ms,
            now_ms + 300 + APPROACH_REPATH_INTERVAL_MS
        );

        // 3. Negative control: target inside sealed nswe=0 room right past wall stops immediately
        //    with SysMsg 181 + ActionFailed and no MoveToPawn/MoveToLocation.
        state.hot_world.set_position(player_id, 888.0, 1088.0, -3104.0);
        state.hot_world.set_position(npc_id, 1088.0, 1088.0, -3104.0);
        let mut out_sealed = Vec::new();
        begin_player_approach(
            &mut state, 1, player_id, npc_id, 40.0, false, false, now_ms + 1000, &mut out_sealed,
        );
        let ops_sealed: Vec<u8> = out_sealed
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            })
            .collect();
        assert!(
            ops_sealed.contains(&0x64)
                && ops_sealed.contains(&0x25)
                && !ops_sealed.contains(&0x60)
                && !ops_sealed.contains(&0x01),
            "sealed-room negative control must emit SysMsg 181 + ActionFailed without moving, got {ops_sealed:?}"
        );
        assert!(
            state.sessions.get(&1).unwrap().player_approach.is_none(),
            "sealed-room rejection must clear player_approach"
        );
    }

    #[test]
    fn talking_island_real_geodata_gremlin_approach_and_melee_los() {
        let geodata_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/Geodata");
        if !geodata_dir.join("17_25.l2j").is_file() {
            return;
        }
        let (world_data, store, mut state, player_id, npc_id, _) =
            test_world_state_seeded(100.0, 1, 0, 0, 1);
        state.geodata = super::geodata::NativeGeodata::new(geodata_dir);
        let now_ms = state.wall_clock.now_ms();
        let hunt = (-71338, 258271, -3104);
        assert!(state.geodata.has_region_for(hunt.0, hunt.1));
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.radius = 9.0;
            a.run_speed = 120;
            a.combat.attack_range = 40.0;
        }
        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.radius = 10.0;
            t.atk_radius = 40;
            n.template = Arc::new(t);
        }

        // Exact gludio32_qm1725_00 spawn polygon around Talking Island HUNT_SPOT.
        let poly: [(i32, i32); 4] = [
            (-71944, 258332),
            (-71316, 257772),
            (-70728, 258468),
            (-71364, 259000),
        ];
        let in_poly = |x: i32, y: i32| -> bool {
            let mut inside = false;
            let mut j = poly.len() - 1;
            for i in 0..poly.len() {
                let (xi, yi) = (f64::from(poly[i].0), f64::from(poly[i].1));
                let (xj, yj) = (f64::from(poly[j].0), f64::from(poly[j].1));
                let (xf, yf) = (f64::from(x), f64::from(y));
                if ((yi > yf) != (yj > yf)) && (xf < (xj - xi) * (yf - yi) / (yj - yi) + xi) {
                    inside = !inside;
                }
                j = i;
            }
            inside
        };

        let mut straight_blocked = 0usize;
        let mut reachable = 0usize;
        let mut failures = Vec::new();
        for x in (-71944..=-70728).step_by(32) {
            for y in (257772..=259000).step_by(32) {
                if !in_poly(x, y) {
                    continue;
                }
                if (f64::from(x - hunt.0)).hypot(f64::from(y - hunt.1)) > 700.0 {
                    continue;
                }
                let Some(gz) = state.geodata.floor_z(x, y, -2948) else {
                    continue;
                };
                if !(-3148..=-2948).contains(&gz) {
                    continue;
                }
                if !state.geodata.is_walkable_stand_point(x, y, gz) {
                    continue;
                }
                let has_path = state
                    .geodata
                    .find_path_with_goal(hunt, (x, y, gz), 48.0, 64.0)
                    .is_some();
                if !has_path {
                    continue;
                }
                reachable += 1;
                if !state.geodata.can_walk_straight(hunt, (x, y, gz)) {
                    straight_blocked += 1;
                }
                // Simulate player starting at HUNT_SPOT and attacking the Gremlin via
                // begin_player_approach + movement stepping until within melee range,
                // then start_player_melee_swing.
                let _ = state.hot_world.set_position(player_id, hunt.0 as f32, hunt.1 as f32, hunt.2 as f32);
                let _ = state.hot_world.stop_movement(player_id);
                let _ = state.hot_world.set_position(npc_id, x as f32, y as f32, gz as f32);
                if let Some(s) = state.sessions.get_mut(&1) {
                    s.player_approach = None;
                    s.combat.swing_end_ms = 0;
                    s.combat.pending_hit = None;
                }
                let mut cur_t = now_ms;
                let mut out = Vec::new();
                if is_within_range(f64::from(hunt.0), f64::from(hunt.1), 9.0, f64::from(x), f64::from(y), 10.0, 40.0) {
                    start_player_melee_swing(&world_data, &store, &mut state, 1, player_id, npc_id, cur_t, &mut out);
                } else {
                    begin_player_approach(&mut state, 1, player_id, npc_id, 40.0, false, false, cur_t, &mut out);
                    for _ in 0..80 {
                        let ps = state.hot_world.get_entity(player_id).unwrap();
                        if is_within_range(f64::from(ps.x), f64::from(ps.y), 9.0, f64::from(x), f64::from(y), 10.0, 40.0)
                            && state.geodata.has_line_of_sight(
                                (f64_to_i32(f64::from(ps.x)), f64_to_i32(f64::from(ps.y)), f64_to_i32(f64::from(ps.z))),
                                (x, y, gz),
                            )
                        {
                            let _ = state.hot_world.stop_movement(player_id);
                            out.clear();
                            start_player_melee_swing(&world_data, &store, &mut state, 1, player_id, npc_id, cur_t, &mut out);
                            break;
                        }
                        if state.sessions.get(&1).unwrap().player_approach.is_none() {
                            break;
                        }
                        // Advance player linearly toward hot_world destination (200ms step at 120u/s = 24u).
                        let dx = f64::from(ps.dest_x) - f64::from(ps.x);
                        let dy = f64::from(ps.dest_y) - f64::from(ps.y);
                        let dz = f64::from(ps.dest_z) - f64::from(ps.z);
                        let d = dx.hypot(dy);
                        if d <= 24.0 {
                            let _ = state.hot_world.set_position(player_id, ps.dest_x, ps.dest_y, ps.dest_z);
                            let _ = state.hot_world.stop_movement(player_id);
                        } else {
                            let r = 24.0 / d;
                            let _ = state.hot_world.set_position(
                                player_id,
                                (f64::from(ps.x) + dx * r) as f32,
                                (f64::from(ps.y) + dy * r) as f32,
                                (f64::from(ps.z) + dz * r) as f32,
                            );
                        }
                        cur_t += 300;
                        let mut step_out = Vec::new();
                        begin_player_approach(&mut state, 1, player_id, npc_id, 40.0, false, true, cur_t, &mut step_out);
                    }
                }
                let saw_attack = out.iter().any(|cmd| {
                    let OutboundCmd::Send(_, frame) = cmd else { return false };
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x05)
                });
                if !saw_attack {
                    let ps = state.hot_world.get_entity(player_id).unwrap();
                    failures.push((x, y, gz, f64_to_i32(f64::from(ps.x)), f64_to_i32(f64::from(ps.y)), f64_to_i32(f64::from(ps.z))));
                }
            }
        }
        assert!(reachable > 500 && straight_blocked > 150, "expected real blocked Talking Island cells, got reachable={reachable} straight_blocked={straight_blocked}");
        assert!(
            failures.is_empty(),
            "failed to approach/swing at {}/{reachable} reachable Gremlin cells (straight_blocked={straight_blocked}): {:?}",
            failures.len(),
            &failures[..failures.len().min(10)]
        );

        // Negative control on real 17_25.l2j: (-71208, 258732, -3016) sits atop a +88u rock
        // surrounded by inward-blocking nswe bits (b/7/e/d); standing below it at -3104 must
        // refuse the melee swing with SysMsg 181 + ActionFailed rather than bypassing LOS.
        let _ = state.hot_world.set_position(player_id, -71213.0, 258683.0, -3104.0);
        let _ = state.hot_world.stop_movement(player_id);
        let _ = state.hot_world.set_position(npc_id, -71208.0, 258732.0, -3016.0);
        let mut rock_out = Vec::new();
        begin_player_approach(&mut state, 1, player_id, npc_id, 40.0, false, false, now_ms + 5000, &mut rock_out);
        let rock_ops: Vec<u8> = rock_out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            })
            .collect();
        assert!(
            rock_ops.contains(&0x64) && rock_ops.contains(&0x25) && !rock_ops.contains(&0x60),
            "unreachable +88u rock top must reject with SysMsg 181 + ActionFailed, got {rock_ops:?}"
        );
    }

    #[test]
    fn player_approach_prevents_los_livelock_allows_elevated_bow_and_exempts_siege_doors() {
        let (world_data, store, mut state, player_id, npc_id, _) =
            test_world_state_seeded(100.0, 1, 0, 0, 78);
        let now_ms = state.wall_clock.now_ms();
        let ops_of = |cmds: &[OutboundCmd]| -> Vec<u8> {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(_, frame) => {
                        l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied())
                    }
                    _ => None,
                })
                .collect()
        };

        let blocks = 256 * 256;
        let mut index = vec![0i32; blocks];
        let enc_cell = |z: i16, nswe: u8| -> [u8; 2] {
            let v = (((z << 1) as u16) & 0xFFF0) | u16::from(nswe);
            v.to_le_bytes()
        };
        let fz = (-200i16).to_le_bytes();
        let mut bytes = vec![0u8, fz[0], fz[1]];
        // Wall block (height +200, nswe=0)
        let wall_off = bytes.len() as i32;
        bytes.push(1u8);
        for _ in 0..64 {
            bytes.extend_from_slice(&enc_cell(200, 0));
        }
        // Unreachable elevated clear-LOS plateau (height -20, i.e., +180u above -200 floor;
        // nswe=0 blocks walking onto it, while a distant bow shot from the floor has clear LOS
        // along the interpolated ray).
        let battlement_off = bytes.len() as i32;
        bytes.push(1u8);
        for _ in 0..64 {
            bytes.extend_from_slice(&enc_cell(-20, 0));
        }
        // Single flat non-sealed pillar block at (1024..1151, 1024..1151) for detour-from-range check.
        index[((1024 >> 7) << 8) + (1024 >> 7)] = wall_off;
        // Sealed room enclosing (2048..2175, 2048..2175) on all 8 neighbor blocks.
        for bx in 15usize..=17 {
            for by in 15usize..=17 {
                if bx == 16 && by == 16 {
                    continue;
                }
                index[(bx << 8) + by] = wall_off;
            }
        }
        // Elevated battlement block at (3072..3199, 2048..2175) with open floor west of it.
        index[((3072 >> 7) << 8) + (2048 >> 7)] = battlement_off;
        state.geodata.register_test_region(20, 18, index, bytes).unwrap();
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.radius = 9.0;
            a.run_speed = 120;
            a.combat.attack_range = 500.0;
        }
        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.radius = 10.0;
            t.atk_radius = 40;
            n.template = Arc::new(t);
        }

        // 1. Finding 1A (sealed wall, bow player 600u away, stop is 91u ahead on open floor):
        //    must NOT emit MoveToPawn (0x60) or walk into wall; must cancel with SysMsg 181 + ActionFailed.
        let _ = state.hot_world.set_position(player_id, 1512.0, 2112.0, -200.0);
        let _ = state.hot_world.stop_movement(player_id);
        let _ = state.hot_world.set_position(npc_id, 2112.0, 2112.0, -200.0);
        assert!(state.geodata.can_walk_straight((1512, 2112, -200), (1603, 2112, -200)));
        assert!(!state.geodata.has_line_of_sight((1603, 2112, -200), (2112, 2112, -200)));
        let mut out_sealed_bow = Vec::new();
        begin_player_approach(
            &mut state, 1, player_id, npc_id, 500.0, false, false, now_ms, &mut out_sealed_bow,
        );
        let ops_sealed_bow = ops_of(&out_sealed_bow);
        assert!(
            ops_sealed_bow.contains(&0x64)
                && ops_sealed_bow.contains(&0x25)
                && !ops_sealed_bow.contains(&0x60)
                && !ops_sealed_bow.contains(&0x01),
            "sealed-wall bow approach must reject with SysMsg 181 + ActionFailed without MoveToPawn/move, got {ops_sealed_bow:?}"
        );
        assert!(state.sessions.get(&1).unwrap().player_approach.is_none());

        // 2. Finding 1B (non-sealed pillar, bow player already within eff_range=519 at dist=500 with blocked LOS):
        //    tick_player_combat must NOT livelock broadcasting MoveToPawn (0x60); it must route around via MoveToLocation (0x01).
        let _ = state.hot_world.set_position(player_id, 800.0, 1088.0, -200.0);
        let _ = state.hot_world.stop_movement(player_id);
        let _ = state.hot_world.set_position(npc_id, 1300.0, 1088.0, -200.0);
        assert!(!state.geodata.has_line_of_sight((800, 1088, -200), (1300, 1088, -200)));
        if let Some(s) = state.sessions.get_mut(&1) {
            s.player_approach = Some(PlayerApproachState {
                target_id: npc_id,
                attack_range: 500.0,
                talk: false,
                next_repath_ms: now_ms,
            });
        }
        let mut out_pillar_tick = Vec::new();
        tick_player_combat(&world_data, &store, &mut state, 1, now_ms + 100, &mut out_pillar_tick);
        let ops_pillar = ops_of(&out_pillar_tick);
        assert!(
            ops_pillar.contains(&0x01) && !ops_pillar.contains(&0x60),
            "in-range LOS-blocked tick must detour with MoveToLocation (0x01) instead of livelocking MoveToPawn (0x60), got {ops_pillar:?}"
        );
        let ps_pillar = state.hot_world.get_entity(player_id).unwrap();
        assert!(
            ps_pillar.dest_y < 1024.0 || ps_pillar.dest_y >= 1152.0,
            "detour around pillar (y=1024..1152) must step off the blocked row, got ({}, {})",
            ps_pillar.dest_x,
            ps_pillar.dest_y
        );

        // 3. Finding 2 (positive control: elevated clear-LOS defender 522u away on unreachable +180u battlement):
        //    bow player standing 13u outside move_radius=509 must step forward via MoveToPawn (0x60), NOT SysMsg 181.
        let _ = state.hot_world.set_position(player_id, 2614.0, 2112.0, -200.0);
        let _ = state.hot_world.stop_movement(player_id);
        let _ = state.hot_world.set_position(npc_id, 3136.0, 2112.0, -20.0);
        assert!(
            state.geodata.has_line_of_sight((2627, 2112, -200), (3136, 2112, -20)),
            "fixture must have clear LOS up to elevated battlement"
        );
        assert!(
            state.geodata.find_path_with_goal((2614, 2112, -200), (3136, 2112, -20), 48.0, 64.0).is_none(),
            "battlement fixture must be unreachable on foot"
        );
        let mut out_elev = Vec::new();
        begin_player_approach(
            &mut state, 1, player_id, npc_id, 500.0, false, false, now_ms + 500, &mut out_elev,
        );
        let ops_elev = ops_of(&out_elev);
        assert!(
            ops_elev.contains(&0x60) && !ops_elev.contains(&0x64) && !ops_elev.contains(&0x25),
            "elevated clear-LOS bow step-forward must emit MoveToPawn (0x60) without SysMsg 181/ActionFailed, got {ops_elev:?}"
        );
        assert!(state.sessions.get(&1).unwrap().player_approach.is_some());

        // 1b. Thin sealed-wall polearm/melee just outside move_radius: must NOT livelock MoveToPawn (0x60).
        let _ = state.hot_world.set_position(player_id, 1900.0, 2112.0, -200.0);
        let _ = state.hot_world.stop_movement(player_id);
        let _ = state.hot_world.set_position(npc_id, 2112.0, 2112.0, -200.0);
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.combat.attack_range = 80.0;
        }
        let mut out_pole = Vec::new();
        begin_player_approach(
            &mut state, 1, player_id, npc_id, 80.0, false, true, now_ms + 700, &mut out_pole,
        );
        let ops_pole = ops_of(&out_pole);
        assert!(
            ops_pole.contains(&0x64) && ops_pole.contains(&0x25) && !ops_pole.contains(&0x60),
            "sealed-wall polearm approach must emit SysMsg 181 + ActionFailed without MoveToPawn (0x60), got {ops_pole:?}"
        );
        assert!(state.sessions.get(&1).unwrap().player_approach.is_none());

        // 4. Finding 1C: siege doors anchored on closed geodata cells are exempt from approach LOS
        //    (matching start_player_melee_swing), so tick_player_combat finishes arrival cleanly
        //    instead of livelocking MoveToPawn (0x60).
        // A registered attacker must actually stand in Gludio. Mirror the
        // closed-cell fixture at the real gate, in region (19, 21).
        let door_id = 19_210_001u32;
        let gate = (-18_416, 113_065, -2_787);
        let player = (gate.0, gate.1 - 88, gate.2);
        let mut gate_index = vec![0i32; blocks];
        let bx = ((gate.0 + 32_768) >> 7) as usize;
        let by = ((gate.1 - 98_304) >> 7) as usize;
        let z = (gate.2 as i16).to_le_bytes();
        let mut floor = vec![0u8, z[0], z[1]];
        gate_index[(bx << 8) + by] = floor.len() as i32;
        floor.push(1);
        for _ in 0..64 {
            floor.extend_from_slice(&enc_cell(gate.2 as i16 + 400, 0));
        }
        state.geodata.register_test_region(19, 21, gate_index, floor).unwrap();
        state.npc_world.siege_runtime.doors.insert(
            door_id,
            super::siege::CastleDoorState {
                object_id: door_id,
                castle_id: 1,
                door_id: 19_210_001,
                group: "outer",
                x: f64::from(gate.0),
                y: f64::from(gate.1),
                z: f64::from(gate.2),
                hp: 10_000,
                max_hp: 10_000,
                open: false,
                default_open: false,
                invulnerable: false,
                p_def: 500,
            },
        );
        assert!(!approach_needs_los(&state, player_id, door_id, false));
        assert!(approach_needs_los(&state, player_id, npc_id, false));
        assert!(!approach_needs_los(&state, player_id, player_id, false));
        assert!(!approach_needs_los(&state, player_id, npc_id, true));
        // Activate castle 1 siege with the player clan registered as an attacker so
        // door_attack_target_for_actor reports attackable=true and tick_player_combat
        // must actually pass !approach_needs_los(...) and invoke start_player_melee_swing.
        let attacker_clan_id = 777i64;
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.clan_id = attacker_clan_id;
        }
        if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == 1) {
            castle.active = true;
            castle.owner_clan_id = None;
            castle.attacker_clan_id = Some(attacker_clan_id);
            castle.registrations = vec![(attacker_clan_id, "attacker".to_string())];
        } else {
            state.sim.sieges.push(super::siege::CastleState {
                id: 1,
                name: "Gludio".to_string(),
                starts_at: 0,
                ends_at: i64::MAX / 2,
                active: true,
                owner_clan_id: None,
                attacker_clan_id: Some(attacker_clan_id),
                tax_percent: 0,
                treasury: 0,
                registrations: vec![(attacker_clan_id, "attacker".to_string())],
                score: 0.0,
                herald_x: 0,
                herald_y: 0,
                herald_z: 0,
                interval_ms: 0,
                lead_ms: 0,
                duration_ms: 0,
                route: None,
                route_requested: false,
            });
        }
        assert!(
            matches!(
                super::siege::door_attack_target_for_actor(
                    &state,
                    door_id,
                    attacker_clan_id,
                    Some((1000.0, 1088.0, -200.0)),
                ),
                Some((false, false, ..))
            ),
            "registration alone must not authorize a remote attack"
        );
        assert!(
            matches!(
                super::siege::door_attack_target_for_actor(
                    &state,
                    door_id,
                    attacker_clan_id,
                    Some((f64::from(player.0), f64::from(player.1), f64::from(player.2))),
                ),
                Some((true, false, ..))
            ),
            "castle 1 siege door must be attackable and alive for registered attacker clan"
        );
        assert!(!state.geodata.has_line_of_sight(player, gate));
        let _ = state.hot_world.set_position(
            player_id, player.0 as f32, player.1 as f32, player.2 as f32,
        );
        let _ = state.hot_world.stop_movement(player_id);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.combat.pending_hit = None;
            s.combat.swing_end_ms = 0;
            s.player_approach = Some(PlayerApproachState {
                target_id: door_id,
                attack_range: 80.0,
                talk: false,
                next_repath_ms: now_ms,
            });
        }
        let mut out_door = Vec::new();
        tick_player_combat(&world_data, &store, &mut state, 1, now_ms + 900, &mut out_door);
        let ops_door = ops_of(&out_door);
        let s_after_door = state.sessions.get(&1).unwrap();
        assert!(
            s_after_door.player_approach.is_none()
                && ops_door.contains(&0x05)
                && s_after_door.combat.pending_hit.is_some()
                && !ops_door.contains(&0x60)
                && !ops_door.contains(&0x64),
            "siege-door arrival must emit Attack (0x05) and schedule pending_hit without MoveToPawn/SysMsg 181, got ops={ops_door:?} pending_hit={:?}",
            s_after_door.combat.pending_hit
        );
    }

    #[test]
    fn regular_raid_boss_leash_excludes_grand_boss_preserves_spawn_hp_and_clears_effects() {
        let (wd, store, mut st, player_id, npc_id, _helper) = test_world_state(1000.0);
        let (hx, hy, hz) = (1000, 1000, 0);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.self_id = 10375;
            t.raid_boss = true;
            t.atk_radius = 40;
            n.template = Arc::new(t);
            n.home_x = hx;
            n.home_y = hy;
            n.home_z = hz;
        }
        let _ = st.hot_world.set_position(npc_id, hx as f32, hy as f32, hz as f32);
        let _ = st.hot_world.set_vitals(npc_id, 500.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        st.npc_world.npc_effects.entry(npc_id).or_default().push(super::effects::ActiveEffect {
            key: "poison".to_string(),
            id: 4036,
            level: 1,
            name: "Poison".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "poison".to_string(),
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
            source_id: player_id,
            source_playable: false,
            expires_at_ms: Some(10_000_000),
            sequence: 1,
        });
        let mut out = Vec::new();
        // Ending combat damaged right at spawn (away <= 50) MUST preserve HP (no instant full heal).
        end_npc_fight(&mut st, npc_id, &mut out);
        assert_eq!(st.hot_world.get_entity(npc_id).unwrap().hp, 500.0);

        // Exact 1500.0 boundary stays engaged while target is 40u away; 1500.1 resets home & clears npc_effects.
        let now = 100_000;
        let _ = st.hot_world.set_position(npc_id, (hx + 1500) as f32, hy as f32, hz as f32);
        let _ = st.hot_world.set_position(player_id, (hx + 1540) as f32, hy as f32, hz as f32);
        enter_npc_combat_impl(&mut st, npc_id, player_id, now, &mut out, true, false);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = n.combat.as_mut() {
                c.combat_start_at_ms = 0;
                c.swing_end_ms = now + 5000;
            }
        }
        assert!(tick_single_npc_combat(&wd, &store, &mut st, npc_id, now + 10, &mut out));
        let _ = st.hot_world.set_position(npc_id, (hx + 1501) as f32, hy as f32, hz as f32);
        assert!(!tick_single_npc_combat(&wd, &store, &mut st, npc_id, now + 20, &mut out));
        let snap = st.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(snap.hp, 1000.0);
        assert_eq!(snap.x.round() as i32, hx);
        assert!(!st.npc_world.npc_effects.contains_key(&npc_id), "leash reset must clear npc_effects");

        // Grand Boss (Queen Ant 12001) with raid_boss=true is excluded from the 1500u leash reset.
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.self_id = 12001;
            t.raid_boss = true;
            n.template = Arc::new(t);
        }
        let _ = st.hot_world.set_position(npc_id, (hx + 2000) as f32, hy as f32, hz as f32);
        let _ = st.hot_world.set_position(player_id, (hx + 2040) as f32, hy as f32, hz as f32);
        let _ = st.hot_world.set_vitals(npc_id, 400.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        enter_npc_combat_impl(&mut st, npc_id, player_id, now + 100, &mut out, true, false);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = n.combat.as_mut() {
                c.combat_start_at_ms = 0;
                c.swing_end_ms = now + 5000;
            }
        }
        assert!(tick_single_npc_combat(&wd, &store, &mut st, npc_id, now + 110, &mut out));
        assert_eq!(st.hot_world.get_entity(npc_id).unwrap().hp, 400.0);
    }

    #[test]
    fn regular_raid_boss_end_fight_preserves_state_and_walks_home_within_leash() {
        let (_wd, _store, mut st, player_id, npc_id, _helper) = test_world_state(1000.0);
        let (hx, hy, hz) = (1000, 1000, 0);
        let set_boss = |st: &mut WorldState, self_id: u32| {
            if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
                let mut t = (*n.template).clone();
                t.self_id = self_id;
                t.kind = "Boss".to_string();
                t.raid_boss = true;
                t.walk_spd = 24;
                n.template = Arc::new(t);
                n.home_x = hx;
                n.home_y = hy;
                n.home_z = hz;
            }
        };
        let seed_engaged = |st: &mut WorldState, x_off: i32| {
            let _ = st.hot_world.stop_movement(npc_id);
            let _ = st.hot_world.set_position(npc_id, (hx + x_off) as f32, hy as f32, hz as f32);
            let _ = st.hot_world.set_vitals(npc_id, 300.0, 1000.0, 50.0, 100.0, 0.0, 0.0);
            st.npc_world.npc_hate.remove(&npc_id);
            st.npc_world.npc_effects.remove(&npc_id);
            st.npc_world.record_npc_hate(npc_id, player_id, 250.0);
            st.npc_world.npc_effects.entry(npc_id).or_default().push(super::effects::ActiveEffect {
                key: "poison".to_string(),
                id: 4036,
                level: 1,
                name: "Poison".to_string(),
                kind: l2_hot_combat_core::EffectKind::Debuff,
                category: "poison".to_string(),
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
                source_id: player_id,
                source_playable: false,
                expires_at_ms: Some(10_000_000),
                sequence: 1,
            });
            let mut tmp = Vec::new();
            enter_npc_combat_impl(st, npc_id, player_id, 100, &mut tmp, true, true);
        };

        set_boss(&mut st, 10375);

        // Solo Fake Death at 200u (51u..=400u): no reset, no teleport, preserves hate/effects/HP.
        seed_engaged(&mut st, 200);
        let mut out = Vec::new();
        assert_eq!(end_npc_fights_targeting(&mut st, player_id, &mut out), 1);
        let ops: Vec<u8> = outgoing_bodies(&out).iter().map(|b| b[0]).collect();
        let snap = st.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(snap.hp, 300.0);
        assert_eq!(snap.x.round() as i32, hx + 200);
        assert_eq!(snap.flags & l2_hot_world_core::FLAG_MOVING, 0);
        assert!(st.npc_world.npc_hate.contains_key(&npc_id), "Fake Death must preserve hate at 200u");
        assert!(st.npc_world.npc_effects.contains_key(&npc_id), "Fake Death must preserve effects at 200u");
        assert!(!ops.contains(&0x28), "must not teleport home at 200u: {ops:?}");

        // Solo Fake Death at 700u (401u..=1500u): preserves hate/effects/HP and walks home (0x01).
        seed_engaged(&mut st, 700);
        out.clear();
        assert_eq!(end_npc_fights_targeting(&mut st, player_id, &mut out), 1);
        let ops: Vec<u8> = outgoing_bodies(&out).iter().map(|b| b[0]).collect();
        let snap = st.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(snap.hp, 300.0);
        assert_ne!(snap.flags & l2_hot_world_core::FLAG_MOVING, 0, "boss at 700u must walk home");
        assert!(st.npc_world.npc_hate.contains_key(&npc_id), "Fake Death must preserve hate at 700u");
        assert!(st.npc_world.npc_effects.contains_key(&npc_id), "Fake Death must preserve effects at 700u");
        assert!(ops.contains(&0x01), "boss at 700u must emit MoveToLocation (0x01): {ops:?}");
        assert!(!ops.contains(&0x28), "must not teleport home at 700u: {ops:?}");

        // Target death / end_npc_fight at exact 1500u boundary: still walks home without resetting.
        seed_engaged(&mut st, 1500);
        out.clear();
        end_npc_fight(&mut st, npc_id, &mut out);
        let ops: Vec<u8> = outgoing_bodies(&out).iter().map(|b| b[0]).collect();
        let snap = st.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(snap.hp, 300.0);
        assert_ne!(snap.flags & l2_hot_world_core::FLAG_MOVING, 0);
        assert!(st.npc_world.npc_hate.contains_key(&npc_id));
        assert!(st.npc_world.npc_effects.contains_key(&npc_id));
        assert!(ops.contains(&0x01) && !ops.contains(&0x28), "1500u must walk home without teleport: {ops:?}");

        // Positive control: end_npc_fight at 1501u (over leash) teleports home, full-heals, clears hate/effects.
        seed_engaged(&mut st, 1501);
        out.clear();
        end_npc_fight(&mut st, npc_id, &mut out);
        let ops: Vec<u8> = outgoing_bodies(&out).iter().map(|b| b[0]).collect();
        let snap = st.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(snap.hp, 1000.0);
        assert_eq!(snap.x.round() as i32, hx);
        assert!(!st.npc_world.npc_hate.contains_key(&npc_id));
        assert!(!st.npc_world.npc_effects.contains_key(&npc_id));
        assert!(ops.contains(&0x28), "1501u must teleport home via 0x28: {ops:?}");

        // Grand Boss (Queen Ant 12001) at 700u is excluded from both regular leash reset and return-home walk.
        set_boss(&mut st, 12001);
        seed_engaged(&mut st, 700);
        out.clear();
        end_npc_fight(&mut st, npc_id, &mut out);
        let ops: Vec<u8> = outgoing_bodies(&out).iter().map(|b| b[0]).collect();
        let snap = st.hot_world.get_entity(npc_id).unwrap();
        assert_eq!(snap.hp, 300.0);
        assert_eq!(snap.flags & l2_hot_world_core::FLAG_MOVING, 0);
        assert!(st.npc_world.npc_hate.contains_key(&npc_id));
        assert!(st.npc_world.npc_effects.contains_key(&npc_id));
        assert!(!ops.contains(&0x01) && !ops.contains(&0x28), "Grand Boss must be excluded: {ops:?}");
    }

    #[test]
    fn fake_death_retargets_other_attacker_without_resetting_raid_boss() {
        let (_wd, _store, mut st, player_id, npc_id, _helper) = test_world_state(1000.0);
        let (hx, hy, hz) = (1000, 1000, 0);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.self_id = 10375;
            t.raid_boss = true;
            n.template = Arc::new(t);
            n.home_x = hx;
            n.home_y = hy;
            n.home_z = hz;
        }
        let p2_id = player_id + 1;
        st.char_to_conn.insert(i64::from(p2_id), 2);
        let mut a2 = st.sessions.get(&1).unwrap().actor.clone().unwrap();
        a2.char_id = i64::from(p2_id);
        let mut s2 = ConnSession::new([0u8; 8]);
        s2.phase = ConnPhase::InWorld;
        s2.actor = Some(a2);
        st.sessions.insert(2, s2);
        let _ = st.hot_world.upsert_entity(EntitySpec {
            entity_id: p2_id,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 500.0,
            max_hp: 500.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: (hx + 50) as f32,
            y: hy as f32,
            z: hz as f32,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let _ = st.hot_world.set_position(npc_id, (hx + 400) as f32, hy as f32, hz as f32);
        let _ = st.hot_world.set_vitals(npc_id, 300.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        let mut out = Vec::new();
        enter_npc_combat_impl(&mut st, npc_id, player_id, 100, &mut out, true, false);
        st.npc_world.record_npc_hate(npc_id, player_id, 500.0);
        st.npc_world.record_npc_hate(npc_id, p2_id, 100.0);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = n.combat.as_mut() {
                c.unreachable_since_ms = Some(50);
            }
        }
        assert_eq!(end_npc_fights_targeting(&mut st, player_id, &mut out), 1);
        let c = st.npc_world.npcs.get(&npc_id).unwrap().combat.unwrap();
        assert_eq!(c.target_id, p2_id, "must retarget remaining party member");
        assert_eq!(c.unreachable_since_ms, None, "target switch must clear unreachable_since_ms");
        assert_eq!(st.hot_world.get_entity(npc_id).unwrap().hp, 300.0, "boss HP must NOT reset");
    }

    #[test]
    fn unreachable_raid_boss_holds_without_attacking_before_reset() {
        let (wd, store, mut st, player_id, npc_id, _helper) = test_world_state(1000.0);
        let (hx, hy, hz) = (1000, 1000, 0);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.self_id = 10375;
            t.raid_boss = true;
            n.template = Arc::new(t);
            n.home_x = hx;
            n.home_y = hy;
            n.home_z = hz;
        }
        let _ = st.hot_world.set_position(npc_id, hx as f32, hy as f32, hz as f32);
        let _ = st.hot_world.set_position(player_id, hx as f32, hy as f32, (hz + 400) as f32);
        let mut out = Vec::new();
        enter_npc_combat_impl(&mut st, npc_id, player_id, 100, &mut out, true, false);
        if let Some(n) = st.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = n.combat.as_mut() {
                c.combat_start_at_ms = 0;
                c.swing_end_ms = 0;
            }
        }
        out.clear();
        assert!(tick_single_npc_combat(&wd, &store, &mut st, npc_id, 1000, &mut out));
        let ops: Vec<u8> = outgoing_bodies(&out).iter().map(|b| b[0]).collect();
        assert!(!ops.contains(&0x05) && !ops.contains(&0x48) && !ops.contains(&0x60), "blocked boss must not swing/cast/approach: {ops:?}");
        assert!(!tick_single_npc_combat(&wd, &store, &mut st, npc_id, 6000, &mut out));
    }

    #[test]
    fn npc_blow_skill_emits_launched_before_hp_drop_and_omits_on_miss() {
        use l2_world_data::{NpcCombatSkill, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY};
        let (mut world_data, store, mut state, player_id, npc_id, _helper_id) =
            test_world_state_seeded(100.0, 28, 0, 0, 78);
        let tmpl = Arc::clone(&state.npc_world.npcs.get(&npc_id).unwrap().template);
        let tmpl_id = tmpl.self_id;
        let blow_skill = NpcCombatSkill {
            self_id: 4733,
            level: 2,
            target_kind: SKILL_TARGET_ENEMY,
            category: SKILL_CAT_DAMAGE,
            flags: l2_world_data::NPC_SKILL_FLAG_BLOW,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp: 25.0,
            power: 179.0,
            hit_time_ms: 830.0,
            reuse_ms: 0.0,
            distance: 40.0,
            raw_distance: 40.0,
            duration_ms: 0.0,
            magic_level: 28.0,
            level_depend: 0.0,
            eff_level_depend: 0.0,
            base_land_rate: 100.0,
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            effect_name: String::new(),
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        };
        world_data
            .npc_combat_skills
            .insert(tmpl_id, Arc::from(vec![blow_skill]));
        state.hot_world.set_position(player_id, 100.0, 100.0, 0.0);
        state.hot_world.set_position(npc_id, 130.0, 100.0, 0.0);
        if let Some(actor) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            actor.head = 0; // NPC is directly in front for blow chance coverage.
        }
        let no_imp = l2_hot_combat_core::EffectImpairments::default();
        let mut saw_hit = false;
        let mut saw_miss = false;
        for step in 0..240u64 {
            state.npc_world.npc_skill_cooldowns.remove(&npc_id);
            state.hot_world.set_vitals(npc_id, 500.0, 500.0, 200.0, 200.0, 0.0, 0.0);
            state.hot_world.set_vitals(player_id, 1000.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
            let nsnap = state.hot_world.get_entity(npc_id).unwrap();
            let mut out = Vec::new();
            let now_ms = 20_000 + step * 1000;
            if !try_cast_npc_combat_skill(
                &world_data,
                &store,
                &mut state,
                npc_id,
                &tmpl,
                player_id,
                Some(1),
                &no_imp,
                nsnap,
                30.0,
                now_ms,
                &mut out,
            ) {
                continue;
            }
            let bodies: Vec<Vec<u8>> = out
                .iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(1, framed) => l2_c4_protocol::unframe_body(framed).ok().map(|b| b.to_vec()),
                    _ => None,
                })
                .collect();
            let ops: Vec<u8> = bodies.iter().filter_map(|b| b.first().copied()).collect();
            let post_hp = state.hot_world.get_entity(player_id).unwrap().hp;
            if ops == vec![0x48, 0x76, 0x0e] || ops == vec![0x48, 0x76, 0x0e, 0x2b] {
                assert_eq!(i32::from_le_bytes(bodies[0][9..13].try_into().unwrap()), 4733);
                assert_eq!(i32::from_le_bytes(bodies[0][13..17].try_into().unwrap()), 2);
                assert_eq!(i32::from_le_bytes(bodies[1][1..5].try_into().unwrap()), npc_id as i32);
                assert_eq!(i32::from_le_bytes(bodies[1][5..9].try_into().unwrap()), 4733);
                assert_eq!(i32::from_le_bytes(bodies[1][9..13].try_into().unwrap()), 2);
                assert_eq!(i32::from_le_bytes(bodies[1][13..17].try_into().unwrap()), 1);
                assert_eq!(i32::from_le_bytes(bodies[1][17..21].try_into().unwrap()), player_id as i32);
                assert!(post_hp < 1000.0, "landed blow must reduce target HP");
                saw_hit = true;
            } else if ops == vec![0x48, 0x05] {
                assert_eq!(bodies[1][13], l2_hot_combat_core::HITFLAG_MISS);
                assert_eq!(i32::from_le_bytes(bodies[1][9..13].try_into().unwrap()), 0);
                assert_eq!(post_hp, 1000.0, "missed blow must not reduce target HP");
                saw_miss = true;
            } else {
                panic!("unexpected NPC blow packet sequence: {ops:?}");
            }
            if saw_hit && saw_miss {
                break;
            }
        }
        assert!(saw_hit, "expected landed blow sequence [0x48, 0x76, 0x0e]");
        assert!(saw_miss, "expected missed blow sequence [0x48, 0x05] without 0x76");
    }

    #[test]
    fn pet_death_loss_quarter_only_on_war_or_siege() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).unwrap();
        let (_minimal, store, mut state, owner_real, mob_id, _npc_helper) =
            test_world_state(500.0);
        let now_ms = state.wall_clock.now_ms() + 10;
        let owner_char = i64::from(owner_real);
        if let Some(sess) = state.sessions.get_mut(&1) {
            if let Some(actor) = sess.actor.as_mut() {
                actor.clan_id = 10;
            }
        }
        let attacker_real = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_pw2", "pw").unwrap();
            let ch = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_pw2".to_string(),
                    name: "HeadlessPw2".to_string(),
                    class_id: 0, race: 0, sex: 0, face: 0, hair: 0, hair_color: 0,
                    level: 20, hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0,
                    cp: 0.0, max_cp: 0.0,
                    loc_x: 116_500, loc_y: 145_000, loc_z: -2500,
                    starter_items: vec![], starter_skills: vec![], starter_shortcuts: vec![],
                })
                .unwrap();
            let rid = ch.id as u32;
            let mut actor = super::packets::build_user_info_and_view(&ch, &world_data, 0).1;
            actor.clan_id = 20;
            let mut sess = ConnSession::new([0u8; 8]);
            sess.phase = ConnPhase::InWorld;
            sess.username = Some("headless_pw2".to_string());
            sess.actor = Some(actor);
            sess.pvp_flag_until_ms = now_ms + 60_000;
            state.sessions.insert(2, sess);
            state.char_to_conn.insert(ch.id, 2);
            let _ = state.hot_world.upsert_entity(EntitySpec {
                entity_id: rid, flags: FLAG_ALIVE,
                hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0, cp: 0.0, max_cp: 0.0,
                hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
                x: 116_500.0, y: 145_000.0, z: -2500.0, move_speed: 120.0,
                aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
            rid
        };
        let table = world_data.pet_catalog.exp_table(12077).unwrap();
        let exp_before = world_data.pet_catalog.stats_for(12077, 20).unwrap().exp + 20_000;
        let neutral_expected = l2_c4_rules_core::pet_rules::compute_pet_death_loss(
            table,
            l2_c4_rules_core::pet_rules::PetDeathLossInput {
                level: 20,
                exp_before,
                peace_zone: false,
                pvp_flag: false,
                safe_cell: false,
                recovery: 0.0,
            },
        )
        .unwrap();
        let quarter_expected = l2_c4_rules_core::pet_rules::compute_pet_death_loss(
            table,
            l2_c4_rules_core::pet_rules::PetDeathLossInput {
                level: 20,
                exp_before,
                peace_zone: false,
                pvp_flag: true,
                safe_cell: false,
                recovery: 0.0,
            },
        )
        .unwrap();
        assert!(quarter_expected.death_loss * 4 <= neutral_expected.death_loss + 1);
        assert_ne!(quarter_expected.lost_exp, neutral_expected.lost_exp);

        let spawn_wolf = |st: &mut WorldState, x: f32, y: f32, z: f32| -> u32 {
            let wid = st.npc_world.allocate_id();
            let tmpl = Arc::clone(world_data.npc_templates.get(&12077).unwrap());
            let _ = st.hot_world.upsert_entity(EntitySpec {
                entity_id: wid,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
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
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            st.npc_world.npcs.insert(
                wid,
                NpcInstance {
                    id: wid,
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
            let mut ss = super::summon::SummonState::new_servitor(
                owner_char, 2046, super::summon::SummonControlMode::Idle, false,
                0, 0, 0, 0, 0, 0, 0, -1, 0, 0,
            );
            ss.is_pet = true;
            ss.pet_level = 20;
            ss.pet_exp = exp_before;
            st.npc_world.summons.insert(wid, ss);
            st.npc_world.owner_to_summon.insert(owner_char, wid);
            wid
        };

        let mut out = Vec::new();
        // 1. Neutral mob kill -> FULL neutral loss.
        let w_mob = spawn_wolf(&mut state, 116_500.0, 145_000.0, -2500.0);
        apply_damage_with_stats(&world_data, &store, &mut state, mob_id, w_mob, 500, now_ms, &mut out);
        assert_eq!(state.npc_world.summons[&w_mob].pet_lost_exp, neutral_expected.lost_exp, "mob kill must take full loss");

        // 2. Ordinary PvP-flagged non-war player kill -> FULL neutral loss (NOT 1/4!).
        let w_ord = spawn_wolf(&mut state, 116_500.0, 145_000.0, -2500.0);
        apply_damage_with_stats(&world_data, &store, &mut state, attacker_real, w_ord, 500, now_ms + 50, &mut out);
        assert_eq!(state.npc_world.summons[&w_ord].pet_lost_exp, neutral_expected.lost_exp, "ordinary PvP kill must NOT apply 1/4 reduction");

        // 3. Active clan war kill -> EXACT 1/4 loss.
        state.sim.player_clan_wars.insert((20, 10));
        let w_war = spawn_wolf(&mut state, 116_500.0, 145_000.0, -2500.0);
        apply_damage_with_stats(&world_data, &store, &mut state, attacker_real, w_war, 500, now_ms + 100, &mut out);
        assert_eq!(state.npc_world.summons[&w_war].pet_lost_exp, quarter_expected.lost_exp, "clan war kill must apply 1/4 reduction");
        state.sim.player_clan_wars.clear();

        // 4. Active siege battlefield participant -> EXACT 1/4 loss.
        let epoch_ms = state.epoch_now_ms();
        super::siege::ensure_castles_initialized(&mut state.sim, &store, epoch_ms);
        let b = l2_siege_core::catalog_data::GLUDIO_DEF.battlefield.bounds;
        let sx = ((b[0] + b[3]) / 2.0) as f32;
        let sy = ((b[1] + b[4]) / 2.0) as f32;
        let sz = ((b[2] + b[5]) / 2.0) as f32;
        if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == l2_siege_core::catalog_data::GLUDIO_DEF.id) {
            castle.active = true;
            castle.registrations.push((10, "attacker".to_string()));
        } else {
            panic!("GLUDIO castle missing in default WorldState");
        }
        let w_siege = spawn_wolf(&mut state, sx, sy, sz);
        apply_damage_with_stats(&world_data, &store, &mut state, attacker_real, w_siege, 500, now_ms + 200, &mut out);
        assert_eq!(state.npc_world.summons[&w_siege].pet_lost_exp, quarter_expected.lost_exp, "active siege kill must apply 1/4 reduction");
        // Clean siege flag; peace zone (Giran town center 83400, 147943, -3404) -> 0 EXP loss.
        if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == l2_siege_core::catalog_data::GLUDIO_DEF.id) {
            castle.active = false;
        }
        let w_peace = spawn_wolf(&mut state, 83_400.0, 147_943.0, -3404.0);
        apply_damage_with_stats(&world_data, &store, &mut state, mob_id, w_peace, 500, now_ms + 300, &mut out);
        assert_eq!(state.npc_world.summons[&w_peace].pet_lost_exp, 0, "peace zone kill must take 0 loss");
    }

    #[test]
    fn dead_attacker_from_lethal_reflect_does_not_trigger_oncrit_sa_proc() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let run_case = |player_hp: f32, reflected: i32| -> (bool, bool) {
            let (world_data, store, mut state, player_id, gremlin_id, _) = test_world_state(500.0);
            state.sim.weapon_sa_procs = Arc::new(load_weapon_sa_proc_catalog(&data_dir));
            let now = state.wall_clock.now_ms() + 10;
            let _ = state.hot_world.set_vitals(gremlin_id, 5000.0, 5000.0, 0.0, 0.0, 0.0, 0.0);
            let _ = state.hot_world.set_vitals(player_id, player_hp, 500.0, 100.0, 100.0, 0.0, 0.0);
            // Set Bloody Orchid - Critical Bleed (5616) to a 100% deterministic proc chance
            // so the negative control proves lethal reflect blocks it rather than RNG missing.
            let mut cat = (*state.sim.weapon_sa_procs).clone();
            let proc_key = if let Some(t) = cat.oncrit.get_mut(&5616) {
                t.chance = 100.0;
                (t.skill_id, t.level)
            } else {
                panic!("missing oncrit SA trigger for weapon 5616");
            };
            if let Some(d) = cat.procs.get_mut(&proc_key) {
                d.semantic.base_land_rate = Some(100.0);
            } else {
                panic!("missing SA proc def for weapon 5616 -> {proc_key:?}");
            }
            state.sim.weapon_sa_procs = Arc::new(cat);
            if let Some(s) = state.sessions.get_mut(&1) {
                if let Some(a) = s.actor.as_mut() {
                    a.paperdoll[7] = PaperdollSlot { id: 99_5616, self_id: 5616, enchant: 0 };
                }
                s.combat.pending_hit = Some(PlayerPendingHit {
                    hit_at_ms: now,
                    target_id: gremlin_id,
                    landed: true,
                    damage: 100,
                    critical: true,
                    critical_anger_hp_cost: 0.0,
                    reflected,
                    weapon_self_id: 5616,
                });
            }
            let mut out = Vec::new();
            tick_combat(&world_data, &store, &mut state, now + 1, &mut out);
            let alive = state
                .hot_world
                .get_entity(player_id)
                .is_some_and(|e| (e.flags & FLAG_ALIVE) != 0);
            let bled = state
                .npc_world
                .npc_effects
                .get(&gremlin_id)
                .is_some_and(|effs| effs.iter().any(|e| e.id == proc_key.0));
            (alive, bled)
        };
        let (dead_alive, dead_bled) = run_case(50.0, 100);
        assert!(!dead_alive, "attacker must die to lethal reflected damage");
        assert!(!dead_bled, "dead attacker must never trigger on-crit weapon SA proc");

        let (live_alive, live_bled) = run_case(500.0, 100);
        assert!(live_alive, "positive control attacker must survive non-lethal reflect");
        assert!(live_bled, "positive control live attacker must trigger on-crit weapon SA proc");
    }

    #[test]
    fn wyvern_blocks_request_attack_on_both_monster_and_player() {
        let (world_data, store, mut state, player_id, gremlin_id, _) = test_world_state(1000.0);
        let peer_id: u32 = 900_002;
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: peer_id,
            flags: FLAG_ALIVE,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 100.0,
            y: 0.0,
            z: 0.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        let peer_conn = 2u64;
        let mut peer_session = ConnSession::new([0u8; 8]);
        peer_session.phase = ConnPhase::InWorld;
        let mut peer_actor = state.sessions[&1].actor.clone().unwrap();
        peer_actor.char_id = i64::from(peer_id);
        peer_actor.name = "HeadlessPeer".to_string();
        peer_session.actor = Some(peer_actor);
        state.sessions.insert(peer_conn, peer_session);
        state.char_to_conn.insert(i64::from(peer_id), peer_conn);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_actors.insert(i64::from(peer_id));
            s.known_npcs.insert(gremlin_id);
            s.mount_npc_id = l2_siege_core::rules::WYVERN_NPC_ID;
            if let Some(a) = s.actor.as_mut() {
                a.mount_npc_id = l2_siege_core::rules::WYVERN_NPC_ID;
            }
        }
        let (_, _, dummy_state, _, _, _) = test_world_state(1000.0);
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::new(world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(dummy_state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let saw_opcode = |out: &[OutboundCmd], op: u8| -> bool {
            out.iter().any(|cmd| match cmd {
                OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.first() == Some(&op)),
                _ => false,
            })
        };

        // Wyvern rejects BOTH monster and playable player targets even with ctrl=true.
        for (label, target_id) in [("monster", gremlin_id as i32), ("player", peer_id as i32)] {
            let mut out = Vec::new();
            runtime.on_attack_request(&mut state, 1, target_id, true, &mut out);
            assert!(saw_opcode(&out, 0x25), "wyvern must emit ActionFailed attacking {label}");
            assert!(!saw_opcode(&out, 0x05), "wyvern must not emit Attack (0x05) attacking {label}");
        }

        // Positive control: dismounting restores normal attack initiation on the player target.
        if let Some(s) = state.sessions.get_mut(&1) {
            s.mount_npc_id = 0;
            if let Some(a) = s.actor.as_mut() {
                a.mount_npc_id = 0;
            }
        }
        let _ = state.hot_world.set_position(player_id, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(peer_id, 20.0, 0.0, 0.0);
        let mut out = Vec::new();
        runtime.on_attack_request(&mut state, 1, peer_id as i32, true, &mut out);
        assert!(!saw_opcode(&out, 0x25), "positive control: unmounted player attack must not be blocked by wyvern guard");
        assert!(
            state.sessions[&1].combat.auto_target_id == Some(peer_id)
                || state.sessions[&1].player_approach.is_some(),
            "positive control: unmounted player attack must initiate combat or approach"
        );
    }

    #[test]
    fn all_seven_grand_bosses_kill_persists_respawn_and_suppresses_after_restart() {
        check_grand_respawn(false);
    }

    #[cfg(feature = "bots")]
    #[test]
    fn independent_bot_kills_also_suppress_grand_bosses_after_sqlite_reopen() {
        check_grand_respawn(true);
    }

    fn check_grand_respawn(autonomous: bool) {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = std::sync::Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data"));
        let unique = format!(
            "l2-w6-7boss-kill-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("epoch")
                .as_nanos()
        );
        let db_path = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_file(&db_path);
        let (store_raw, _) = crate::persistence::WorldStore::open(&db_path).expect("open sqlite");
        let store = Arc::new(Mutex::new(store_raw));
        let sim_cfg = super::SimulationConfig {
            bot_population: crate::config::BotPopulationConfig {
                enabled: false,
                ..Default::default()
            },
            seven_signs: crate::config::SevenSignsConfig {
                enabled: false,
                ..Default::default()
            },
            sieges: crate::config::SiegesConfig {
                enabled: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let opts = super::GameServerOptions {
            port: 0,
            ..Default::default()
        };

        let bosses: &[(u32, u64, u64)] = &[
            (12_001, 19, 53),   // Queen Ant: 36 +- 17h
            (12_052, 37, 83),   // Core: 60 +- 23h
            (12_169, 28, 68),   // Orfen: 48 +- 20h
            (12_374, 40, 80),   // Zaken: 60 +- 20h
            (12_372, 120, 216), // Baium: 168 +- 48h
            (12_211, 192, 336), // Antharas: 264 +- 72h
            (12_899, 192, 336), // Valakas: 264 +- 72h
        ];

        // Boot 1: kill all 7 Grand Bosses via the real `apply_damage_to_npc` path.
        let gs1 = super::GameServer::start_with_sim(
            opts.clone(),
            Arc::clone(&wd),
            Arc::clone(&store),
            super::SessionAdmissionBook::default(),
            sim_cfg.clone(),
        )
        .expect("start gs1");
        let before_kill_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("epoch")
            .as_millis() as i64;
        {
            let mut st = gs1.runtime.state.lock().expect("lock gs1 state");
            let attacker_id = 900_001_u32;
            #[cfg(feature = "bots")]
            if autonomous {
                crate::game_server::bots::bot_visibility::seed_bot_with_tracked_cp_for_test(
                    &wd, &mut st, attacker_id, 40, 500., 500., 0., 100.,
                );
            }
            let now_ms = 1_000_000_u64;
            let mut out = Vec::new();
            for &(boss_id, _, _) in bosses {
                let obj_id = st
                    .npc_world
                    .npcs
                    .values()
                    .find(|n| n.template.self_id == boss_id && !n.dead)
                    .unwrap_or_else(|| panic!("boss {boss_id} not spawned alive in boot 1"))
                    .id;
                let hp = st.hot_world.get_entity(obj_id).expect("boss entity").max_hp.ceil() as i32;
                let dealt = if autonomous {
                    #[cfg(feature = "bots")]
                    {
                        let hit = apply_damage_to_npc_from_bot(
                            &wd, &store, &mut st, attacker_id, obj_id, hp + 100, now_ms,
                            &mut out, None, false, None,
                        );
                        if matches!(boss_id, 12001 | 12052 | 12169) {
                            assert_eq!(hit.epic_level, Some(40));
                        }
                        hit.dealt
                    }
                    #[cfg(not(feature = "bots"))]
                    unreachable!()
                } else {
                    apply_damage_to_npc(
                        &mut st, attacker_id, obj_id, hp + 100, now_ms, &mut out,
                        Some((&wd, &store)), false, Credit::Player, None,
                    ).dealt
                };
                assert!(dealt >= hp, "boss {boss_id} kill damage mismatch: dealt={dealt}, hp={hp}");
                assert!(
                    st.npc_world.npcs.get(&obj_id).is_some_and(|n| n.dead),
                    "boss {boss_id} did not transition to dead"
                );
            }
        }
        drop(gs1);

        // Verify all 7 respawn rows persisted to SQLite within exact integer-hour windows.
        let rows = store.lock().expect("lock store").load_raid_boss_respawns().expect("load respawns");
        assert_eq!(rows.len(), 7, "expected 7 persisted raid_boss_state rows, got {rows:?}");
        for &(boss_id, min_h, max_h) in bosses {
            let (_, respawn_at) = rows
                .iter()
                .find(|(id, _)| *id == boss_id)
                .unwrap_or_else(|| panic!("boss {boss_id} missing from raid_boss_state"));
            let delta = *respawn_at - before_kill_ms;
            let min_ms = (min_h * 3_600_000) as i64 - 60_000;
            let max_ms = (max_h * 3_600_000) as i64 + 60_000;
            assert!(
                (min_ms..=max_ms).contains(&delta),
                "boss {boss_id} respawn delta {delta}ms outside [{min_h}h, {max_h}h]"
            );
        }
        drop(store);

        // Boot 2: reopen the same SQLite DB from scratch — all 7 killed bosses MUST stay suppressed!
        let (store2_raw, _) = crate::persistence::WorldStore::open(&db_path).expect("reopen sqlite");
        let store2 = Arc::new(Mutex::new(store2_raw));
        let gs2 = super::GameServer::start_with_sim(
            opts,
            Arc::clone(&wd),
            store2,
            super::SessionAdmissionBook::default(),
            sim_cfg,
        )
        .expect("start gs2");
        {
            let st2 = gs2.runtime.state.lock().expect("lock gs2 state");
            for &(boss_id, _, _) in bosses {
                assert!(
                    st2.npc_world.suppressed_boss_spawns.contains(&boss_id),
                    "boss {boss_id} not suppressed after restart"
                );
                assert!(
                    !st2.npc_world.npcs.values().any(|n| n.template.self_id == boss_id && !n.dead),
                    "killed boss {boss_id} falsely spawned alive after restart"
                );
            }
            assert!(
                st2.npc_world.pending_respawns.len() >= 7,
                "expected >= 7 rescheduled respawn timers after restart"
            );
        }
        drop(gs2);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(format!("{}-wal", db_path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db_path.display()));
    }

    #[test]
    fn distrust_and_randomize_hate_behave_per_c4_bounds() {
        let (_wd, _store, mut state, player_id, npc_a, _helper) = test_world_state(5_000.0);
        let now_ms = state.wall_clock.now_ms() + 100;
        let base_tmpl = Arc::clone(&state.npc_world.npcs[&npc_a].template);
        let a_snap = state.hot_world.get_entity(npc_a).unwrap();
        for (&oid, n) in state.npc_world.npcs.iter_mut() {
            if oid != npc_a {
                n.dead = true;
            }
        }
        let spawn_mob = |st: &mut WorldState, dx: f32, dz: f32, dead: bool| -> u32 {
            let oid = st.npc_world.allocate_id();
            let _ = st.hot_world.upsert_entity(EntitySpec {
                entity_id: oid,
                flags: if dead { l2_hot_world_core::FLAG_NPC } else { FLAG_ALIVE | l2_hot_world_core::FLAG_NPC },
                hp: if dead { 0.0 } else { 5_000.0 },
                max_hp: 5_000.0, mp: 0.0, max_mp: 0.0, cp: 0.0, max_cp: 0.0,
                hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
                x: a_snap.x + dx, y: a_snap.y, z: a_snap.z + dz,
                move_speed: 0.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
            st.npc_world.npcs.insert(oid, super::npc_world::NpcInstance {
                id: oid, template: Arc::clone(&base_tmpl), blueprint: None, head: 0, dead,
                state_run: false, state_attack: false, show_summon_animation: false, combat: None,
                spoil: None, sown: None, home_x: 0, home_y: 0, home_z: 0,
            });
            st.aoi_grid.upsert(oid, f64::from(a_snap.x + dx), f64::from(a_snap.y));
            oid
        };
        let _dead_near = spawn_mob(&mut state, 20.0, 0.0, true);
        let _far_3d = spawn_mob(&mut state, 400.0, 350.0, false); // sqrt(160000+122500) > 500
        let mut out = Vec::new();
        enter_npc_combat(&mut state, npc_a, player_id, now_ms, &mut out);
        // Negative control: no living attackable NPC within 500u 3D.
        assert!(!apply_npc_distrust(&mut state, player_id, npc_a, 20.0, now_ms, &mut out));
        assert_eq!(state.npc_world.npcs[&npc_a].combat.unwrap().target_id, player_id);

        // Positive control: living NPC within 500u 3D becomes the new target with hate above player.
        let valid_near = spawn_mob(&mut state, 100.0, 0.0, false);
        assert!(apply_npc_distrust(&mut state, player_id, npc_a, 20.0, now_ms, &mut out));
        assert_eq!(state.npc_world.npcs[&npc_a].combat.unwrap().target_id, valid_near);
        assert!(state.npc_world.get_npc_hate(npc_a, valid_near) >= 20.0);

        // randomize_hate negative control: < 2 entries returns false.
        state.npc_world.npc_hate.clear();
        state.npc_world.record_npc_hate(npc_a, player_id, 100.0);
        assert!(!randomize_npc_hate(&mut state, npc_a, now_ms, &mut out));

        // Positive control: 3 live entries preserve exact sorted multiset of hate values.
        let extra_b = spawn_mob(&mut state, 120.0, 0.0, false);
        let extra_c = spawn_mob(&mut state, 140.0, 0.0, false);
        state.npc_world.record_npc_hate(npc_a, extra_b, 250.0);
        state.npc_world.record_npc_hate(npc_a, extra_c, 50.0);
        let mut before: Vec<i64> = state.npc_world.npc_hate[&npc_a].iter().map(|(_, h)| *h as i64).collect();
        before.sort_unstable();
        assert!(randomize_npc_hate(&mut state, npc_a, now_ms, &mut out));
        let mut after: Vec<i64> = state.npc_world.npc_hate[&npc_a].iter().map(|(_, h)| *h as i64).collect();
        after.sort_unstable();
        assert_eq!(before, after, "randomize_hate must preserve exact hate multiset");

        // Skill 2/12/2074 (i_randomize_hate) tagged as "confusion" must NOT trigger NPC confusion retargeting/reset on next tick.
        let (wd_tick, store_tick, mut st_tick, p_tick, npc_t, _) = test_world_state(5_000.0);
        let now_t = st_tick.wall_clock.now_ms() + 100;
        let base_t = Arc::clone(&st_tick.npc_world.npcs[&npc_t].template);
        let snap_t = st_tick.hot_world.get_entity(npc_t).unwrap();
        let dec_npc = st_tick.npc_world.allocate_id();
        let _ = st_tick.hot_world.upsert_entity(EntitySpec {
            entity_id: dec_npc, flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 5_000.0, max_hp: 5_000.0, mp: 0.0, max_mp: 0.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: snap_t.x + 30.0, y: snap_t.y, z: snap_t.z,
            move_speed: 0.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        st_tick.npc_world.npcs.insert(dec_npc, super::npc_world::NpcInstance {
            id: dec_npc, template: base_t, blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 0, home_y: 0, home_z: 0,
        });
        st_tick.aoi_grid.upsert(dec_npc, f64::from(snap_t.x + 30.0), f64::from(snap_t.y));
        let mut out_t = Vec::new();
        enter_npc_combat(&mut st_tick, npc_t, p_tick, now_t, &mut out_t);
        st_tick.npc_world.record_npc_hate(npc_t, p_tick, 200.0);
        st_tick.npc_world.record_npc_hate(npc_t, dec_npc, 50.0);
        st_tick.npc_world.npc_effects.entry(npc_t).or_default().push(super::effects::ActiveEffect {
            key: "confusion".to_string(), id: 2, level: 1, name: "Confusion".to_string(),
            kind: l2_hot_combat_core::effects::EffectKind::Debuff, category: "confusion".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(), bool_stats: Vec::new(),
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: p_tick, source_playable: false, expires_at_ms: Some(now_t + 30_000), sequence: 1,
        });
        assert!(randomize_npc_hate(&mut st_tick, npc_t, now_t, &mut out_t));
        assert!(!super::effects::npc_impairments(&st_tick, npc_t, now_t + 100).confused);
        let shuffled_target = st_tick.npc_world.npcs[&npc_t].combat.unwrap().target_id;
        assert!(tick_single_npc_combat(&wd_tick, &store_tick, &mut st_tick, npc_t, now_t + 100, &mut out_t));
        assert_eq!(
            st_tick.npc_world.npcs[&npc_t].combat.unwrap().target_id,
            shuffled_target,
            "i_randomize_hate (skill 2) must keep its shuffled target on the next combat tick"
        );
    }

    #[test]
    fn npc_boom_attack_4139_uses_distance_magic_even_without_spell_flag() {
        let cast_at_dist = |dist_x: f32| -> f32 {
            let (mut wd, store, mut state, player_id, npc_a, _helper) = test_world_state(5_000.0);
            let now_ms = state.wall_clock.now_ms() + 100;
            let psnap = state.hot_world.get_entity(player_id).unwrap();
            let _ = state.hot_world.set_position(npc_a, psnap.x + dist_x, psnap.y, psnap.z);
            let _ = state.hot_world.set_vitals(npc_a, 500.0, 500.0, 100.0, 100.0, 0.0, 0.0);
            let _ = state.hot_world.set_vitals(player_id, 5_000.0, 5_000.0, 100.0, 100.0, 0.0, 0.0);
            let mut tmpl = (*state.npc_world.npcs[&npc_a].template).clone();
            tmpl.m_atk = 500.0;
            tmpl.p_atk = 1.0;
            let tmpl_arc = Arc::new(tmpl);
            state.npc_world.npcs.get_mut(&npc_a).unwrap().template = Arc::clone(&tmpl_arc);
            let boom = l2_world_data::NpcCombatSkill {
                self_id: 4139,
                level: 1,
                target_kind: l2_world_data::SKILL_TARGET_ENEMY,
                category: l2_world_data::SKILL_CAT_DAMAGE,
                flags: l2_world_data::NPC_SKILL_FLAG_MAGIC_FORMULA, // is_magic=0, uses magic formula
                vuln_idx: 0,
                resist_stat_code: 0,
                consumed_mp: 0.0,
                power: 120.0,
                hit_time_ms: 0.0,
                reuse_ms: 0.0,
                distance: 200.0,
                raw_distance: -1.0,
                duration_ms: 0.0,
                magic_level: 10.0,
                level_depend: 0.0,
                eff_level_depend: 0.0,
                base_land_rate: 100.0,
                dot_count: 0,
                dot_interval_ms: 0.0,
                dot_damage: 0.0,
                effect_name: String::new(),
                resist_stat_name: String::new(),
                vuln_stat_name: String::new(),
                buff_muls: [1.0; 7],
                buff_adds: [0.0; 3],
            };
            wd.npc_combat_skills.insert(tmpl_arc.self_id, Arc::from(vec![boom]));
            let nsnap = state.hot_world.get_entity(npc_a).unwrap();
            let no_imp = l2_hot_combat_core::EffectImpairments::default();
            let mut out = Vec::new();
            enter_npc_combat(&mut state, npc_a, player_id, now_ms, &mut out);
            let mut cast = false;
            for step in 0..500u64 {
                if try_cast_npc_combat_skill(
                    &wd,
                    &store,
                    &mut state,
                    npc_a,
                    &tmpl_arc,
                    player_id,
                    Some(1),
                    &no_imp,
                    nsnap,
                    f64::from(dist_x),
                    now_ms + step * 1_000,
                    &mut out,
                ) {
                    cast = true;
                    break;
                }
            }
            assert!(cast, "expected NPC to cast 4139 Boom Attack");
            5_000.0 - state.hot_world.get_entity(player_id).unwrap().hp
        };
        let dmg_close = cast_at_dist(0.0);
        let dmg_far = cast_at_dist(200.0);
        assert!(dmg_close > 0.0 && dmg_far > 0.0, "expected positive damage: close={dmg_close}, far={dmg_far}");
        assert!(
            dmg_close > dmg_far * 2.5,
            "Boom Attack 4139 must use distance-scaled magic formula without spell flag: close={dmg_close}, far={dmg_far}"
        );
    }

    #[test]
    fn feared_player_flees_away_and_confused_player_retargets_npc() {
        let (world_data, store, mut state, player_id, npc_a, _helper) = test_world_state(5_000.0);
        let now_ms = state.wall_clock.now_ms() + 100;
        let psnap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_position(npc_a, psnap.x - 50.0, psnap.y, psnap.z);
        state.aoi_grid.upsert(npc_a, f64::from(psnap.x - 50.0), f64::from(psnap.y));
        for (&oid, n) in state.npc_world.npcs.iter_mut() {
            if oid != npc_a {
                n.dead = true;
            }
        }
        // Apply fear from npc_a; clear all approaches/combat so tick_combat must still tick player!
        let fear_eff = super::effects::ActiveEffect {
            key: "fear".to_string(), id: 1092, level: 1, name: "Fear".to_string(),
            kind: l2_hot_combat_core::effects::EffectKind::Debuff, category: "fear".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(), bool_stats: Vec::new(),
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: npc_a, source_playable: false, expires_at_ms: Some(now_ms + 20_000), sequence: 1,
        };
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.player_approach = None;
            s.skill_approach = None;
            s.combat.auto_target_id = None;
            s.combat.pending_hit = None;
            s.combat.active_cast = None;
            s.effects.push(fear_eff.clone());
        }
        // Pre-fear movement toward the fear source (-X) must be stopped by
        // interrupt_player_on_effect so the next tick immediately flees (+X).
        let _ = state.hot_world.set_destination(player_id, psnap.x - 400.0, psnap.y, psnap.z, 115.0);
        assert_ne!(state.hot_world.get_entity(player_id).unwrap().flags & l2_hot_world_core::FLAG_MOVING, 0);
        let mut out = Vec::new();
        super::effects::interrupt_player_on_effect(&mut state, 1, player_id, now_ms, &mut out);
        assert_eq!(
            state.hot_world.get_entity(player_id).unwrap().flags & l2_hot_world_core::FLAG_MOVING,
            0,
            "interrupt_player_on_effect must clear pre-fear movement so fear flee starts immediately"
        );
        out.clear();
        tick_combat(&world_data, &store, &mut state, now_ms, &mut out);
        let moved_away = out.iter().any(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return false; };
            frame.len() >= 19 && frame[2] == 0x01
                && i32::from_le_bytes([frame[7], frame[8], frame[9], frame[10]]) > psnap.x.round() as i32
        });
        assert!(moved_away, "feared player must receive MoveToLocation fleeing away from fear source (+X)");

        // Negative controls: Fear combined with Root, Immobile, Petrified, Stun, or Fake Death must NOT flee.
        let mk_debuff = |id: u32, key: &str, cat: &str, bools: Vec<(&str, bool)>, toggle: bool| super::effects::ActiveEffect {
            key: key.to_string(), id, level: 1, name: key.to_string(),
            kind: l2_hot_combat_core::effects::EffectKind::Debuff, category: cat.to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle,
            stats: Vec::new(), conditional_stats: Vec::new(),
            bool_stats: bools.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: npc_a, source_playable: false, expires_at_ms: Some(now_ms + 20_000), sequence: u64::from(id),
        };
        for (label, extra, add_fd_toggle) in [
            ("root", mk_debuff(1201, "root", "root", vec![], false), false),
            ("immobile", mk_debuff(368, "vengeance", "buff", vec![("immobile", true)], false), false),
            ("petrified", mk_debuff(367, "petrification", "paralyze", vec![], false), false),
            ("stun", mk_debuff(100, "stun", "shock", vec![], false), false),
            ("fake_death", mk_debuff(60, "fake_death", "buff", vec![], true), true),
        ] {
            let _ = state.hot_world.stop_movement(player_id);
            {
                let s = state.sessions.get_mut(&1).unwrap();
                s.effects = vec![fear_eff.clone(), extra];
                s.toggle_states.clear();
                if add_fd_toggle {
                    s.toggle_states.push(super::toggle_skills::ToggleState {
                        skill_id: 60, level: 1, key: "fake_death".to_string(),
                        interval_ms: 1000, next_tick_ms: now_ms + 1000,
                        mana_consume: 1.0, health_consume: 0.0, mana_per_level: false,
                        requires_seated: false, stop_at_full_hp: false,
                        silent_moving: false, fake_death: true, relaxing: false,
                    });
                }
            }
            out.clear();
            tick_combat(&world_data, &store, &mut state, now_ms + 20, &mut out);
            assert!(
                !out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, frame) if frame.len() >= 3 && frame[2] == 0x01)),
                "feared player with {label} must NOT flee"
            );
        }
        state.sessions.get_mut(&1).unwrap().toggle_states.clear();

        // Passive selection (merchant/player click with no auto-attack) must NOT redirect under confusion.
        let confuse_eff = super::effects::ActiveEffect {
            key: "confusion".to_string(), id: 1105, level: 1, name: "Madness".to_string(),
            kind: l2_hot_combat_core::effects::EffectKind::Debuff, category: "confusion".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(), bool_stats: Vec::new(),
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: npc_a, source_playable: false, expires_at_ms: Some(now_ms + 20_000), sequence: 2,
        };
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects = vec![confuse_eff.clone()];
            s.target_id = Some(player_id as i32);
            s.combat.auto_target_id = None;
            s.combat.repeat_target_id = None;
            s.combat.pending_hit = None;
            s.player_approach = None;
        }
        out.clear();
        tick_combat(&world_data, &store, &mut state, now_ms + 50, &mut out);
        assert_eq!(
            state.sessions[&1].target_id,
            Some(player_id as i32),
            "passive target selection must not auto-attack nearby NPC under confusion"
        );

        // Confused player actively attacking non-NPC (self/player) redirects to nearby attackable NPC (npc_a).
        let _ = state.hot_world.stop_movement(player_id);
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects = vec![confuse_eff];
            s.target_id = Some(player_id as i32);
            s.combat.auto_target_id = Some(player_id);
        }
        out.clear();
        tick_combat(&world_data, &store, &mut state, now_ms + 100, &mut out);
        assert_eq!(state.sessions[&1].target_id, Some(npc_a as i32), "confused player must retarget nearby NPC");

        // Negative control: with no living attackable NPC nearby, confused player clears non-NPC target.
        state.npc_world.npcs.get_mut(&npc_a).unwrap().dead = true;
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.target_id = Some(player_id as i32);
            s.combat.auto_target_id = Some(player_id);
        }
        out.clear();
        tick_combat(&world_data, &store, &mut state, now_ms + 200, &mut out);
        assert_eq!(state.sessions[&1].target_id, None, "confused player must clear non-NPC lock when no NPC nearby");
    }

    #[test]
    fn feared_player_flee_clamps_to_geodata_wall_and_skips_blocked_step() {
        let floor_z = -7_150_i16;
        let run_case = |px: i32, with_wall: bool| -> Option<i32> {
            let (world_data, store, mut state, player_id, npc_a, _helper) = test_world_state(5_000.0);
            let py = -85_594_i32;
            let pz = i32::from(floor_z);
            let rx = l2_geodata_core::region_x_of(px);
            let ry = l2_geodata_core::region_y_of(py);
            if with_wall {
                let (idx, bytes) =
                    super::geodata::NativeGeodata::test_region_with_wall_block(floor_z, -6_000, 181_200, py);
                state.geodata.register_test_region(rx, ry, idx, bytes).unwrap();
            } else {
                let zb = floor_z.to_le_bytes();
                state
                    .geodata
                    .register_test_region(
                        rx,
                        ry,
                        vec![0i32; l2_geodata_core::L2J_REGION_BLOCKS],
                        vec![0u8, zb[0], zb[1]],
                    )
                    .unwrap();
            }
            let now_ms = state.wall_clock.now_ms() + 100;
            let _ = state.hot_world.set_position(player_id, px as f32, py as f32, pz as f32);
            state.aoi_grid.upsert(player_id, f64::from(px), f64::from(py));
            let _ = state.hot_world.set_position(npc_a, (px - 50) as f32, py as f32, pz as f32);
            state.aoi_grid.upsert(npc_a, f64::from(px - 50), f64::from(py));
            let _ = state.hot_world.stop_movement(player_id);
            {
                let s = state.sessions.get_mut(&1).unwrap();
                s.player_approach = None;
                s.skill_approach = None;
                s.combat.auto_target_id = None;
                s.combat.pending_hit = None;
                s.combat.active_cast = None;
                s.effects = vec![super::effects::ActiveEffect {
                    key: "fear".to_string(), id: 1092, level: 1, name: "Fear".to_string(),
                    kind: l2_hot_combat_core::effects::EffectKind::Debuff, category: "fear".to_string(),
                    stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
                    stats: Vec::new(), conditional_stats: Vec::new(), bool_stats: Vec::new(),
                    dot: None, hot: None, mana_dot: None, mana_hot: None,
                    source_id: npc_a, source_playable: false, expires_at_ms: Some(now_ms + 20_000), sequence: 1,
                }];
            }
            let mut out = Vec::new();
            tick_combat(&world_data, &store, &mut state, now_ms, &mut out);
            out.iter().find_map(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return None; };
                (frame.len() >= 19 && frame[2] == 0x01)
                    .then(|| i32::from_le_bytes([frame[7], frame[8], frame[9], frame[10]]))
            })
        };

        // Positive control: open field flees full 350u east.
        let open_dest_x = run_case(181_040, false).expect("open-field fear must emit MoveToLocation");
        assert_eq!(open_dest_x, 181_040 + 350);

        // Wall block starts at x=181_120: flee clamps strictly before the wall.
        let clamped_dest_x = run_case(181_040, true).expect("mid-distance wall must clamp flee path");
        assert!(
            clamped_dest_x > 181_040 && clamped_dest_x < 181_120,
            "feared flee destination {clamped_dest_x} must stop strictly before wall at 181120"
        );

        // Immediately adjacent wall (< 16u away): skip MoveToLocation entirely.
        assert_eq!(
            run_case(181_110, true),
            None,
            "feared player blocked within <16u must not emit MoveToLocation through wall"
        );
    }

    #[test]
    fn boss_non_magic_skill_uses_magic_formula_and_ignores_magic_mute() {
        use l2_world_data::{
            NPC_SKILL_FLAG_MAGIC_FORMULA, NPC_SKILL_FLAG_SPELL, SKILL_CAT_DAMAGE,
            SKILL_TARGET_ENEMY,
        };
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real_wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let find_skill = |sid: u32| {
            real_wd
                .npc_combat_skills
                .values()
                .flat_map(|skills| skills.iter())
                .find(|sk| sk.self_id == sid)
                .cloned()
        };
        let s4178 = find_skill(4178).expect("real NPC skill 4178");
        assert_eq!(s4178.flags & NPC_SKILL_FLAG_SPELL, 0, "4178 must have is_magic=0");
        assert_ne!(
            s4178.flags & NPC_SKILL_FLAG_MAGIC_FORMULA,
            0,
            "4178 must keep NPC_SKILL_FLAG_MAGIC_FORMULA"
        );
        let s4683 = l2_skills_core::skill_rules::resolve_rule(4683, 1, "Valakas Dragon Breath", 499.0, 10_000.0, true, 600.0);
        assert_eq!(s4683.is_magic, Some(false), "4683 must have is_magic=0");
        assert!(
            s4683.uses_magic_formula_effective(true),
            "4683 must keep uses_magic_formula=true"
        );
        let s4607 = find_skill(4607).expect("real NPC skill 4607");
        assert_eq!(s4607.flags & (NPC_SKILL_FLAG_SPELL | NPC_SKILL_FLAG_MAGIC_FORMULA), 0);

        let magic_muted = l2_hot_combat_core::EffectImpairments {
            magic_muted: true,
            ..Default::default()
        };
        let cast_boss_skill = |sk: l2_world_data::NpcCombatSkill,
                               imp: &l2_hot_combat_core::EffectImpairments,
                               target_p_def: f64,
                               target_m_def: f64|
         -> Option<f32> {
            let (mut wd, store, mut state, player_id, npc_a, _helper) = test_world_state(5_000.0);
            let now_ms = state.wall_clock.now_ms() + 100;
            let _ = state.hot_world.set_vitals(npc_a, 500.0, 500.0, 1_000.0, 1_000.0, 0.0, 0.0);
            let _ = state.hot_world.set_vitals(player_id, 5_000.0, 5_000.0, 100.0, 100.0, 0.0, 0.0);
            if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
                a.combat.p_def = target_p_def;
                a.combat.m_def = target_m_def;
            }
            let mut tmpl = (*state.npc_world.npcs[&npc_a].template).clone();
            tmpl.m_atk = 600.0;
            tmpl.p_atk = 5.0;
            let tmpl_arc = Arc::new(tmpl);
            state.npc_world.npcs.get_mut(&npc_a).unwrap().template = Arc::clone(&tmpl_arc);
            wd.npc_combat_skills.insert(tmpl_arc.self_id, Arc::from(vec![sk]));
            let nsnap = state.hot_world.get_entity(npc_a).unwrap();
            let mut out = Vec::new();
            enter_npc_combat(&mut state, npc_a, player_id, now_ms, &mut out);
            for step in 0..200_u64 {
                if try_cast_npc_combat_skill(
                    &wd,
                    &store,
                    &mut state,
                    npc_a,
                    &tmpl_arc,
                    player_id,
                    Some(1),
                    imp,
                    nsnap,
                    100.0,
                    now_ms + step * 1_000,
                    &mut out,
                ) {
                    return Some(5_000.0 - state.hot_world.get_entity(player_id).unwrap().hp);
                }
            }
            None
        };

        // Positive control: 4178 fires under magicMute and scales with M.Def, not P.Def.
        let dmg_low_mdef = cast_boss_skill(s4178.clone(), &magic_muted, 100.0, 100.0)
            .expect("4178 must cast while magicMuted");
        let dmg_high_pdef = cast_boss_skill(s4178.clone(), &magic_muted, 5_000.0, 100.0)
            .expect("4178 must cast while magicMuted with high P.Def");
        let dmg_high_mdef = cast_boss_skill(s4178, &magic_muted, 100.0, 2_500.0)
            .expect("4178 must cast while magicMuted with high M.Def");
        assert!(dmg_low_mdef > 0.0);
        assert!(
            (dmg_low_mdef - dmg_high_pdef).abs() <= 1.0,
            "4178 must ignore P.Def (low={dmg_low_mdef}, high_pdef={dmg_high_pdef})"
        );
        assert!(
            dmg_high_mdef * 3.0 < dmg_low_mdef,
            "4178 must scale down sharply with M.Def (low={dmg_low_mdef}, high_mdef={dmg_high_mdef})"
        );

        // Negative control: a true is_magic=1 skill (NPC_SKILL_FLAG_SPELL) is silenced by magicMute,
        // and positive control: the exact same skill casts when unmuted.
        let true_spell = l2_world_data::NpcCombatSkill {
            self_id: 4261,
            level: 1,
            target_kind: SKILL_TARGET_ENEMY,
            category: SKILL_CAT_DAMAGE,
            flags: NPC_SKILL_FLAG_SPELL | NPC_SKILL_FLAG_MAGIC_FORMULA,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp: 0.0,
            power: 50.0,
            hit_time_ms: 0.0,
            reuse_ms: 0.0,
            distance: 600.0,
            raw_distance: 600.0,
            duration_ms: 0.0,
            magic_level: 10.0,
            level_depend: 0.0,
            eff_level_depend: 0.0,
            base_land_rate: 100.0,
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            effect_name: String::new(),
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        };
        let unmuted = l2_hot_combat_core::EffectImpairments::default();
        assert!(
            cast_boss_skill(true_spell.clone(), &unmuted, 100.0, 100.0).is_some(),
            "true is_magic=1 skill 4261 must cast when unmuted"
        );
        assert!(
            cast_boss_skill(true_spell, &magic_muted, 100.0, 100.0).is_none(),
            "true is_magic=1 skill must be blocked by magicMute"
        );

        // Non-magic boss debuffs (4182/4185) ignore magicMute while real apply_skill_effect_to_target
        // land-rate rolls scale with M.Atk/M.Def.
        for debuff_sid in [4182_u32, 4185] {
            let def = real_wd.skill_def(debuff_sid).expect("boss debuff skill def");
            let lv = def.resolve_level_def(1).expect("boss debuff lv1");
            let sem = l2_skills_core::skill_rules::resolve_rule(
                debuff_sid as i32,
                lv.level,
                &def.name,
                lv.power,
                f64::from(def.buff),
                def.spell,
                f64::from(def.distance),
            );
            assert_eq!(sem.is_magic, Some(false), "{debuff_sid} must be immune to magicMute");
            assert!(
                l2_hot_combat_core::can_cast(&magic_muted, sem.is_magic.unwrap_or(def.spell)),
                "{debuff_sid} must remain castable under magicMute"
            );
            assert!(
                sem.uses_magic_formula_effective(def.spell),
                "{debuff_sid} must use magic M.Atk/M.Def formula for effect landing"
            );
            let trial_land_count = |target_m_def: f64| -> usize {
                let (wd, store, mut state, player_id, npc_a, _helper) = test_world_state(5_000.0);
                let now_ms = state.wall_clock.now_ms() + 100;
                let mut tmpl = (*state.npc_world.npcs[&npc_a].template).clone();
                tmpl.m_atk = 150.0;
                state.npc_world.npcs.get_mut(&npc_a).unwrap().template = Arc::new(tmpl);
                if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
                    a.level = 14;
                    a.combat.m_def = target_m_def;
                }
                let mut hits = 0usize;
                let mut out = Vec::new();
                for _ in 0..120 {
                    state.sessions.get_mut(&1).unwrap().effects.clear();
                    if super::effects::apply_skill_effect_to_target(
                        &real_wd,
                        &store,
                        &mut state,
                        npc_a,
                        player_id,
                        debuff_sid,
                        1,
                        now_ms,
                        false,
                        &mut out,
                    ) {
                        hits += 1;
                    }
                    let _ = &wd;
                }
                hits
            };
            let low_hits = trial_land_count(20.0);
            let high_hits = trial_land_count(5_000.0);
            assert!(
                low_hits > high_hits,
                "{debuff_sid} real effect land rate must scale down with target M.Def (low={low_hits}/120 vs high={high_hits}/120)"
            );
        }
    }

    #[test]
    fn hero_infinity_sa_procs_execute_cancel_distrust_mute_and_full_heal() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real_wd = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");

        let mk_buff = |id: u32, key: &str, seq: u64| super::effects::ActiveEffect {
            key: key.to_string(),
            id,
            level: 1,
            name: key.to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: Some(key.to_string()),
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![("pDefAdd".to_string(), 10.0)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(10_000_000),
            sequence: seq,
        };

        // 1. Infinity Spear (6621 -> 3592-1) Critical Cancel:
        //    removes dispellable buffs at partial rate, caps at max_cancelled=5, and preserves non-dispellable / magic_level<0 buffs.
        let mut total_dispellable_removed = 0usize;
        {
            let (_wd, store, mut state, player_id, _npc_a, _helper) = test_world_state(1_000.0);
            let now_ms = state.wall_clock.now_ms() + 100;
            for trial in 0..80_u64 {
                let mut effs = vec![super::effects::ActiveEffect {
                    dispellable: false,
                    ..mk_buff(1040, "immune_shield", 1)
                }];
                // Skill 1356 has ml=10 fallback in this dataset so 3592 (ml=80, base=25%) rolls below 100% per buff.
                for idx in 0..8_u64 {
                    effs.push(super::effects::ActiveEffect {
                        expires_at_ms: Some(now_ms + 30_000),
                        ..mk_buff(1356, &format!("disp_{idx}"), 10 + idx)
                    });
                }
                state.sessions.get_mut(&1).unwrap().effects = effs;
                let mut out = Vec::new();
                let removed = super::skills::apply_sa_cancel_proc(
                    &real_wd,
                    &store,
                    &mut state,
                    player_id + 1,
                    player_id,
                    3592,
                    1,
                    now_ms + trial,
                    &mut out,
                );
                assert!(
                    state.sessions[&1].effects.iter().any(|e| e.key == "immune_shield"),
                    "3592 cancel must preserve non-dispellable buff"
                );
                assert!(removed <= 5, "3592 cancel must honor max_cancelled=5 (removed {removed})");
                total_dispellable_removed += removed;
            }
        }
        assert!(
            total_dispellable_removed > 0 && total_dispellable_removed < 80 * 5,
            "3592 cancel must roll partial chance (<100%), not 0% or 100% (total={total_dispellable_removed}/400)"
        );

        // Non-vacuous negative control: register a synthetic skill 99990 with magic_level = -1
        // and confirm 80 rolls of 3592 cancel never strip it even when dispellable = true.
        {
            let mut wd_neg = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
            wd_neg.add_test_skill(crate::data_loader::SkillDef {
                self_id: 99990,
                name: "Synthetic Negative Magic Level Buff".to_string(),
                passive: false,
                spell: true,
                distance: 0,
                hit_time: 0,
                reuse: 0,
                buff: 60_000,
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
                level_defs: vec![crate::data_loader::SkillLevelDef {
                    level: 1,
                    power: 0.0,
                    mp: 0.0,
                    mp_consume1: 0.0,
                    mp_consume2: 0.0,
                    hp: 0.0,
                    magic_level: Some(-1),
                    item_id: 0,
                    item_count: 0,
                    item_count_ot: 0,
                    npc_id: 0,
                    reuse: None,
                }],
            });
            let (_wd, store, mut state, player_id, _npc_a, _helper) = test_world_state(1_000.0);
            let now_ms = state.wall_clock.now_ms() + 100;
            state.sessions.get_mut(&1).unwrap().effects = vec![mk_buff(99990, "neg_ml_buff", 1)];
            assert!(state.sessions[&1].effects.iter().any(|e| e.key == "neg_ml_buff"));
            let mut out = Vec::new();
            for trial in 0..80_u64 {
                let _ = super::skills::apply_sa_cancel_proc(
                    &wd_neg,
                    &store,
                    &mut state,
                    player_id + 1,
                    player_id,
                    3592,
                    1,
                    now_ms + trial,
                    &mut out,
                );
            }
            assert!(
                state.sessions[&1].effects.iter().any(|e| e.key == "neg_ml_buff"),
                "3592 cancel must preserve synthetic magic_level=-1 buff across 80 trials"
            );
        }

        // 2. Infinity Axe (6613 -> 3581-1) Critical Discord: gated by roll_effect_land;
        //    switches NPC target hate onto a real attackable nearby NPC unless debuffVuln == 0.
        let cat = load_weapon_sa_proc_catalog(&data_dir);
        let p3581 = cat.procs.get(&(3581, 1)).expect("3581-1 proc");
        {
            let (_wd, _store, mut state, player_id, npc_a, npc_b) = test_world_state(1_000.0);
            let now_ms = state.wall_clock.now_ms() + 100;
            let asnap = state.hot_world.get_entity(npc_a).unwrap();
            let _ = state.hot_world.set_position(npc_b, asnap.x + 100.0, asnap.y, asnap.z);
            let mut out = Vec::new();
            enter_npc_combat(&mut state, npc_a, player_id, now_ms, &mut out);

            // Negative control: immune NPC (debuffVuln = 0.0) must reject 3581-1 and keep targeting player.
            state.npc_world.npc_effects.insert(
                npc_a,
                vec![super::effects::ActiveEffect {
                    stats: vec![("debuffVuln".to_string(), 0.0)],
                    ..mk_buff(9992, "debuff_immune", 1)
                }],
            );
            assert!(
                !apply_sa_distrust_proc(&real_wd, &mut state, player_id, npc_a, p3581, now_ms, &mut out),
                "3581-1 must fail roll_effect_land against debuffVuln=0.0 immune NPC"
            );
            assert_eq!(
                state.npc_world.npcs[&npc_a].combat.unwrap().target_id,
                player_id,
                "immune NPC must keep targeting player"
            );

            // Positive control: vulnerable NPC retargets onto an attackable nearby NPC.
            state.npc_world.npc_effects.remove(&npc_a);
            assert!(
                apply_sa_distrust_proc(&real_wd, &mut state, player_id, npc_a, p3581, now_ms, &mut out),
                "3581-1 must switch NPC target when vulnerable and nearby NPC exists"
            );
            let new_target = state.npc_world.npcs[&npc_a].combat.unwrap().target_id;
            assert!(
                new_target != player_id
                    && new_target != npc_a
                    && state.npc_world.npcs.get(&new_target).is_some_and(|n| !n.dead && n.template.is_attackable()),
                "3581-1 must retarget NPC A from player {player_id} onto an attackable nearby NPC (got {new_target})"
            );
            state.npc_world.npcs.get_mut(&npc_a).unwrap().dead = true;
            assert!(!apply_sa_distrust_proc(&real_wd, &mut state, player_id, npc_a, p3581, now_ms, &mut out));
        }

        // 3. Infinity Wing (6620 -> 3586-1) Physical Mute:
        //    apply real weapon_sa.json 3586-1 proc via apply_semantic_effect_to_target,
        //    verify player_impairments sets physical_muted, blocking physical casts while allowing magic.
        let p3586 = cat.procs.get(&(3586, 1)).expect("3586-1 proc");
        {
            let (_wd, store, mut state, player_id, npc_a, _helper) = test_world_state(1_000.0);
            let now_ms = state.wall_clock.now_ms() + 100;
            let mut out = Vec::new();
            let mut landed = false;
            for trial in 0..200_u64 {
                if super::effects::apply_semantic_effect_to_target(
                    &real_wd,
                    &store,
                    &mut state,
                    npc_a,
                    player_id,
                    p3586.skill_id,
                    p3586.level,
                    &p3586.name,
                    p3586.semantic.uses_magic_formula_effective(p3586.spell),
                    p3586.buff_time_ms as f64,
                    p3586.semantic.magic_level.map(f64_to_i32),
                    &p3586.semantic,
                    true,
                    now_ms + trial,
                    false,
                    &mut out,
                ) {
                    landed = true;
                    break;
                }
            }
            assert!(landed, "real 3586-1 proc must land within 200 trials");
            let imp = super::effects::player_impairments(&state.sessions[&1], now_ms + 201);
            assert!(imp.physical_muted, "applied 3586-1 must set player_impairments.physical_muted");
            assert!(!l2_hot_combat_core::can_cast(&imp, false), "physical_muted must block physical skill");
            assert!(l2_hot_combat_core::can_cast(&imp, true), "physical_muted must allow magic skill");
        }

        // 4. Infinity Rod/Scepter (6614/6616 -> 3598-1/3596-1) Full Recover:
        //    heals damaged alive friendly target and skips dead or blockHp targets.
        {
            let (_wd, store, mut state, player_id, _npc_a, _helper) = test_world_state(1_000.0);
            let now_ms = state.wall_clock.now_ms() + 100;
            let _ = state.hot_world.set_vitals(player_id, 200.0, 1_000.0, 100.0, 100.0, 0.0, 0.0);
            let mut out = Vec::new();
            assert!(
                super::skills::apply_sa_heal_percent_proc(&real_wd, &store, &mut state, player_id, 100.0, now_ms, &mut out),
                "3596/3598 healPercent must heal damaged alive friendly target"
            );
            assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 1_000.0);

            let _ = state.hot_world.set_vitals(player_id, 200.0, 1_000.0, 100.0, 100.0, 0.0, 0.0);
            state.sessions.get_mut(&1).unwrap().effects = vec![super::effects::ActiveEffect {
                bool_stats: vec![("blockHp".to_string(), true)],
                ..mk_buff(9991, "block_hp", 1)
            }];
            assert!(!super::skills::apply_sa_heal_percent_proc(&real_wd, &store, &mut state, player_id, 100.0, now_ms, &mut out));
            assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 200.0);

            state.sessions.get_mut(&1).unwrap().effects.clear();
            let _ = state.hot_world.set_flags(player_id, 0);
            assert!(!super::skills::apply_sa_heal_percent_proc(&real_wd, &store, &mut state, player_id, 100.0, now_ms, &mut out));
            assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 200.0);
        }
    }

    #[test]
    fn c4_direct_and_social_aggro_hate_scaling_keeps_damage_contrib_raw() {
        assert_eq!(scaled_direct_damage_hate(0, 10), 0.0);
        assert_eq!(scaled_direct_damage_hate(-5, 10), 0.0);
        assert_eq!(scaled_social_assist_hate(0, 10), 0.0);
        assert_eq!(scaled_social_assist_hate(-5, 10), 0.0);
        assert!((scaled_direct_damage_hate(100, 13) - 500.0).abs() < 1e-9);
        assert!((scaled_social_assist_hate(100, 13) - 150.0).abs() < 1e-9);

        let (_wd, _store, mut state, player_id, gremlin_id, helper_id) =
            test_world_state_seeded(1000.0, 1, 0, 0, 13);
        let set_level = |st: &mut WorldState, id: u32, lv: i32| {
            let npc = st.npc_world.npcs.get_mut(&id).unwrap();
            let mut tmpl = (*npc.template).clone();
            tmpl.kind = "Monster".to_string();
            tmpl.level = lv;
            npc.template = Arc::new(tmpl);
        };
        set_level(&mut state, gremlin_id, 13);
        set_level(&mut state, helper_id, 43);
        set_npc_clan(&mut state, gremlin_id, "Goblin", 600.0);
        set_npc_clan(&mut state, helper_id, "Goblin", 600.0);
        state.hot_world.set_position(gremlin_id, 100.0, 100.0, -200.0);
        state.aoi_grid.upsert(gremlin_id, 100.0, 100.0);
        state.hot_world.set_position(helper_id, 200.0, 100.0, -200.0);
        state.aoi_grid.upsert(helper_id, 200.0, 100.0);
        state.npc_world.social_assist_spawn_at_ms.insert(helper_id, 0);

        // Negative control: while helper is inside 7s social-assist grace, only attacked mob receives scaled hate.
        let mut out = Vec::new();
        apply_damage(&mut state, player_id, gremlin_id, 100, 6_999, &mut out);
        let direct_hate = state.npc_world.get_npc_hate(gremlin_id, player_id);
        assert!(
            (direct_hate - 500.0).abs() < 1e-9,
            "direct hit hate must be 100 * 100 / (13 + 7) = 500, got {direct_hate}"
        );
        assert_eq!(
            state.npc_world.get_npc_hate(helper_id, player_id),
            0.0,
            "helper inside 7s grace must gain zero hate"
        );
        let contrib = state
            .npc_world
            .npc_damage_contrib
            .get(&gremlin_id)
            .and_then(|m| m.get(&player_id))
            .map(|c| c.0)
            .unwrap_or(0.0);
        assert!(
            (contrib - 100.0).abs() < 1e-9,
            "loot/EXP damage contribution must remain raw hp_lost=100, got {contrib}"
        );

        // Positive control: past 7s grace, social helper (lv43) gains 100 * 30 / (43 + 7) = 60.0 (no extra +1.0 engage point).
        apply_damage(&mut state, player_id, gremlin_id, 100, 7_000, &mut out);
        assert!(
            (state.npc_world.get_npc_hate(gremlin_id, player_id) - 1000.0).abs() < 1e-9,
            "second hit must bring direct hate to 1000.0"
        );
        let helper_hate = state.npc_world.get_npc_hate(helper_id, player_id);
        assert!(
            (helper_hate - 60.0).abs() < 1e-9,
            "social assist hate must be 100 * 30 / (43 + 7) = 60.0, got {helper_hate}"
        );

        // Negative control: passive Grand Boss helper (12002) rejected by evaluate_aggro_target_validity
        // must accumulate 0 social hate and stay out of combat.
        state.npc_world.npc_hate.remove(&helper_id);
        if let Some(npc) = state.npc_world.npcs.get_mut(&helper_id) {
            npc.combat = None;
            let mut tmpl = (*npc.template).clone();
            tmpl.self_id = PASSIVE_GRAND_BOSS_SELF_ID;
            npc.template = Arc::new(tmpl);
        }
        apply_damage(&mut state, player_id, gremlin_id, 100, 7_100, &mut out);
        assert!(
            state.npc_world.npcs.get(&helper_id).unwrap().combat.is_none(),
            "passive Grand Boss 12002 helper must stay out of combat"
        );
        assert_eq!(
            state.npc_world.get_npc_hate(helper_id, player_id),
            0.0,
            "passive Grand Boss 12002 helper must accumulate zero social hate"
        );
    }

    #[test]
    fn raid_healer_prioritizes_boss_heals_siblings_emits_launch_and_clan_buffs() {
        use l2_world_data::{
            NpcCombatSkill, NPC_SKILL_FLAG_BUFF_EFFECT, SKILL_CAT_DEBUFF, SKILL_CAT_HEAL,
            SKILL_TARGET_FRIENDLY, SKILL_TARGET_SELF,
        };
        let (mut world_data, store, mut state, player_id, boss_id, healer_id) =
            test_world_state_seeded(50_000.0, 21, 0, 0, 78);
        let sibling_id = healer_id + 1;
        // Clone healer template as sibling minion.
        let mut boss_tmpl = (*state.npc_world.npcs.get(&boss_id).unwrap().template).clone();
        boss_tmpl.self_id = 10_357;
        boss_tmpl.raid_boss = true;
        boss_tmpl.max_hp = 50_000.0;
        let boss_tmpl = Arc::new(boss_tmpl);
        state.npc_world.npcs.get_mut(&boss_id).unwrap().template = Arc::clone(&boss_tmpl);

        let mut healer_tmpl = (*state.npc_world.npcs.get(&healer_id).unwrap().template).clone();
        healer_tmpl.self_id = 10_359;
        healer_tmpl.level = 20;
        healer_tmpl.max_hp = 10_000.0;
        healer_tmpl.max_mp = 500.0;
        let healer_tmpl = Arc::new(healer_tmpl);
        state.npc_world.npcs.get_mut(&healer_id).unwrap().template = Arc::clone(&healer_tmpl);

        let mut sib_tmpl = (*healer_tmpl).clone();
        sib_tmpl.self_id = 10_358;
        let sib_tmpl = Arc::new(sib_tmpl);
        state.npc_world.npcs.insert(
            sibling_id,
            super::super::npc_world::NpcInstance {
                id: sibling_id,
                template: Arc::clone(&sib_tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: true,
                show_summon_animation: false,
                state_attack: true,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 120,
                home_y: 100,
                home_z: 0,
            },
        );
        state
            .hot_world
            .upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: sibling_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 10_000.0,
                max_hp: 10_000.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 120.0,
                y: 100.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(sibling_id, 120.0, 100.0);
        state.hot_world.set_position(boss_id, 100.0, 100.0, 0.0);
        state.hot_world.set_position(healer_id, 160.0, 100.0, 0.0);
        state.hot_world.set_position(player_id, 180.0, 100.0, 0.0);
        state.aoi_grid.upsert(boss_id, 100.0, 100.0);
        state.aoi_grid.upsert(healer_id, 160.0, 100.0);
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(boss_id);
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(healer_id);
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(sibling_id);

        state.npc_world.minion_leader_by_npc.insert(healer_id, boss_id);
        state.npc_world.minion_leader_by_npc.insert(sibling_id, boss_id);
        state.npc_world.minions_by_leader.insert(boss_id, vec![healer_id, sibling_id]);
        state.npc_world.npcs.get_mut(&boss_id).unwrap().combat = Some(super::super::npc_world::NpcCombatState {
            target_id: player_id, combat_start_at_ms: 0, combat_active_at_ms: 0, swing_end_ms: 0, pending_hit: None, unreachable_since_ms: None,
        });
        state.npc_world.npcs.get_mut(&healer_id).unwrap().combat = Some(super::super::npc_world::NpcCombatState {
            target_id: player_id, combat_start_at_ms: 0, combat_active_at_ms: 0, swing_end_ms: 0, pending_hit: None, unreachable_since_ms: None,
        });
        state.npc_world.register_combat_npc(boss_id);
        state.npc_world.register_combat_npc(healer_id);

        let heal_skill = NpcCombatSkill {
            self_id: 4783, level: 2, target_kind: SKILL_TARGET_FRIENDLY, category: SKILL_CAT_HEAL,
            flags: 0, vuln_idx: 0, resist_stat_code: 0, consumed_mp: 34.0, power: 1115.0,
            hit_time_ms: 2000.0, reuse_ms: 8000.0, distance: 700.0, raw_distance: 700.0,
            duration_ms: 0.0, magic_level: 0.0, level_depend: 0.0, eff_level_depend: 0.0,
            base_land_rate: 100.0, dot_count: 0, dot_interval_ms: 0.0, dot_damage: 0.0,
            effect_name: String::new(), resist_stat_name: String::new(), vuln_stat_name: String::new(),
            buff_muls: [1.0; 7], buff_adds: [0.0; 3],
        };
        let buff_skill = NpcCombatSkill {
            self_id: 4211, level: 2, target_kind: SKILL_TARGET_SELF, category: SKILL_CAT_DEBUFF,
            flags: NPC_SKILL_FLAG_BUFF_EFFECT, vuln_idx: 0, resist_stat_code: 0, consumed_mp: 10.0,
            power: 0.0, hit_time_ms: 1500.0, reuse_ms: 0.0, distance: 0.0, raw_distance: 0.0,
            duration_ms: 60_000.0, magic_level: 24.0, level_depend: 1.0, eff_level_depend: 0.0,
            base_land_rate: 100.0, dot_count: 0, dot_interval_ms: 0.0, dot_damage: 0.0,
            effect_name: "boss_might".to_string(), resist_stat_name: String::new(), vuln_stat_name: String::new(),
            buff_muls: [1.0; 7], buff_adds: [0.0; 3],
        };
        world_data.add_test_skill(crate::data_loader::SkillDef {
            self_id: 4211,
            name: "BOSS Might".to_string(),
            passive: false,
            spell: false,
            distance: -1,
            hit_time: 1500,
            reuse: 0,
            buff: 60_000,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
            summon_activation_time_s: 0,
            summon_activation_chance: 0,
            summon_save_cubic_on_exit: false,
            levels: vec![2],
            level_defs: vec![crate::data_loader::SkillLevelDef {
                level: 2,
                power: 0.0,
                mp: 10.0,
                mp_consume1: 0.0,
                mp_consume2: 10.0,
                hp: 0.0,
                magic_level: Some(24),
                item_id: 0,
                item_count: 0,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            }],
        });
        world_data.npc_combat_skills.insert(10_359, Arc::from(vec![buff_skill, heal_skill]));
        let no_imp = l2_hot_combat_core::EffectImpairments::default();

        // 1. All at 100% HP: healer MUST NOT heal; instead casts clan buff 4211 covering boss + sibling + self.
        let _ = state.hot_world.set_vitals(boss_id, 50_000.0, 50_000.0, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(healer_id, 10_000.0, 10_000.0, 500.0, 500.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(sibling_id, 10_000.0, 10_000.0, 200.0, 200.0, 0.0, 0.0);
        let hsnap = state.hot_world.get_entity(healer_id).unwrap();
        let mut out = Vec::new();
        assert!(try_cast_npc_combat_skill(
            &world_data, &store, &mut state, healer_id, &healer_tmpl, player_id, Some(1),
            &no_imp, hsnap, 20.0, 10_000, &mut out,
        ));
        let ops: Vec<u8> = out.iter().filter_map(|c| match c {
            OutboundCmd::Send(_, f) => unframe_body(f).ok().and_then(|b| b.first().copied()),
            _ => None,
        }).collect();
        assert!(ops.contains(&0x48) && ops.contains(&0x76), "clan buff must emit 0x48 and 0x76: {ops:?}");
        assert!(state.npc_world.npc_effects.get(&boss_id).is_some_and(|e| e.iter().any(|x| x.id == 4211)));
        assert!(state.npc_world.npc_effects.get(&sibling_id).is_some_and(|e| e.iter().any(|x| x.id == 4211)));
        assert!(state.npc_world.npc_effects.get(&healer_id).is_some_and(|e| e.iter().any(|x| x.id == 4211)));
        assert_eq!(state.hot_world.get_entity(boss_id).unwrap().hp, 50_000.0);

        // 2. Boss < 50% (49%) and sibling much lower (10%): boss takes heal priority and emits 0x48 -> 0x76 -> 0x0e.
        let _ = state.hot_world.set_vitals(boss_id, 24_500.0, 50_000.0, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(sibling_id, 1_000.0, 10_000.0, 200.0, 200.0, 0.0, 0.0);
        let hsnap2 = state.hot_world.get_entity(healer_id).unwrap();
        let mut out_boss = Vec::new();
        assert!(try_cast_npc_combat_skill(
            &world_data, &store, &mut state, healer_id, &healer_tmpl, player_id, Some(1),
            &no_imp, hsnap2, 20.0, 20_000, &mut out_boss,
        ));
        let boss_ops: Vec<u8> = out_boss.iter().filter_map(|c| match c {
            OutboundCmd::Send(_, f) => unframe_body(f).ok().and_then(|b| b.first().copied()),
            _ => None,
        }).collect();
        assert_eq!(boss_ops, vec![0x48, 0x76, 0x0e], "heal wire order must be 0x48->0x76->0x0e");
        assert!((state.hot_world.get_entity(boss_id).unwrap().hp - 25_615.0).abs() < 1.0);
        assert_eq!(state.hot_world.get_entity(sibling_id).unwrap().hp, 1_000.0);

        // 3. Boss at 50% (negative control for boss heal) while sibling is 10%: sibling receives heal.
        let _ = state.hot_world.set_vitals(boss_id, 25_000.0, 50_000.0, 100.0, 100.0, 0.0, 0.0);
        let hsnap3 = state.hot_world.get_entity(healer_id).unwrap();
        let mut out_sib = Vec::new();
        assert!(try_cast_npc_combat_skill(
            &world_data, &store, &mut state, healer_id, &healer_tmpl, player_id, Some(1),
            &no_imp, hsnap3, 20.0, 30_000, &mut out_sib,
        ));
        assert_eq!(state.hot_world.get_entity(boss_id).unwrap().hp, 25_000.0);
        assert!((state.hot_world.get_entity(sibling_id).unwrap().hp - 2_115.0).abs() < 1.0);

        // 4. SEE_SPELL hate: non-enemy spell with effect_point=600 adds 36 hate to boss and 90 to
        //    raid_fighter minion; raid_healer overrides SEE_SPELL with an empty handler (0 hate).
        //    Enemy spell, zero effect_point, and dead speller add 0 hate.
        let blow_skill = NpcCombatSkill {
            self_id: 4733, level: 2, target_kind: l2_world_data::SKILL_TARGET_ENEMY,
            category: l2_world_data::SKILL_CAT_DAMAGE, flags: l2_world_data::NPC_SKILL_FLAG_BLOW,
            vuln_idx: 0, resist_stat_code: 0, consumed_mp: 25.0, power: 179.0,
            hit_time_ms: 830.0, reuse_ms: 5_000.0, distance: 120.0, raw_distance: 120.0,
            duration_ms: 0.0, magic_level: 20.0, level_depend: 0.0, eff_level_depend: 0.0,
            base_land_rate: 100.0, dot_count: 0, dot_interval_ms: 0.0, dot_damage: 0.0,
            effect_name: String::new(), resist_stat_name: String::new(), vuln_stat_name: String::new(),
            buff_muls: [1.0; 7], buff_adds: [0.0; 3],
        };
        world_data.npc_combat_skills.insert(10_358, Arc::from(vec![blow_skill]));
        let other_target_id = 8_888u32;
        state.npc_world.npcs.get_mut(&sibling_id).unwrap().combat = Some(super::super::npc_world::NpcCombatState {
            target_id: other_target_id, combat_start_at_ms: 0, combat_active_at_ms: 0, swing_end_ms: 0, pending_hit: None, unreachable_since_ms: None,
        });
        state.npc_world.register_combat_npc(sibling_id);

        let speller_id = 9_999u32;
        state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: speller_id, flags: 0, hp: 0.0, max_hp: 1000.0,
            mp: 500.0, max_mp: 500.0, cp: 0.0, max_cp: 0.0, hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: 200.0, y: 100.0, z: 0.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        let mut out_see = Vec::new();
        // Dead speller negative control.
        notify_raid_see_spell(&world_data, &store, &mut state, speller_id, false, 600.0, 31_000, &mut out_see);
        assert_eq!(state.npc_world.get_npc_hate(boss_id, speller_id), 0.0);
        // Revive speller and verify enemy / zero-effect-point negative controls.
        state.hot_world.set_flags(speller_id, FLAG_ALIVE);
        state.hot_world.set_vitals(speller_id, 1000.0, 1000.0, 500.0, 500.0, 0.0, 0.0);
        notify_raid_see_spell(&world_data, &store, &mut state, speller_id, true, 600.0, 31_000, &mut out_see);
        notify_raid_see_spell(&world_data, &store, &mut state, speller_id, false, 0.0, 31_000, &mut out_see);
        assert_eq!(state.npc_world.get_npc_hate(boss_id, speller_id), 0.0);
        assert_eq!(state.npc_world.get_npc_hate(healer_id, speller_id), 0.0);
        assert_eq!(state.npc_world.get_npc_hate(sibling_id, speller_id), 0.0);
        // Positive control: boss gets 36.0, raid_fighter gets 90.0 (600/10000*1500), raid_healer stays 0.0.
        notify_raid_see_spell(&world_data, &store, &mut state, speller_id, false, 600.0, 31_000, &mut out_see);
        let b_hate = state.npc_world.get_npc_hate(boss_id, speller_id);
        let f_hate = state.npc_world.get_npc_hate(sibling_id, speller_id);
        let h_hate = state.npc_world.get_npc_hate(healer_id, speller_id);
        assert!((b_hate - 36.0).abs() < 1e-6, "boss SEE_SPELL hate expected 36.0, got {b_hate}");
        assert!((f_hate - 90.0).abs() < 1e-6, "fighter minion SEE_SPELL hate expected 90.0 (600/10000*1500), got {f_hate}");
        assert_eq!(h_hate, 0.0, "raid_healer must gain 0.0 SEE_SPELL hate");

        // 5. raid_fighter SEE_SPELL: minion whose current target casts a spell fires physical special 4733:2 on 1/15 roll.
        let _ = state.hot_world.set_vitals(sibling_id, 10_000.0, 10_000.0, 200.0, 200.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(player_id, 1_000.0, 1_000.0, 500.0, 500.0, 0.0, 0.0);
        state.npc_world.npcs.get_mut(&sibling_id).unwrap().combat = Some(super::super::npc_world::NpcCombatState {
            target_id: player_id, combat_start_at_ms: 0, combat_active_at_ms: 0, swing_end_ms: 0, pending_hit: None, unreachable_since_ms: None,
        });
        state.npc_world.register_combat_npc(sibling_id);
        // Find a seed whose first roll is < 1/15 (triggers raid_fighter SEE_SPELL) and one >= 1/15 (skips).
        let mut low_seed = 1u64;
        let mut high_seed = 1u64;
        let (mut found_low, mut found_high) = (false, false);
        for s in 1..200u64 {
            let r = l2_hot_combat_core::CombatRng::new(s).next_f64();
            if !found_low && r < 1.0 / 15.0 { low_seed = s; found_low = true; }
            if !found_high && r >= 1.0 / 15.0 { high_seed = s; found_high = true; }
            if found_low && found_high { break; }
        }
        assert!(found_low && found_high);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(high_seed);
        let mut out_skip = Vec::new();
        notify_raid_see_spell(&world_data, &store, &mut state, player_id, true, 0.0, 32_000, &mut out_skip);
        assert!(out_skip.is_empty(), "roll >= 1/15 must not trigger raid_fighter SEE_SPELL");
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let mut out_fire = Vec::new();
        notify_raid_see_spell(&world_data, &store, &mut state, player_id, true, 0.0, 32_000, &mut out_fire);
        let fire_ops: Vec<u8> = out_fire.iter().filter_map(|c| match c {
            OutboundCmd::Send(_, f) => unframe_body(f).ok().and_then(|b| b.first().copied()),
            _ => None,
        }).collect();
        assert!(fire_ops.contains(&0x48), "roll < 1/15 must fire raid_fighter SEE_SPELL skill 0x48, got {fire_ops:?}");
    }

    #[test]
    fn npc_combat_skill_range_matches_attack_range_rounding_tolerance() {
        let (mut world_data, store, mut state, player_id, npc_id, _helper_id) =
            test_world_state_seeded(10_000.0, 50, 0, 0, 20);
        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
            let mut t = (*n.template).clone();
            t.self_id = 10_358;
            t.level = 20;
            t.atk_radius = 40;
            n.template = Arc::new(t);
        }
        let boss_id = 77_700u32;
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: boss_id, flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC | FLAG_RAID_BOSS,
            hp: 18_330.0, max_hp: 18_330.0, mp: 1_000.0, max_mp: 1_000.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: 100.0, y: 100.0, z: 0.0, move_speed: 200.0, aggro_radius: 0.0,
            aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        let mut boss_tmpl = (*state.npc_world.npcs[&npc_id].template).clone();
        boss_tmpl.self_id = 10_357;
        boss_tmpl.raid_boss = true;
        state.npc_world.npcs.insert(boss_id, super::super::npc_world::NpcInstance {
            id: boss_id,
            template: Arc::new(boss_tmpl),
            blueprint: None,
            head: 0,
            dead: false,
            state_run: true,
            show_summon_animation: false,
            state_attack: true,
            combat: None,
            spoil: None,
            sown: None,
            home_x: 100,
            home_y: 100,
            home_z: 0,
        });
        state.npc_world.minion_leader_by_npc.insert(npc_id, boss_id);
        state.npc_world.minions_by_leader.insert(boss_id, vec![npc_id]);
        let blow_skill = l2_world_data::NpcCombatSkill {
            self_id: 4733, level: 2, target_kind: l2_world_data::SKILL_TARGET_ENEMY,
            category: l2_world_data::SKILL_CAT_DAMAGE, flags: l2_world_data::NPC_SKILL_FLAG_BLOW,
            vuln_idx: 0, resist_stat_code: 0, consumed_mp: 25.0, power: 179.0,
            hit_time_ms: 830.0, reuse_ms: 0.0, distance: 40.0, raw_distance: 40.0,
            duration_ms: 0.0, magic_level: 20.0, level_depend: 0.0, eff_level_depend: 0.0,
            base_land_rate: 100.0, dot_count: 0, dot_interval_ms: 0.0, dot_damage: 0.0,
            effect_name: String::new(), resist_stat_name: String::new(), vuln_stat_name: String::new(),
            buff_muls: [1.0; 7], buff_adds: [0.0; 3],
        };
        world_data.npc_combat_skills.insert(10_358, Arc::from(vec![blow_skill]));
        let guard_tmpl = Arc::clone(&state.npc_world.npcs[&npc_id].template);
        let no_imp = l2_hot_combat_core::EffectImpairments::default();
        let low_seed = (1..200u64)
            .find(|&s| l2_hot_combat_core::CombatRng::new(s).next_f64() < 1.0 / 15.0)
            .expect("seed with roll < 1/15");

        let _ = state.hot_world.set_vitals(npc_id, 2_308.0, 2_308.0, 1_859.0, 1_859.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(player_id, 100.0, 100.0, 0.0);
        state.aoi_grid.upsert(player_id, 100.0, 100.0);
        state.npc_world.npcs.get_mut(&npc_id).unwrap().combat = Some(super::super::npc_world::NpcCombatState {
            target_id: player_id, combat_start_at_ms: 0, combat_active_at_ms: 0, swing_end_ms: 0, pending_hit: None, unreachable_since_ms: None,
        });
        state.npc_world.register_combat_npc(npc_id);

        // Positive control: dist_3d = 40.327 (integer-rounded action_stop_coords range) must be eligible in both paths.
        let _ = state.hot_world.set_position(npc_id, 140.327, 100.0, 0.0);
        state.aoi_grid.upsert(npc_id, 140.327, 100.0);
        let snap_in = state.hot_world.get_entity(npc_id).unwrap();
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let mut out_in = Vec::new();
        assert!(
            try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &guard_tmpl, player_id, Some(1),
                &no_imp, snap_in, 40.327, 10_000, &mut out_in,
            ),
            "distance=40 skill must cast at dist_3d=40.327 (<= 41.0)"
        );
        assert!(out_in.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x48))));

        let _ = state.hot_world.set_vitals(npc_id, 2_308.0, 2_308.0, 1_859.0, 1_859.0, 0.0, 0.0);
        state.npc_world.npcs.get_mut(&npc_id).unwrap().combat.as_mut().unwrap().swing_end_ms = 0;
        state.npc_world.npc_skill_cooldowns.remove(&npc_id);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let mut out_see_in = Vec::new();
        notify_raid_see_spell(&world_data, &store, &mut state, player_id, true, 0.0, 11_000, &mut out_see_in);
        assert!(
            out_see_in.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x48))),
            "raid_fighter SEE_SPELL must cast distance=40 skill at dist_3d=40.327 (<= 41.0)"
        );

        // Negative control: dist_3d = 41.1 (> 41.0) must be rejected in both paths.
        let _ = state.hot_world.set_vitals(npc_id, 2_308.0, 2_308.0, 1_859.0, 1_859.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(npc_id, 141.1, 100.0, 0.0);
        state.aoi_grid.upsert(npc_id, 141.1, 100.0);
        state.npc_world.npcs.get_mut(&npc_id).unwrap().combat.as_mut().unwrap().swing_end_ms = 0;
        state.npc_world.npc_skill_cooldowns.remove(&npc_id);
        let snap_out = state.hot_world.get_entity(npc_id).unwrap();
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let mut out_far = Vec::new();
        assert!(
            !try_cast_npc_combat_skill(
                &world_data, &store, &mut state, npc_id, &guard_tmpl, player_id, Some(1),
                &no_imp, snap_out, 41.1, 12_000, &mut out_far,
            ),
            "distance=40 skill must NOT cast at dist_3d=41.1 (> 41.0)"
        );
        assert!(out_far.is_empty());

        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let mut out_see_far = Vec::new();
        notify_raid_see_spell(&world_data, &store, &mut state, player_id, true, 0.0, 13_000, &mut out_see_far);
        assert!(out_see_far.is_empty(), "raid_fighter SEE_SPELL must NOT cast distance=40 skill at dist_3d=41.1 (> 41.0)");
    }

    #[test]
    fn new4_raid_hate_scaling_neg_effect_point_and_anti_glitch_teleport() {
        // NEW-4.1: regular raid boss direct damage hate uses * 20_000 / (level + 7).
        assert_eq!(scaled_raid_direct_damage_hate(0, 73), 0.0);
        assert_eq!(scaled_raid_direct_damage_hate(-10, 73), 0.0);
        assert!((scaled_raid_direct_damage_hate(100, 73) - 25_000.0).abs() < 1e-6);

        let (world_data, store, mut state, player_id, boss_id, _helper_id) =
            test_world_state_seeded(10_000.0, 50, 0, 0, 78);
        if let Some(n) = state.npc_world.npcs.get_mut(&boss_id) {
            let mut t = (*n.template).clone();
            t.self_id = 10_375;
            t.level = 73;
            t.raid_boss = true;
            n.template = Arc::new(t);
            n.home_x = 100;
            n.home_y = 100;
            n.home_z = 0;
        }
        state.hot_world.set_flags(boss_id, FLAG_ALIVE | l2_hot_world_core::FLAG_NPC | FLAG_HOSTILE | FLAG_RAID_BOSS);
        state.hot_world.set_position(boss_id, 100.0, 100.0, 0.0);
        state.hot_world.set_position(player_id, 120.0, 100.0, 0.0);
        state.aoi_grid.upsert(boss_id, 100.0, 100.0);

        let mut out = Vec::new();
        apply_damage(&mut state, player_id, boss_id, 100, 1_000, &mut out);
        let boss_hate = state.npc_world.get_npc_hate(boss_id, player_id);
        assert!(
            (boss_hate - 25_000.0).abs() < 1e-6,
            "regular raid boss direct hate must be 100 * 20000 / (73 + 7) = 25000, got {boss_hate}"
        );

        // NEW-4.1: negative EffectPoint on enemy spell adds threat; non-enemy negative is ignored.
        let speller_id = 9_991u32;
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: speller_id, flags: FLAG_ALIVE, hp: 1000.0, max_hp: 1000.0,
            mp: 500.0, max_mp: 500.0, cp: 0.0, max_cp: 0.0, hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: 150.0, y: 100.0, z: 0.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        // NEW-4.1: skills.rs see_spell_effect_point_from_aggro preserves negative finite EffectPoint
        // and forwards it to notify_raid_see_spell (positive/negative/zero/non-finite controls).
        assert_eq!(super::super::skills::see_spell_effect_point_from_aggro(600.0), 600.0);
        assert_eq!(super::super::skills::see_spell_effect_point_from_aggro(-600.0), -600.0);
        assert_eq!(super::super::skills::see_spell_effect_point_from_aggro(0.0), 0.0);
        assert_eq!(super::super::skills::see_spell_effect_point_from_aggro(f64::NAN), 0.0);
        assert_eq!(super::super::skills::see_spell_effect_point_from_aggro(f64::NEG_INFINITY), 0.0);
        let forwarded_neg_ep = super::super::skills::see_spell_effect_point_from_aggro(-600.0);
        let mut out_see = Vec::new();
        notify_raid_see_spell(&world_data, &store, &mut state, speller_id, false, forwarded_neg_ep, 2_000, &mut out_see);
        assert_eq!(state.npc_world.get_npc_hate(boss_id, speller_id), 0.0);
        notify_raid_see_spell(&world_data, &store, &mut state, speller_id, true, forwarded_neg_ep, 2_000, &mut out_see);
        assert!(
            (state.npc_world.get_npc_hate(boss_id, speller_id) - 180.0).abs() < 1e-6,
            "enemy spell negative effect_point=-600 on max_hp=10000 boss must add 180 hate"
        );

        // NEW-4.2: raid boss anti-glitch teleport fires at fail_count > 10 && dist < 1000.
        let (rx, ry) = (l2_geodata_core::region_x_of(200), l2_geodata_core::region_y_of(200));
        let tx = 400; // block (3,0) surrounded by closed wall blocks
        let ty = 8;
        state.hot_world.set_position(boss_id, 136.0, 8.0, 0.0);
        state.hot_world.set_position(player_id, tx as f32, ty as f32, 0.0);
        if let Some(n) = state.npc_world.npcs.get_mut(&boss_id) {
            n.home_x = 136;
            n.home_y = 8;
            n.home_z = 0;
            if let Some(c) = n.combat.as_mut() {
                c.target_id = player_id;
                c.combat_start_at_ms = 0;
                c.swing_end_ms = 0;
                c.unreachable_since_ms = None;
            }
        }
        let mut wall_idx2 = vec![0i32; 65_536];
        let mut bytes2 = vec![0u8, 0u8, 0u8]; // flat z=0 open
        let closed_block_off = bytes2.len() as i32;
        bytes2.push(1u8); // complex block with all 64 cells z=0, nswe=0
        for _ in 0..64 {
            bytes2.extend_from_slice(&0u16.to_le_bytes());
        }
        wall_idx2[2 << 8] = closed_block_off; // block (2,0) between x=136 and x=400
        // Ring blocks around x=400 (3,0): (2,0), (4,0), (3,1)
        wall_idx2[4 << 8] = closed_block_off;
        wall_idx2[(3 << 8) + 1] = closed_block_off;
        wall_idx2[(2 << 8) + 1] = closed_block_off;
        wall_idx2[(4 << 8) + 1] = closed_block_off;
        state.geodata.register_test_region(rx, ry, wall_idx2, bytes2).unwrap();
        state.npc_world.npc_pathfind_fails.insert(boss_id, 10);
        let mut out_tp = Vec::new();
        assert!(tick_single_npc_combat(&world_data, &store, &mut state, boss_id, 3_000, &mut out_tp));
        let bsnap = state.hot_world.get_entity(boss_id).unwrap();
        assert_eq!((bsnap.x.round() as i32, bsnap.y.round() as i32), (tx, ty),
            "raid boss at fail_count=10->11 and dist<1000 must anti-glitch teleport onto target");
        assert!(!state.npc_world.npc_pathfind_fails.contains_key(&boss_id));

        // NEW-4.2: periodic 60s raid-boss hate randomize defers tick cleanly when target switches.
        let summon_tmpl = Arc::clone(&state.npc_world.npcs.get(&boss_id).unwrap().template);
        state.npc_world.npcs.insert(speller_id, super::super::npc_world::NpcInstance {
            id: speller_id, template: summon_tmpl, blueprint: None, home_x: 140, home_y: 8, home_z: 0, head: 0,
            dead: false, state_attack: false, state_run: false, show_summon_animation: false,
            combat: None, spoil: None, sown: None,
        });
        state.npc_world.summons.insert(
            speller_id,
            super::super::summon::SummonState::new_servitor(
                i64::from(player_id), 1128, super::super::summon::SummonControlMode::Follow, true,
                600_000, 600_000, 1_000, 1_000, 0, 0, 0, 0, 0, 0,
            ),
        );
        state.npc_world.npc_hate.remove(&boss_id);
        state.npc_world.record_npc_hate(boss_id, player_id, 500.0);
        state.npc_world.record_npc_hate(boss_id, speller_id, 100.0);
        state.hot_world.set_position(boss_id, 136.0, 8.0, 0.0);
        state.hot_world.set_position(player_id, 150.0, 8.0, 0.0); // in melee range
        state.hot_world.set_position(speller_id, 140.0, 8.0, 0.0);
        if let Some(c) = state.npc_world.npcs.get_mut(&boss_id).and_then(|n| n.combat.as_mut()) {
            c.target_id = player_id;
            c.combat_start_at_ms = 0;
            c.swing_end_ms = 0;
            c.pending_hit = None;
        }
        // Pick a seed whose first shuffle swaps player_id (500) and speller_id (100).
        let mut swap_seed = 0u64;
        for s in 1..100u64 {
            let r = l2_hot_combat_core::CombatRng::new(s).next_f64();
            if (r.clamp(0.0, 0.999_999_9) * 2.0) as usize == 0 {
                let mut probe = l2_hot_combat_core::CombatRng::new(s);
                let first = probe.next_f64();
                let second = probe.next_f64();
                if first < l2_hot_world_core::npc_ai::RAID_BOSS_RANDOMIZE_CHANCE
                    && (second.clamp(0.0, 0.999_999_9) * 2.0) as usize == 0
                {
                    swap_seed = s;
                    break;
                }
            }
        }
        assert!(swap_seed > 0, "must find deterministic swap seed");
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(swap_seed);
        state.npc_world.npc_next_randomize_hate_ms.insert(boss_id, 5_000);
        let mut out_rand = Vec::new();
        assert!(tick_single_npc_combat(&world_data, &store, &mut state, boss_id, 5_000, &mut out_rand));
        assert_eq!(
            state.npc_world.npcs.get(&boss_id).and_then(|n| n.combat).map(|c| c.target_id),
            Some(speller_id),
            "raid boss 60s randomize must switch top target"
        );
        assert!(
            !out_rand.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, f) if unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x05))),
            "switched target must return before swinging at stale pre-shuffle target"
        );
    }

    #[test]
    fn new4_summon_aggro_hate_cap_remove_if_and_16_fail_cap() {
        let (world_data, store, mut state, player_id, mob_id, helper_id) =
            test_world_state_seeded(1000.0, 20, 0, 0, 78);
        // NEW-4.9: MAX_NPC_HATE_ENTRIES eviction cap keeps highest-hate entries.
        let cap = l2_hot_world_core::npc_ai::MAX_NPC_HATE_ENTRIES;
        for i in 1..=(cap as u32 + 5) {
            state.npc_world.record_npc_hate(mob_id, 500 + i, f64::from(i * 10));
        }
        assert_eq!(state.npc_world.npc_hate[&mob_id].len(), cap);
        assert_eq!(state.npc_world.get_npc_hate(mob_id, 501), 0.0, "lowest-hate entry must be evicted");
        assert!(state.npc_world.get_npc_hate(mob_id, 500 + cap as u32 + 5) > 0.0);

        // NEW-4.9: RemoveAllHateInfoIF conditions (`Below`, `BeyondDistSq`, `Invalid`, `All`).
        state.npc_world.npc_hate.remove(&mob_id);
        state.npc_world.record_npc_hate(mob_id, 1, 50.0);
        state.npc_world.record_npc_hate(mob_id, 2, 200.0);
        state.npc_world.record_npc_hate(mob_id, 3, 500.0);
        state.npc_world.remove_npc_hate_if(
            mob_id,
            super::super::npc_world::HateClearCondition::Below(100.0),
            |_| Some((0.0, 0.0, 0.0)),
        );
        assert_eq!(state.npc_world.get_npc_hate(mob_id, 1), 0.0);
        assert_eq!(state.npc_world.get_npc_hate(mob_id, 2), 200.0);
        state.npc_world.remove_npc_hate_if(
            mob_id,
            super::super::npc_world::HateClearCondition::BeyondDistSq {
                origin: (0.0, 0.0, 0.0),
                max_dist_sq: 100.0 * 100.0,
            },
            |id| match id {
                2 => Some((50.0, 0.0, 0.0)),
                3 => Some((500.0, 0.0, 0.0)),
                _ => None,
            },
        );
        assert_eq!(state.npc_world.get_npc_hate(mob_id, 2), 200.0);
        assert_eq!(state.npc_world.get_npc_hate(mob_id, 3), 0.0);
        state.npc_world.remove_npc_hate_if(
            mob_id,
            super::super::npc_world::HateClearCondition::Invalid,
            |_| None,
        );
        assert!(!state.npc_world.npc_hate.contains_key(&mob_id));

        // NEW-4.5: live player summon pulls hostile NPC aggro (owner FakeDeath does not hide pet).
        let summon_id = 77_001u32;
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: summon_id, flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC, hp: 500.0, max_hp: 500.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: 110.0, y: 100.0, z: 0.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        let owner_char_id = i64::from(player_id);
        let summon_tmpl = Arc::clone(&state.npc_world.npcs.get(&helper_id).unwrap().template);
        state.npc_world.npcs.insert(summon_id, super::super::npc_world::NpcInstance {
            id: summon_id,
            template: summon_tmpl, blueprint: None, home_x: 110, home_y: 100, home_z: 0, head: 0,
            dead: false, state_attack: false, state_run: false, show_summon_animation: false,
            combat: None, spoil: None, sown: None,
        });
        state.npc_world.summons.insert(
            summon_id,
            super::super::summon::SummonState::new_servitor(
                owner_char_id,
                1128,
                super::super::summon::SummonControlMode::Follow,
                true,
                600_000,
                600_000,
                1_000,
                1_000,
                0,
                0,
                0,
                0,
                0,
                0,
            ),
        );
        state.hot_world.set_flags(mob_id, FLAG_ALIVE | l2_hot_world_core::FLAG_NPC | FLAG_HOSTILE);
        state.hot_world.set_aggro_state(mob_id, 500.0, 0);
        state.hot_world.set_position(mob_id, 100.0, 100.0, 0.0);
        state.aoi_grid.upsert(mob_id, 100.0, 100.0);
        // Move player far away so only the summon is inside mob_id's aggro radius.
        state.hot_world.set_position(player_id, 5_000.0, 5_000.0, 0.0);
        // Negative control: dead pet must NOT pull hostile NPC aggro.
        state.npc_world.summons.get_mut(&summon_id).unwrap().pet_dead = true;
        let mut out_dead = Vec::new();
        tick_npc_aggro(&mut state, 10_000, &mut out_dead);
        assert!(
            state.npc_world.npcs.get(&mob_id).unwrap().combat.is_none(),
            "dead pet must not pull hostile NPC aggro"
        );
        // Positive control: live summon pulls hostile NPC aggro.
        state.npc_world.summons.get_mut(&summon_id).unwrap().pet_dead = false;
        let mut out_aggro = Vec::new();
        tick_npc_aggro(&mut state, 10_000, &mut out_aggro);
        assert_eq!(
            state.npc_world.npcs.get(&mob_id).and_then(|n| n.combat).map(|c| c.target_id),
            Some(summon_id),
            "hostile NPC must aggro a live player summon inside aggro radius"
        );

        // NEW-4.9: non-raid NPC drops target after > 16 consecutive pathfind failures.
        let (rx, ry) = (l2_geodata_core::region_x_of(200), l2_geodata_core::region_y_of(200));
        let mut wall_idx = vec![0i32; 65_536];
        let mut bytes = vec![0u8, 0u8, 0u8];
        let closed_off = bytes.len() as i32;
        bytes.push(1u8);
        for _ in 0..64 {
            bytes.extend_from_slice(&0u16.to_le_bytes());
        }
        wall_idx[2 << 8] = closed_off;
        wall_idx[4 << 8] = closed_off;
        wall_idx[(3 << 8) + 1] = closed_off;
        wall_idx[(2 << 8) + 1] = closed_off;
        wall_idx[(4 << 8) + 1] = closed_off;
        state.geodata.register_test_region(rx, ry, wall_idx, bytes).unwrap();
        state.hot_world.set_position(mob_id, 136.0, 8.0, 0.0);
        state.hot_world.set_position(summon_id, 400.0, 8.0, 0.0);
        if let Some(n) = state.npc_world.npcs.get_mut(&mob_id) {
            n.home_x = 136;
            n.home_y = 8;
            n.home_z = 0;
            if let Some(c) = n.combat.as_mut() {
                c.combat_start_at_ms = 0;
                c.swing_end_ms = 0;
            }
        }
        state.npc_world.npc_pathfind_fails.insert(mob_id, 16);
        let mut out_drop = Vec::new();
        assert!(!tick_single_npc_combat(&world_data, &store, &mut state, mob_id, 11_000, &mut out_drop),
            "non-raid mob exceeding 16 pathfind failures must drop target");
        assert!(state.npc_world.npcs.get(&mob_id).unwrap().combat.is_none());

        // NEW-4.9: hollow-ring minion spawn validation with loaded geodata.
        let ring_idx = vec![0i32; 65_536];
        let ring_bytes = vec![0u8, 0u8, 0u8];
        state.geodata.register_test_region(rx, ry, ring_idx, ring_bytes).unwrap();
        let minion_tmpl = Arc::clone(&state.npc_world.npcs.get(&helper_id).unwrap().template);
        state.npc_world.leader_minion_defs.insert(90_001, Arc::from(vec![super::super::npc_world::ResolvedMinionSpec {
            template: minion_tmpl, min: 3, max: 3, respawn_sec: 0, respawn_jitter_sec: 0,
            coords: Vec::new(), offsets: Vec::new(), aggro_radius: 500.0,
            clan_name: Arc::from(""), help_radius: 0.0, has_spoils: false,
        }]));
        let spawned = super::super::npc_world::spawn_minions_for_leader_with_geo(
            mob_id, 90_001, 500, 500, 0, crate::data_loader::SpawnPeriod::Always,
            &mut state.npc_world, &mut state.hot_world, &mut state.aoi_grid, Some(&mut state.geodata),
        );
        assert_eq!(spawned.len(), 3);
        for (_, mx, my) in spawned {
            let ox = mx - 500;
            let oy = my - 500;
            assert!((-200..=-51).contains(&ox) || (50..=199).contains(&ox), "ox={ox} outside hollow ring");
            assert!((-200..=-51).contains(&oy) || (50..=199).contains(&oy), "oy={oy} outside hollow ring");
        }

        // Negative control: when ALL 10 hollow-ring attempts fail bidirectional geo validation,
        // minion falls back to leader coords (500, 500) instead of spawning inside a wall.
        let mut all_closed_bytes = vec![1u8];
        for _ in 0..64 {
            all_closed_bytes.extend_from_slice(&0u16.to_le_bytes()); // z=0, nswe=0
        }
        let all_closed_idx = vec![0i32; 65_536];
        state.geodata.register_test_region(rx, ry, all_closed_idx, all_closed_bytes).unwrap();
        let leader2 = 90_002u32;
        let fallback_spawned = super::super::npc_world::spawn_minions_for_leader_with_geo(
            leader2, 90_001, 500, 500, 0, crate::data_loader::SpawnPeriod::Always,
            &mut state.npc_world, &mut state.hot_world, &mut state.aoi_grid, Some(&mut state.geodata),
        );
        assert_eq!(fallback_spawned.len(), 3);
        for (_, mx, my) in fallback_spawned {
            assert_eq!((mx, my), (500, 500), "all-failed hollow ring must fall back to leader coords");
        }

        // Wall-rejection control: block everything east of x=512 (blocks x >= 4);
        // every spawned minion MUST land strictly west of the wall (`mx < 512`).
        let mut east_wall_bytes = vec![0u8, 0u8, 0u8];
        let e_closed_off = east_wall_bytes.len() as i32;
        east_wall_bytes.push(1u8);
        for _ in 0..64 {
            east_wall_bytes.extend_from_slice(&0u16.to_le_bytes());
        }
        let mut east_wall_idx = vec![0i32; 65_536];
        for bx in 4..8 {
            for by in 0..8 {
                east_wall_idx[(bx << 8) + by] = e_closed_off;
            }
        }
        state.geodata.register_test_region(rx, ry, east_wall_idx, east_wall_bytes).unwrap();
        let leader3 = 90_003u32;
        let west_spawned = super::super::npc_world::spawn_minions_for_leader_with_geo(
            leader3, 90_001, 500, 500, 0, crate::data_loader::SpawnPeriod::Always,
            &mut state.npc_world, &mut state.hot_world, &mut state.aoi_grid, Some(&mut state.geodata),
        );
        assert_eq!(west_spawned.len(), 3);
        for (_, mx, _my) in west_spawned {
            assert!(mx < 512, "minion spawned inside east wall at mx={mx}");
        }
    }

    #[test]
    fn pick_random_nearby_npc_3d_respects_siege_hq_attackability() {
        let (_world_data, _store, mut state, player_id, mob_id, _helper_id) =
            test_world_state(500.0);
        let hq_owner_clan = 8001i64;
        let rival_clan = 8002i64;
        let hq_oid = 950_001u32;

        // Place player at origin, Siege HQ at (100, 0, 0), and remove default mob initially.
        let _ = state.hot_world.set_position(player_id, 0.0, 0.0, 0.0);
        let mob_tmpl = Arc::clone(&state.npc_world.npcs[&mob_id].template);
        state.aoi_grid.remove(mob_id);
        state.npc_world.npcs.remove(&mob_id);
        state.hot_world.remove_entity(mob_id);
        let spawn_npc = |state: &mut WorldState, oid: u32, x: f32, y: f32, z: f32| {
            state.npc_world.npcs.insert(
                oid,
                NpcInstance {
                    id: oid,
                    template: Arc::clone(&mob_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: x as i32,
                    home_y: y as i32,
                    home_z: z as i32,
                },
            );
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: oid,
                    flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                    hp: 50_000.0,
                    max_hp: 50_000.0,
                    mp: 0.0,
                    max_mp: 0.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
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
            state.aoi_grid.upsert(oid, f64::from(x), f64::from(y));
        };
        spawn_npc(&mut state, hq_oid, 100.0, 0.0, 0.0);
        state.npc_world.siege_runtime.hqs.insert(
            (1, hq_owner_clan),
            super::super::siege::SiegeHqState {
                #[cfg(feature = "bots")]
                fallen_at: None,
                #[cfg(feature = "bots")]
                hit_at: None,
                x: 100.0,
                y: 0.0,
                z: 0.0,
                alive: true,
                clan_name: "HeadlessHqOwner".to_string(),
            },
        );
        state
            .npc_world
            .siege_runtime
            .hq_by_object_id
            .insert(hq_oid, (1, hq_owner_clan));

        // Only HQ nearby: clanless and owning clan must get None; rival clan picks HQ.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 0;
        assert_eq!(
            pick_random_nearby_npc_3d(&mut state, None, player_id, 0.0, 0.0, 0.0, 500.0),
            None,
            "confused clanless player must not be redirected to Siege HQ"
        );
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = hq_owner_clan;
        assert_eq!(
            pick_random_nearby_npc_3d(&mut state, None, player_id, 0.0, 0.0, 0.0, 500.0),
            None,
            "confused owning-clan player must not be redirected to own Siege HQ"
        );
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = rival_clan;
        assert_eq!(
            pick_random_nearby_npc_3d(&mut state, None, player_id, 0.0, 0.0, 0.0, 500.0),
            Some(hq_oid),
            "confused rival-clan player must still be eligible for alive Siege HQ"
        );

        // Dead HQ is excluded even for rival clan.
        state
            .npc_world
            .siege_runtime
            .hqs
            .get_mut(&(1, hq_owner_clan))
            .unwrap()
            .alive = false;
        assert_eq!(
            pick_random_nearby_npc_3d(&mut state, None, player_id, 0.0, 0.0, 0.0, 500.0),
            None,
            "dead Siege HQ must not be selected even for rival clan"
        );
        state
            .npc_world
            .siege_runtime
            .hqs
            .get_mut(&(1, hq_owner_clan))
            .unwrap()
            .alive = true;

        // Add a normal attackable NPC nearby: clanless and owning clan must always pick it (never HQ).
        let normal_oid = 950_002u32;
        spawn_npc(&mut state, normal_oid, 120.0, 0.0, 0.0);
        for (clan_id, label) in [(0i64, "clanless"), (hq_owner_clan, "owner_clan")] {
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
            for _ in 0..32 {
                assert_eq!(
                    pick_random_nearby_npc_3d(&mut state, None, player_id, 0.0, 0.0, 0.0, 500.0),
                    Some(normal_oid),
                    "{label} confused player must pick normal NPC and never HQ"
                );
            }
        }

        // Positive control: rival clan can pick BOTH the alive HQ and the normal NPC.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = rival_clan;
        let mut saw_hq = false;
        let mut saw_normal = false;
        for _ in 0..64 {
            match pick_random_nearby_npc_3d(&mut state, None, player_id, 0.0, 0.0, 0.0, 500.0) {
                Some(id) if id == hq_oid => saw_hq = true,
                Some(id) if id == normal_oid => saw_normal = true,
                other => panic!("unexpected candidate {other:?}"),
            }
            if saw_hq && saw_normal {
                break;
            }
        }
        assert!(saw_hq && saw_normal, "rival clan must be able to pick both HQ and normal NPC");
    }
}
