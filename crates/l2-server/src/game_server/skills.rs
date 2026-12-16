//! Hot-world skill casting: `SkillUse` validation, approach, `SkillStarted`,
//! `MagicSkillLaunched`, MP consumption, and magic damage execution.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_magic_skill_canceld,
    encode_magic_skill_launched, encode_move_to_pawn, encode_revive, encode_skill_duration_bar,
    encode_skill_started, encode_social_action, encode_stop_move, ConsoleParam,
};
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_hot_combat_core::{
    action_stop_coords, calc_death_link_power, calc_fatal_power, calc_melee_damage,
    calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms, distance_2d, js_round,
    magic_critical_rate, movement_stop_radius, physical_skill_crit_rate, resolve_magic_skill_hit,
    roll_critical, DamageTrait, MagicSkillAttacker, MagicSkillDefender, PlayerCombatStats,
};
use l2_cold_world_core::hit_rules::calc_drain_heal;
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
use l2_c4_rules_core::calc_resurrect_restore_pct;
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic};

use super::combat::{
    cancel_player_attack_and_approach, enter_npc_combat, enter_player_combat_stance,
    APPROACH_REPATH_INTERVAL_MS, WORLD_CLIENT_VIEW_RADIUS,
};
use super::*;

const CONSOLE_DEPLETED_MP: i32 = 24;
const CONSOLE_ACTOR_HIT: i32 = 35;
const CONSOLE_USED_SKILL: i32 = 46;
const CONSOLE_INCORRECT_TARGET: i32 = 109;
const MAGIC_LAUNCH_LEAD_THRESHOLD_MS: u64 = 420;
const MAGIC_LAUNCH_LEAD_MS: u64 = 400;

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerSkillApproach {
    pub skill_id: i32,
    pub target_id: u32,
    pub cast_range: f64,
    pub ctrl: bool,
    pub next_repath_ms: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerActiveCast {
    pub skill_id: u32,
    pub skill_level: i32,
    pub target_id: u32,
    pub magic_skill: bool,
    /// Skill semantic trait read by `HitRules.targetModifier` (element for
    /// magic, bow/dagger for physical skills).
    pub trait_kind: DamageTrait,
    pub mp_cost: f64,
    pub hp_cost: f64,
    pub power: f64,
    /// `semantic.base_crit_rate`: physical-skill critical base rate (15 for
    /// Sonic Rage 345/Force Rage 346/Earthquake 347/Spoil Crush 348/Shock Blast
    /// 361/Armor Crush 362; 0 for other skills).
    pub base_crit_rate: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub rolls_magic_level: bool,
    pub is_enemy_target: bool,
    pub is_damage_skill: bool,
    pub is_effect_skill: bool,
    pub is_spoil: bool,
    pub is_sweep: bool,
    pub spoil_on_hit: bool,
    pub is_drain_skill: bool,
    pub is_cleanse_skill: bool,
    pub is_create_item_skill: bool,
    /// `semantic.over_hit`: this skill is eligible for the C4 overhit EXP bonus.
    pub over_hit: bool,
    /// `semantic.skill_type == "resurrect"`: revives a dead `corpse_player` target.
    pub is_resurrect_skill: bool,
    /// Resurrection restore percentage (`skill.power`, e.g. 20/30/.../70).
    pub resurrect_percent: f64,
    pub is_summon_skill: bool,
    pub absorb_part: f64,
    pub absorb_abs: f64,
    /// Required reagent for DAMAGE/EFFECT/HEAL_PERCENT/SIEGE_FLAG casts
    /// (0/0 when the skill has none); validated before cast, consumed at landing.
    pub consume_item_id: u32,
    pub consume_item_count: i64,
    pub summon_npc_template_id: u32,
    pub summon_item_id: u32,
    pub summon_item_count: i64,
    pub is_corpse_target: bool,
    pub launch_at_ms: Option<u64>,
    pub launched: bool,
    pub land_at_ms: u64,
    pub cool_end_ms: u64,
    pub landed: bool,
}

fn is_self_centered_skill(semantic: &SkillSemantic) -> bool {
    matches!(
        semantic.target.as_str(),
        "self" | "party" | "ally" | "corpse_ally"
    ) || semantic.source_target.as_deref() == Some("aura")
}

fn is_corpse_target_kind(target_kind: &str) -> bool {
    matches!(
        target_kind,
        "corpse_mob" | "corpse_player" | "corpse_pet" | "corpse_ally"
    )
}

/// Single-target player resurrection skills wired by the hot runtime. Mass
/// `corpse_ally` (1254) and pet `corpse_pet` (2179) are explicitly rejected
/// instead of being silently treated as single-target casts; scroll-style
/// `corpse_player` skills (2014/2049/2062) use their base recovery.
fn is_supported_resurrect_skill(skill_id: u32) -> bool {
    matches!(skill_id, 1016 | 2014 | 2049 | 2062)
}

fn is_damage_skill_type(skill_type: &str) -> bool {
    matches!(
        skill_type,
        "damage" | "damageEffect" | "deathLink" | "fatal" | "blow" | "charge"
    )
}

fn is_effect_skill_type(skill_type: &str) -> bool {
    matches!(
        skill_type,
        "effect" | "damageEffect" | "hot" | "manaHot" | "healHot"
    )
}

fn is_drain_skill_type(skill_type: &str) -> bool {
    skill_type == "drain"
}

fn is_cleanse_skill_type(skill_type: &str) -> bool {
    matches!(skill_type, "cleanse" | "healCleanse")
}

/// Required reagent (item_id, count) for a cast: semantic override first, then
/// the level record from active skill data (e.g. Mana Regeneration 1047
/// consumes Spirit Ore 3031, 7/9/12/15 by level).
fn skill_item_requirement(
    semantic: &SkillSemantic,
    level_def: &crate::data_loader::SkillLevelDef,
) -> (u32, i64) {
    let sem_id = semantic
        .item_consume_id
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v as u32)
        .unwrap_or(0);
    let sem_count = semantic
        .item_consume_count
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v as i64)
        .unwrap_or(0);
    let level_id = level_def.item_id.max(0) as u32;
    let level_count = i64::from(level_def.item_count.max(0));
    let id = if sem_id > 0 { sem_id } else { level_id };
    let count = if sem_count > 0 { sem_count } else { level_count };
    (id, count)
}

/// JS Attack.shouldConsumeSkillItems: only DAMAGE, EFFECT, HEAL_PERCENT and
/// SIEGE_FLAG casts consume generic reagents (summons use their own path).
/// Resurrection scrolls 2014/2049/2062 are item-skill casts in JS
/// (`Backpack.useResurrectionItem` spends the scroll at cast start), so the
/// native skill-path scroll casts consume the same item (737/3936/3959) at
/// landing; 1016 has no reagent and 1254/2179 are rejected before casting.
fn should_consume_skill_items(skill_type: &str) -> bool {
    matches!(
        skill_type,
        "damage" | "effect" | "healPercent" | "siegeFlag" | "resurrect"
    )
}

fn has_required_skill_items(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    item_id: u32,
    count: i64,
) -> bool {
    if item_id == 0 || count <= 0 {
        return true;
    }
    let Ok(st) = store.lock() else {
        return false;
    };
    st.character_by_id(char_id).is_some_and(|ch| {
        ch.items
            .iter()
            .filter(|it| it.self_id == item_id)
            .map(|it| it.amount)
            .sum::<i64>()
            >= count
    })
}

fn rolls_magic_level(semantic: &SkillSemantic, magic: bool) -> bool {
    let offensive = semantic.target != "self" && semantic.effect_type.as_deref() != Some("buff");
    magic
        && offensive
        && semantic.skill_type != "blow"
        && !matches!(
            semantic.skill_type.as_str(),
            "effect"
                | "damageEffect"
                | "cancel"
                | "bane"
                | "aggroRemove"
                | "aggroReduceChar"
        )
}

fn effective_skill_power(
    semantic: &SkillSemantic,
    base_power: f64,
    cur_hp: f64,
    max_hp: f64,
) -> f64 {
    match semantic.skill_type.as_str() {
        "deathLink" => calc_death_link_power(base_power, cur_hp, max_hp),
        "fatal" => calc_fatal_power(base_power, cur_hp, max_hp),
        _ => base_power,
    }
}

pub(super) fn resolve_known_skill<'a>(
    world_data: &'a LoadedWorldData,
    session: &ConnSession,
    skill_id: i32,
) -> Option<(i32, &'a crate::data_loader::SkillDef, &'a crate::data_loader::SkillLevelDef, SkillSemantic)> {
    let skill_u32 = u32::try_from(skill_id).ok()?;
    let &(level, db_passive) = session.known_skills.get(&skill_id)?;
    let def = world_data.skill_def(skill_u32)?;
    if db_passive || def.passive {
        return None;
    }
    let level_def = def.resolve_level_def(level)?;
    let semantic = resolve_rule(
        skill_id,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    Some((level_def.level, def, level_def, semantic))
}

fn target_is_valid(
    state: &WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    semantic: &SkillSemantic,
    ctrl: bool,
) -> Result<(f64, f64, f64, f64), Option<i32>> {
    if target_id == player_id {
        if (semantic.target == "enemy" && semantic.source_target.as_deref() != Some("aura"))
            || is_corpse_target_kind(&semantic.target)
        {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            return Err(None);
        };
        if (psnap.flags & FLAG_ALIVE) == 0 {
            return Err(None);
        }
        return Ok((
            f64::from(psnap.x),
            f64::from(psnap.y),
            f64::from(psnap.z),
            0.0,
        ));
    }

    let Some(session) = state.sessions.get(&conn_id) else {
        return Err(None);
    };
    let target_i64 = i64::from(target_id);
    if session.known_bots.contains(&target_i64) {
        // Corpse-target skills only accept their own corpse domain; bot corpses
        // are not player resurrection targets (and cannot be revived by scrolls).
        if semantic.target == "corpse_mob" || semantic.target == "corpse_player" {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        // Bot targets: offensive skills only (bots have no effect store yet).
        if semantic.target != "enemy" {
            return Err(None);
        }
        // Neutral bots need an explicit Ctrl/force cast or a hostile relation.
        let viewer_clan = session.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
        if !ctrl
            && !super::bot_visibility::bot_relation_attackable(state, viewer_clan, target_i64)
        {
            return Err(None);
        }
        if semantic.undead_only {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some((x, y, z, radius)) = super::bot_visibility::bot_skill_target(state, target_id)
        else {
            return Err(None);
        };
        return Ok((x, y, z, radius));
    }
    if session.known_npcs.contains(&target_id) {
        // Player resurrection skills (1016/2014/2049/2062) only target playable
        // corpses. Reject NPC/summon corpses before the cast starts so a scroll
        // reagent can never be consumed for a target that cannot be revived.
        if semantic.target == "corpse_player" {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some(npc) = state.npc_world.npcs.get(&target_id) else {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        };
        let Some(tsnap) = state.hot_world.get_entity(target_id) else {
            return Err(None);
        };
        let corpse_target = is_corpse_target_kind(&semantic.target);
        if semantic.target == "corpse_mob" && !npc.template.is_attackable() {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        if corpse_target != npc.dead {
            return Err(None);
        }
        if semantic.target == "enemy" && !npc.template.is_attackable() && !ctrl {
            return Err(None);
        }
        if semantic.target == "friendly" && npc.template.is_attackable() {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        if semantic.undead_only && !npc.template.undead {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        return Ok((
            f64::from(tsnap.x),
            f64::from(tsnap.y),
            f64::from(tsnap.z),
            npc.template.radius,
        ));
    }

    if session.known_actors.contains(&target_i64) {
        // Corpse-mob skills consume monster corpses only; living players,
        // bots and player corpses are not valid targets in C4.
        if semantic.target == "corpse_mob" {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        if semantic.target == "enemy" {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        // A player resurrection target must have a live player session; a dead
        // actor with no connection (for example a bot actor or a disconnected
        // corpse) is rejected before casting instead of consuming a scroll later.
        if semantic.target == "corpse_player" && !state.char_to_conn.contains_key(&target_i64) {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some(tsnap) = state.hot_world.get_entity(target_id) else {
            return Err(None);
        };
        let dead = (tsnap.flags & FLAG_ALIVE) == 0;
        let corpse_target = is_corpse_target_kind(&semantic.target);
        if corpse_target != dead {
            return Err(None);
        }
        return Ok((
            f64::from(tsnap.x),
            f64::from(tsnap.y),
            f64::from(tsnap.z),
            0.0,
        ));
    }

    Err(None)
}

fn target_alive_for_cast(state: &WorldState, player_id: u32, target_id: u32, corpse_target: bool) -> bool {
    if target_id == player_id {
        return state
            .hot_world
            .get_entity(player_id)
            .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
    }
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        return state.hot_world.get_entity(target_id).is_some() && (npc.dead == corpse_target);
    }
    state
        .hot_world
        .get_entity(target_id)
        .is_some_and(|s| ((s.flags & FLAG_ALIVE) == 0) == corpse_target)
}

fn begin_skill_approach(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: i32,
    target_id: u32,
    cast_range: f64,
    ctrl: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return;
    };
    let Some((run_speed, walk_speed, walking, prev_head)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            s.actor
                .as_ref()
                .map(|a| (a.run_speed, a.walk_speed, s.walking, a.head))
        })
    else {
        return;
    };

    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let pz = f64::from(psnap.z);
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let tz = f64::from(tsnap.z);

    let move_radius = movement_stop_radius(cast_range);
    let (stop_x, stop_y, stop_z) = action_stop_coords(px, py, pz, tx, ty, tz, move_radius, true);

    let new_head = compute_l2_heading(tx - px, ty - py, prev_head);
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(actor) = session.actor.as_mut() {
            actor.head = new_head;
        }
        session.skill_approach = Some(PlayerSkillApproach {
            skill_id,
            target_id,
            cast_range,
            ctrl,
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

    let move_pkt = encode_move_to_pawn(
        player_id as i32,
        target_id as i32,
        move_radius.round() as i32,
        f64_to_i32(px),
        f64_to_i32(py),
        f64_to_i32(pz),
        f64_to_i32(tx),
        f64_to_i32(ty),
        f64_to_i32(tz),
    );
    broadcast_to_player_and_viewers(state, conn_id, &move_pkt, outbound);
}

#[allow(clippy::too_many_arguments)]
fn begin_skill_cast(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: u32,
    skill_level: i32,
    target_id: u32,
    def: &crate::data_loader::SkillDef,
    level_def: &crate::data_loader::SkillLevelDef,
    semantic: &SkillSemantic,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let Some((actor_name, cast_spd, atk_spd, caster_wit, mods)) =
        state.sessions.get(&conn_id).and_then(|s| {
        let a = s.actor.as_ref()?;
        let mods = super::effects::compute_modifiers(&s.effects, now_ms);
        Some((a.name.clone(), a.cast_spd, a.combat.atk_spd, a.combat.wit, mods))
    }) else {
        return;
    };

    let base_mp = semantic.mp_consume.unwrap_or(level_def.mp);
    let magic_skill = semantic.is_magic.unwrap_or(def.spell);
    let mp_mul = if magic_skill {
        mods.magic_mp_consume_mul
    } else {
        mods.physical_mp_consume_mul
    };
    let mp_cost = calc_skill_mp_cost(base_mp, mp_mul, 1.0);
    if f64::from(psnap.mp) < mp_cost {
        let msg = encode_console_text(CONSOLE_DEPLETED_MP, &[]);
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        return;
    }

    let is_summon_skill = semantic.skill_type == "summon";
    let (summon_npc_template_id, summon_item_id, summon_item_count) = if is_summon_skill {
        match super::summon::validate_summon_use(
            world_data,
            store,
            state,
            i64::from(player_id),
            def,
            level_def,
            semantic,
        ) {
            Ok(v) => (v.npc_template_id, v.item_id, v.item_count),
            Err(reason) => {
                super::summon::send_summon_rejection(
                    state,
                    conn_id,
                    player_id as i32,
                    &actor_name,
                    reason,
                    outbound,
                );
                return;
            }
        }
    } else {
        (0, 0, 0)
    };

    // `Attack.beginRemoteCast`: an enabled auto shot is charged before the
    // cast time is computed; a loaded spiritshot also scales magic hit time
    // and the next-action cooldown by 0.70 below.
    super::shots::charge_shot_for_skill(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        magic_skill,
        semantic.ss_boost.unwrap_or(0.0),
        outbound,
    );
    let cast_spiritshot = super::shots::loaded_shots(state, conn_id).spiritshot;

    let speed = if magic_skill {
        f64::from(cast_spd)
    } else {
        f64::from(atk_spd)
    };
    let base_hit_time = semantic.hit_time.unwrap_or(f64::from(def.hit_time));
    let hit_time_f64 = calc_skill_hit_time(
        base_hit_time,
        speed,
        magic_skill,
        cast_spiritshot,
        semantic.static_hit_time,
    );
    let hit_time_wire = js_num_to_wire_i32(hit_time_f64);
    let hit_time_ms = hit_time_f64.round().max(0.0) as u64;

    let base_reuse = semantic
        .reuse_time
        .or_else(|| level_def.reuse.map(f64::from))
        .unwrap_or(f64::from(def.reuse));
    let (reuse_mul, reuse_div) = if magic_skill {
        (mods.m_reuse_mul, mods.m_reuse_div)
    } else {
        (mods.p_reuse_mul, mods.p_reuse_div)
    };
    let reuse_ms = calc_skill_reuse_ms(base_reuse, speed, semantic.static_reuse, reuse_mul, reuse_div);
    let reuse_wire = reuse_ms.min(i64::from(i32::MAX) as u64) as i32;

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session
            .skill_reuse_until
            .insert(skill_id, now_ms.saturating_add(reuse_ms));
        session
            .skill_reuse_duration_ms
            .insert(skill_id, reuse_ms);
        session.skill_reuse_level.insert(skill_id, skill_level);
    }

    let px = f64_to_i32(f64::from(psnap.x));
    let py = f64_to_i32(f64::from(psnap.y));
    let pz = f64_to_i32(f64::from(psnap.z));

    let started_pkt = encode_skill_started(
        player_id as i32,
        target_id as i32,
        skill_id as i32,
        skill_level,
        hit_time_wire,
        reuse_wire,
        px,
        py,
        pz,
    );
    broadcast_to_player_and_viewers(state, conn_id, &started_pkt, outbound);

    let bar_pkt = encode_skill_duration_bar(hit_time_wire, 0, hit_time_wire);
    queue_send(&mut state.sessions, conn_id, &bar_pkt, outbound);

    let used_msg = encode_console_text(
        CONSOLE_USED_SKILL,
        &[ConsoleParam::Skill {
            id: skill_id as i32,
            level: skill_level,
        }],
    );
    queue_send(&mut state.sessions, conn_id, &used_msg, outbound);

    let launch_at_ms = if magic_skill && hit_time_ms > MAGIC_LAUNCH_LEAD_THRESHOLD_MS {
        Some(now_ms.saturating_add(hit_time_ms - MAGIC_LAUNCH_LEAD_MS))
    } else {
        None
    };
    let land_at_ms = now_ms.saturating_add(hit_time_ms);
    let cool_ms = if semantic.next_action_attack {
        let base_cool = semantic.cool_time.unwrap_or(0.0).max(0.0);
        if base_cool <= 0.0 || semantic.static_hit_time {
            base_cool.round().max(0.0) as u64
        } else {
            let scaled = ((base_cool * 333.0) / speed.max(1.0)).floor().max(0.0);
            if magic_skill && cast_spiritshot {
                (scaled * l2_hot_combat_core::shots::cast_time_spiritshot_multiplier(true)).floor()
                    as u64
            } else {
                scaled as u64
            }
        }
    } else {
        0
    };

    let base_power = semantic.power.unwrap_or(level_def.power);
    let power = effective_skill_power(
        semantic,
        base_power,
        f64::from(psnap.hp),
        f64::from(psnap.max_hp),
    );
    let hp_cost = semantic.hp_consume.unwrap_or(level_def.hp).max(0.0);
    let is_enemy_target = semantic.target == "enemy";
    let is_damage_skill = is_damage_skill_type(&semantic.skill_type);
    let is_drain_skill = is_drain_skill_type(&semantic.skill_type);
    let is_drain_with_effect = is_drain_skill && semantic.effect.is_some();
    let is_effect_skill = is_effect_skill_type(&semantic.skill_type) || is_drain_with_effect;
    let is_cleanse_skill = is_cleanse_skill_type(&semantic.skill_type);
    let is_spoil = semantic.skill_type == "spoil";
    let is_sweep = semantic.skill_type == "sweep";
    let spoil_on_hit = semantic.spoil_on_hit;
    let is_create_item_skill = semantic.skill_type == "createItem";
    let is_resurrect_skill =
        semantic.skill_type == "resurrect" && is_supported_resurrect_skill(skill_id);
    // C4SkillEffects: skill 1016 (Resurrection) scales its base recovery by the
    // caster's effective WIT (baseStat WIT including gear/passive/buff modifiers);
    // 2014/2049/2062 use base power unchanged. `caster_wit` comes from the
    // refreshed actor combat view, which already folds equipment and effects.
    let resurrect_percent = if is_resurrect_skill {
        let resolved = l2_cold_world_core::resurrect::resurrect_recovery_percent(
            skill_id,
            u32::try_from(skill_level).unwrap_or(0),
            caster_wit,
        );
        resolved.unwrap_or(if skill_id == 1016 {
            calc_resurrect_restore_pct(power, caster_wit)
        } else {
            power
        })
    } else {
        0.0
    };
    let is_corpse_target = is_corpse_target_kind(&semantic.target);
    let magic_level = semantic.magic_level.unwrap_or(0.0);
    let base_crit_rate = semantic.base_crit_rate.unwrap_or(0.0);
    let level_depend = semantic.level_depend.unwrap_or(0.0);
    let rolls_magic = rolls_magic_level(semantic, magic_skill);
    let (consume_item_id, consume_item_count) = if should_consume_skill_items(&semantic.skill_type) {
        skill_item_requirement(semantic, level_def)
    } else {
        (0, 0)
    };

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.active_cast = Some(PlayerActiveCast {
            skill_id,
            skill_level,
            target_id,
            magic_skill,
            trait_kind: DamageTrait::from_trait_name(&semantic.trait_name),
            mp_cost,
            hp_cost,
            power,
            base_crit_rate,
            magic_level,
            level_depend,
            rolls_magic_level: rolls_magic,
            is_enemy_target,
            is_damage_skill,
            is_effect_skill,
            is_spoil,
            is_sweep,
            spoil_on_hit,
            is_drain_skill,
            is_cleanse_skill,
            is_create_item_skill,
            over_hit: semantic.over_hit,
            is_resurrect_skill,
            resurrect_percent,
            is_summon_skill,
            absorb_part: semantic.absorb_part,
            absorb_abs: semantic.absorb_abs,
            consume_item_id,
            consume_item_count,
            summon_npc_template_id,
            summon_item_id,
            summon_item_count,
            is_corpse_target,
            launch_at_ms,
            launched: false,
            land_at_ms,
            cool_end_ms: land_at_ms.saturating_add(cool_ms),
            landed: false,
        });
    }
}

/// Interrupts an in-flight cast (JS `Attack.abortCast`): clears the cast and
/// queued action state, broadcasts `MagicSkillCanceled` (0x49) and sends
/// `ActionFailed` to the caster. Returns `true` when a cast was in flight.
pub(super) fn interrupt_player_cast(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((player_id, was_casting)) = state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        Some((
            actor.char_id as u32,
            session.combat.active_cast.is_some(),
        ))
    }) else {
        return false;
    };
    if !was_casting {
        return false;
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.active_cast = None;
        session.combat.queued_skill = None;
        session.combat.queued_move = None;
    }
    let cancel = encode_magic_skill_canceld(player_id as i32);
    broadcast_to_player_and_viewers(state, conn_id, &cancel, outbound);
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
}

pub(super) fn handle_skill_use_request(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    ctrl: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    // Toggle skills (ToggleSkills.js) run outside the cast pipeline: re-cast
    // turns an active toggle off, otherwise it activates. Fake Death also
    // blocks ordinary actions here.
    if super::toggle_skills::handle_toggle_request(
        world_data, store, state, conn_id, skill_id, outbound,
    ) {
        return;
    }
    // Unsupported resurrection modes (mass corpse_ally 1254 / pet corpse_pet
    // 2179) are rejected explicitly before any active-skill requirement or cast
    // logic, so they cannot be mistaken for single-target resurrections or emit
    // unrelated reagent/requirement failures.
    if let Some((_, _, _, semantic)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| resolve_known_skill(world_data, s, skill_id))
    {
        if semantic.skill_type == "resurrect"
            && u32::try_from(skill_id).map_or(true, |id| !is_supported_resurrect_skill(id))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    }
    // Active-skill requirements (Attack.skillUseConditionFailure) reject before
    // the cast starts so no MP, cooldown or movement is spent.
    if super::skill_requirements::reject_if_unmet(
        world_data, store, state, conn_id, skill_id, outbound,
    ) {
        return;
    }
    let now_ms = state.wall_clock.now_ms();
    let Some((player_id, is_alive, is_moving, target_sel, is_blocked, reuse_until)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let pid = actor.char_id as u32;
            let psnap = state.hot_world.get_entity(pid)?;
            let alive = (psnap.flags & FLAG_ALIVE) != 0;
            let moving = (psnap.flags & FLAG_MOVING) != 0;
            let blocked = s.combat.active_cast.is_some() || s.combat.swing_end_ms > now_ms;
            let reuse_until = u32::try_from(skill_id)
                .ok()
                .and_then(|sid| s.skill_reuse_until.get(&sid).copied())
                .unwrap_or(0);
            Some((pid, alive, moving, s.target_id, blocked, reuse_until))
        })
    else {
        return;
    };

    if !is_alive {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let Some((skill_level, def, level_def, semantic)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| resolve_known_skill(world_data, s, skill_id))
    else {
        return;
    };

    // C4 Weight Penalty Lv3+ (skill 4270 physical/magic mute) blocks casts,
    // matching EffectRestrictions.canCast.
    if super::stat_sources::weight_penalty_blocks_combat_for(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    // C4 control/mute gating: control and silence block every cast; magicMute
    // blocks magic skills and physicalMute blocks physical skills (never normal
    // auto-attacks, TON14/L2Solo#193).
    let magic_skill = semantic.is_magic.unwrap_or(def.spell);
    let impairments = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::player_impairments(s, now_ms))
        .unwrap_or_default();
    if !l2_hot_combat_core::can_cast(&impairments, magic_skill) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    // C4 validates required reagents before the cast starts (e.g. Mana
    // Regeneration 1047 needs Spirit Ore 3031) and consumes them at landing.
    if should_consume_skill_items(&semantic.skill_type) {
        let (item_id, count) = skill_item_requirement(&semantic, level_def);
        if !has_required_skill_items(store, i64::from(player_id), item_id, count) {
            let actor_name = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
                .unwrap_or_default();
            super::summon::send_summon_rejection(
                state,
                conn_id,
                player_id as i32,
                &actor_name,
                "Not enough required items.",
                outbound,
            );
            return;
        }
    }

    let skill_u32 = skill_id as u32;
    let self_centered = is_self_centered_skill(&semantic);
    let target_u32 = if self_centered {
        player_id
    } else {
        let Some(tid) = target_sel.and_then(|id| u32::try_from(id).ok()) else {
            return;
        };
        tid
    };

    if reuse_until > now_ms {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if is_blocked {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.combat.queued_move = None;
            session.combat.queued_skill = Some((skill_id, ctrl));
        }
        return;
    }

    // Validate the target before stopping movement or cancelling an active
    // attack/approach: an invalid target must leave existing combat state alone.
    let (tx, ty, tz, _target_radius) = match target_is_valid(
        state,
        conn_id,
        player_id,
        target_u32,
        &semantic,
        ctrl,
    ) {
        Ok(coords) => coords,
        Err(Some(caption_id)) => {
            let msg = encode_console_text(caption_id, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        Err(None) => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    };

    // C4 peace-zone refusal (`SkillExec.handleUser`): an enemy skill against a
    // playable bot is refused when the caster or target stands in a peace zone
    // (checked after the Ctrl/relation permission gate, before cast start).
    let target_is_bot = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.known_bots.contains(&i64::from(target_u32)))
        && super::bot_visibility::is_bot_id(state, target_u32);
    if target_is_bot && semantic.target == "enemy" {
        if let Some(psnap) = state.hot_world.get_entity(player_id) {
            if super::pvp::refuse_peace_zone_attack(
                world_data,
                state,
                conn_id,
                player_id,
                (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
                (tx, ty, tz),
                outbound,
            ) {
                return;
            }
        }
    }

    // Spoil/Sweeper pre-cast gates (`SpoilSweep.castSpoil/castSweep` send
    // ActionFailed before any SkillStarted when the target is ineligible).
    if semantic.skill_type == "spoil"
        && !super::spoil_sweep::can_spoil(state, target_u32)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if semantic.skill_type == "sweep"
        && !super::spoil_sweep::validate_sweep_cast_target(state, player_id, target_u32)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    cancel_player_attack_and_approach(state, conn_id);
    if is_moving {
        let _ = state.hot_world.stop_movement(player_id);
        if let (Some(psnap), Some(head)) = (
            state.hot_world.get_entity(player_id),
            state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.head)),
        ) {
            let stop_pkt = encode_stop_move(
                player_id as i32,
                f64_to_i32(f64::from(psnap.x)),
                f64_to_i32(f64::from(psnap.y)),
                f64_to_i32(f64::from(psnap.z)),
                head,
            );
            broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
        }
    }

    if !self_centered {
        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            return;
        };
        let cast_range = semantic
            .cast_range
            .unwrap_or(f64::from(def.distance))
            .max(0.0);
        let dist = distance_2d(f64::from(psnap.x), f64::from(psnap.y), tx, ty);
        if dist > cast_range {
            begin_skill_approach(
                state,
                conn_id,
                player_id,
                skill_id,
                target_u32,
                cast_range,
                ctrl,
                now_ms,
                outbound,
            );
            return;
        }
    }

    // Geodata LOS decision: `l2-geodata-core` has no `.l2j` directory/file loader,
    // so when no geodata is loaded, JS `GeodataEngine.hasLineOfSight` returns `true`.
    begin_skill_cast(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        skill_u32,
        skill_level,
        target_u32,
        def,
        level_def,
        &semantic,
        now_ms,
        outbound,
    );
}

pub(super) fn tick_player_skill_approach(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    player_alive: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(mut approach) = state.sessions.get(&conn_id).and_then(|s| s.skill_approach) else {
        return;
    };
    if !player_alive {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        return;
    }

    let Some((skill_level, def, level_def, semantic)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| resolve_known_skill(world_data, s, approach.skill_id))
    else {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        return;
    };

    let Ok((tx, ty, _tz, _)) = target_is_valid(
        state,
        conn_id,
        player_id,
        approach.target_id,
        &semantic,
        approach.ctrl,
    ) else {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        return;
    };

    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let dist = distance_2d(px, py, tx, ty);
    if dist >= WORLD_CLIENT_VIEW_RADIUS {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        return;
    }

    if dist <= approach.cast_range {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        begin_skill_cast(
            world_data,
            store,
            state,
            conn_id,
            player_id,
            approach.skill_id as u32,
            skill_level,
            approach.target_id,
            def,
            level_def,
            &semantic,
            now_ms,
            outbound,
        );
    } else if now_ms >= approach.next_repath_ms {
        approach.next_repath_ms = now_ms.saturating_add(APPROACH_REPATH_INTERVAL_MS);
        begin_skill_approach(
            state,
            conn_id,
            player_id,
            approach.skill_id,
            approach.target_id,
            approach.cast_range,
            approach.ctrl,
            now_ms,
            outbound,
        );
    }
}

pub(super) fn tick_player_skill_cast(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    player_alive: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(mut cast) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.combat.active_cast)
    else {
        return;
    };

    if !player_alive {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.active_cast = None;
            s.combat.queued_skill = None;
        }
        return;
    }

    // A control/mute applied mid-cast aborts the cast (C4 interruptOnApply).
    let impairments = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::player_impairments(s, now_ms))
        .unwrap_or_default();
    if !l2_hot_combat_core::can_cast(&impairments, cast.magic_skill) {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.active_cast = None;
            s.combat.queued_skill = None;
        }
        let cancel = encode_magic_skill_canceld(player_id as i32);
        broadcast_to_player_and_viewers(state, conn_id, &cancel, outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if !cast.landed {
        if let Some(launch_at) = cast.launch_at_ms {
            if now_ms >= launch_at {
                cast.launch_at_ms = None;
                if !target_alive_for_cast(state, player_id, cast.target_id, cast.is_corpse_target) {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.combat.active_cast = None;
                    }
                    let cancel = encode_magic_skill_canceld(player_id as i32);
                    let fail = encode_action_failed();
                    broadcast_to_player_and_viewers(state, conn_id, &cancel, outbound);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                let launched_pkt = encode_magic_skill_launched(
                    player_id as i32,
                    cast.skill_id as i32,
                    cast.skill_level,
                    &[cast.target_id as i32],
                );
                broadcast_to_player_and_viewers(state, conn_id, &launched_pkt, outbound);
                cast.launched = true;
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = Some(cast);
                }
            }
        }

        if now_ms >= cast.land_at_ms {
            let Some(psnap) = state.hot_world.get_entity(player_id) else {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                return;
            };
            let target_in_view = state.hot_world.get_entity(cast.target_id).is_some_and(|ts| {
                distance_2d(
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    f64::from(ts.x),
                    f64::from(ts.y),
                ) < WORLD_CLIENT_VIEW_RADIUS
            });
            if !target_in_view
                || !target_alive_for_cast(state, player_id, cast.target_id, cast.is_corpse_target)
            {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                return;
            }

            // A resurrection cast must land on a connected player corpse; if the
            // target lost its session mid-cast, abort before consuming any scroll
            // reagent so the item is not spent on a no-op revive.
            if cast.is_resurrect_skill
                && !state
                    .char_to_conn
                    .contains_key(&i64::from(cast.target_id))
            {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            if cast.magic_skill && !cast.launched {
                let launched_pkt = encode_magic_skill_launched(
                    player_id as i32,
                    cast.skill_id as i32,
                    cast.skill_level,
                    &[cast.target_id as i32],
                );
                broadcast_to_player_and_viewers(state, conn_id, &launched_pkt, outbound);
                cast.launched = true;
            }

            // Consume required skill reagents at landing (C4 Attack.consumeSkillItems).
            if cast.consume_item_id > 0
                && cast.consume_item_count > 0
                && !super::summon::consume_summon_items(
                    world_data,
                    store,
                    state,
                    conn_id,
                    i64::from(player_id),
                    cast.consume_item_id,
                    cast.consume_item_count,
                    outbound,
                )
            {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            if cast.is_spoil {
                super::spoil_sweep::land_spoil(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    cast.skill_id,
                    cast.skill_level,
                    cast.magic_level,
                    cast.target_id,
                    now_ms,
                    outbound,
                );
            } else if cast.is_sweep {
                super::spoil_sweep::land_sweep(
                    world_data, store, state, conn_id, player_id, cast.target_id, outbound,
                );
            } else if cast.is_summon_skill {
                let char_id = i64::from(player_id);
                if state.npc_world.active_summon_for_owner(char_id).is_some()
                    || !super::summon::consume_summon_items(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        cast.summon_item_id,
                        cast.summon_item_count,
                        outbound,
                    )
                {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.combat.active_cast = None;
                    }
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            }

            // createItem re-check before payment: if the material stack vanished
            // mid-cast, fail cleanly without spending MP (the landing helper also
            // verifies before consuming the material).
            if cast.is_create_item_skill
                && !super::skill_requirements::create_item_material_available(
                    world_data, store, player_id, &cast,
                )
            {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            // Consume MP (and HP if any) + broadcast StatusUpdate vitals to caster
            let new_mp = (f64::from(psnap.mp) - cast.mp_cost).max(0.0) as f32;
            let new_hp = if cast.hp_cost > 0.0 {
                (f64::from(psnap.hp) - cast.hp_cost).max(1.0) as f32
            } else {
                psnap.hp
            };
            let _ = state.hot_world.set_vitals(
                player_id,
                new_hp,
                psnap.max_hp,
                new_mp,
                psnap.max_mp,
                psnap.cp,
                psnap.max_cp,
            );
            let status_pkt = build_vitals_status_update(
                player_id as i32,
                f64::from(new_hp),
                f64::from(psnap.max_hp),
                f64::from(new_mp),
                f64::from(psnap.max_mp),
                f64::from(psnap.cp),
                f64::from(psnap.max_cp),
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
            if (new_hp - psnap.hp).abs() > f32::EPSILON {
                super::items::refresh_player_conditional_stats_after_hp_change(
                    world_data,
                    store,
                    state,
                    conn_id,
                    super::items::HpRefreshChange {
                        old_hp: f64::from(psnap.hp),
                        new_hp: f64::from(new_hp),
                        send_status_update: false,
                    },
                    outbound,
                );
            }

            // C4 flags the attacker at an offensive skill's landing, resisted or
            // not (`Attack.applyRemoteCastEffect` -> `PvpFlag.attack`).
            if cast.is_enemy_target {
                super::pvp::mark_attack_on_bot(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    cast.target_id,
                    now_ms,
                    outbound,
                );
            }

            let mut landing_rejected = false;
            if cast.is_summon_skill {
                if let Some((def, level_def)) = world_data
                    .skill_def(cast.skill_id)
                    .and_then(|d| d.resolve_level_def(cast.skill_level).map(|ld| (d, ld)))
                {
                    let aoi_radius = state.npc_world.aoi_radius;
                    let placed = super::summon::place_summon(
                        world_data,
                        state,
                        conn_id,
                        i64::from(player_id),
                        def,
                        level_def,
                        cast.summon_npc_template_id,
                        now_ms,
                        aoi_radius,
                        outbound,
                    );
                    if placed.is_some() && cast.is_corpse_target {
                        super::summon::consume_npc_corpse(state, cast.target_id, outbound);
                    }
                }
            } else if cast.is_drain_skill {
                apply_skill_drain(
                    world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                );
            } else if cast.is_damage_skill {
                landing_rejected = !apply_skill_damage(
                    world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                );
            } else if cast.is_resurrect_skill {
                apply_resurrection_skill(world_data, store, state, &cast, outbound);
            } else if cast.is_cleanse_skill {
                apply_skill_cleanse(world_data, store, state, &cast, now_ms, outbound);
            } else if cast.is_create_item_skill {
                // C4SkillEffects CREATE_ITEM: consume material, create product.
                super::skill_requirements::apply_create_item(
                    world_data, store, state, conn_id, player_id, &cast, outbound,
                );
            }
            if cast.is_effect_skill && !landing_rejected {
                // `C4SkillEffects` DAMAGE_EFFECT: the damage branch calls
                // `prepareSkillDamage`, which clears the loaded shot before
                // `resistEffect`; pure EFFECT and DRAIN branches roll first.
                if cast.is_damage_skill {
                    super::shots::clear_loaded_shot_for_cast(state, conn_id, cast.magic_skill);
                }
                super::effects::apply_skill_effect_to_target(
                    world_data,
                    store,
                    state,
                    player_id,
                    cast.target_id,
                    cast.skill_id,
                    cast.skill_level,
                    now_ms,
                    state.npc_world.show_monster_level,
                    outbound,
                );
            }

            // A charge-spender landing rejected for missing charges ends here:
            // JS consumes charges before damage/clear and returns without
            // clearing the loaded shot or running finish/recovery steps.
            if landing_rejected {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                return;
            }

            // `C4SkillEffects.clearLoadedShot` / `Attack.finishRemoteCast`: magic
            // clears spiritshot + blessed, physical clears soulshot. A resisted
            // effect, missed blow or blocked hit still clears at landing.
            super::shots::clear_loaded_shot_for_cast(state, conn_id, cast.magic_skill);

            if cast.cool_end_ms > now_ms {
                cast.landed = true;
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = Some(cast);
                }
                return;
            }

            finish_skill_cast(world_data, store, state, conn_id, &cast, now_ms, outbound);
        }
    } else if now_ms >= cast.cool_end_ms {
        finish_skill_cast(world_data, store, state, conn_id, &cast, now_ms, outbound);
    }
}

/// Target combat stats used by skill damage and drain resolution:
/// (level, m_def, p_def, is_attackable_npc).
fn skill_target_defense(state: &WorldState, target_id: u32) -> Option<(i32, f64, f64, bool)> {
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        return Some((
            npc.template.level,
            npc.template.m_def,
            npc.template.p_def,
            npc.template.is_attackable(),
        ));
    }
    if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        let ta = state.sessions.get(&tconn)?.actor.as_ref()?;
        return Some((ta.level, ta.combat.m_def, ta.combat.p_def, false));
    }
    super::bot_visibility::bot_skill_defender(state, target_id).map(|(l, m, p)| (l, m, p, false))
}

/// One skill hit's damage (magic hit formula or physical melee skill formula),
/// shared by damaging casts and HP-drain casts.
#[allow(clippy::too_many_arguments)]
fn compute_skill_damage(
    attacker_level: i32,
    combat_stats: PlayerCombatStats,
    target_level: i32,
    target_m_def: f64,
    target_p_def: f64,
    cast: &PlayerActiveCast,
    shots: l2_hot_combat_core::shots::LoadedShots,
    modifier: f64,
    rng: &mut l2_hot_combat_core::CombatRng,
) -> i32 {
    if cast.magic_skill {
        let m_crit_rate = magic_critical_rate(
            combat_stats.m_crit_rate_mul,
            combat_stats.m_crit_rate_add,
            combat_stats.wit,
            combat_stats.weapon_kind.is_armed(),
        );
        let outcome = resolve_magic_skill_hit(
            &MagicSkillAttacker {
                level: attacker_level,
                m_atk: combat_stats.m_atk,
                m_crit_rate,
                spiritshot: shots.spiritshot,
                blessed_spiritshot: shots.blessed_active(),
            },
            &MagicSkillDefender {
                level: target_level,
                m_def: target_m_def,
            },
            cast.power,
            cast.magic_level,
            cast.level_depend,
            cast.rolls_magic_level,
            modifier,
            rng,
        );
        outcome.damage
    } else {
        let spread_roll = rng.next_f64();
        // Attack.prepareSkillDamage passes pCritDamageMul/Add into
        // HitRules.physicalSkill; for the non-blow formula the critical flag is
        // false, so these matter only if the formula took its critical branch.
        // The physical-skill critical roll then doubles the rounded damage.
        // HitRules.physicalSkill multiplies the formula by the target/PvP
        // modifier before Math.round.
        let eff_modifier = if modifier.is_finite() && modifier >= 0.0 {
            modifier
        } else {
            1.0
        };
        let mut spread_damage = f64_to_i32(js_round(calc_melee_damage(
            combat_stats.p_atk,
            combat_stats.p_atk_rnd,
            target_p_def,
            false,
            shots.soulshot,
            cast.power,
            combat_stats.crit_damage_mul,
            combat_stats.crit_damage_add,
            spread_roll,
        ) * eff_modifier))
        .max(0);
        let skill_crit_rate =
            physical_skill_crit_rate(cast.base_crit_rate, f64::from(combat_stats.str));
        if skill_crit_rate > 0.0 && roll_critical(skill_crit_rate, rng.next_f64()) {
            spread_damage = spread_damage.saturating_mul(2);
        }
        spread_damage
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_skill_damage(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    // Blow skills (`Formulas.calcBlowDamage` + land roll) and sonic/force charge
    // skills have their own landing rules; everything else uses the generic
    // physical / magic formula below.
    match super::blow_skills::try_handle_cast_damage(
        world_data, store, state, conn_id, player_id, cast, now_ms, outbound,
    ) {
        super::blow_skills::CastDamageResult::Handled => return true,
        super::blow_skills::CastDamageResult::Rejected => return false,
        super::blow_skills::CastDamageResult::NotHandled => {}
    }
    let Some((attacker_level, combat_stats)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.level, a.combat)))
    else {
        return true;
    };
    let Some((target_level, target_m_def, target_p_def, npc_attackable)) =
        skill_target_defense(state, cast.target_id)
    else {
        return true;
    };
    let Some(target_terms) = super::damage_modifiers::target_hit_terms(state, cast.target_id, now_ms)
    else {
        return true;
    };
    let modifier = super::damage_modifiers::skill_cast_modifier(
        cast.magic_skill,
        cast.trait_kind,
        combat_stats.weapon_kind,
        &combat_stats.damage_modifiers,
        &target_terms,
    );
    let damage = compute_skill_damage(
        attacker_level,
        combat_stats,
        target_level,
        target_m_def,
        target_p_def,
        cast,
        super::shots::loaded_shots(state, conn_id),
        modifier,
        &mut state.npc_world.rng,
    );

    if damage > 0 {
        let hit_msg = encode_console_text(
            CONSOLE_ACTOR_HIT,
            &[ConsoleParam::Int {
                kind: 1,
                value: damage,
            }],
        );
        queue_send(&mut state.sessions, conn_id, &hit_msg, outbound);
        super::combat::apply_damage_with_stats_overhit(
            world_data,
            store,
            state,
            player_id,
            cast.target_id,
            damage,
            now_ms,
            cast.over_hit,
            outbound,
        );
    } else if cast.is_enemy_target && npc_attackable {
        enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
        super::combat::notify_social_aggro(state, cast.target_id, player_id, now_ms, outbound);
    } else if cast.is_enemy_target {
        if super::bot_visibility::is_bot_id(state, cast.target_id) {
            super::bot_visibility::notify_bot_attacked(state, cast.target_id, player_id);
        } else if npc_attackable {
            enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
            super::combat::notify_social_aggro(state, cast.target_id, player_id, now_ms, outbound);
        }
    }
    // Spoil Crush (`spoil_on_hit`): after the hit resolves, a surviving
    // unspoiled target rolls the same C4 Spoil chance.
    if cast.spoil_on_hit {
        super::spoil_sweep::try_spoil_crush(
            state,
            conn_id,
            cast.skill_id,
            cast.magic_level,
            cast.target_id,
            now_ms,
            outbound,
        );
    }
    true
}

/// C4 HP-drain cast (C4SkillEffects.applyDrain + Attack.applyRemoteCastEffect):
/// deal skill damage, then heal the caster from the target's actual HP loss
/// after CP absorption (TON14/L2Solo#194). Corpse-target drains deal no damage
/// and heal their flat absorb amount.
#[allow(clippy::too_many_arguments)]
fn apply_skill_drain(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((attacker_level, combat_stats)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.level, a.combat)))
    else {
        return;
    };
    let mut target_hp_before = 0.0f64;
    let mut damage = 0i32;
    let mut npc_attackable = false;
    if !cast.is_corpse_target {
        let Some((target_level, target_m_def, target_p_def, attackable)) =
            skill_target_defense(state, cast.target_id)
        else {
            return;
        };
        let Some(target_terms) =
            super::damage_modifiers::target_hit_terms(state, cast.target_id, now_ms)
        else {
            return;
        };
        let modifier = super::damage_modifiers::skill_cast_modifier(
            cast.magic_skill,
            cast.trait_kind,
            combat_stats.weapon_kind,
            &combat_stats.damage_modifiers,
            &target_terms,
        );
        target_hp_before = state
            .hot_world
            .get_entity(cast.target_id)
            .map(|s| f64::from(s.hp))
            .unwrap_or(0.0);
        npc_attackable = attackable;
        damage = compute_skill_damage(
            attacker_level,
            combat_stats,
            target_level,
            target_m_def,
            target_p_def,
            cast,
            super::shots::loaded_shots(state, conn_id),
            modifier,
            &mut state.npc_world.rng,
        );
    }

    let mut hp_lost = 0i32;
    if damage > 0 {
        let hit_msg = encode_console_text(
            CONSOLE_ACTOR_HIT,
            &[ConsoleParam::Int {
                kind: 1,
                value: damage,
            }],
        );
        queue_send(&mut state.sessions, conn_id, &hit_msg, outbound);
        hp_lost = super::combat::apply_damage_with_stats(
            world_data,
            store,
            state,
            player_id,
            cast.target_id,
            damage,
            now_ms,
            outbound,
        );
    } else if cast.is_enemy_target {
        if super::bot_visibility::is_bot_id(state, cast.target_id) {
            super::bot_visibility::notify_bot_attacked(state, cast.target_id, player_id);
        } else if npc_attackable {
            enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
        }
    }

    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let heal = calc_drain_heal(
        f64::from(hp_lost),
        target_hp_before,
        cast.absorb_part,
        cast.absorb_abs,
    );
    if heal > 0.0 && (psnap.flags & FLAG_ALIVE) != 0 {
        let new_hp = (f64::from(psnap.hp) + heal).min(f64::from(psnap.max_hp)) as f32;
        if new_hp > psnap.hp {
            let _ = state.hot_world.set_vitals(
                player_id,
                new_hp,
                psnap.max_hp,
                psnap.mp,
                psnap.max_mp,
                psnap.cp,
                psnap.max_cp,
            );
            let status = build_vitals_status_update(
                player_id as i32,
                f64::from(new_hp),
                f64::from(psnap.max_hp),
                f64::from(psnap.mp),
                f64::from(psnap.max_mp),
                f64::from(psnap.cp),
                f64::from(psnap.max_cp),
            );
            queue_send(&mut state.sessions, conn_id, &status, outbound);
            super::items::refresh_player_conditional_stats_after_hp_change(
                world_data,
                store,
                state,
                conn_id,
                super::items::HpRefreshChange {
                    old_hp: f64::from(psnap.hp),
                    new_hp: f64::from(new_hp),
                    send_status_update: false,
                },
                outbound,
            );
        }
    }
    if cast.is_enemy_target {
        enter_player_combat_stance(state, conn_id, now_ms, outbound);
    }
}

/// C4 Cleanse (C4SkillEffects.applyCleanse): removes matching debuffs from a
/// friendly player or NPC target by category/id up to the skill level's
/// max_level; refreshes stats, abnormal status and NpcInfo.
fn apply_skill_cleanse(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(def) = world_data.skill_def(cast.skill_id) else {
        return false;
    };
    let Some(level_def) = def.resolve_level_def(cast.skill_level) else {
        return false;
    };
    let semantic = resolve_rule(
        cast.skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if semantic.cleanse.is_empty() {
        return false;
    }
    let matches = |eff: &super::effects::ActiveEffect| -> bool {
        semantic.cleanse.iter().any(|entry| {
            let level_ok = entry.max_level.is_none_or(|max| eff.level <= max);
            if !level_ok {
                return false;
            }
            if let Some(skill_id) = entry.skill_id {
                return eff.id as i32 == skill_id;
            }
            match entry.category {
                Some(category) => eff.key == category || eff.category == category,
                None => false,
            }
        })
    };
    if let Some(&target_conn) = state.char_to_conn.get(&i64::from(cast.target_id)) {
        let removed = state
            .sessions
            .get_mut(&target_conn)
            .map(|s| {
                let before = s.effects.len();
                s.effects.retain(|e| !matches(e));
                let removed = s.effects.len() != before;
                if removed {
                    s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
                }
                removed
            })
            .unwrap_or(false);
        if removed {
            super::effects::refresh_player_after_effect_change(
                world_data, store, state, target_conn, now_ms, true, outbound,
            );
        }
        return removed;
    }

    let mut removed = false;
    let mut next_ms = None;
    let mut became_empty = false;
    if let Some(effs) = state.npc_world.npc_effects.get_mut(&cast.target_id) {
        let before = effs.len();
        effs.retain(|e| !matches(e));
        removed = effs.len() != before;
        if removed {
            next_ms = super::effects::next_expiry_ms(effs);
            became_empty = effs.is_empty();
        }
    }
    if removed {
        if became_empty {
            state.npc_world.npc_effects.remove(&cast.target_id);
        }
        state
            .npc_world
            .schedule_effect_expiry(cast.target_id, next_ms);
        let show = state.npc_world.show_monster_level;
        if let (Some(npc), Some(snap)) = (
            state.npc_world.npcs.get(&cast.target_id),
            state.hot_world.get_entity(cast.target_id),
        ) {
            let effs = state
                .npc_world
                .npc_effects
                .get(&cast.target_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let npc_pkt = build_npc_info_packet_with_effects(npc, &snap, show, effs, now_ms);
            broadcast_to_npc_viewers(state, cast.target_id, None, &npc_pkt, outbound);
        }
    }
    removed
}

/// Hot resurrection skill (`resurrect` on `corpse_player`): revives a dead
/// player at C4 respawn HP (70% max HP, MP/CP preserved), consumes the pending
/// `character_death_experience` entitlement with `restorePercent = skill power`,
/// and emits `UserInfo` (from the restore helper), `StatusUpdate`, `Revive` and
/// `SocialAction 9`. Mass (`corpse_ally`, skill 1254) and pet resurrection
/// remain follow-ups.
fn apply_resurrection_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    cast: &PlayerActiveCast,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !is_supported_resurrect_skill(cast.skill_id) {
        return;
    }
    let target_id = cast.target_id;
    let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) else {
        return;
    };
    let Some(target_char_id) = state
        .sessions
        .get(&target_conn)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    let Some(snap) = state.hot_world.get_entity(target_id) else {
        return;
    };
    if (snap.flags & FLAG_ALIVE) != 0 {
        return;
    }
    let respawn_hp = l2_cold_world_core::resurrect::respawn_hp(f64::from(snap.max_hp)) as f32;
    let _ = state.hot_world.set_flags(
        target_id,
        (snap.flags | FLAG_ALIVE) & !l2_hot_world_core::FLAG_COMBAT,
    );
    let _ = state.hot_world.stop_movement(target_id);
    let _ = state.hot_world.set_vitals(
        target_id,
        respawn_hp,
        snap.max_hp,
        snap.mp,
        snap.max_mp,
        snap.cp,
        snap.max_cp,
    );
    if let Some(session) = state.sessions.get_mut(&target_conn) {
        session.target_id = None;
        session.player_approach = None;
        session.skill_approach = None;
        session.pickup_approach = None;
        session.combat.reset();
    }
    if let Ok(mut st) = store.lock() {
        let _ = st.record_vitals(
            target_char_id,
            f64::from(respawn_hp),
            f64::from(snap.max_hp),
            f64::from(snap.mp),
            f64::from(snap.max_mp),
            f64::from(snap.cp),
            true,
        );
    }
    let restore_percent = l2_cold_world_core::resurrect::clamp_resurrection_percent(
        cast.resurrect_percent,
    );
    let _ = super::death::restore_on_resurrection(
        world_data,
        store,
        state,
        target_conn,
        target_char_id,
        restore_percent,
        outbound,
    );
    let status_pkt = build_vitals_status_update(
        target_id as i32,
        f64::from(respawn_hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        f64::from(snap.cp),
        f64::from(snap.max_cp),
    );
    queue_send(&mut state.sessions, target_conn, &status_pkt, outbound);
    let revive_pkt = encode_revive(target_id as i32);
    broadcast_to_player_and_viewers(state, target_conn, &revive_pkt, outbound);
    let social = encode_social_action(target_id as i32, 9);
    broadcast_to_player_and_viewers(state, target_conn, &social, outbound);
    let _ = super::items::refresh_player_conditional_stats_after_hp_change(
        world_data,
        store,
        state,
        target_conn,
        super::items::HpRefreshChange {
            old_hp: 0.0,
            new_hp: f64::from(respawn_hp),
            send_status_update: false,
        },
        outbound,
    );
}

fn finish_skill_cast(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let (queued_skill, queued_move) = state
        .sessions
        .get_mut(&conn_id)
        .map(|s| {
            s.combat.active_cast = None;
            (s.combat.queued_skill.take(), s.combat.queued_move.take())
        })
        .unwrap_or((None, None));
    if cast.is_enemy_target {
        enter_player_combat_stance(state, conn_id, now_ms, outbound);
    }
    if let Some((dst_x, dst_y, dst_z)) = queued_move {
        super::movement::start_player_move_to(state, conn_id, dst_x, dst_y, dst_z, outbound);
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{
        NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, SkillDef, SkillLevelDef,
        SpawnPeriod,
    };
    use crate::persistence::{
        AddItemSpec, ItemRecord, NewCharacterSpec, NewSkillSpec, WorldStore,
    };
    use super::super::effects::{apply_skill_effect_to_target, tick_effects, ActiveEffect};
    use l2_hot_combat_core::CombatRng;
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn mystic_test_world(mob_hp: f64, mob_x: i32) -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32, u32) {
        let mut world_data = LoadedWorldData::minimal_builtin();
        let mob_tmpl = NpcTemplate {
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
            max_hp: mob_hp,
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
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
        };
        world_data.add_test_npc(
            mob_tmpl,
            NpcSpawnArea {
                self_id: "ti_mystic_mob".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: 5198,
                    name: "Gremlin".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: mob_x,
                        loc_y: 248250,
                        loc_z: -3568,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 10,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(11);
        assert_eq!(
            spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid),
            1
        );
        let mob_id = *npc_world.npcs.keys().next().unwrap();

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!(
            "l2_skills_unit_{}_{nanos}.sqlite",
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
                level: 1,
                hp: 159.58,
                max_hp: 159.58,
                mp: 58.4,
                max_mp: 58.4,
                cp: 63.83,
                max_cp: 63.83,
                loc_x: -90600,
                loc_y: 248250,
                loc_z: -3568,
                starter_items: Vec::new(),
                starter_skills: vec![NewSkillSpec {
                    self_id: 1177,
                    name: "Wind Strike".to_string(),
                    passive: false,
                    level: 1,
                }],
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let player_id = ch.id as u32;
        let mut ch_rec = store.character_by_id(ch.id).unwrap();
        ch_rec.items.push(ItemRecord {
            id: 4_000_001,
            self_id: 6,
            name: "Apprentice's Wand".to_string(),
            amount: 1,
            equipped: true,
            slot: 7,
            enchant: 0,
            class1: 0,
            class2: 0,
        });
        let (_, view) = build_user_info_and_view(&ch_rec, &world_data, 0);

        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 159.58,
                max_hp: 159.58,
                mp: 58.4,
                max_mp: 58.4,
                cp: 63.83,
                max_cp: 63.83,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -90600.0,
                y: 248250.0,
                z: -3568.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, -90600.0, 248250.0);

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_npcs.insert(mob_id);
        session.known_skills.insert(1177, (1, false));
        session.target_id = Some(mob_id as i32);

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

        (world_data, Arc::new(Mutex::new(store)), state, player_id, mob_id)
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
    fn skill_use_checks_mp_reuse_launch_damage_and_kill() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(62.0, -90400);

        // 1. Unknown skill ID is ignored silently (no disconnect, no SkillStarted)
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 99_999, false, &mut out);
        assert!(out.is_empty());

        // 2. Negative control: depleted MP sends ConsoleText(24) and does not start cast
        state.hot_world.set_vitals(player_id, 159.58, 159.58, 5.0, 58.4, 63.83, 63.83);
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.len(), 1);
        assert_eq!(pkts[0][0], 0x64);
        assert_eq!(PacketReader::new(&pkts[0]).read_d().unwrap(), CONSOLE_DEPLETED_MP);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // 3. Sufficient MP starts Wind Strike cast: SkillStarted (0x48), SkillDurationBar (0x6d), ConsoleText(46)
        state.hot_world.set_vitals(player_id, 159.58, 159.58, 58.4, 58.4, 63.83, 63.83);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let land_at = state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("active Wind Strike cast")
            .land_at_ms;
        let pkts = packets_of(&out);
        let ops: Vec<u8> = pkts.iter().map(|p| p[0]).collect();
        assert_eq!(ops, vec![0x48, 0x6d, 0x64]);
        let mut sr = PacketReader::new(&pkts[0]);
        assert_eq!(sr.read_d().unwrap(), player_id as i32);
        assert_eq!(sr.read_d().unwrap(), mob_id as i32);
        assert_eq!(sr.read_d().unwrap(), 1177);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 3999);
        assert_eq!(sr.read_d().unwrap(), 6000);

        // 4. Negative control: reuse blocks immediate recast with ActionFailed (0x25)
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        assert_eq!(packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);

        // 5. At hitTime - 400 ms: MagicSkillLaunched (0x76) is emitted. Use the
        // cast's own deadline so a slow request start cannot make t0+4000 miss it.
        out.clear();
        tick_combat(&world_data, &store, &mut state, land_at - 200, &mut out);
        let launch_pkts = packets_of(&out);
        assert!(launch_pkts.iter().any(|p| p[0] == 0x76));

        // 6. At hitTime: MP consumed (58.4 - 9 = 49.4), StatusUpdate emitted, damage kills mob (Die 0x06)
        out.clear();
        tick_combat(&world_data, &store, &mut state, land_at, &mut out);
        let land_pkts = packets_of(&out);
        let land_ops: Vec<u8> = land_pkts.iter().map(|p| p[0]).collect();
        assert!(land_ops.contains(&0x0e)); // StatusUpdate for MP + target HP
        assert!(land_ops.contains(&0x06)); // Die for slain mob
        assert!(land_ops.contains(&0x2b)); // AutoAttackStart combat stance
        assert!((state.hot_world.get_entity(player_id).unwrap().mp - 49.4).abs() < 0.05);
        assert!(state.npc_world.npcs.get(&mob_id).unwrap().dead);
    }

    #[test]
    fn out_of_range_skill_triggers_approach_then_casts_in_range() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(62.0, -89500);
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x60]); // MoveToPawn
        assert!(state.sessions.get(&1).unwrap().skill_approach.is_some());

        // Move player into 600 range and tick -> starts cast
        state.hot_world.set_position(player_id, -90000.0, 248250.0, -3568.0);
        out.clear();
        let t = state.wall_clock.now_ms() + 100;
        tick_combat(&world_data, &store, &mut state, t, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert!(ops.contains(&0x48)); // SkillStarted
        assert!(state.sessions.get(&1).unwrap().skill_approach.is_none());
        assert_eq!(state.sessions.get(&1).unwrap().combat.active_cast.unwrap().target_id, mob_id);
    }

    #[test]
    fn enemy_skill_rejects_self_and_other_players_and_uses_session_skill_cache() {
        let (world_data, store, mut state, player_id, _) = mystic_test_world(62.0, -90400);
        let other_player_id = player_id + 1;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: other_player_id,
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
                x: -90500.0,
                y: 248250.0,
                z: -3568.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.char_to_conn.insert(i64::from(other_player_id), 2);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_actors
            .insert(i64::from(other_player_id));

        // 1. Enemy skill targeting self is rejected with ConsoleText(109) + ActionFailed(0x25)
        state.sessions.get_mut(&1).unwrap().target_id = Some(player_id as i32);
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x64, 0x25]);
        assert_eq!(PacketReader::new(&pkts[0]).read_d().unwrap(), CONSOLE_INCORRECT_TARGET);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // 2. Enemy skill targeting another player is rejected (even with ctrl = true)
        state.sessions.get_mut(&1).unwrap().target_id = Some(other_player_id as i32);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x64, 0x25]);
        assert_eq!(PacketReader::new(&pkts[0]).read_d().unwrap(), CONSOLE_INCORRECT_TARGET);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());
    }

    #[allow(clippy::too_many_arguments)]
    fn add_test_skill(
        world_data: &mut LoadedWorldData,
        self_id: u32,
        name: &str,
        spell: bool,
        distance: i32,
        hit_time: i32,
        reuse: i32,
        buff: i32,
        power: f64,
        item: (i32, i32),
    ) {
        world_data.add_test_skill(SkillDef {
            self_id,
            name: name.to_string(),
            passive: false,
            spell,
            distance,
            hit_time,
            reuse,
            buff,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
            levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1,
                power,
                mp: 10.0,
                hp: 0.0,
                item_id: item.0,
                item_count: item.1,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            }],
        });
    }

    fn inject_npc_effect(
        state: &mut WorldState,
        npc_id: u32,
        stats: Vec<(&str, f64)>,
        bools: Vec<(&str, bool)>,
    ) {
        state
            .npc_world
            .npc_effects
            .entry(npc_id)
            .or_default()
            .push(ActiveEffect {
                key: "test_trait".to_string(),
                id: 9900,
                level: 1,
                name: "Test Trait".to_string(),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: "test_trait".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: stats.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                conditional_stats: Vec::new(),
                bool_stats: bools.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 0,
                expires_at_ms: None,
                sequence: 0,
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn inject_player_effect(
        state: &mut WorldState,
        conn_id: u64,
        key: &str,
        category: &str,
        level: i32,
        stats: Vec<(&str, f64)>,
        bools: Vec<(&str, bool)>,
        duration_ms: u64,
    ) {
        let now = state.wall_clock.now_ms();
        let session = state.sessions.get_mut(&conn_id).unwrap();
        let seq = 1000 + session.effects.len() as u64;
        session.effects.push(ActiveEffect {
            key: key.to_string(),
            id: 9901,
            level,
            name: key.to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: category.to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: stats.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            conditional_stats: Vec::new(),
            bool_stats: bools.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            expires_at_ms: Some(now.saturating_add(duration_ms)),
            sequence: seq,
        });
        session.next_effect_expiry_ms = super::super::effects::next_expiry_ms(&session.effects);
    }

    #[test]
    fn poison_effect_respects_land_rate_and_ticks_dot_without_killing() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(200.0, -90400);
        add_test_skill(&mut world_data, 129, "Poison", true, 600, 3000, 9000, 30000, 1.0, (0, 0));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(129, (1, false));
        let now = state.wall_clock.now_ms();

        // 1. 100% poison resist: the land roll fails, no effect is stored and the
        // caster receives ConsoleText 158 (attack failed).
        inject_npc_effect(&mut state, mob_id, vec![("poisonResist", 100.0)], vec![]);
        state.npc_world.rng = CombatRng::new(1);
        let mut out = Vec::new();
        let applied = apply_skill_effect_to_target(
            &world_data, &store, &mut state, player_id, mob_id, 129, 1, now, true, &mut out,
        );
        assert!(!applied, "100% poison resist must resist the debuff");
        assert!(
            state.npc_world.npc_effects.get(&mob_id).is_none_or(|effs| {
                !effs.iter().any(|e| e.key == "poison")
            }),
            "resisted poison must not be applied"
        );
        let pkts = packets_of(&out);
        assert!(
            pkts.iter().any(|p| p[0] == 0x64 && PacketReader::new(p).read_d().unwrap() == 158),
            "caster must get ConsoleText 158 on a resisted effect"
        );

        // 2. Positive control: a vulnerable target lands; Poison 129 Lv1 ticks
        // 18 damage every 3 s for 10 ticks and never takes the last HP.
        state.npc_world.npc_effects.get_mut(&mob_id).unwrap().clear();
        inject_npc_effect(&mut state, mob_id, vec![("poisonVuln", 10.0)], vec![]);
        state.npc_world.rng = CombatRng::new(1);
        out.clear();
        let applied = apply_skill_effect_to_target(
            &world_data, &store, &mut state, player_id, mob_id, 129, 1, now, true, &mut out,
        );
        assert!(applied, "poison must land on a vulnerable target");
        let dot = state.npc_world.npc_effects.get(&mob_id).unwrap().iter()
            .find(|e| e.key == "poison")
            .and_then(|e| e.dot.clone());
        let dot = dot.expect("poison effect carries a periodic tick");
        assert_eq!(dot.amount, 18.0);
        assert_eq!(dot.remaining, 10);
        assert_eq!(dot.interval_ms, 3000);

        let mut tick_out = Vec::new();
        let mut t = now + 3000;
        tick_effects(&world_data, &store, &mut state, t, true, &mut tick_out);
        let hp = state.hot_world.get_entity(mob_id).unwrap().hp;
        assert!((hp - 182.0).abs() < 0.01, "first poison tick should deal 18, hp={hp}");

        // Nine more ticks (total 10 = 180) leave the mob alive at 20 HP.
        for _ in 0..9 {
            t += 3000;
            tick_effects(&world_data, &store, &mut state, t, true, &mut tick_out);
        }
        let hp = state.hot_world.get_entity(mob_id).unwrap().hp;
        assert!((hp - 20.0).abs() < 0.01, "ten poison ticks should deal 180, hp={hp}");
        assert!(!state.npc_world.npcs.get(&mob_id).unwrap().dead);
        // Effect expired at +30 s; an extra tick beyond expiry deals nothing.
        t += 3000;
        tick_effects(&world_data, &store, &mut state, t, true, &mut tick_out);
        assert!((state.hot_world.get_entity(mob_id).unwrap().hp - 20.0).abs() < 0.01);

        // 3. DoT never takes the target's last HP point: at 10 HP a tick deals 9.
        state.npc_world.npc_effects.get_mut(&mob_id).unwrap().clear();
        assert!(state.hot_world.set_vitals(mob_id, 10.0, 200.0, 44.0, 44.0, 0.0, 0.0));
        state.npc_world.rng = CombatRng::new(1);
        let applied = apply_skill_effect_to_target(
            &world_data, &store, &mut state, player_id, mob_id, 129, 1, t, true, &mut tick_out,
        );
        assert!(applied);
        tick_effects(&world_data, &store, &mut state, t + 3000, true, &mut tick_out);
        let hp = state.hot_world.get_entity(mob_id).unwrap().hp;
        assert!((hp - 1.0).abs() < 0.01, "DoT must leave 1 HP, got {hp}");
        assert!(!state.npc_world.npcs.get(&mob_id).unwrap().dead);
    }

    #[test]
    fn stun_suspends_npc_combat_and_resumes_after_expiry() {
        // Positive control: an unstunned NPC in combat approaches/attacks.
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(200.0, -90400);
        let now = state.wall_clock.now_ms();
        let mut out = Vec::new();
        enter_npc_combat(&mut state, mob_id, player_id, now, &mut out);
        out.clear();
        tick_combat(&world_data, &store, &mut state, now + 2000, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert!(
            ops.contains(&0x60) || ops.contains(&0x2f),
            "positive control: unstunned NPC must move or attack, ops={ops:?}"
        );

        // Stun Attack (100) lands on a vulnerable NPC, suspends its loop, and
        // the loop resumes after the 9 s stun expires.
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(200.0, -90400);
        add_test_skill(&mut world_data, 100, "Stun Attack", false, 40, 1080, 13000, 9000, 30.0, (0, 0));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(100, (1, false));
        state.npc_world.rng = CombatRng::new(1);
        inject_npc_effect(&mut state, mob_id, vec![("stunVuln", 10.0)], vec![]);
        let now = state.wall_clock.now_ms();
        let mut out = Vec::new();
        assert!(apply_skill_effect_to_target(
            &world_data, &store, &mut state, player_id, mob_id, 100, 1, now, true, &mut out,
        ));
        assert!(state.npc_world.npc_effects.get(&mob_id).unwrap().iter().any(|e| e.key == "stun"));
        enter_npc_combat(&mut state, mob_id, player_id, now, &mut out);

        out.clear();
        tick_combat(&world_data, &store, &mut state, now + 2000, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert!(
            !ops.contains(&0x60) && !ops.contains(&0x2f),
            "stunned NPC must neither move nor attack, ops={ops:?}"
        );
        assert!(
            state.npc_world.npcs.get(&mob_id).unwrap().combat.is_some(),
            "stun keeps the NPC combat intention/hate"
        );

        // Expire at +9001 ms; the next combat tick resumes the chase.
        let mut expire_out = Vec::new();
        tick_effects(&world_data, &store, &mut state, now + 9001, true, &mut expire_out);
        assert!(
            state.npc_world.npc_effects.get(&mob_id).is_none_or(|effs| {
                !effs.iter().any(|e| e.key == "stun")
            }),
            "stun expires on the tick clock"
        );
        let mut resume_out = Vec::new();
        tick_combat(&world_data, &store, &mut state, now + 9500, &mut resume_out);
        let resumed: Vec<u8> = packets_of(&resume_out).iter().map(|p| p[0]).collect();
        assert!(
            resumed.contains(&0x60) || resumed.contains(&0x2f),
            "NPC must resume fighting after the stun expires, ops={resumed:?}"
        );
    }

    #[test]
    fn physical_mute_blocks_skill_casts_but_not_normal_auto_attacks() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(500.0, -90400);
        add_test_skill(&mut world_data, 100, "Stun Attack", false, 40, 1080, 13000, 9000, 30.0, (0, 0));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(100, (1, false));
        inject_player_effect(
            &mut state, 1, "curse_of_doom", "mute", 1, vec![], vec![
                ("magicMute", true), ("physicalMute", true),
            ], 60_000,
        );

        // Magic skill (Wind Strike 1177) and physical skill (Stun Attack 100)
        // are both rejected with ActionFailed while muted.
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        assert_eq!(packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 100, false, &mut out);
        assert_eq!(packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // The same player's normal auto-attack still lands while physicalMute is
        // active (TON14/L2Solo#193): the pending swing is not cancelled.
        let now = state.wall_clock.now_ms();
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id: mob_id,
            hit_at_ms: now + 10,
            damage: 25,
            landed: true,
        });
        let mut out = Vec::new();
        tick_combat(&world_data, &store, &mut state, now + 20, &mut out);
        let hp = state.hot_world.get_entity(mob_id).unwrap().hp;
        assert!((hp - 475.0).abs() < 0.01, "physicalMute must not block auto-attacks, hp={hp}");

        // Positive control: Stun (disabled) blocks the same pending auto-attack.
        inject_player_effect(&mut state, 1, "stun", "shock", 1, vec![], vec![], 9_000);
        state.sessions.get_mut(&1).unwrap().combat.pending_hit = Some(PlayerPendingHit {
            target_id: mob_id,
            hit_at_ms: now + 30,
            damage: 25,
            landed: true,
        });
        let mut out2 = Vec::new();
        tick_combat(&world_data, &store, &mut state, now + 40, &mut out2);
        let hp = state.hot_world.get_entity(mob_id).unwrap().hp;
        assert!((hp - 475.0).abs() < 0.01, "stun must block auto-attacks, hp={hp}");
        let _ = player_id;
    }

    fn add_second_player(
        state: &mut WorldState,
        store: &Arc<Mutex<WorldStore>>,
        world_data: &LoadedWorldData,
        conn_id: u64,
        name: &str,
        hp: f32,
        cp: f32,
    ) -> u32 {
        let username = format!("headless_{conn_id}");
        let ch = {
            let mut st = store.lock().unwrap();
            st.ensure_account(&username, "").unwrap();
            st.create_character(NewCharacterSpec {
                username,
                name: name.to_string(),
                class_id: 10,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 70,
                hp: f64::from(hp),
                max_hp: f64::from(hp),
                mp: 500.0,
                max_mp: 500.0,
                cp: f64::from(cp),
                max_cp: f64::from(cp.max(500.0)),
                loc_x: -90500,
                loc_y: 248250,
                loc_z: -3568,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
        };
        let ch_rec = store.lock().unwrap().character_by_id(ch.id).unwrap();
        let (_, view) = build_user_info_and_view(&ch_rec, world_data, 0);
        let actor_id = ch.id as u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: actor_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp,
                max_hp: hp,
                mp: 500.0,
                max_mp: 500.0,
                cp,
                max_cp: cp.max(500.0),
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -90500.0,
                y: 248250.0,
                z: -3568.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(actor_id, -90500.0, 248250.0);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(ch.id, conn_id);
        actor_id
    }

    fn drain_cast(target_id: u32, power: f64) -> PlayerActiveCast {
        PlayerActiveCast {
            skill_id: 1234,
            skill_level: 1,
            target_id,
            magic_skill: true,
            trait_kind: DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power,
            base_crit_rate: 0.0,
            magic_level: 0.0,
            level_depend: 0.0,
            rolls_magic_level: true,
            is_enemy_target: true,
            is_damage_skill: false,
            is_effect_skill: false,
            is_drain_skill: true,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            is_spoil: false,
            is_sweep: false,
            spoil_on_hit: false,
            over_hit: false,
            is_resurrect_skill: false,
            resurrect_percent: 0.0,
            is_summon_skill: false,
            absorb_part: 0.4,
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
            landed: false,
        }
    }

    #[test]
    fn hp_drain_heals_only_from_actual_hp_damage_after_cp_absorption() {
        let (world_data, store, mut state, player_id, _mob_id) = mystic_test_world(500.0, -90400);
        let target = add_second_player(&mut state, &store, &world_data, 2, "TargetTwo", 1000.0, 0.0);
        {
            let caster = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            caster.level = 75;
            caster.combat.m_atk = 50.0;
        }
        let caster_cp = state.hot_world.get_entity(player_id).unwrap().cp;
        assert!(state
            .hot_world
            .set_vitals(player_id, 100.0, 1000.0, 500.0, 500.0, caster_cp, caster_cp.max(63.83)));
        let now = state.wall_clock.now_ms();

        // Positive control: 0 CP target takes real HP damage; caster heals 40%
        // of the actual HP lost (Vampiric Claw 1234 absorbPart = 0.4).
        state.npc_world.rng = CombatRng::new(1);
        let mut out = Vec::new();
        apply_skill_drain(
            &world_data, &store, &mut state, 1, player_id, &drain_cast(target, 10.0), now, &mut out,
        );
        let target_hp_lost = 1000.0 - f64::from(state.hot_world.get_entity(target).unwrap().hp);
        let caster_hp = f64::from(state.hot_world.get_entity(player_id).unwrap().hp);
        assert!(target_hp_lost > 0.0, "drain must damage a 0-CP target");
        assert!(
            state.hot_world.get_entity(target).unwrap().hp > 0.0,
            "positive control target must survive the first drain"
        );
        let expected = 0.4 * target_hp_lost.min(1000.0);
        assert!(
            (caster_hp - 100.0 - expected).abs() < 0.05,
            "caster should heal 40% of {target_hp_lost} HP lost; hp={caster_hp}, expected heal={expected}"
        );

        // RED case (TON14/L2Solo#194): target CP absorbs all damage -> 0 HP lost
        // -> caster must heal 0 HP.
        assert!(state
            .hot_world
            .set_vitals(target, 1000.0, 1000.0, 500.0, 500.0, 100_000.0, 100_000.0));
        assert!(state
            .hot_world
            .set_vitals(player_id, 100.0, 1000.0, 500.0, 500.0, caster_cp, caster_cp.max(63.83)));
        state.npc_world.rng = CombatRng::new(1);
        let mut out2 = Vec::new();
        apply_skill_drain(
            &world_data, &store, &mut state, 1, player_id, &drain_cast(target, 10.0), now + 10, &mut out2,
        );
        let target_hp_after = f64::from(state.hot_world.get_entity(target).unwrap().hp);
        let target_cp_after = f64::from(state.hot_world.get_entity(target).unwrap().cp);
        let caster_hp_after = f64::from(state.hot_world.get_entity(player_id).unwrap().hp);
        assert!((target_hp_after - 1000.0).abs() < 0.01, "full-CP target loses 0 HP, got {target_hp_after}");
        assert!(target_cp_after < 100_000.0, "damage must be absorbed by CP");
        assert!(
            (caster_hp_after - 100.0).abs() < 0.01,
            "HP drain fully absorbed by CP must heal 0 HP, caster hp={caster_hp_after}"
        );
    }

    #[test]
    fn vampiric_claw_full_cast_drains_and_heals() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, -90400);
        add_test_skill(&mut world_data, 1234, "Vampiric Claw", true, 900, 4000, 12000, 0, 100.0, (0, 0));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1234, (1, false));
        {
            let caster = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            caster.level = 75;
            caster.combat.m_atk = 300.0;
        }
        let caster_cp = state.hot_world.get_entity(player_id).unwrap().cp;
        assert!(state
            .hot_world
            .set_vitals(player_id, 100.0, 1000.0, 500.0, 500.0, caster_cp, caster_cp.max(63.83)));
        state.npc_world.rng = CombatRng::new(1);
        let now = state.wall_clock.now_ms();
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1234, false, &mut out);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_some(), "drain cast starts");
        let mut land_out = Vec::new();
        tick_combat(&world_data, &store, &mut state, now + 4000, &mut land_out);
        let mob_hp = f64::from(state.hot_world.get_entity(mob_id).unwrap().hp);
        let caster_hp = f64::from(state.hot_world.get_entity(player_id).unwrap().hp);
        assert!(mob_hp < 1000.0, "Vampiric Claw must damage the target, hp={mob_hp}");
        assert!(caster_hp > 100.0, "Vampiric Claw must heal the caster, hp={caster_hp}");
    }

    #[test]
    fn cleanse_removes_matching_debuffs_up_to_the_skill_level_cap() {
        let (mut world_data, store, mut state, _player_id, _mob_id) = mystic_test_world(500.0, -90400);
        let target = add_second_player(&mut state, &store, &world_data, 2, "CleanseTarget", 1000.0, 0.0);
        add_test_skill(&mut world_data, 1018, "Purify", true, 600, 4000, 15000, 0, 1.0, (0, 0));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1018, (1, false));
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_actors
            .insert(i64::from(target));
        state.sessions.get_mut(&1).unwrap().target_id = Some(target as i32);
        inject_player_effect(&mut state, 2, "poison", "poison", 2, vec![], vec![], 30_000);
        inject_player_effect(&mut state, 2, "bleed", "bleed", 5, vec![], vec![], 30_000);
        inject_player_effect(&mut state, 2, "stun", "shock", 2, vec![], vec![], 30_000);
        assert_eq!(state.sessions.get(&2).unwrap().effects.len(), 3);

        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1018, false, &mut out);
        let land_at_ms = state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("cleanse cast starts")
            .land_at_ms;
        let mut land_out = Vec::new();
        tick_combat(&world_data, &store, &mut state, land_at_ms, &mut land_out);
        let keys: Vec<&str> = state
            .sessions
            .get(&2)
            .unwrap()
            .effects
            .iter()
            .map(|e| e.key.as_str())
            .collect();
        assert!(!keys.contains(&"poison"), "Poison lvl 2 is cleansed by Purify lvl 1");
        assert!(keys.contains(&"bleed"), "Bleed lvl 5 exceeds Purify lvl 1 maxLevel 3 and stays");
        assert!(keys.contains(&"stun"), "Stun is not in Purify 1018 cleanse categories");
    }

    #[test]
    fn mana_regeneration_requires_and_consumes_spirit_ore() {
        let (mut world_data, store, mut state, player_id, _mob_id) = mystic_test_world(500.0, -90400);
        add_test_skill(&mut world_data, 1047, "Mana Regeneration", true, -1, 4000, 6000, 1_200_000, 1.0, (3031, 7));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1047, (1, false));
        {
            let caster = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            caster.level = 40;
        }
        // 1. No Spirit Ore: cast is rejected before SkillStarted and nothing is consumed.
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1047, false, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert!(!ops.contains(&0x48), "missing reagent must not start the cast: {ops:?}");
        assert!(ops.contains(&0x25), "missing reagent returns ActionFailed");
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // 2. 6 Spirit Ore is one short of level 1's 7: still rejected, no consumption.
        let add = |store: &Arc<Mutex<WorldStore>>, amount: i64| {
            store
                .lock()
                .unwrap()
                .add_item(
                    i64::from(player_id),
                    AddItemSpec {
                        self_id: 3031,
                        name: "Spirit Ore".to_string(),
                        amount,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
        };
        add(&store, 6);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1047, false, &mut out);
        assert!(packets_of(&out).iter().all(|p| p[0] != 0x48));
        assert_eq!(
            store.lock().unwrap().character_by_id(i64::from(player_id)).unwrap()
                .items.iter().filter(|it| it.self_id == 3031).map(|it| it.amount).sum::<i64>(),
            6
        );

        // 3. 7 Spirit Ore: cast starts and consumes all 7 at landing.
        add(&store, 1);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1047, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48), "with 7 ore the cast starts");
        let land_at = state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("active Mana Regeneration cast")
            .land_at_ms;
        let mut land_out = Vec::new();
        tick_combat(&world_data, &store, &mut state, land_at, &mut land_out);
        let remaining: i64 = store
            .lock()
            .unwrap()
            .character_by_id(i64::from(player_id))
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == 3031)
            .map(|it| it.amount)
            .sum();
        assert_eq!(remaining, 0, "Mana Regeneration Lv1 must consume 7 Spirit Ore at landing");
        assert!(
            state.sessions.get(&1).unwrap().effects.iter().any(|e| e.key == "mana_regeneration"),
            "Mana Regeneration buff lands after consuming Spirit Ore"
        );
    }

    #[test]
    fn active_skill_data_matches_c4_reagent_and_level_depend_tables() {
        let raw = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/Skills/Active/active.json"
        ))
        .expect("active.json readable");
        let parsed = crate::json::parse_json(&raw).expect("active.json parses");
        let entries = parsed.as_array().or_else(|| parsed.as_object()?.get("skills").and_then(|v| v.as_array())).expect("skill array");
        let skill = entries
            .iter()
            .find(|e| e.as_object().and_then(|o| o.get("selfId")).and_then(|v| v.as_i64()) == Some(1047))
            .expect("Mana Regeneration 1047 present");
        let levels = skill.as_object().unwrap().get("levels").and_then(|v| v.as_array()).unwrap();
        let pairs: Vec<(i64, i64)> = levels
            .iter()
            .map(|l| {
                let o = l.as_object().unwrap();
                (
                    o.get("itemId").and_then(|v| v.as_i64()).unwrap(),
                    o.get("itemCount").and_then(|v| v.as_i64()).unwrap(),
                )
            })
            .collect();
        assert_eq!(pairs, vec![(3031, 7), (3031, 9), (3031, 12), (3031, 15)]);

        let semantic = resolve_rule(1047, 1, "Mana Regeneration", 1.0, 1_200_000.0, true, -1.0);
        assert_eq!(semantic.item_consume_id, Some(3031.0));
        assert_eq!(semantic.level_depend, None, "absent levelDepend stays distinguishable from explicit 0");
    }

    /// Inserts a dead summon/pet-like NPC (killable, but not attackable) for
    /// corpse-mob target negative controls.
    fn insert_dead_summon_for_test(state: &mut WorldState, like_npc_id: u32) -> u32 {
        let summon_id = state.npc_world.allocate_id();
        let mut template = (*state.npc_world.npcs.get(&like_npc_id).unwrap().template).clone();
        template.kind = "Summon".to_string();
        let (x, y, z) = {
            let snap = state.hot_world.get_entity(like_npc_id).expect("source entity");
            (snap.x, snap.y, snap.z)
        };
        state.npc_world.npcs.insert(
            summon_id,
            crate::game_server::npc_world::NpcInstance {
                id: summon_id,
                template: Arc::new(template),
                blueprint: None,
                head: 0,
                dead: true,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: summon_id,
                flags: 0,
                hp: 1.0,
                max_hp: 1.0,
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
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(summon_id);
        summon_id
    }

    #[test]
    fn corpse_mob_skill_rejects_living_players_bots_player_corpses_and_dead_summons() {
        use l2_skills_core::skill_rules::resolve_rule;

        let (_world_data, _store, mut state, player_id, mob_id) = mystic_test_world(62.0, -90400);
        let semantic = resolve_rule(1129, 1, "Summon Reanimated Man", 1.0, 0.0, true, -1.0);
        assert_eq!(semantic.target, "corpse_mob", "skill 1129 target kind");
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(mob_id);

        // Self is never a valid corpse target.
        assert!(matches!(
            target_is_valid(&state, 1, player_id, player_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));

        // A living player, and even a dead player corpse, is not a monster corpse.
        let other_player_id = player_id + 1;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: other_player_id,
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
                x: -90500.0,
                y: 248250.0,
                z: -3568.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.char_to_conn.insert(i64::from(other_player_id), 2);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_actors
            .insert(i64::from(other_player_id));
        assert!(matches!(
            target_is_valid(&state, 1, player_id, other_player_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));
        state.hot_world.set_flags(other_player_id, 0);
        assert!(matches!(
            target_is_valid(&state, 1, player_id, other_player_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));

        // Bots are rejected too.
        let bot_id = other_player_id + 1;
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_bots
            .insert(i64::from(bot_id));
        assert!(matches!(
            target_is_valid(&state, 1, player_id, bot_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));

        // Dead summons/pets are killable but not attackable, so they must never be
        // consumed as corpse_mob targets (JS SkillExec requires attackable && dead).
        let dead_summon_id = insert_dead_summon_for_test(&mut state, mob_id);
        assert!(matches!(
            target_is_valid(&state, 1, player_id, dead_summon_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));

        // Positive control: a dead attackable monster corpse is a valid corpse_mob target.
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = true;
        state.hot_world.set_flags(mob_id, 0);
        assert!(target_is_valid(&state, 1, player_id, mob_id, &semantic, false).is_ok());
    }

    #[test]
    fn consuming_a_monster_corpse_removes_it_and_broadcasts_delete() {
        let (_world_data, _store, mut state, _player_id, mob_id) = mystic_test_world(62.0, -90400);
        let session = state.sessions.get_mut(&1).unwrap();
        session.known_npcs.insert(mob_id);
        session.target_id = Some(mob_id as i32);
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = true;
        state.hot_world.set_flags(mob_id, 0);
        state.npc_world.record_drop_attacker_levels(mob_id, 5.0, 5.0);

        let mut out = Vec::new();
        crate::game_server::summon::consume_npc_corpse(&mut state, mob_id, &mut out);

        assert!(!state.npc_world.npcs.contains_key(&mob_id), "corpse must leave NpcWorld");
        assert!(state.hot_world.get_entity(mob_id).is_none(), "corpse must leave hot world");
        assert!(
            !state.npc_world.drop_attacker_levels.contains_key(&mob_id),
            "consumed corpse must clear recorded drop-attacker levels"
        );
        let session = state.sessions.get(&1).unwrap();
        assert!(!session.known_npcs.contains(&mob_id), "viewer must forget the corpse");
        assert!(session.target_id.is_none(), "target must be cleared");
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert!(ops.contains(&0x12), "consumed corpse must broadcast DeleteObject, got {ops:?}");

        // Negative control: a living NPC is never removed by corpse consumption.
        let (_world_data, _store, mut state, _player_id, living_mob_id) =
            mystic_test_world(62.0, -90400);
        let mut out = Vec::new();
        crate::game_server::summon::consume_npc_corpse(&mut state, living_mob_id, &mut out);
        assert!(state.npc_world.npcs.contains_key(&living_mob_id));
        assert!(packets_of(&out).is_empty());

        // Negative control: a dead summon/pet is killable but not attackable, so
        // corpse consumption must leave it alone and emit no DeleteObject.
        let (_world_data, _store, mut state, _player_id, mob_id) = mystic_test_world(62.0, -90400);
        let dead_summon_id = insert_dead_summon_for_test(&mut state, mob_id);
        let mut out = Vec::new();
        crate::game_server::summon::consume_npc_corpse(&mut state, dead_summon_id, &mut out);
        assert!(state.npc_world.npcs.contains_key(&dead_summon_id));
        assert!(packets_of(&out).is_empty());
    }
    #[test]
    fn spiritshot_scales_magic_next_action_cooldown() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(500.0, -90400);
        let def = world_data.skill_def(1177).expect("Wind Strike");
        let level_def = def.resolve_level_def(1).expect("Wind Strike level 1");
        let mut semantic = resolve_rule(
            1177,
            1,
            &def.name,
            level_def.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        // No current C4 skill data has a magic cast with a positive
        // nextActionAttack cooldown (positive rows are physical; magic 279 has
        // 0), so drive the cooldown branch with a magic next-action semantic.
        semantic.next_action_attack = true;
        semantic.cool_time = Some(3000.0);
        semantic.static_hit_time = false;
        let now_ms = state.wall_clock.now_ms();
        let cast_spd = f64::from(
            state
                .sessions
                .get(&1)
                .unwrap()
                .actor
                .as_ref()
                .unwrap()
                .cast_spd,
        );
        let scaled = ((3000.0 * 333.0) / cast_spd.max(1.0)).floor().max(0.0);
        assert!(scaled > 100.0, "fixture cast speed {cast_spd}");

        let mut out = Vec::new();
        state.sessions.get_mut(&1).unwrap().spiritshot_loaded = false;
        begin_skill_cast(
            &world_data,
            &store,
            &mut state,
            1,
            player_id,
            1177,
            1,
            mob_id,
            def,
            level_def,
            &semantic,
            now_ms,
            &mut out,
        );
        let plain = state
            .sessions
            .get_mut(&1)
            .unwrap()
            .combat
            .active_cast
            .take()
            .expect("plain cast");
        assert!(plain.magic_skill);
        assert_eq!(plain.cool_end_ms - plain.land_at_ms, scaled as u64);

        out.clear();
        state.sessions.get_mut(&1).unwrap().spiritshot_loaded = true;
        begin_skill_cast(
            &world_data,
            &store,
            &mut state,
            1,
            player_id,
            1177,
            1,
            mob_id,
            def,
            level_def,
            &semantic,
            now_ms,
            &mut out,
        );
        let shot = state
            .sessions
            .get_mut(&1)
            .unwrap()
            .combat
            .active_cast
            .take()
            .expect("spiritshot cast");
        let expected_shot_cool = (scaled * 0.70).floor() as u64;
        assert_eq!(shot.cool_end_ms - shot.land_at_ms, expected_shot_cool);
        assert!(
            expected_shot_cool < scaled as u64,
            "spiritshot must reduce the next-action cooldown"
        );
        assert!(
            shot.land_at_ms - now_ms < plain.land_at_ms - now_ms,
            "spiritshot also reduces the magic cast hit time"
        );
        assert!(
            state.sessions.get(&1).unwrap().spiritshot_loaded,
            "the loaded shot stays set until landing"
        );
    }
}
