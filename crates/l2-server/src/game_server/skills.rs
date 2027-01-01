//! Hot-world skill casting: `SkillUse` validation, approach, `SkillStarted`,
//! `MagicSkillLaunched`, MP consumption, and magic damage execution.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_confirm_dlg, encode_console_text, encode_dest_selected,
    encode_magic_skill_canceld, encode_magic_skill_launched, encode_move_to_location,
    encode_move_to_pawn, encode_revive, encode_skill_duration_bar, encode_skill_started,
    encode_social_action, encode_stop_move, encode_target_selected, ConsoleParam,
};
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_hot_combat_core::{
    action_stop_coords, balance_life, c4_calc_melee_damage, calc_death_link_power, calc_fatal_power,
    calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms, combat_point_damage,
    combat_point_heal, distance_2d, magic_critical_rate, mana_heal_amount, mana_heal_percent,
    mana_recharge_amount, movement_stop_radius, physical_skill_crit_rate,
    resolve_damage_edge_rounding, resolve_magic_skill_hit, DamageTrait,
    MagicSkillAttacker, MagicSkillDefender, PlayerCombatStats,
};
use l2_cold_world_core::hit_rules::{calc_drain_heal, calc_heal_amount};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
use l2_c4_rules_core::calc_resurrect_restore_pct;
use l2_c4_rules_core::skills_buffs::{
    c4_cast_break_rolls, c4_dance_song_mp_cost, c4_skill_reflect_applies_bucket,
    c4_split_mp_consume, music_group_for_skill, should_replace_resurrect_offer,
    PendingResurrectOffer,
};
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_skills_core::lifecycle::{
    aggro_hate_for_skill, aggro_reduce_amount, apply_give_sp, c4_dispel_all_chance,
    c4_dispel_effect_chance,
    calc_heal_clamped, calc_heal_percent, calc_heal_with_gain_mul, is_cleanse_skill_type,
    select_bane_effects, select_cancel_effects_with_vuln, select_negate_effects,
    select_skill_targets, CleanEffectEntry, TargetCandidate,
};
use l2_skills_core::skill_rules::{resolve_rule, rolls_magic_level, shot_boosts_heal, SkillSemantic};
use l2_world_data::restart::{
    chaotic_respawn_coords, evaluate_recall_escape, respawn_coords, RecallEscapeState,
    RestartDestination,
};

use super::combat::{
    cancel_player_attack_and_approach, enter_npc_combat, enter_player_combat_stance,
    APPROACH_REPATH_INTERVAL_MS, WORLD_CLIENT_VIEW_RADIUS,
};
use super::*;

const CONSOLE_DEPLETED_MP: i32 = 24;
const CONSOLE_ACTOR_HIT: i32 = 35;
const CONSOLE_USED_SKILL: i32 = 46;
const CONSOLE_INCORRECT_TARGET: i32 = 109;
const SYSMSG_S1_S2: i32 = 614;
/// C4 `SystemMessageId`: `Resurrection has already been proposed.`
const SYSMSG_RESURRECTION_ALREADY_PROPOSED: i32 = 1513;
/// C4 `SystemMessageId`: pet already has a pending resurrection proposal (`0x5ea`).
const SYSMSG_RESURRECTION_PET_ALREADY_PROPOSED: i32 = 1514;
/// C4 `SystemMessageId`: owner already has a pending resurrection proposal (`0x5eb`).
const SYSMSG_RESURRECTION_OWNER_ALREADY_PROPOSED: i32 = 1515;
/// C4 `SystemMessageId::CANT_SEE_TARGET` ("Cannot see target.").
const SYSMSG_CANT_SEE_TARGET: i32 = 181;
const MAGIC_LAUNCH_LEAD_THRESHOLD_MS: u64 = 420;
const MAGIC_LAUNCH_LEAD_MS: u64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CastLandingKind {
    #[default]
    None,
    CombatPointHeal,
    CombatPointDamage,
    BalanceLife,
    ManaHeal,
    ManaHealPercent,
    ManaRecharge,
    Heal,
    HealPercent,
    HealStatic,
    HealHot,
    HealCleanse,
    GiveSp,
    Recall,
    Cancel,
    Bane,
    Negate,
    AggroHate,
    AggroReduce,
    Unlock,
    AggroReduceChar,
    AggroRemove,
}

impl CastLandingKind {
    fn from_skill_type(skill_type: &str) -> Self {
        match skill_type {
            "combatPointHeal" => Self::CombatPointHeal,
            "combatPointDamage" => Self::CombatPointDamage,
            "balanceLife" => Self::BalanceLife,
            "manaHeal" => Self::ManaHeal,
            "manaHealPercent" => Self::ManaHealPercent,
            "manaRecharge" => Self::ManaRecharge,
            "heal" => Self::Heal,
            "healPercent" => Self::HealPercent,
            "healStatic" => Self::HealStatic,
            "healHot" => Self::HealHot,
            "healCleanse" => Self::HealCleanse,
            "giveSp" => Self::GiveSp,
            "recall" => Self::Recall,
            "cancel" => Self::Cancel,
            "bane" => Self::Bane,
            "negate" => Self::Negate,
            "aggro" | "aggroHate" | "aggroDamage" => Self::AggroHate,
            "unlock" => Self::Unlock,
            "aggroReduce" => Self::AggroReduce,
            "aggroReduceChar" => Self::AggroReduceChar,
            "aggroRemove" => Self::AggroRemove,
            _ => Self::None,
        }
    }

    fn as_skill_type(self) -> &'static str {
        match self {
            Self::CombatPointHeal => "combatPointHeal",
            Self::CombatPointDamage => "combatPointDamage",
            Self::BalanceLife => "balanceLife",
            Self::ManaHeal => "manaHeal",
            Self::ManaHealPercent => "manaHealPercent",
            Self::ManaRecharge => "manaRecharge",
            Self::Heal => "heal",
            Self::HealPercent => "healPercent",
            Self::HealStatic => "healStatic",
            Self::HealHot => "healHot",
            Self::HealCleanse => "healCleanse",
            Self::GiveSp => "giveSp",
            Self::Recall => "recall",
            Self::Cancel => "cancel",
            Self::Bane => "bane",
            Self::Negate => "negate",
            Self::Unlock => "unlock",
            Self::AggroHate => "aggroDamage",
            Self::AggroReduce => "aggroReduce",
            Self::AggroReduceChar => "aggroReduceChar",
            Self::AggroRemove => "aggroRemove",
            Self::None => "",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum RecallWhere {
    #[default]
    Town,
    ClanHall,
    Castle,
    Unknown,
}

impl RecallWhere {
    fn from_semantic(raw: Option<&str>) -> Self {
        match raw {
            None | Some("Town") => Self::Town,
            Some("ClanHall") => Self::ClanHall,
            Some("Castle") => Self::Castle,
            Some(_) => Self::Unknown,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Town => "Town",
            Self::ClanHall => "ClanHall",
            Self::Castle => "Castle",
            Self::Unknown => "",
        }
    }
}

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
    /// Routes damage/scaling through the magic formula (`M.Atk` vs `M.Def`) even
    /// when `magic_skill` (`is_magic = 0`, immune to `magicMute`) is false.
    pub uses_magic_formula: bool,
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
    pub is_sow: bool,
    pub is_harvest: bool,
    pub spoil_on_hit: bool,
    pub is_drain_skill: bool,
    pub is_cleanse_skill: bool,
    pub is_create_item_skill: bool,
    pub unlock_door_chance: f64,
    pub landing_kind: CastLandingKind,
    pub area_radius: f64,
    pub is_aura: bool,
    /// Explicit Ctrl/force modifier captured at cast start.
    pub force: bool,
    pub target_is_party: bool,
    pub target_is_ally: bool,
    pub cp_damage_percent: f64,
    pub mana_heal_percent: f64,
    pub recall_where: RecallWhere,
    /// `semantic.over_hit`: this skill is eligible for the C4 overhit EXP bonus.
    pub over_hit: bool,
    /// `semantic.hp_link`: scales final hit damage by missing HP (`i_physical_attack_hp_link`).
    pub hp_link: bool,
    /// `semantic.turn_back`: flips target heading by 180 degrees (e.g. Bluff 358).
    pub turn_back: bool,
    /// `semantic.remove_target`: clears target lock on affected enemies (347/353/358).
    pub remove_target: bool,
    /// `semantic.skill_type == "seed"`: instills an elemental seed (1285-1287).
    pub is_seed_skill: bool,
    /// `semantic.skill_type == "resurrect"`: revives a dead `corpse_player` target.
    pub is_resurrect_skill: bool,
    /// Resurrection restore percentage (`skill.power`, e.g. 20/30/.../70).
    pub resurrect_percent: f64,
    /// `semantic.effect_range`: maximum 2D range allowed at cast landing (used by `corpse_pet` `2179`).
    pub effect_range: f64,
    /// `semantic.lethal`: C4 lethal / half-kill rule applied after a landing hit.
    pub lethal: Option<l2_skills_core::skill_rules::LethalDef>,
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
    pub is_item_skill: bool,
    pub weapon_self_id: u32,
}

fn is_self_centered_skill(semantic: &SkillSemantic) -> bool {
    matches!(
        semantic.target.as_str(),
        "self" | "party" | "ally" | "corpse_ally"
    ) || semantic.source_target.as_deref() == Some("aura")
}

/// Hostile self/enemy aura predicate using an explicit allowlist so utility
/// auras (`createItem`, `summon`, `teleport`, `heal`, `buff`) are never treated
/// as hostile. Covers canonical C4 `target="self"` hostile auras (`4690`, `4738`).
fn is_hostile_aura_skill(semantic: &SkillSemantic) -> bool {
    semantic.source_target.as_deref() == Some("aura")
        && (semantic.target == "enemy"
            || (semantic.target == "self"
                && (matches!(
                    semantic.skill_type.as_str(),
                    "damage"
                        | "damageEffect"
                        | "aggroDamage"
                        | "aggro"
                        | "aggroHate"
                        | "cancel"
                        | "bane"
                        | "negate"
                ) || semantic.effect_type.as_deref() == Some("debuff"))))
}

fn is_blow_cast(world_data: &LoadedWorldData, cast: &PlayerActiveCast) -> bool {
    if cast.magic_skill {
        return false;
    }
    world_data
        .skill_def(cast.skill_id)
        .and_then(|d| {
            let lv = d.resolve_level_def(cast.skill_level)?;
            let sem = resolve_rule(
                cast.skill_id as i32,
                lv.level,
                &d.name,
                lv.power,
                f64::from(d.buff),
                d.spell,
                f64::from(d.distance),
            );
            Some(sem.skill_type == "blow")
        })
        .unwrap_or(false)
}

/// C4 skill reflection bucket: `0` = physical, `1` = magic, `2` = other (song/dance).
fn skill_reflect_bucket(skill_id: u32, magic_skill: bool) -> u8 {
    if music_group_for_skill(skill_id as i32).is_some() {
        2
    } else if magic_skill {
        1
    } else {
        0
    }
}

fn is_corpse_target_kind(target_kind: &str) -> bool {
    matches!(
        target_kind,
        "corpse_mob" | "corpse_player" | "corpse_pet" | "corpse_ally"
    )
}

/// Resurrection skills wired by the hot runtime: single-target `1016`,
/// mass `corpse_ally` (`1254`), scroll-style `corpse_player` skills
/// (`2014`/`2049`/`2062`), and pet `corpse_pet` (`2179`).
fn is_supported_resurrect_skill(skill_id: u32) -> bool {
    matches!(skill_id, 1016 | 1254 | 2014 | 2049 | 2062 | 2179)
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
        "effect" | "damageEffect" | "hot" | "manaHot" | "healHot" | "seed"
    )
}

fn is_drain_skill_type(skill_type: &str) -> bool {
    skill_type == "drain"
}

/// Required reagent (item_id, count) for a cast: semantic override first, then
/// the level record from active skill data (e.g. Mana Regeneration 1047
/// consumes Spirit Ore 3031, 7/9/12/15 by level).
pub(super) fn skill_item_requirement(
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
/// Resurrection scrolls 2014/2049/2062 and pet scroll 2179 consume their
/// scroll item (737/3936/3959/6387) at landing; 1016/1254 have no reagent.
fn should_consume_skill_items(skill_type: &str) -> bool {
    l2_skills_core::lifecycle::should_consume_skill_items(skill_type)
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
            .filter(|it| it.self_id == item_id && !it.equipped && it.amount > 0)
            .map(|it| it.amount)
            .sum::<i64>()
            >= count
    })
}

fn effective_skill_power(
    semantic: &SkillSemantic,
    base_power: f64,
    cur_hp: f64,
    max_hp: f64,
) -> f64 {
    match semantic.skill_type.as_str() {
        "deathLink" => calc_death_link_power(base_power, cur_hp, max_hp),
        "fatal" if semantic.hp_link => base_power,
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
    Some((level, def, level_def, semantic))
}

fn target_is_valid(
    state: &WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: u32,
    target_id: u32,
    semantic: &SkillSemantic,
    ctrl: bool,
) -> Result<(f64, f64, f64, f64), Option<i32>> {
    // Olympiad spectators cannot cast self-skills or any targeted skills (incl. Return / Party Return).
    if super::olympiad::is_spectator(state, i64::from(player_id)) {
        return Err(None);
    }
    if target_id == player_id {
        if (semantic.target == "enemy" && semantic.source_target.as_deref() != Some("aura") && semantic.skill_type != "seed")
            || (is_corpse_target_kind(&semantic.target) && semantic.target != "corpse_ally")
            || l2_skills_core::lifecycle::is_siege_hammer_skill(skill_id)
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
    // Giran Arena and Olympiad combat isolation.
    if !super::arena::check_arena_interaction(state, player_id, target_id).0 {
        return Err(None);
    }
    if super::olympiad::check_olympiad_interaction(state, player_id, target_id)
        .is_some_and(|(can_interact, _)| !can_interact)
    {
        return Err(None);
    }
    // Strict `op_siege_hammer` gate (`325` Strider Siege Assault): ONLY this
    // skill accepts intact castle doors, and ONLY while mounted on a strider
    // belonging to an active attacking clan on that door's castle.
    if l2_skills_core::lifecycle::is_siege_hammer_skill(skill_id) {
        let mounted_on_strider =
            super::summon::is_strider_npc_id(session.mount_npc_id.max(0) as u32);
        let door_info = super::siege::castle_door_attack_target(state, target_id);
        let (is_door, is_destroyed, is_invuln) = door_info
            .map(|(_, _, _, _, d, inv)| (true, d, inv))
            .unwrap_or((false, false, false));
        if l2_skills_core::lifecycle::validate_siege_hammer_target(
            mounted_on_strider,
            is_door,
            is_destroyed,
            is_invuln,
        )
        .is_err()
        {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let caster_clan = session.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
        let caster_pos = state
            .hot_world
            .get_entity(player_id)
            .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
        if !super::siege::is_castle_door_attackable_by_clan(
            state,
            target_id,
            caster_clan,
            caster_pos,
        ) {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some((x, y, z, radius, _, _)) = door_info else {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        };
        return Ok((x, y, z, radius));
    }
    let required_race =
        l2_skills_core::lifecycle::required_target_race(semantic.undead_only, None);
    let companion_req = l2_skills_core::lifecycle::companion_requirement_for_skill(skill_id)
        .or_else(|| {
            (semantic.target == "corpse_pet")
                .then_some(l2_skills_core::lifecycle::CompanionKind::Pet)
        });
    if super::arena::is_arena_opponent(state, target_id) {
        if semantic.target != "enemy" || required_race.is_some() {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some((_, radius, x, y, z)) = super::arena::opponent_attack_target(state, target_id)
        else {
            return Err(None);
        };
        return Ok((x, y, z, radius));
    }
    if semantic.skill_type == "unlock" {
        if let Some(coords) = super::siege::castle_door_target(state, target_id) {
            return Ok(coords);
        }
        if session.known_npcs.contains(&target_id)
            && let Some(npc) = state.npc_world.npcs.get(&target_id)
            && !npc.dead
            && l2_skills_core::lifecycle::is_unlockable_chest_kind(&npc.template.kind)
            && let Some(snap) = state.hot_world.get_entity(target_id)
        {
            return Ok((
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
                npc.template.radius,
            ));
        }
        return Err(Some(CONSOLE_INCORRECT_TARGET));
    }
    if session.known_bots.contains(&target_i64) {
        // A player may resurrect a fallen companion, but cannot use a bot
        // as a pet/mob corpse or resurrect an unrelated character.
        #[cfg(feature = "bots")]
        if semantic.target == "corpse_player" && semantic.skill_type == "resurrect"
            && super::bots::aid::corpse(state, player_id, target_id)
        {
            return super::bots::bot_attack_target(state, target_id)
                .map(|(_, r, x, y, z)| (x, y, z, r)).ok_or(None);
        }
        if matches!(
            semantic.target.as_str(),
            "corpse_mob" | "corpse_player" | "corpse_pet"
        ) {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        if semantic.target == "clan" || semantic.source_target.as_deref() == Some("clan") {
            let viewer_clan = session.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
            let target_clan = super::bots::bot_clan_id(&state.sim.living, target_i64).unwrap_or(0);
            if !l2_skills_core::lifecycle::same_pledge_satisfied(viewer_clan, target_clan) {
                return Err(Some(CONSOLE_INCORRECT_TARGET));
            }
        }
        // Bot targets: offensive skills only (bots have no effect store yet).
        if semantic.target != "enemy" {
            #[cfg(feature = "bots")]
            if super::bots::aid::allowed(semantic)
                && super::bots::aid::companion(state, player_id, target_id)
            {
                return super::bots::bot_skill_target(state, target_id).ok_or(None);
            }
            return Err(None);
        }
        // Neutral bots need an explicit Ctrl/force cast or a hostile relation.
        let viewer_clan = session.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
        if !ctrl
            && !super::bots::bot_relation_attackable(state, viewer_clan, target_i64)
        {
            return Err(None);
        }
        if required_race.is_some() || semantic.mob_only || semantic.confusion_mob_only {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some((x, y, z, radius)) = super::bots::bot_skill_target(state, target_id)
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
        if let Some(req_kind) = companion_req {
            let summon_opt = state.npc_world.summons.get(&target_id);
            let companion_ok = l2_skills_core::lifecycle::companion_requirement_satisfied(
                req_kind,
                summon_opt.is_some(),
                summon_opt.is_some_and(|s| s.is_pet),
            );
            let dead_ok = if semantic.target == "corpse_pet" {
                summon_opt.is_some_and(|s| s.pet_dead)
                    && state.npc_world.npcs.get(&target_id).is_some_and(|n| n.dead)
            } else {
                true
            };
            if !companion_ok || !dead_ok {
                return Err(Some(CONSOLE_INCORRECT_TARGET));
            }
        }
        let Some(npc) = state.npc_world.npcs.get(&target_id) else {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        };
        let Some(tsnap) = state.hot_world.get_entity(target_id) else {
            return Err(None);
        };
        let corpse_target = is_corpse_target_kind(&semantic.target);
        if corpse_target != npc.dead {
            return Err(None);
        }
        if semantic.target == "corpse_mob" {
            let consumes_body = !matches!(semantic.skill_type.as_str(), "sweep" | "harvest");
            let valid = if consumes_body {
                l2_skills_core::lifecycle::validate_consume_body_target(
                    npc.template.is_attackable(),
                    npc.dead,
                    npc.template.raid_boss || npc.template.kind == "Boss",
                )
            } else {
                npc.template.is_attackable()
            };
            if !valid {
                return Err(Some(CONSOLE_INCORRECT_TARGET));
            }
        }
        let viewer_clan = session.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
        let hq_attackable =
            super::siege::siege_hq_attackable_by_clan(state, target_id, viewer_clan);
        if semantic.target == "enemy"
            && (hq_attackable == Some(false) || (!npc.template.is_attackable() && !ctrl))
        {
            return Err(None);
        }
        if semantic.target == "friendly" && npc.template.is_attackable() {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        if required_race.is_some_and(|req| {
            !l2_skills_core::lifecycle::target_race_satisfied(
                req,
                &npc.template.race,
                npc.template.undead,
            )
        }) {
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
        if matches!(semantic.target.as_str(), "corpse_mob" | "corpse_pet") {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        if semantic.target == "clan" || semantic.source_target.as_deref() == Some("clan") {
            let caster_clan = session.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
            let target_clan = state
                .char_to_conn
                .get(&target_i64)
                .and_then(|tc| state.sessions.get(tc))
                .and_then(|s| s.actor.as_ref())
                .map(|a| a.clan_id)
                .unwrap_or(0);
            if !l2_skills_core::lifecycle::same_pledge_satisfied(caster_clan, target_clan) {
                return Err(Some(CONSOLE_INCORRECT_TARGET));
            }
        }
        if semantic.skill_type == "seed" {
            let Some(tsnap) = state.hot_world.get_entity(target_id) else {
                return Err(None);
            };
            if (tsnap.flags & FLAG_ALIVE) == 0 {
                return Err(None);
            }
            let radius = state
                .char_to_conn
                .get(&target_i64)
                .and_then(|tc| state.sessions.get(tc))
                .and_then(|s| s.actor.as_ref())
                .map(|a| a.radius)
                .unwrap_or(0.0);
            return Ok((f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z), radius));
        }
        if semantic.target == "enemy" {
            if target_id == player_id {
                return Err(Some(CONSOLE_INCORRECT_TARGET));
            }
            let Some(&tconn) = state.char_to_conn.get(&target_i64) else {
                return Err(Some(CONSOLE_INCORRECT_TARGET));
            };
            if required_race.is_some() || semantic.mob_only || semantic.confusion_mob_only {
                return Err(Some(CONSOLE_INCORRECT_TARGET));
            }
            let Some(tsnap) = state.hot_world.get_entity(target_id) else {
                return Err(None);
            };
            if (tsnap.flags & FLAG_ALIVE) == 0 {
                return Err(None);
            }
            let Some(tactor) = state.sessions.get(&tconn).and_then(|s| s.actor.as_ref()) else {
                return Err(None);
            };
            if semantic.skill_type != "seed"
                && !ctrl
                && !super::pvp::is_player_auto_attackable_no_peace(state, conn_id, tconn, state.wall_clock.now_ms())
            {
                return Err(None);
            }
            return Ok((
                f64::from(tsnap.x),
                f64::from(tsnap.y),
                f64::from(tsnap.z),
                tactor.radius,
            ));
        }
        // A player resurrection target must have a live player session; a dead
        // actor with no connection (for example a bot actor or a disconnected
        // corpse) is rejected before casting instead of consuming a scroll later.
        let Some(tsnap) = state.hot_world.get_entity(target_id) else {
            return Err(None);
        };
        let dead = (tsnap.flags & FLAG_ALIVE) == 0;
        if semantic.target == "corpse_player" {
            let has_session = state.char_to_conn.contains_key(&target_i64);
            let in_oly = super::olympiad::is_in_active_olympiad_match(state, target_i64);
            if l2_skills_core::lifecycle::evaluate_resurrection_cond(
                dead,
                has_session,
                false,
                false,
                in_oly,
                false,
            )
            .is_err()
            {
                return Err(if has_session && !in_oly {
                    None
                } else {
                    Some(CONSOLE_INCORRECT_TARGET)
                });
            }
        }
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
    if state.sim.vehicles.boat_id_for_char(i64::from(player_id)) != 0 {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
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
    let (mut stop_x, mut stop_y, mut stop_z) =
        action_stop_coords(px, py, pz, tx, ty, tz, move_radius, true);

    let px_i = f64_to_i32(px);
    let py_i = f64_to_i32(py);
    let pz_i = f64_to_i32(pz);
    let mut clamped_to_wall = false;
    if state.geodata.has_region_for(px_i, py_i) {
        let scz = state.geodata.floor_z(px_i, py_i, pz_i).unwrap_or(pz_i);
        let dcz = state.geodata.floor_z(stop_x, stop_y, stop_z).unwrap_or(stop_z);
        let (reached, (cx, cy, cz)) =
            state.geodata.walk_straight_end((px_i, py_i, scz), (stop_x, stop_y, dcz));
        if !reached {
            let step_dist = (f64::from(cx) - px).hypot(f64::from(cy) - py);
            if step_dist < 16.0 || state.geodata.is_in_virtual_obstacle(cx, cy) {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.skill_approach = None;
                }
                let was_moving = (psnap.flags & FLAG_MOVING) != 0;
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
                let msg = encode_console_text(SYSMSG_CANT_SEE_TARGET, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            stop_x = cx;
            stop_y = cy;
            stop_z = cz;
            clamped_to_wall = true;
        }
    }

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
    ctrl: bool,
    def: &crate::data_loader::SkillDef,
    level_def: &crate::data_loader::SkillLevelDef,
    semantic: &SkillSemantic,
    consume_reagent_at_landing: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let Some((actor_name, actor_level, cast_spd, atk_spd, caster_wit, weapon_self_id, mods, gear_magic_mp_mul)) =
        state.sessions.get(&conn_id).and_then(|s| {
        let a = s.actor.as_ref()?;
        let wid = super::shots::equipped_weapon_self_id(a).unwrap_or(0);
        let mods = super::effects::compute_modifiers(&s.effects, now_ms);
        Some((
            a.name.clone(),
            a.level,
            a.cast_spd,
            a.combat.atk_spd,
            a.combat.wit,
            wid,
            mods,
            a.gear_stats.magic_mp_consume_mul,
        ))
    }) else {
        return;
    };

    let ench_scale = l2_skills_core::skill_enchant::enchant_scaling(skill_level);
    // C4 Raid Curse (4215 Silence) when casting on an alive Raid Boss > 8 levels below,
    // casting a non-offensive support/party/ally skill on an actor engaged with such a boss,
    // or casting an aura/area offensive skill overlapping such a boss.
    if let Some(boss_id) =
        raid_curse_boss_for_skill(state, conn_id, player_id, target_id, actor_level, semantic)
    {
        super::effects::apply_raid_curse(
            world_data,
            store,
            state,
            conn_id,
            boss_id,
            true,
            now_ms,
            outbound,
        );
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let base_mp = semantic.mp_consume.unwrap_or(level_def.mp);
    let magic_skill = semantic.is_magic.unwrap_or(def.spell);
    let music_group = music_group_for_skill(skill_id as i32);
    let (mp_mul, mp_diff) = if music_group.is_some() {
        (1.0, mods.music_mp_consume_diff)
    } else if magic_skill {
        (mods.magic_mp_consume_mul * gear_magic_mp_mul, mods.magic_mp_consume_diff)
    } else {
        (mods.physical_mp_consume_mul, mods.physical_mp_consume_diff)
    };
    let mp_mul = mp_mul * ench_scale.mp_cost_mul;
    let stacked_mp = if let Some(group) = music_group {
        let active_same_group = state
            .sessions
            .get(&conn_id)
            .map(|s| {
                s.effects
                    .iter()
                    .filter(|e| {
                        e.expires_at_ms.is_none_or(|exp| exp > now_ms)
                            && e.id != skill_id
                            && music_group_for_skill(e.id as i32) == Some(group)
                    })
                    .count()
            })
            .unwrap_or(0);
        let music_mp_mul = match group {
            l2_c4_rules_core::skills_buffs::MusicGroup::Dance => mods.dance_mp_consume_mul,
            l2_c4_rules_core::skills_buffs::MusicGroup::Song => mods.song_mp_consume_mul,
        };
        c4_dance_song_mp_cost(base_mp, active_same_group, music_mp_mul)
    } else {
        base_mp
    };
    let total_mp_cost = (calc_skill_mp_cost(stacked_mp, mp_mul, 1.0) + mp_diff).max(0.0);
    let (raw_mp1, raw_mp2) = c4_split_mp_consume(
        level_def.mp_consume1,
        level_def.mp_consume2,
        stacked_mp,
        magic_skill,
    );
    let (mp_consume1, mp_consume2) =
        split_mp_consume_with_diff(raw_mp1, raw_mp2, total_mp_cost, mp_mul, mp_diff);
    if f64::from(psnap.mp) < mp_consume1 + mp_consume2 {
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

    // Re-check elemental seeds at cast start (using `now_ms`) so seeds that
    // expired while approaching an out-of-range target cannot fire `i_remove_m_power` skills (1288-1294, 1326-1327).
    if l2_skills_core::lifecycle::is_remove_m_power_skill(skill_id)
        && let Some(cond) = semantic.condition.as_ref()
        && !cond.elemental_seeds.is_empty()
        && state.sessions.get(&conn_id).is_some_and(|s| {
            !l2_skills_core::lifecycle::elemental_seeds_satisfied(
                &s.elemental_seeds,
                now_ms,
                cond.elemental_seeds,
            )
        })
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        let speak = l2_c4_protocol::game_responses::encode_speak(
            player_id as i32,
            0,
            &actor_name,
            "Not enough elemental seeds.",
        );
        queue_send(&mut state.sessions, conn_id, &speak, outbound);
        return;
    }

    if target_id != player_id
        && semantic.effect_type.as_deref() != Some("buff")
        && matches!(semantic.target.as_str(), "enemy" | "area" | "enemy_only")
    {
        super::combat::maybe_apply_raid_anti_strider_curse(
            world_data, store, state, player_id, target_id, now_ms, outbound,
        );
    }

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
    let raw_hit_time_f64 = calc_skill_hit_time(
        base_hit_time,
        speed,
        magic_skill,
        cast_spiritshot,
        semantic.static_hit_time,
    );
    let hit_time_f64 = if skill_id == l2_siege_core::rules::SEAL as u32
        && state.sim.config.sieges.seal_cast_ms > 0
    {
        state.sim.config.sieges.seal_cast_ms as f64
    } else {
        raw_hit_time_f64
    };
    let hit_time_wire = js_num_to_wire_i32(hit_time_f64);
    let hit_time_ms = hit_time_f64.round().max(0.0) as u64;

    let base_reuse = semantic
        .reuse_time
        .or_else(|| level_def.reuse.map(f64::from))
        .unwrap_or(f64::from(def.reuse));
    let (reuse_mul, reuse_div) = if music_group.is_some() {
        (mods.music_reuse_mul, 1.0)
    } else if magic_skill {
        (mods.m_reuse_mul, mods.m_reuse_div)
    } else {
        (mods.p_reuse_mul, mods.p_reuse_div)
    };
    let mut reuse_ms = calc_skill_reuse_ms(base_reuse, speed, semantic.static_reuse, reuse_mul, reuse_div);
    let (mastery_base, mastery_mul, actor_str, actor_class_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.combat.skill_mastery, a.combat.skill_mastery_mul, a.combat.str, a.class_id))
        .unwrap_or((0.0, 1.0, 20, 0));
    let mastery_factor = mastery_base * mastery_mul;
    if !semantic.static_reuse && reuse_ms > 0 && mastery_factor > 0.0 {
        let stat_factor = if magic_skill {
            let base_int = world_data
                .static_world
                .get_class_template(actor_class_id as u32)
                .map(|t| t.base_int as i32)
                .unwrap_or(20);
            let eff_int = l2_hot_combat_core::effects::apply_base_stat_mod(
                base_int,
                mods.int_add,
                mods.int_mul,
            );
            l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_INT, eff_int.clamp(1, 99))
        } else {
            l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_STR, actor_str.clamp(1, 99))
        };
        let chance_pct =
            l2_hot_combat_core::skill_mastery_chance_pct(stat_factor, mastery_base, mastery_mul);
        if state.npc_world.rng.next_f64() * 100.0 < chance_pct {
            reuse_ms = 0;
        }
    }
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

    // C4 split MP consumption: deduct mpConsume1 immediately on cast start (0x48);
    // mpConsume2 is stored on PlayerActiveCast.mp_cost and deducted only on completion.
    if mp_consume1 > 0.0 {
        let new_mp = (f64::from(psnap.mp) - mp_consume1).max(0.0) as f32;
        let _ = state.hot_world.set_vitals(
            player_id,
            psnap.hp,
            psnap.max_hp,
            new_mp,
            psnap.max_mp,
            psnap.cp,
            psnap.max_cp,
        );
        let status_pkt = build_vitals_status_update(
            player_id as i32,
            f64::from(psnap.hp),
            f64::from(psnap.max_hp),
            f64::from(new_mp),
            f64::from(psnap.max_mp),
            f64::from(psnap.cp),
            f64::from(psnap.max_cp),
        );
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
    }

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

    // Consume required elemental seeds on cast start (0x48) so `i_remove_m_power` spells with
    // hitTime > seed_duration_ms (e.g. 1288-1294, 1326-1327 hitTime=7s vs 5s seeds) consume
    // them immediately instead of letting them expire mid-cast.
    if l2_skills_core::lifecycle::is_remove_m_power_skill(skill_id)
        && let Some(cond) = semantic.condition.as_ref()
    {
        if !cond.elemental_seeds.is_empty() {
            let removed_visual = if let Some(s) = state.sessions.get_mut(&conn_id) {
                l2_skills_core::lifecycle::consume_elemental_seeds(
                    &mut s.elemental_seeds,
                    now_ms,
                    cond.elemental_seeds,
                );
                let changed = super::effects::remove_consumed_seed_effects(
                    &mut s.effects,
                    &s.elemental_seeds,
                    now_ms,
                );
                if changed {
                    s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
                }
                changed
            } else {
                false
            };
            if removed_visual {
                super::effects::refresh_player_after_effect_change(
                    world_data, store, state, conn_id, now_ms, false, outbound,
                );
            }
        }
    }

    let launch_at_ms = if magic_skill && hit_time_ms > MAGIC_LAUNCH_LEAD_THRESHOLD_MS {
        Some(now_ms.saturating_add(hit_time_ms - MAGIC_LAUNCH_LEAD_MS))
    } else {
        None
    };
    let land_at_ms = now_ms.saturating_add(hit_time_ms);
    let cool_ms = if semantic.next_action_attack {
        l2_hot_combat_core::shots::compute_skill_cool_time_ms(
            semantic.cool_time.unwrap_or(0.0),
            speed,
            magic_skill,
            cast_spiritshot,
            semantic.static_hit_time,
        ) as u64
    } else {
        0
    };

    let base_power = semantic.power.unwrap_or(level_def.power);
    let landing_kind = CastLandingKind::from_skill_type(&semantic.skill_type);
    let power = match landing_kind {
        CastLandingKind::Heal
        | CastLandingKind::HealPercent
        | CastLandingKind::HealStatic
        | CastLandingKind::HealHot
        | CastLandingKind::HealCleanse
        | CastLandingKind::CombatPointHeal => {
            semantic.heal_power.unwrap_or(base_power) * ench_scale.power_mul
        }
        CastLandingKind::ManaHeal | CastLandingKind::ManaRecharge => {
            semantic.mana_power.unwrap_or(base_power) * ench_scale.power_mul
        }
        CastLandingKind::ManaHealPercent => {
            semantic.mana_heal_percent.unwrap_or(base_power) * ench_scale.power_mul
        }
        _ => effective_skill_power(
            semantic,
            base_power * ench_scale.power_mul,
            f64::from(psnap.hp),
            f64::from(psnap.max_hp),
        ),
    };
    let area_radius = semantic.radius;
    let target_is_party = semantic.target == "party";
    let target_is_ally = semantic.target == "ally";
    let cp_damage_percent = semantic.cp_damage_percent.unwrap_or(base_power);
    let mana_heal_percent = semantic.mana_heal_percent.unwrap_or(0.0);
    let recall_where = RecallWhere::from_semantic(semantic.teleport_where_type.as_deref());
    let hp_cost = semantic.hp_consume.unwrap_or(level_def.hp).max(0.0);
    let is_aura_enemy = is_hostile_aura_skill(semantic);
    let is_enemy_target = semantic.target == "enemy" || is_aura_enemy;
    let is_damage_skill = is_damage_skill_type(&semantic.skill_type);
    let is_drain_skill = is_drain_skill_type(&semantic.skill_type);
    let is_drain_with_effect = is_drain_skill && semantic.effect.is_some();
    let is_effect_skill = is_effect_skill_type(&semantic.skill_type)
        || is_drain_with_effect
        || ((landing_kind == CastLandingKind::HealPercent
            || semantic.skill_type == "aggroReduceChar")
            && semantic.effect.is_some());
    let is_cleanse_skill = is_cleanse_skill_type(&semantic.skill_type);
    let is_spoil = semantic.skill_type == "spoil";
    let is_sweep = semantic.skill_type == "sweep";
    let is_sow = semantic.skill_type == "sow";
    let is_harvest = semantic.skill_type == "harvest";
    let spoil_on_hit = semantic.spoil_on_hit;
    let is_create_item_skill = semantic.skill_type == "createItem";
    let unlock_door_chance = semantic.unlock_door_chance.unwrap_or(0.0);
    let is_resurrect_skill =
        semantic.skill_type == "resurrect" && is_supported_resurrect_skill(skill_id);
    // Canonical C4: caster WIT modifier applies to all `i_resurrection` skills
    // (1016, 1254, and scrolls 2014/2049/2062). 2179 uses
    // `pet_resurrect_recovery_percent` with canonical C4 effect power 200
    // (100% recovery for all WIT >= 6, scaling down to 80%..96% for WIT 1..5).
    let resurrect_percent = if is_resurrect_skill {
        if skill_id == 2179 {
            l2_cold_world_core::resurrect::pet_resurrect_recovery_percent(
                l2_cold_world_core::resurrect::PET_RESURRECT_2179_EFFECT_POWER,
                caster_wit,
            )
        } else {
            let base_lv = l2_skills_core::skill_enchant::enchant_base_level(
                skill_level,
                level_def.level,
            );
            let resolved = l2_cold_world_core::resurrect::c4_resurrect_recovery_percent(
                skill_id,
                u32::try_from(base_lv).unwrap_or(0),
                caster_wit,
            );
            resolved.unwrap_or_else(|| calc_resurrect_restore_pct(power, caster_wit))
        }
    } else {
        0.0
    };
    let is_corpse_target =
        is_corpse_target_kind(&semantic.target) && semantic.target != "corpse_ally";
    let magic_level = level_def
        .magic_level
        .map(f64::from)
        .or(semantic.magic_level)
        .unwrap_or(0.0);
    let base_crit_rate = semantic.base_crit_rate.unwrap_or(0.0);
    let level_depend = semantic.level_depend.unwrap_or(0.0);
    let rolls_magic = rolls_magic_level(semantic, magic_skill);
    let (consume_item_id, consume_item_count) = if consume_reagent_at_landing {
        let base = if should_consume_skill_items(&semantic.skill_type) {
            skill_item_requirement(semantic, level_def)
        } else {
            (0, 0)
        };
        if base.0 > 0 && base.1 > 0 {
            base
        } else if let Some(arrow_id) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .and_then(|a| {
                super::skill_requirements::bow_skill_arrow_item(world_data, a, semantic)
            })
        {
            (arrow_id, 1)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.active_cast = Some(PlayerActiveCast {
            skill_id,
            skill_level,
            target_id,
            magic_skill,
            uses_magic_formula: semantic.uses_magic_formula_effective(def.spell),
            trait_kind: DamageTrait::from_trait_name(&semantic.trait_name),
            mp_cost: mp_consume2,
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
            is_sow,
            is_harvest,
            spoil_on_hit,
            is_drain_skill,
            is_cleanse_skill,
            is_create_item_skill,
            unlock_door_chance,
            landing_kind,
            area_radius,
            is_aura: semantic.source_target.as_deref() == Some("aura"),
            force: ctrl,
            target_is_party,
            target_is_ally,
            cp_damage_percent,
            mana_heal_percent,
            recall_where,
            over_hit: semantic.over_hit,
            hp_link: semantic.hp_link,
            turn_back: semantic.turn_back,
            remove_target: semantic.remove_target,
            is_seed_skill: semantic.skill_type == "seed"
                || l2_skills_core::lifecycle::is_transmit_m_power_skill(skill_id),
            is_resurrect_skill,
            resurrect_percent,
            effect_range: if is_resurrect_skill {
                semantic.effect_range.unwrap_or(600.0)
            } else if semantic.target != "enemy" && target_id != player_id {
                semantic.effect_range.filter(|&r| r > 0.)
                    .or(semantic.cast_range).unwrap_or(f64::from(def.distance))
            } else {
                0.0
            },
            lethal: semantic.lethal,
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
            is_item_skill: !consume_reagent_at_landing,
            weapon_self_id,
        });
        #[cfg(feature = "bots")]
        if is_enemy_target && !is_aura_enemy {
            super::bots::competition::accepted(Some(world_data),state,player_id,target_id);
        }
    }
}

/// Validates recall/escape preconditions and starts a cast for an item scroll
/// (`736`/`1538`/`1829`/`1830`/`5858`/`5859`) or `/unstuck` (`2099`).
/// Runs `pre_consume` only after every guard succeeds; if it returns `false`,
/// no cast begins and no packets are sent.
#[allow(clippy::too_many_arguments)]
pub(super) fn start_recall_cast(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    skill_level: i32,
    pre_consume: impl FnOnce() -> bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let now_ms = state.wall_clock.now_ms();
    let Some((player_id, private_store_type)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let a = s.actor.as_ref()?;
        let imp = super::effects::player_impairments(s, now_ms);
        if !l2_hot_combat_core::can_use_basic_action(&imp)
            || a.seated
            || s.active_trade.is_some()
            || s.combat.active_cast.is_some()
            || s.combat.swing_end_ms > now_ms
            || s.skill_approach.is_some()
            || s.skill_reuse_until
                .get(&skill_id)
                .is_some_and(|&until| now_ms < until)
        {
            return None;
        }
        Some((a.char_id as u32, a.private_store_type))
    }) else {
        return false;
    };
    let Some(snap) = state.hot_world.get_entity(player_id) else {
        return false;
    };
    if (snap.flags & FLAG_ALIVE) == 0
        || private_store_type != 0
        || super::olympiad::is_in_active_olympiad_match(state, i64::from(player_id))
        || (l2_skills_core::lifecycle::has_escape_not_territory_cond(skill_id as i32)
            && l2_skills_core::lifecycle::is_in_escape_restricted_territory(
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
            ))
    {
        return false;
    }
    let Some(def) = world_data.skill_def(skill_id) else {
        return false;
    };
    let Some(level_def) = def.resolve_level_def(skill_level) else {
        return false;
    };
    let semantic = resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if semantic.skill_type != "recall"
        || RecallWhere::from_semantic(semantic.teleport_where_type.as_deref()) == RecallWhere::Unknown
    {
        return false;
    }
    let mp_req = semantic.mp_consume.unwrap_or(level_def.mp).max(0.0);
    if f64::from(snap.mp) < mp_req {
        return false;
    }
    if !pre_consume() {
        return false;
    }
    cancel_player_attack_and_approach(state, conn_id);
    if (snap.flags & FLAG_MOVING) != 0 {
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
    begin_skill_cast(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        skill_id,
        level_def.level,
        player_id,
        false,
        def,
        level_def,
        &semantic,
        false,
        now_ms,
        outbound,
    );
    true
}

/// Interrupts an in-flight cast (JS `Attack.abortCast`): clears the cast and
/// queued action state, broadcasts `MagicSkillCanceled` (0x49) and sends
/// `ActionFailed` to the caster. Returns `true` when a cast was in flight.
fn raid_curse_boss_for_skill(
    state: &WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    attacker_level: i32,
    semantic: &SkillSemantic,
) -> Option<u32> {
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        if !npc.dead
            && npc.template.raid_boss
            && l2_c4_rules_core::raid_curse_applies(attacker_level, npc.template.level)
        {
            return Some(target_id);
        }
    }
    let offensive = matches!(
        semantic.target.as_str(),
        "enemy" | "unlockable" | "corpse_mob"
    ) && semantic.effect_type.as_deref() != Some("buff");
    if offensive {
        if matches!(semantic.source_target.as_deref(), Some("aura" | "area")) {
            let center_id = if semantic.source_target.as_deref() == Some("aura") {
                player_id
            } else {
                target_id
            };
            let radius = if semantic.radius > 0.0 {
                semantic.radius
            } else {
                200.0
            };
            if let Some(csnap) = state.hot_world.get_entity(center_id) {
                let cx = f64::from(csnap.x);
                let cy = f64::from(csnap.y);
                let cz = f64::from(csnap.z);
                for nid in state.aoi_grid.query_radius(cx, cy, radius) {
                    if let Some(boss) = state.npc_world.npcs.get(&nid) {
                        let Some(bsnap) = state.hot_world.get_entity(nid) else {
                            continue;
                        };
                        if (f64::from(bsnap.z) - cz).abs() > super::aoi::NPC_VISIBILITY_MAX_Z_DELTA {
                            continue;
                        }
                        if !boss.dead
                            && boss.template.raid_boss
                            && boss.template.is_attackable()
                            && l2_c4_rules_core::raid_curse_applies(
                                attacker_level,
                                boss.template.level,
                            )
                        {
                            return Some(nid);
                        }
                    }
                }
            }
        }
        return None;
    }

    let mut recipient_keys: Vec<String> = vec![target_id.to_string()];
    if semantic.target == "corpse_ally" {
        for dead_ally_id in collect_mass_resurrect_targets(
            state,
            player_id,
            l2_cold_world_core::resurrect::MASS_RESURRECTION_RADIUS,
        ) {
            if dead_ally_id != target_id {
                recipient_keys.push(dead_ally_id.to_string());
            }
        }
    } else if matches!(semantic.target.as_str(), "party" | "ally") {
        let radius = if semantic.radius > 0.0 {
            semantic.radius
        } else {
            400.0
        };
        for (member_id, _) in party_member_targets(state, conn_id, player_id, radius) {
            if member_id != target_id {
                recipient_keys.push(member_id.to_string());
            }
        }
    }
    for (&boss_id, entries) in &state.npc_world.npc_hate {
        if !entries.iter().any(|(k, _)| recipient_keys.iter().any(|rk| rk == k)) {
            continue;
        }
        if let Some(boss) = state.npc_world.npcs.get(&boss_id) {
            if !boss.dead
                && boss.template.raid_boss
                && l2_c4_rules_core::raid_curse_applies(attacker_level, boss.template.level)
            {
                return Some(boss_id);
            }
        }
    }
    None
}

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
    // Wyvern riders may only use Wyvern Aegis (327) and Wyvern Breath (4289);
    // active toggles still deactivate in `handle_toggle_request` above, while
    // fishing skills and all other non-toggle skills are rejected here.
    if !matches!(skill_id, 327 | 4289)
        && state.sessions.get(&conn_id).is_some_and(|s| {
            s.phase == ConnPhase::InWorld
                && s.mount_npc_id == l2_siege_core::rules::WYVERN_NPC_ID
        })
    {
        if let Some(player_id) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().and_then(|a| u32::try_from(a.char_id).ok()))
        {
            let alive = state
                .hot_world
                .get_entity(player_id)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
            if alive {
                if let Ok(speaker_id) = i32::try_from(player_id) {
                    let reject_pkt = encode_speak(
                        speaker_id,
                        0,
                        "",
                        "Skills cannot be used while riding a wyvern.",
                    );
                    queue_send(&mut state.sessions, conn_id, &reject_pkt, outbound);
                }
            }
        }
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if super::fishing::handle_fishing_skill(
        world_data, store, state, conn_id, skill_id, outbound,
    ) {
        return;
    }
    if l2_siege_core::olympiad::is_olympiad_forbidden_skill(skill_id)
        && state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .is_some_and(|a| super::olympiad::is_in_active_olympiad_match(state, a.char_id))
    {
        let pkt = encode_console_text(
            SYSMSG_S1_S2,
            &[
                ConsoleParam::Text(
                    "This skill cannot be used during a Grand Olympiad match.",
                ),
                ConsoleParam::Text(""),
            ],
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    // Unsupported resurrection skill IDs outside the wired set are rejected
    // explicitly before any active-skill requirement or cast logic.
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
    // C4 instant recipe-book skills (`1321` Dwarven Craft, `1322` Common Craft) are
    // allowed while seated, but blocked while impaired (stun/sleep), casting, or in a private store.
    if matches!(skill_id, 1321 | 1322) {
        let blocked = state.sessions.get(&conn_id).is_none_or(|s| {
            let imp = super::effects::player_impairments(s, now_ms);
            !l2_hot_combat_core::can_use_basic_action(&imp)
                || s.combat.active_cast.is_some()
                || s.actor.as_ref().is_none_or(|a| a.private_store_type != 0)
                || !s.known_skills.contains_key(&skill_id)
        });
        if blocked {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let _ = if skill_id == 1321 {
            super::craft::open_dwarf_recipe_book_from_skill(
                world_data, state, conn_id, outbound,
            )
        } else {
            super::craft::open_common_recipe_book_from_skill(
                world_data, state, conn_id, outbound,
            )
        };
        return;
    }
    // Seated actors cannot cast non-seated skills (Relax 226 / Fake Death 60 stay allowed).
    let is_seated = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .is_some_and(|a| a.seated);
    if is_seated && !matches!(skill_id, 60 | 226) {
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
    let mount_npc_id = state.sessions.get(&conn_id).map_or(0, |s| s.mount_npc_id);
    if mount_npc_id != 0
        && mount_npc_id != l2_siege_core::rules::WYVERN_NPC_ID
        && !def.spell
        && skill_id != 325
    {
        let reject_pkt = encode_speak(
            player_id as i32,
            0,
            "",
            "Physical skills cannot be used while riding a strider.",
        );
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &reject_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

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
    let (tx, ty, tz, _target_radius) = if super::siege::is_siege_skill(skill_id as u32) {
        match super::siege::validate_siege_skill_target(
            world_data,
            store,
            state,
            conn_id,
            skill_id as u32,
            target_u32,
        ) {
            Ok(coords) => coords,
            Err(msg) => {
                let text_pkt = encode_console_text(
                    SYSMSG_S1_S2,
                    &[ConsoleParam::Text(msg), ConsoleParam::Text("")],
                );
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &text_pkt, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        }
    } else {
        match target_is_valid(state, conn_id, player_id, skill_u32, target_u32, &semantic, ctrl) {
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
        }
    };

    // C4 peace-zone refusal (`SkillExec.handleUser`): an enemy skill against a
    // playable target (bot or live player) is refused when the caster or target
    // stands in a peace zone (checked after Ctrl/relation gate, before cast start).
    let target_player_conn = if target_u32 != player_id
        && state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.known_actors.contains(&i64::from(target_u32)))
    {
        state.char_to_conn.get(&i64::from(target_u32)).copied()
    } else {
        None
    };
    let target_is_bot = target_player_conn.is_none()
        && state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.known_bots.contains(&i64::from(target_u32)))
        && super::bots::is_bot_id(state, target_u32);
    if semantic.target == "enemy" && semantic.skill_type != "seed" && target_u32 != player_id {
        if let Some(owner_char_id) = state
            .npc_world
            .summons
            .get(&target_u32)
            .map(|sm| sm.owner_char_id)
        {
            if super::pvp::refuse_same_cc_attack(
                state,
                conn_id,
                i64::from(player_id),
                owner_char_id,
                outbound,
            ) {
                return;
            }
        }
    }
    if (target_is_bot || target_player_conn.is_some())
        && semantic.target == "enemy"
        && semantic.skill_type != "seed"
    {
        if super::pvp::refuse_same_cc_attack(
            state,
            conn_id,
            i64::from(player_id),
            i64::from(target_u32),
            outbound,
        ) {
            return;
        }
        let target_karma = if let Some(tconn) = target_player_conn {
            state
                .sessions
                .get(&tconn)
                .and_then(|s| s.actor.as_ref().map(|a| a.karma))
                .unwrap_or(0)
        } else {
            super::bots::bot_view_karma(state, i64::from(target_u32))
        };
        if let Some(psnap) = state.hot_world.get_entity(player_id) {
            if super::pvp::refuse_peace_zone_attack(
                world_data,
                state,
                conn_id,
                player_id,
                target_karma,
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
    if semantic.skill_type == "sow"
        && !super::manor::can_sow(store, state, conn_id, player_id, target_u32)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if semantic.skill_type == "harvest"
        && !super::manor::validate_harvest_cast_target(state, player_id, target_u32)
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

    if !self_centered && target_u32 != player_id && !super::siege::is_siege_skill(skill_u32) {
        if let Some(psnap) = state.hot_world.get_entity(player_id) {
            let from_pos = (
                f64_to_i32(f64::from(psnap.x)),
                f64_to_i32(f64::from(psnap.y)),
                f64_to_i32(f64::from(psnap.z)),
            );
            let to_pos = (f64_to_i32(tx), f64_to_i32(ty), f64_to_i32(tz));
            if !state.geodata.has_line_of_sight(from_pos, to_pos) {
                let msg = encode_console_text(SYSMSG_CANT_SEE_TARGET, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        }
    }
    begin_skill_cast(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        skill_u32,
        skill_level,
        target_u32,
        ctrl,
        def,
        level_def,
        &semantic,
        true,
        now_ms,
        outbound,
    );
}

/// Dispatches a resurrection scroll (`737`/`3936`/`3959`/`6387` -> skills
/// `2014`/`2049`/`2062`/`2179`) used via `RequestUseItem (0x14)`.
///
/// Matches C4 `Backpack.useResurrectionItem`: validate caster state, target
/// corpse domain, and cast range BEFORE consuming the scroll at cast start,
/// and suppress landing-time reagent consumption so skills with `ItemConsumeId`
/// (`2062`/`2179`) are never double-consumed.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_resurrection_item_use(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    item_obj_id: i64,
    item_skill: &l2_items_core::item_skills::ItemSkillDef,
    semantic: &SkillSemantic,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(skill_id) = u32::try_from(item_skill.skill_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if !is_supported_resurrect_skill(skill_id) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some(def) = world_data.skill_def(skill_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let Some(level_def) = def.resolve_level_def(item_skill.level) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let now_ms = state.wall_clock.now_ms();
    let Some((player_id, is_alive, is_moving, target_sel, is_blocked, is_seated, reuse_until)) =
        state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let pid = u32::try_from(char_id).ok()?;
                let psnap = state.hot_world.get_entity(pid)?;
                let alive = (psnap.flags & FLAG_ALIVE) != 0;
                let moving = (psnap.flags & FLAG_MOVING) != 0;
                let blocked = s.combat.active_cast.is_some() || s.combat.swing_end_ms > now_ms;
                let reuse_until = s.skill_reuse_until.get(&skill_id).copied().unwrap_or(0);
                Some((pid, alive, moving, s.target_id, blocked, actor.seated, reuse_until))
            })
    else {
        return;
    };
    if !is_alive || is_seated || is_blocked || reuse_until > now_ms {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    if super::stat_sources::weight_penalty_blocks_combat_for(state, conn_id) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let magic_skill = semantic.is_magic.unwrap_or(def.spell);
    let impairments = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::player_impairments(s, now_ms))
        .unwrap_or_default();
    if !l2_hot_combat_core::can_use_basic_action(&impairments)
        || !l2_hot_combat_core::can_cast(&impairments, magic_skill)
    {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some(target_u32) = target_sel.and_then(|id| u32::try_from(id).ok()) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let (tx, ty, tz, _target_radius) =
        match target_is_valid(state, conn_id, player_id, skill_id, target_u32, semantic, false) {
            Ok(coords) => coords,
            Err(Some(caption_id)) => {
                let msg = encode_console_text(caption_id, &[]);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            Err(None) => {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
        };
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let cast_range = semantic
        .cast_range
        .unwrap_or(f64::from(def.distance))
        .max(0.0);
    if distance_2d(f64::from(psnap.x), f64::from(psnap.y), tx, ty) > cast_range {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    if target_u32 != player_id {
        let from_pos = (
            f64_to_i32(f64::from(psnap.x)),
            f64_to_i32(f64::from(psnap.y)),
            f64_to_i32(f64::from(psnap.z)),
        );
        let to_pos = (f64_to_i32(tx), f64_to_i32(ty), f64_to_i32(tz));
        if !state.geodata.has_line_of_sight(from_pos, to_pos) {
            let msg = encode_console_text(SYSMSG_CANT_SEE_TARGET, &[]);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
    }
    let actor_level = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.level))
        .unwrap_or(0);
    if let Some(boss_id) =
        raid_curse_boss_for_skill(state, conn_id, player_id, target_u32, actor_level, semantic)
    {
        super::effects::apply_raid_curse(
            world_data,
            store,
            state,
            conn_id,
            boss_id,
            true,
            now_ms,
            outbound,
        );
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    if item_skill.consume {
        let updated_items = store.lock().ok().and_then(|mut st| {
            st.consume_item(char_id, item_obj_id, 1, true).ok()?;
            st.character_by_id(char_id).map(|ch| ch.items)
        });
        let Some(items) = updated_items else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let list_pkt = super::packets::build_items_list_sorted_packet(false, &items);
        queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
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
    begin_skill_cast(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        skill_id,
        level_def.level,
        target_u32,
        false,
        def,
        level_def,
        semantic,
        false,
        now_ms,
        outbound,
    );
}

/// Dispatches the Harvester item (`5125` -> skill `2098`) through the canonical
/// cast pipeline: enforces alive, standing, non-busy, 8000ms reuse, weight
/// penalty, control impairments, corpse-sown target gate, and effect range
/// (`100.0`), then starts the 500ms static cast emitting `MagicSkillUse(0x48)`
/// and landing via `manor::land_harvest`.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_harvester_item_use(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    item_skill: &l2_items_core::item_skills::ItemSkillDef,
    semantic: &l2_skills_core::skill_rules::SkillSemantic,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(skill_id) = u32::try_from(item_skill.skill_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let Some(def) = world_data.skill_def(skill_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let Some(level_def) = def.resolve_level_def(item_skill.level) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let now_ms = state.wall_clock.now_ms();
    let Some((player_id, is_alive, is_moving, target_sel, is_blocked, is_seated, reuse_until)) =
        state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let pid = u32::try_from(char_id).ok()?;
                let psnap = state.hot_world.get_entity(pid)?;
                let alive = (psnap.flags & FLAG_ALIVE) != 0;
                let moving = (psnap.flags & FLAG_MOVING) != 0;
                let blocked = s.combat.active_cast.is_some() || s.combat.swing_end_ms > now_ms;
                let reuse_until = s.skill_reuse_until.get(&skill_id).copied().unwrap_or(0);
                Some((pid, alive, moving, s.target_id, blocked, actor.seated, reuse_until))
            })
    else {
        return;
    };
    if !is_alive || is_seated || is_blocked || reuse_until > now_ms {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    if super::stat_sources::weight_penalty_blocks_combat_for(state, conn_id) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let magic_skill = semantic.is_magic.unwrap_or(def.spell);
    let impairments = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::player_impairments(s, now_ms))
        .unwrap_or_default();
    if !l2_hot_combat_core::can_use_basic_action(&impairments)
        || !l2_hot_combat_core::can_cast(&impairments, magic_skill)
    {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some(target_u32) = target_sel.and_then(|id| u32::try_from(id).ok()) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if !super::manor::validate_harvest_cast_target(state, player_id, target_u32) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let (Some(psnap), Some(tsnap)) = (
        state.hot_world.get_entity(player_id),
        state.hot_world.get_entity(target_u32),
    ) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let cast_range = semantic
        .effect_range
        .unwrap_or(100.0)
        .max(semantic.cast_range.unwrap_or(f64::from(def.distance)))
        .max(0.0);
    if distance_2d(f64::from(psnap.x), f64::from(psnap.y), f64::from(tsnap.x), f64::from(tsnap.y)) > cast_range {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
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
    begin_skill_cast(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        skill_id,
        level_def.level,
        target_u32,
        false,
        def,
        level_def,
        semantic,
        false,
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

    let Ok((tx, ty, tz, _)) = target_is_valid(
        state,
        conn_id,
        player_id,
        approach.skill_id as u32,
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
        if super::skill_requirements::reject_if_unmet(
            world_data,
            store,
            state,
            conn_id,
            approach.skill_id,
            outbound,
        ) {
            return;
        }
        if semantic.target == "enemy"
            && semantic.skill_type != "seed"
            && approach.target_id != player_id
        {
            let cc_target_id = state
                .npc_world
                .summons
                .get(&approach.target_id)
                .map(|sm| sm.owner_char_id)
                .unwrap_or_else(|| i64::from(approach.target_id));
            if super::pvp::refuse_same_cc_attack(
                state,
                conn_id,
                i64::from(player_id),
                cc_target_id,
                outbound,
            ) {
                return;
            }
            let target_karma_opt = state
                .char_to_conn
                .get(&i64::from(approach.target_id))
                .and_then(|&tconn| {
                    state
                        .sessions
                        .get(&tconn)
                        .and_then(|s| s.actor.as_ref().map(|a| a.karma))
                })
                .or_else(|| {
                    super::bots::is_bot_id(state, approach.target_id)
                        .then(|| super::bots::bot_view_karma(state, i64::from(approach.target_id)))
                });
            if let Some(target_karma) = target_karma_opt {
                if let Some(tsnap) = state.hot_world.get_entity(approach.target_id) {
                    if super::pvp::refuse_peace_zone_attack(
                        world_data,
                        state,
                        conn_id,
                        player_id,
                        target_karma,
                        (px, py, f64::from(psnap.z)),
                        (f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z)),
                        outbound,
                    ) {
                        return;
                    }
                }
            }
        }
        if !is_self_centered_skill(&semantic)
            && approach.target_id != player_id
            && !u32::try_from(approach.skill_id)
                .is_ok_and(|sid| super::siege::is_siege_skill(sid) && !matches!(sid, 4079 | 4230))
        {
            let from_pos = (
                f64_to_i32(f64::from(psnap.x)),
                f64_to_i32(f64::from(psnap.y)),
                f64_to_i32(f64::from(psnap.z)),
            );
            let to_pos = (f64_to_i32(tx), f64_to_i32(ty), f64_to_i32(tz));
            if !state.geodata.has_line_of_sight(from_pos, to_pos) {
                let msg = encode_console_text(SYSMSG_CANT_SEE_TARGET, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        }
        begin_skill_cast(
            world_data,
            store,
            state,
            conn_id,
            player_id,
            approach.skill_id as u32,
            skill_level,
            approach.target_id,
            approach.ctrl,
            def,
            level_def,
            &semantic,
            true,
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
            let (target_in_view, target_valid_alive) = if cast.landing_kind == CastLandingKind::Unlock {
                let door_in_view = super::siege::castle_door_target(state, cast.target_id).is_some_and(|(dx, dy, _, _)| {
                    distance_2d(f64::from(psnap.x), f64::from(psnap.y), dx, dy) < WORLD_CLIENT_VIEW_RADIUS
                });
                let eff_range = if cast.effect_range > 0.0 {
                    cast.effect_range
                } else {
                    400.0
                };
                let npc_in_view = !door_in_view
                    && state.npc_world.npcs.get(&cast.target_id).is_some_and(|n| {
                        !n.dead
                            && l2_skills_core::lifecycle::is_unlockable_chest_kind(&n.template.kind)
                    })
                    && state.hot_world.get_entity(cast.target_id).is_some_and(|nsnap| {
                        distance_2d(
                            f64::from(psnap.x),
                            f64::from(psnap.y),
                            f64::from(nsnap.x),
                            f64::from(nsnap.y),
                        ) < eff_range
                    });
                let in_view = door_in_view || npc_in_view;
                (in_view, in_view)
            } else if l2_skills_core::lifecycle::is_siege_hammer_skill(cast.skill_id) {
                let (mounted_on_strider, caster_clan) = state
                    .sessions
                    .get(&conn_id)
                    .map(|s| {
                        (
                            super::summon::is_strider_npc_id(s.mount_npc_id.max(0) as u32),
                            s.actor.as_ref().map(|a| a.clan_id).unwrap_or(0),
                        )
                    })
                    .unwrap_or((false, 0));
                let caster_pos = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
                let in_view = super::siege::castle_door_attack_target(state, cast.target_id)
                    .is_some_and(|(dx, dy, _, _, is_destroyed, is_invuln)| {
                        l2_skills_core::lifecycle::validate_siege_hammer_target(
                            mounted_on_strider,
                            true,
                            is_destroyed,
                            is_invuln,
                        )
                        .is_ok()
                            && super::siege::is_castle_door_attackable_by_clan(
                                state,
                                cast.target_id,
                                caster_clan,
                                Some(caster_pos),
                            )
                            && distance_2d(caster_pos.0, caster_pos.1, dx, dy)
                                < WORLD_CLIENT_VIEW_RADIUS
                    });
                (in_view, in_view)
            } else if matches!(cast.skill_id, 4079 | 4230) {
                let caster_pos = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
                let caster_clan = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                    .unwrap_or(0);
                let in_view = super::siege::castle_door_attack_target(state, cast.target_id)
                    .is_some_and(|(dx, dy, _, _, is_destroyed, is_invuln)| {
                        !is_destroyed
                            && !is_invuln
                            && super::siege::is_castle_door_attackable_by_clan(
                                state,
                                cast.target_id,
                                caster_clan,
                                Some(caster_pos),
                            )
                            && distance_2d(caster_pos.0, caster_pos.1, dx, dy)
                                < WORLD_CLIENT_VIEW_RADIUS
                    });
                (in_view, in_view)
            } else {
                let in_view = state.hot_world.get_entity(cast.target_id).is_some_and(|ts| {
                    distance_2d(
                        f64::from(psnap.x),
                        f64::from(psnap.y),
                        f64::from(ts.x),
                        f64::from(ts.y),
                    ) < WORLD_CLIENT_VIEW_RADIUS
                });
                (in_view, target_alive_for_cast(state, player_id, cast.target_id, cast.is_corpse_target))
            };
            #[cfg(feature = "bots")]
            let target_valid_alive = target_valid_alive && (cast.is_enemy_target
                || cast.target_id == player_id || !super::bots::is_bot_id(state, cast.target_id)
                || if cast.is_resurrect_skill && cast.is_corpse_target && cast.skill_id != 2179 {
                    super::bots::aid::corpse_in_range(state, player_id, cast.target_id, cast.effect_range)
                } else {
                    super::bots::aid::in_range(state, player_id, cast.target_id, cast.effect_range)
                });
            if !target_in_view || !target_valid_alive {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                let cancel = encode_magic_skill_canceld(player_id as i32);
                let fail = encode_action_failed();
                broadcast_to_player_and_viewers(state, conn_id, &cancel, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            // A resurrection cast must land on a connected player corpse (or,
            // for `2179`, a dead persistent pet corpse); if the target went
            // invalid mid-cast, abort before consuming any scroll reagent so
            // the item is not spent on a no-op revive.
            let resurrect_target_valid = if let Some(req_kind) =
                l2_skills_core::lifecycle::companion_requirement_for_skill(cast.skill_id)
            {
                let in_effect_range = cast.effect_range <= 0.0
                    || state.hot_world.get_entity(cast.target_id).is_some_and(|ts| {
                        distance_2d(
                            f64::from(psnap.x),
                            f64::from(psnap.y),
                            f64::from(ts.x),
                            f64::from(ts.y),
                        ) <= cast.effect_range
                    });
                let summon_opt = state.npc_world.summons.get(&cast.target_id);
                let is_dead = summon_opt.is_some_and(|s| s.pet_dead)
                    && state.npc_world.npcs.get(&cast.target_id).is_some_and(|n| n.dead);
                in_effect_range
                    && l2_skills_core::lifecycle::companion_requirement_satisfied(
                        req_kind,
                        summon_opt.is_some(),
                        summon_opt.is_some_and(|s| s.is_pet),
                    )
                    && l2_skills_core::lifecycle::evaluate_resurrection_cond(
                        is_dead,
                        true,
                        summon_opt.is_some_and(|s| s.is_pet),
                        req_kind == l2_skills_core::lifecycle::CompanionKind::Pet,
                        false,
                        false,
                    )
                    .is_ok()
            } else if cast.skill_id == 1254 {
                // Mass Resurrection (1254) is self-centered on the living caster.
                state
                    .char_to_conn
                    .contains_key(&i64::from(cast.target_id))
                    && !super::olympiad::is_in_active_olympiad_match(
                        state,
                        i64::from(cast.target_id),
                    )
            } else {
                let has_session = state
                    .char_to_conn
                    .contains_key(&i64::from(cast.target_id));
                let is_dead = state
                    .hot_world
                    .get_entity(cast.target_id)
                    .is_some_and(|ts| (ts.flags & FLAG_ALIVE) == 0);
                let in_oly =
                    super::olympiad::is_in_active_olympiad_match(state, i64::from(cast.target_id));
                l2_skills_core::lifecycle::evaluate_resurrection_cond(
                    is_dead,
                    has_session,
                    false,
                    false,
                    in_oly,
                    false,
                )
                .is_ok()
            };
            #[cfg(feature = "bots")]
            let resurrect_target_valid = resurrect_target_valid || (cast.is_resurrect_skill
                && cast.skill_id != 2179 && cast.is_corpse_target
                && super::bots::aid::corpse(state, player_id, cast.target_id));
            if cast.is_resurrect_skill && !resurrect_target_valid {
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

            // Pre-validate siege skill placement before consuming reagents so a
            // failed landing (e.g. moved out of HQ field during cast) never
            // destroys the caster's Gemstones. Seal of Ruler (246) allows
            // knockback up to `SEAL_OF_RULER_EFFECTIVE_RANGE` (400) at landing
            // while cast-start remains strictly `SEAL_OF_RULER_MAX_DISTANCE` (85).
            if super::siege::is_siege_skill(cast.skill_id) {
                if let Err(msg) = super::siege::validate_siege_skill_landing_target(
                    world_data,
                    store,
                    state,
                    conn_id,
                    cast.skill_id,
                    cast.target_id,
                ) {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.combat.active_cast = None;
                    }
                    let text_pkt = encode_console_text(
                        SYSMSG_S1_S2,
                        &[ConsoleParam::Text(msg), ConsoleParam::Text("")],
                    );
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &text_pkt, outbound);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            }

            // Consume required skill reagents at landing (C4 Attack.consumeSkillItems).
            // Arrows use the equipped-first helper matching bow auto-attacks so pre-cast
            // validation and landing consumption agree on `equipped = true` arrow stacks.
            let reagent_ok = if cast.consume_item_id > 0 && cast.consume_item_count > 0 {
                if super::skill_requirements::is_arrow_item_id(cast.consume_item_id) {
                    if let Some(items_pkt) = super::combat::consume_bow_arrow_stack(
                        store,
                        player_id,
                        cast.consume_item_id,
                        cast.consume_item_count,
                    ) {
                        queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
                        super::items::refresh_actor_equipment_and_stats(
                            world_data, store, state, conn_id, false, false, false, outbound,
                        );
                        true
                    } else {
                        false
                    }
                } else {
                    super::summon::consume_summon_items(
                        world_data,
                        store,
                        state,
                        conn_id,
                        i64::from(player_id),
                        cast.consume_item_id,
                        cast.consume_item_count,
                        outbound,
                    )
                }
            } else {
                true
            };
            if !reagent_ok {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            super::combat::grand::skill_seen(world_data, state, player_id, cast.skill_id, cast.skill_level);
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
                super::spoil_sweep::land_sweep_with_level(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    cast.target_id,
                    cast.skill_level,
                    outbound,
                );
            } else if cast.is_sow {
                super::manor::land_sow(
                    world_data, store, state, conn_id, player_id, cast.target_id, outbound,
                );
            } else if cast.is_harvest {
                super::manor::land_harvest(
                    world_data, store, state, conn_id, player_id, cast.target_id, outbound,
                );
            } else if cast.is_summon_skill {
                let char_id = i64::from(player_id);
                let is_cubic = world_data
                    .skill_def(cast.skill_id)
                    .is_some_and(|d| d.summon_is_cubic);
                if !super::siege::weapons::may_summon(
                    state, player_id, cast.skill_id, cast.summon_npc_template_id,
                ) || (!is_cubic && state.npc_world.active_summon_for_owner(char_id).is_some())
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

            // Re-check peace zone before charging MP/HP in case either side
            // crossed a town border during cast time.
            if cast.is_enemy_target && cast.target_id != player_id {
                let target_karma_opt = state
                    .char_to_conn
                    .get(&i64::from(cast.target_id))
                    .and_then(|&tconn| {
                        state
                            .sessions
                            .get(&tconn)
                            .and_then(|s| s.actor.as_ref().map(|a| a.karma))
                    })
                    .or_else(|| {
                        super::bots::is_bot_id(state, cast.target_id)
                            .then(|| super::bots::bot_view_karma(state, i64::from(cast.target_id)))
                    });
                if let Some(target_karma) = target_karma_opt {
                    if let Some(ts) = state.hot_world.get_entity(cast.target_id) {
                        if super::pvp::refuse_peace_zone_attack(
                            world_data,
                            state,
                            conn_id,
                            player_id,
                            target_karma,
                            (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
                            (f64::from(ts.x), f64::from(ts.y), f64::from(ts.z)),
                            outbound,
                        ) {
                            if let Some(s) = state.sessions.get_mut(&conn_id) {
                                s.combat.active_cast = None;
                            }
                            let fail = encode_action_failed();
                            queue_send(&mut state.sessions, conn_id, &fail, outbound);
                            return;
                        }
                    }
                }
            }

            // Re-check Siege HQ attackability before charging MP/HP in case the
            // caster left or switched clans mid-cast (single-target enemy casts).
            let is_single_target_enemy_non_aoe = cast.is_enemy_target
                && cast.target_id != player_id
                && !cast.is_seed_skill
                && !cast.is_resurrect_skill
                && !cast.target_is_party
                && !cast.target_is_ally
                && cast.area_radius <= 0.0
                && !cast.is_aura;
            if is_single_target_enemy_non_aoe
                && !super::siege::is_npc_attackable_by_actor(state, cast.target_id, player_id, true)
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
            if cast.is_enemy_target && !cast.is_seed_skill {
                let playable_tid = state
                    .npc_world
                    .summons
                    .get(&cast.target_id)
                    .and_then(|s| u32::try_from(s.owner_char_id).ok())
                    .unwrap_or(cast.target_id);
                super::pvp::mark_attack_on_playable(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    playable_tid,
                    now_ms,
                    outbound,
                );
            }

            let mut landing_rejected = false;
            let mut reflected_to_caster = false;
            let mut effect_landed = true;
            if cast.is_summon_skill {
                if let Some((def, level_def)) = world_data
                    .skill_def(cast.skill_id)
                    .and_then(|d| d.resolve_level_def(cast.skill_level).map(|ld| (d, ld)))
                {
                    let aoi_radius = state.npc_world.aoi_radius;
                    let placed = if def.summon_is_cubic {
                        super::summon::place_cubic(
                            world_data,
                            store,
                            state,
                            conn_id,
                            i64::from(player_id),
                            def,
                            level_def,
                            cast.summon_npc_template_id,
                            now_ms,
                            outbound,
                        )
                        .then_some(cast.summon_npc_template_id)
                    } else {
                        super::summon::place_summon(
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
                        )
                    };
                    if placed.is_some() && cast.is_corpse_target {
                        super::summon::consume_npc_corpse(state, cast.target_id, outbound);
                    } else if placed.is_none() {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    }
                }
            } else if cast.is_drain_skill {
                apply_skill_drain(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    &cast,
                    now_ms,
                    &mut reflected_to_caster,
                    outbound,
                );
            } else if matches!(cast.skill_id, 4079 | 4230) {
                if let Err(msg) = super::siege::apply_siege_skill_landing(
                    world_data,
                    store,
                    state,
                    conn_id,
                    cast.skill_id,
                    cast.target_id,
                    outbound,
                ) {
                    landing_rejected = true;
                    let text_pkt = encode_console_text(
                        SYSMSG_S1_S2,
                        &[ConsoleParam::Text(msg), ConsoleParam::Text("")],
                    );
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &text_pkt, outbound);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            } else if cast.is_damage_skill {
                landing_rejected = !apply_skill_damage(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    &cast,
                    now_ms,
                    &mut reflected_to_caster,
                    outbound,
                );
            } else if cast.is_resurrect_skill {
                apply_resurrection_skill(
                    world_data, store, state, player_id, &cast, now_ms, outbound,
                );
            } else if super::siege::is_siege_skill(cast.skill_id) {
                if let Err(msg) = super::siege::apply_siege_skill_landing(
                    world_data,
                    store,
                    state,
                    conn_id,
                    cast.skill_id,
                    cast.target_id,
                    outbound,
                ) {
                    landing_rejected = true;
                    let text_pkt = encode_console_text(
                        SYSMSG_S1_S2,
                        &[ConsoleParam::Text(msg), ConsoleParam::Text("")],
                    );
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &text_pkt, outbound);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            } else if cast.is_create_item_skill {
                // C4SkillEffects CREATE_ITEM: consume material, create product.
                super::skill_requirements::apply_create_item(
                    world_data, store, state, conn_id, player_id, &cast, outbound,
                );
            } else {
                match cast.landing_kind {
                    CastLandingKind::CombatPointHeal => {
                        apply_combat_point_heal(state, conn_id, player_id, &cast, outbound);
                    }
                    CastLandingKind::CombatPointDamage => {
                        apply_combat_point_damage(
                            world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                        );
                    }
                    CastLandingKind::BalanceLife => {
                        apply_balance_life(
                            world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                        );
                    }
                    CastLandingKind::ManaHeal
                    | CastLandingKind::ManaHealPercent
                    | CastLandingKind::ManaRecharge => {
                        apply_mana_restore(state, conn_id, player_id, &cast, now_ms, outbound);
                    }
                    CastLandingKind::Heal
                    | CastLandingKind::HealPercent
                    | CastLandingKind::HealStatic
                    | CastLandingKind::HealHot => {
                        apply_skill_heal(
                            world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                        );
                    }
                    CastLandingKind::HealCleanse => {
                        apply_skill_heal(
                            world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                        );
                        apply_skill_cleanse(world_data, store, state, &cast, now_ms, outbound);
                    }
                    CastLandingKind::GiveSp => {
                        apply_give_sp_skill(
                            world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                        );
                    }
                    CastLandingKind::Recall => {
                        apply_skill_recall(
                            world_data, store, state, conn_id, player_id, &cast, outbound,
                        );
                    }
                    CastLandingKind::Cancel
                    | CastLandingKind::Bane
                    | CastLandingKind::Negate => {
                        apply_skill_dispel(
                            world_data, store, state, player_id, &cast, now_ms, outbound,
                        );
                    }
                    CastLandingKind::AggroHate
                    | CastLandingKind::AggroReduce
                    | CastLandingKind::AggroReduceChar
                    | CastLandingKind::AggroRemove => {
                        let (aggro_landed, aggro_reflected) = apply_skill_aggro(
                            world_data, store, state, player_id, &cast, now_ms, outbound,
                        );
                        if cast.landing_kind == CastLandingKind::AggroReduceChar {
                            effect_landed = aggro_landed;
                        } else if aggro_landed {
                            effect_landed = true;
                        }
                        if aggro_reflected {
                            reflected_to_caster = true;
                        }
                    }
                    CastLandingKind::Unlock => {
                        let msg = match super::siege::try_unlock_door(
                            state,
                            cast.target_id,
                            cast.unlock_door_chance,
                            outbound,
                        ) {
                            Some(true) => "You have unlocked the door.",
                            Some(false) => "You failed to unlock the door.",
                            None if apply_skill_give_contribution(
                                state,
                                player_id,
                                cast.skill_id,
                                cast.target_id,
                            ) =>
                            {
                                "You have used an unlocking skill on the target."
                            }
                            None => "The target cannot be unlocked.",
                        };
                        let pkt = encode_console_text(
                            SYSMSG_S1_S2,
                            &[ConsoleParam::Text(msg), ConsoleParam::Text("")],
                        );
                        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    }
                    CastLandingKind::None if cast.is_cleanse_skill => {
                        apply_skill_cleanse(world_data, store, state, &cast, now_ms, outbound);
                    }
                    CastLandingKind::None => {
                        if l2_skills_core::lifecycle::is_drain_soul_skill(cast.skill_id) {
                            apply_skill_drain_soul(
                                store, state, conn_id, cast.target_id, now_ms, outbound,
                            );
                        } else if l2_skills_core::lifecycle::is_beast_feed_skill(cast.skill_id) {
                            apply_skill_beast_feed(
                                world_data, store, state, conn_id, cast.skill_id, cast.target_id,
                                now_ms, outbound,
                            );
                        } else if l2_skills_core::lifecycle::summon_npc_spec(cast.skill_id).is_some() {
                            apply_skill_summon_npc(
                                world_data,
                                state,
                                player_id,
                                cast.skill_id,
                                outbound,
                            );
                        } else if !cast.is_item_skill
                            && l2_skills_core::lifecycle::is_summon_soul_shot_skill(cast.skill_id)
                        {
                            let charged = super::shots::try_load_beast_shot(
                                world_data, store, state, conn_id, 6645, outbound,
                            )
                            .is_some_and(|o| o.charged);
                            if !charged {
                                let fail = encode_action_failed();
                                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                            }
                        } else if !cast.is_item_skill
                            && l2_skills_core::lifecycle::is_summon_spirit_shot_skill(cast.skill_id)
                        {
                            let shot_item_id = if cast.skill_id == 2008 { 6646 } else { 6647 };
                            let charged = super::shots::try_load_beast_shot(
                                world_data, store, state, conn_id, shot_item_id, outbound,
                            )
                            .is_some_and(|o| o.charged);
                            if !charged {
                                let fail = encode_action_failed();
                                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                            }
                        } else if !cast.is_item_skill
                            && l2_skills_core::lifecycle::is_food_for_pet_skill(cast.skill_id)
                        {
                            if !super::summon::apply_skill_food_for_pet(
                                world_data,
                                store,
                                state,
                                conn_id,
                                cast.skill_id,
                                outbound,
                            ) {
                                let fail = encode_action_failed();
                                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                            }
                        } else if !cast.is_item_skill
                            && l2_skills_core::lifecycle::is_summon_pet_skill(cast.skill_id)
                        {
                            super::summon::apply_skill_summon_pet(
                                world_data, store, state, conn_id, now_ms, outbound,
                            );
                        }
                    }
                }
            }
            if cast.is_effect_skill
                && !landing_rejected
                && cast.landing_kind != CastLandingKind::AggroReduceChar
            {
                let double_duration = !cast.is_item_skill
                    && roll_player_skill_mastery_double_duration(
                        world_data,
                        state,
                        conn_id,
                        cast.skill_id,
                        cast.skill_level,
                        cast.magic_skill,
                        now_ms,
                    );
                // `C4SkillEffects` DAMAGE_EFFECT: the damage branch calls
                // `prepareSkillDamage`, which clears the loaded shot before
                // `resistEffect`; pure EFFECT and DRAIN branches roll first.
                if cast.is_damage_skill
                    && (cast.magic_skill
                        || !(is_blow_cast(world_data, &cast)
                            && super::shots::soulshot_state(state, conn_id) == 2))
                {
                    super::shots::clear_loaded_shot_for_cast(state, conn_id, cast.magic_skill);
                }
                let is_fly_away = l2_skills_core::lifecycle::is_fly_away_skill(cast.skill_id);
                let is_offensive_debuff = world_data
                    .skill_def(cast.skill_id)
                    .and_then(|d| {
                        let lv = d.resolve_level_def(cast.skill_level)?;
                        let sem = resolve_rule(
                            cast.skill_id as i32,
                            lv.level,
                            &d.name,
                            lv.power,
                            f64::from(d.buff),
                            d.spell,
                            f64::from(d.distance),
                        );
                        Some(sem.effect_type.as_deref() == Some("debuff"))
                    })
                    .unwrap_or(false);
                let is_hostile_aoe = (cast.area_radius > 0.0
                    || (cast.is_aura && cast.is_enemy_target))
                    && !cast.target_is_party
                    && !cast.target_is_ally;
                if is_hostile_aoe {
                    effect_landed = false;
                    let radius = if cast.area_radius > 0.0 {
                        cast.area_radius
                    } else {
                        300.0
                    };
                    let origin_id = if cast.is_aura {
                        player_id
                    } else {
                        cast.target_id
                    };
                    let primary_target = (cast.target_id != player_id).then_some(cast.target_id);
                    let targets = collect_hostile_aoe_targets(
                        world_data,
                        state,
                        player_id,
                        origin_id,
                        radius,
                        cast.force,
                        primary_target,
                        now_ms,
                    );
                    for tid in targets {
                        if cast.is_enemy_target
                            && !cast.is_seed_skill
                            && !cast.is_damage_skill
                        {
                            let playable_tid = state
                                .npc_world
                                .summons
                                .get(&tid)
                                .and_then(|s| u32::try_from(s.owner_char_id).ok())
                                .unwrap_or(tid);
                            super::pvp::mark_attack_on_playable(
                                world_data,
                                store,
                                state,
                                conn_id,
                                player_id,
                                playable_tid,
                                now_ms,
                                outbound,
                            );
                        }
                        let (landed, target_reflected) = apply_offensive_effect_land_then_reflect(
                            world_data,
                            store,
                            state,
                            player_id,
                            tid,
                            cast.skill_id,
                            cast.skill_level,
                            cast.magic_skill,
                            cast.is_enemy_target && !cast.is_seed_skill && is_offensive_debuff,
                            double_duration,
                            now_ms,
                            outbound,
                        );
                        let effect_tid = if target_reflected { player_id } else { tid };
                        if landed {
                            effect_landed = true;
                            if is_fly_away {
                                let (kb_src, kb_dst) = if target_reflected {
                                    (tid, player_id)
                                } else {
                                    (player_id, tid)
                                };
                                if kb_src != kb_dst {
                                    let _ = apply_fly_away_knockback(
                                        state, kb_src, kb_dst, 250.0, outbound,
                                    );
                                }
                            }
                            apply_instant_hate_and_distrust_op(
                                state,
                                player_id,
                                effect_tid,
                                cast.skill_id,
                                now_ms,
                                outbound,
                            );
                        }
                    }
                } else if !reflected_to_caster
                    && cast.target_id != player_id
                    && !super::siege::is_npc_attackable_by_actor(
                        state,
                        cast.target_id,
                        player_id,
                        true,
                    )
                {
                    effect_landed = false;
                } else {
                    let (landed, refl_hit) = if !reflected_to_caster
                        && cast.is_enemy_target
                        && !cast.is_seed_skill
                        && cast.target_id != player_id
                        && is_offensive_debuff
                    {
                        apply_offensive_effect_land_then_reflect(
                            world_data,
                            store,
                            state,
                            player_id,
                            cast.target_id,
                            cast.skill_id,
                            cast.skill_level,
                            cast.magic_skill,
                            true,
                            double_duration,
                            now_ms,
                            outbound,
                        )
                    } else {
                        let effect_tid = if reflected_to_caster {
                            player_id
                        } else {
                            cast.target_id
                        };
                        let ok = super::effects::apply_skill_effect_to_target_with_mastery(
                            world_data,
                            store,
                            state,
                            player_id,
                            effect_tid,
                            cast.skill_id,
                            cast.skill_level,
                            double_duration,
                            now_ms,
                            state.npc_world.show_monster_level,
                            outbound,
                        );
                        (ok, reflected_to_caster)
                    };
                    if refl_hit {
                        reflected_to_caster = true;
                    }
                    let effect_tid = if reflected_to_caster {
                        player_id
                    } else {
                        cast.target_id
                    };
                    effect_landed = landed;
                    if effect_landed {
                        if is_fly_away {
                            let (kb_src, kb_dst) = if reflected_to_caster {
                                (cast.target_id, player_id)
                            } else {
                                (player_id, cast.target_id)
                            };
                            if kb_src != kb_dst {
                                let _ = apply_fly_away_knockback(
                                    state, kb_src, kb_dst, 250.0, outbound,
                                );
                            }
                        }
                        apply_instant_hate_and_distrust_op(
                            state,
                            player_id,
                            effect_tid,
                            cast.skill_id,
                            now_ms,
                            outbound,
                        );
                    }
                }
                if cast.target_is_party && !reflected_to_caster && !is_hostile_aoe {
                    let radius = if cast.area_radius > 0.0 {
                        cast.area_radius
                    } else {
                        1000.0
                    };
                    for (tid, _) in support_party_targets(state, conn_id, player_id, radius) {
                        if tid == cast.target_id || (reflected_to_caster && tid == player_id) {
                            continue;
                        }
                        if super::effects::apply_skill_effect_to_target_with_mastery(
                            world_data,
                            store,
                            state,
                            player_id,
                            tid,
                            cast.skill_id,
                            cast.skill_level,
                            double_duration,
                            now_ms,
                            state.npc_world.show_monster_level,
                            outbound,
                        ) {
                            effect_landed = true;
                        }
                    }
                }
            }
            if cast.is_corpse_target
                && !landing_rejected
                && !cast.is_damage_skill
                && !cast.is_drain_skill
                && !cast.is_summon_skill
                && !cast.is_resurrect_skill
                && !cast.is_sweep
                && !cast.is_harvest
            {
                super::summon::consume_npc_corpse(state, cast.target_id, outbound);
            }
            if !landing_rejected {
                if let Some((def, lv)) = world_data
                    .skill_def(cast.skill_id)
                    .and_then(|d| d.resolve_level_def(cast.skill_level).map(|ld| (d, ld)))
                {
                    let sem = resolve_rule(
                        cast.skill_id as i32,
                        lv.level,
                        &def.name,
                        lv.power,
                        f64::from(def.buff),
                        def.spell,
                        f64::from(def.distance),
                    );
                    if let Some(self_eff) = sem.self_effect {
                        let self_double_duration = !cast.is_item_skill
                            && roll_player_skill_mastery_double_duration(
                                world_data,
                                state,
                                conn_id,
                                cast.skill_id,
                                cast.skill_level,
                                cast.magic_skill,
                                now_ms,
                            );
                        super::effects::apply_self_effect_from_semantic_with_mastery(
                            world_data,
                            store,
                            state,
                            conn_id,
                            player_id,
                            cast.skill_id,
                            cast.skill_level,
                            &def.name,
                            self_eff,
                            self_double_duration,
                            now_ms,
                            outbound,
                        );
                    }
                }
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

            // Elemental seed skills (1285-1287) instill a 5s seed on self/friendly target
            // (or on caster when aimed at an enemy); combo skills (1288/1289) consume seeds at cast start.
            if cast.is_seed_skill {
                apply_elemental_seed(world_data, store, state, player_id, cast.target_id, cast.skill_id, cast.skill_level, now_ms, outbound);
            }
            if !landing_rejected && (cast.is_damage_skill || effect_landed) && (cast.remove_target || cast.turn_back) {
                let is_hostile_aoe = cast.area_radius > 0.0 && !cast.target_is_party && !cast.target_is_ally;
                let effective_target = if reflected_to_caster { player_id } else { cast.target_id };
                let allow_self = reflected_to_caster && !is_hostile_aoe;
                let primary_target =
                    (!reflected_to_caster && cast.target_id != player_id).then_some(cast.target_id);
                let targets: Vec<u32> = if is_hostile_aoe {
                    let origin_id = if cast.is_aura { player_id } else { effective_target };
                    collect_hostile_aoe_targets(
                        world_data,
                        state,
                        player_id,
                        origin_id,
                        cast.area_radius,
                        cast.force,
                        primary_target,
                        now_ms,
                    )
                } else {
                    vec![effective_target]
                };
                for tid in targets {
                    if is_hostile_aoe
                        && cast.is_enemy_target
                        && !cast.is_seed_skill
                        && !reflected_to_caster
                        && (tid != cast.target_id || cast.target_id == player_id)
                    {
                        let playable_tid = state
                            .npc_world
                            .summons
                            .get(&tid)
                            .and_then(|s| u32::try_from(s.owner_char_id).ok())
                            .unwrap_or(tid);
                        super::pvp::mark_attack_on_playable(
                            world_data,
                            store,
                            state,
                            conn_id,
                            player_id,
                            playable_tid,
                            now_ms,
                            outbound,
                        );
                    }
                    apply_target_disruptions(state, player_id, tid, cast.remove_target, cast.turn_back, allow_self, now_ms, outbound);
                }
            }

            // `C4SkillEffects.clearLoadedShot` / `Attack.finishRemoteCast`: magic
            // clears spiritshot + blessed, physical clears soulshot unless a landed
            // unblocked Fatal/Mortal Blow transitioned it to retained `state == 2`.
            if cast.magic_skill
                || !(is_blow_cast(world_data, &cast)
                    && super::shots::soulshot_state(state, conn_id) == 2)
            {
                super::shots::clear_loaded_shot_for_cast(state, conn_id, cast.magic_skill);
            }

            if cast.magic_skill && !cast.is_item_skill && cast.weapon_self_id != 0 {
                let is_toggle = world_data
                    .skill_def(cast.skill_id)
                    .and_then(|d| {
                        let lv = d.resolve_level_def(cast.skill_level)?;
                        Some(
                            resolve_rule(
                                cast.skill_id as i32,
                                lv.level,
                                &d.name,
                                lv.power,
                                f64::from(d.buff),
                                d.spell,
                                f64::from(d.distance),
                            )
                            .operate_type
                            .as_deref()
                                == Some("toggle"),
                        )
                    })
                    .unwrap_or(false);
                let still_valid = !is_toggle
                    && state
                        .hot_world
                        .get_entity(player_id)
                        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
                    && state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| s.actor.as_ref())
                        .and_then(super::shots::equipped_weapon_self_id)
                        == Some(cast.weapon_self_id);
                if still_valid {
                    let wid = cast.weapon_self_id;
                    let offensive = cast.is_enemy_target;
                    let target_alive = state
                        .hot_world
                        .get_entity(cast.target_id)
                        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
                    // Aura AoE offensive spells resolve cast.target_id == player_id; never apply
                    // offensive weapon SA bonus damage or debuff procs back onto the caster, and
                    // dead targets (e.g. Resurrection 1016 corpses) never receive any SA proc.
                    if target_alive {
                        if let Some((trigger, proc_def)) = state
                            .sim
                            .weapon_sa_procs
                            .oncast
                            .get(&wid)
                            .copied()
                            .and_then(|t| {
                                let d = state
                                    .sim
                                    .weapon_sa_procs
                                    .procs
                                    .get(&(t.skill_id, t.level))?
                                    .clone();
                                Some((t, d))
                            })
                        {
                            if proc_def.skill_id == 3049
                                || wid == l2_hot_combat_core::SA_5606_WEAPON_ID
                            {
                                // Magic Damage SA (5606 -> 3049-1): deal extra magic damage on
                                // offensive non-self targets only; never fall through to apply an effect.
                                if offensive && cast.target_id != player_id {
                                    let roll = state.npc_world.rng.next_f64();
                                    if l2_hot_combat_core::sa_proc_triggered(trigger.chance, roll)
                                        == Some(true)
                                    {
                                        if let (Some(combat_stats), Some((_, target_m_def, _, _))) = (
                                            state
                                                .sessions
                                                .get(&conn_id)
                                                .and_then(|s| s.actor.as_ref().map(|a| a.combat)),
                                            skill_target_defense(world_data, state, cast.target_id, now_ms),
                                        ) {
                                            let pvp_mul =
                                                if player_id >= 2_000_000 && cast.target_id >= 2_000_000 {
                                                    combat_stats.damage_modifiers.pvp_magical_dmg_mul
                                                } else {
                                                    1.0
                                                };
                                            let power = proc_def
                                                .power
                                                .filter(|p| p.is_finite() && *p > 0.0)
                                                .unwrap_or(l2_hot_combat_core::SA_5606_POWER);
                                            let extra = f64_to_i32(
                                                l2_hot_combat_core::sa_proc_extra_damage(
                                                    combat_stats.m_atk,
                                                    power,
                                                    target_m_def,
                                                ) * pvp_mul,
                                            )
                                            .max(0);
                                            if extra > 0 {
                                                super::combat::apply_damage_with_stats_overhit_flags(
                                                    world_data,
                                                    store,
                                                    state,
                                                    player_id,
                                                    cast.target_id,
                                                    extra,
                                                    now_ms,
                                                    false,
                                                    false,
                                                    false,
                                                    outbound,
                                                );
                                            }
                                        }
                                    }
                                }
                            } else if proc_def.semantic.skill_type == "healPercent" {
                                if !offensive
                                    && l2_hot_combat_core::sa_proc_triggered(
                                        trigger.chance,
                                        state.npc_world.rng.next_f64(),
                                    ) == Some(true)
                                {
                                    let pct = proc_def
                                        .power
                                        .or(proc_def.semantic.heal_power)
                                        .filter(|p| p.is_finite() && *p > 0.0)
                                        .unwrap_or(100.0);
                                    let _ = apply_sa_heal_percent_proc(
                                        world_data,
                                        store,
                                        state,
                                        cast.target_id,
                                        pct,
                                        now_ms,
                                        outbound,
                                    );
                                }
                            } else {
                                let proc_is_offensive =
                                    proc_def.semantic.effect_type.as_deref() != Some("buff");
                                if proc_is_offensive == offensive
                                    && (!offensive
                                        || (cast.target_id != player_id
                                            && super::siege::is_npc_attackable_by_actor(
                                                state,
                                                cast.target_id,
                                                player_id,
                                                true,
                                            )))
                                    && l2_hot_combat_core::sa_proc_triggered(
                                        trigger.chance,
                                        state.npc_world.rng.next_f64(),
                                    ) == Some(true)
                                {
                                    let magic = proc_def
                                        .semantic
                                        .uses_magic_formula_effective(proc_def.spell);
                                    let magic_level = proc_def
                                        .semantic
                                        .magic_level
                                        .map(f64_to_i32);
                                    // C4 weapon SA procs never inherit armed soulshot/spiritshot land-rate boosts.
                                    let _ = super::effects::apply_semantic_effect_to_target(
                                        world_data,
                                        store,
                                        state,
                                        player_id,
                                        cast.target_id,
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
                }
            }

            if cast.magic_skill && !state.npc_world.active_combat_npcs.is_empty() {
                let effect_point = world_data
                    .skill_def(cast.skill_id)
                    .and_then(|d| {
                        let lv = d.resolve_level_def(cast.skill_level)?;
                        let sem = resolve_rule(
                            cast.skill_id as i32,
                            lv.level,
                            &d.name,
                            lv.power,
                            f64::from(d.buff),
                            d.spell,
                            f64::from(d.distance),
                        );
                        let ep = see_spell_effect_point_from_aggro(sem.aggro_points);
                        (ep != 0.0).then_some(ep)
                    })
                    .unwrap_or(0.0);
                super::combat::notify_raid_see_spell(
                    world_data,
                    store,
                    state,
                    player_id,
                    cast.is_enemy_target,
                    effect_point,
                    now_ms,
                    outbound,
                );
            }

            if cast.cool_end_ms > now_ms {
                if cast.landing_kind == CastLandingKind::Recall
                    && state
                        .sessions
                        .get(&conn_id)
                        .is_some_and(|s| s.combat.active_cast.is_none())
                {
                    return;
                }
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
fn skill_target_defense(world: &LoadedWorldData, state: &WorldState, target_id: u32, now: u64) -> Option<(i32, f64, f64, bool)> {
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        let defense = super::damage_modifiers::npc_defense(
            world, state, target_id, &npc.template, npc.template.effective_max_hp(), now,
        );
        return Some((npc.template.level, defense.m_def, defense.melee.p_def, npc.template.is_attackable()));
    }
    if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        let ta = state.sessions.get(&tconn)?.actor.as_ref()?;
        return Some((ta.level, ta.combat.m_def, ta.combat.p_def, false));
    }
    if let Some((lvl, m_def, p_def)) = super::arena::opponent_skill_defender(state, target_id) {
        return Some((lvl, m_def, p_def, false));
    }
    super::bots::bot_skill_defender(state, target_id).map(|(l, m, p)| (l, m, p, false))
}

/// The damage inputs shared by a player's active cast and a learned bot rank.
/// No session, target vector or packet construction is required for a bot hit.
#[derive(Clone, Copy)]
pub(super) struct DirectSkill {
    pub uses_magic_formula: bool,
    pub power: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub rolls_magic_level: bool,
    pub base_crit_rate: f64,
}

impl From<&PlayerActiveCast> for DirectSkill {
    fn from(cast: &PlayerActiveCast) -> Self {
        Self {
            uses_magic_formula: cast.uses_magic_formula,
            power: cast.power,
            magic_level: cast.magic_level,
            level_depend: cast.level_depend,
            rolls_magic_level: cast.rolls_magic_level,
            base_crit_rate: cast.base_crit_rate,
        }
    }
}

/// One skill hit's damage (magic hit formula or physical melee skill formula),
/// shared by damaging casts and HP-drain casts.
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_skill_damage(
    attacker_level: i32,
    combat_stats: &PlayerCombatStats,
    target_level: i32,
    target_m_def: f64,
    target_p_def: f64,
    cast: DirectSkill,
    shots: l2_hot_combat_core::shots::LoadedShots,
    modifier: f64,
    rng: &mut l2_hot_combat_core::CombatRng,
) -> (i32, bool) {
    if cast.uses_magic_formula {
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
        (outcome.damage, outcome.critical)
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
        let raw = c4_calc_melee_damage(
            combat_stats.p_atk,
            combat_stats.p_atk_rnd,
            target_p_def,
            false,
            shots.soulshot,
            cast.power,
            combat_stats.crit_damage_mul,
            combat_stats.crit_damage_add,
            spread_roll,
        );
        let skill_crit_rate =
            physical_skill_crit_rate(cast.base_crit_rate, f64::from(combat_stats.str));
        let critical = skill_crit_rate > 0.0 && rng.next_f64() * 1000.0 < skill_crit_rate;
        let (rounded, _, _) = resolve_damage_edge_rounding(
            raw * eff_modifier * if critical { 2.0 } else { 1.0 },
            "truncTowardZero",
        );
        (f64_to_i32(rounded).max(0), critical)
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
    _reflected_to_caster: &mut bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if l2_skills_core::lifecycle::is_siege_hammer_skill(cast.skill_id) {
        let Some(combat_stats) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.combat))
        else {
            return false;
        };
        let Some(door_p_def) = super::siege::door_p_def(state, cast.target_id) else {
            return false;
        };
        let used_ss = super::shots::loaded_shots(state, conn_id).soulshot;
        let spread_roll = state.npc_world.rng.next_f64();
        let raw_dmg = l2_hot_combat_core::c4_calc_melee_damage(
            combat_stats.p_atk,
            combat_stats.p_atk_rnd,
            f64::from(door_p_def.max(1)),
            false,
            used_ss,
            cast.power,
            1.0,
            0.0,
            spread_roll,
        )
        .round()
        .clamp(1.0, f64::from(i32::MAX)) as i32;
        return super::siege::apply_damage_to_door(
            state,
            player_id,
            cast.target_id,
            raw_dmg,
            outbound,
        ) > 0;
    }
    let is_hostile_aoe = cast.area_radius > 0.0 && !cast.target_is_party && !cast.target_is_ally;
    if !is_hostile_aoe
        && !super::siege::is_npc_attackable_by_actor(state, cast.target_id, player_id, true)
    {
        return false;
    }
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
    let primary_target = (cast.target_id != player_id).then_some(cast.target_id);
    let targets: Vec<u32> = if is_hostile_aoe {
        let origin_id = if cast.is_aura { player_id } else { cast.target_id };
        collect_hostile_aoe_targets(
            world_data,
            state,
            player_id,
            origin_id,
            cast.area_radius,
            cast.force,
            primary_target,
            now_ms,
        )
    } else {
        vec![cast.target_id]
    };
    let shots = super::shots::loaded_shots(state, conn_id);
    for tid in targets {
        if !super::siege::is_npc_attackable_by_actor(state, tid, player_id, true) {
            continue;
        }
        if is_hostile_aoe
            && cast.is_enemy_target
            && !cast.is_seed_skill
            && (tid != cast.target_id
                || cast.target_id == player_id
                || state.npc_world.summons.contains_key(&tid))
        {
            let playable_tid = state
                .npc_world
                .summons
                .get(&tid)
                .and_then(|s| u32::try_from(s.owner_char_id).ok())
                .unwrap_or(tid);
            super::pvp::mark_attack_on_playable(
                world_data,
                store,
                state,
                conn_id,
                player_id,
                playable_tid,
                now_ms,
                outbound,
            );
        }
        let Some((target_level, target_m_def, target_p_def, npc_attackable)) =
            skill_target_defense(world_data, state, tid, now_ms)
        else {
            continue;
        };
        let Some(target_terms) = super::damage_modifiers::target_hit_terms(state, tid, now_ms)
        else {
            continue;
        };
        let mut modifier = super::damage_modifiers::skill_cast_modifier(
            cast.magic_skill,
            cast.trait_kind,
            combat_stats.weapon_kind,
            &combat_stats.damage_modifiers,
            &target_terms,
        );
        if cast.hp_link {
            let att_snap = state.hot_world.get_entity(player_id);
            let (cur_hp, max_hp) = att_snap
                .map(|s| (f64::from(s.hp), f64::from(s.max_hp)))
                .unwrap_or((1.0, 1.0));
            modifier *= l2_hot_combat_core::physical_attack_hp_link_multiplier(cur_hp, max_hp);
        }
        if matches!(cast.skill_id, 4139 | 4289) {
            if let (Some(csnap), Some(tsnap)) = (
                state.hot_world.get_entity(player_id),
                state.hot_world.get_entity(tid),
            ) {
                let dx = f64::from(csnap.x) - f64::from(tsnap.x);
                let dy = f64::from(csnap.y) - f64::from(tsnap.y);
                let dz = f64::from(csnap.z) - f64::from(tsnap.z);
                let dist_3d = (dx * dx + dy * dy + dz * dz).sqrt();
                let raw_range = world_data
                    .skill_def(cast.skill_id)
                    .map(|d| f64::from(d.distance))
                    .unwrap_or(0.0);
                let range = if raw_range > 0.0 {
                    raw_range
                } else if cast.area_radius > 0.0 {
                    cast.area_radius
                } else {
                    200.0
                };
                modifier *= l2_hot_combat_core::magic_distance_damage_factor(dist_3d, range);
            }
        }
        let (damage, is_crit) = compute_skill_damage(
            attacker_level,
            &combat_stats,
            target_level,
            target_m_def,
            target_p_def,
            cast.into(),
            shots,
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
            let before_vitals = state.hot_world.get_entity(tid).map(|e| (e.hp, e.cp));
            let applied = super::combat::apply_damage_with_stats_overhit_flags(
                world_data,
                store,
                state,
                player_id,
                tid,
                damage,
                now_ms,
                cast.over_hit,
                is_crit,
                cast.uses_magic_formula,
                outbound,
            );
            if damage_hit_landed(state, tid, before_vitals, applied) {
                if tid == cast.target_id {
                    try_apply_lethal_strike(world_data, store, state, player_id, cast, outbound);
                } else {
                    let mut t_cast = cast.clone();
                    t_cast.target_id = tid;
                    try_apply_lethal_strike(world_data, store, state, player_id, &t_cast, outbound);
                }
            }
        } else if cast.is_enemy_target && npc_attackable {
            enter_npc_combat(state, tid, player_id, now_ms, outbound);
            super::combat::notify_social_aggro(state, tid, player_id, now_ms, outbound);
        } else if cast.is_enemy_target {
            if super::bots::is_bot_id(state, tid) {
                super::bots::notify_bot_attacked(state, tid, player_id);
            } else if npc_attackable {
                enter_npc_combat(state, tid, player_id, now_ms, outbound);
                super::combat::notify_social_aggro(state, tid, player_id, now_ms, outbound);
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
                tid,
                now_ms,
                outbound,
            );
        }
    }
    if cast.is_corpse_target {
        super::summon::consume_npc_corpse(state, cast.target_id, outbound);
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
    _reflected_to_caster: &mut bool,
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
    let mut is_crit = false;
    let mut npc_attackable = false;
    if !cast.is_corpse_target {
        if !super::siege::is_npc_attackable_by_actor(state, cast.target_id, player_id, true) {
            return;
        }
        let Some((target_level, target_m_def, target_p_def, attackable)) =
            skill_target_defense(world_data, state, cast.target_id, now_ms)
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
        let (dmg, crit) = compute_skill_damage(
            attacker_level,
            &combat_stats,
            target_level,
            target_m_def,
            target_p_def,
            cast.into(),
            super::shots::loaded_shots(state, conn_id),
            modifier,
            &mut state.npc_world.rng,
        );
        damage = dmg;
        is_crit = crit;
    }

    let mut hp_lost = 0i32;
    let _ = _reflected_to_caster;
    if damage > 0 {
        let hit_msg = encode_console_text(
            CONSOLE_ACTOR_HIT,
            &[ConsoleParam::Int {
                kind: 1,
                value: damage,
            }],
        );
        queue_send(&mut state.sessions, conn_id, &hit_msg, outbound);
        hp_lost = super::combat::apply_damage_with_stats_flags(
            world_data,
            store,
            state,
            player_id,
            cast.target_id,
            damage,
            now_ms,
            is_crit,
            cast.uses_magic_formula,
            outbound,
        );
    } else if cast.is_enemy_target {
        if super::bots::is_bot_id(state, cast.target_id) {
            super::bots::notify_bot_attacked(state, cast.target_id, player_id);
        } else if npc_attackable {
            enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
        }
    }

    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let target_npc_level = state
        .npc_world
        .npcs
        .get(&cast.target_id)
        .map(|n| n.template.level)
        .unwrap_or(attacker_level);
    let heal = if cast.is_corpse_target && cast.absorb_abs > 0.0 && cast.absorb_part == 0.0 {
        l2_skills_core::lifecycle::restore_by_level_self(
            cast.absorb_abs,
            attacker_level,
            target_npc_level,
        )
    } else {
        calc_drain_heal(
            f64::from(hp_lost),
            target_hp_before,
            cast.absorb_part,
            cast.absorb_abs,
        )
    };
    let caster_imp = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::player_impairments(s, now_ms))
        .unwrap_or_default();
    if heal > 0.0 && (psnap.flags & FLAG_ALIVE) != 0 && l2_hot_combat_core::can_change_hp(&caster_imp) {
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
    if cast.is_corpse_target {
        super::summon::consume_npc_corpse(state, cast.target_id, outbound);
    }
    if cast.is_enemy_target {
        enter_player_combat_stance(state, conn_id, now_ms, outbound);
    }
}

/// Applies `i_give_contribution` (`27` Unlock, `2065` Box Key, `2229` Treasure Chest Key)
/// to a living NPC target, recording the skill's contribution points against `caster_id`.
pub(super) fn apply_skill_give_contribution(
    state: &mut WorldState,
    caster_id: u32,
    skill_id: u32,
    target_id: u32,
) -> bool {
    let Some(amount) = l2_skills_core::lifecycle::skill_contribution_amount(skill_id) else {
        return false;
    };
    if !state.npc_world.npcs.get(&target_id).is_some_and(|npc| {
        !npc.dead && l2_skills_core::lifecycle::is_unlockable_chest_kind(&npc.template.kind)
    }) {
        return false;
    }
    let caster_level = state
        .char_to_conn
        .get(&i64::from(caster_id))
        .and_then(|conn| state.sessions.get(conn))
        .and_then(|s| s.actor.as_ref().map(|a| f64::from(a.level.max(1))))
        .unwrap_or(1.0);
    state
        .npc_world
        .record_npc_damage_contrib(target_id, caster_id, caster_level, amount);
    true
}

/// Returns whether `caster_id` can execute `i_summon_npc` for `skill_id` without
/// exceeding per-player or global temporary-NPC caps.
pub(super) fn can_apply_skill_summon_npc(
    world_data: &LoadedWorldData,
    state: &WorldState,
    caster_id: u32,
    skill_id: u32,
) -> bool {
    let Some((template_id, count, _)) = l2_skills_core::lifecycle::summon_npc_spec(skill_id)
    else {
        return false;
    };
    super::npc_world::can_spawn_summoned_skill_npc(world_data, state, caster_id, template_id, count)
}

/// Applies `i_summon_npc` (`2003`/`2004` gourds, `2137`/`2138` Christmas trees),
/// spawning temporary despawning NPC instances at the caster's live position.
pub(super) fn apply_skill_summon_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    caster_id: u32,
    skill_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> Vec<u32> {
    let Some((template_id, count, despawn_delay_ms)) =
        l2_skills_core::lifecycle::summon_npc_spec(skill_id)
    else {
        return Vec::new();
    };
    let Some(csnap) = state.hot_world.get_entity(caster_id) else {
        return Vec::new();
    };
    super::npc_world::spawn_summoned_skill_npc(
        world_data,
        state,
        caster_id,
        template_id,
        count,
        f64_to_i32(f64::from(csnap.x)),
        f64_to_i32(f64::from(csnap.y)),
        f64_to_i32(f64::from(csnap.z)),
        despawn_delay_ms,
        outbound,
    )
}

/// Dispatches `i_distrust` (1163/3581) and `i_randomize_hate` (2/12/2074) after
/// the skill's land roll succeeds on `target_id`.
fn apply_instant_hate_and_distrust_op(
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    match skill_id {
        1163 | 3581 => {
            let _ = super::combat::apply_npc_distrust(
                state, caster_id, target_id, 20.0, now_ms, outbound,
            );
        }
        2 | 12 | 2074 => {
            let _ = super::combat::randomize_npc_hate(state, target_id, now_ms, outbound);
        }
        _ => {}
    }
}

/// Rolls Skill Mastery (`p_skill_critical` / `p_skill_critical_probability`) for
/// doubling a non-toggle timed effect's duration at landing time.
fn roll_player_skill_mastery_double_duration(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    skill_level: i32,
    magic_skill: bool,
    now_ms: u64,
) -> bool {
    let Some(def) = world_data.skill_def(skill_id) else {
        return false;
    };
    let Some(lv) = def.resolve_level_def(skill_level) else {
        return false;
    };
    let sem = resolve_rule(
        skill_id as i32,
        lv.level,
        &def.name,
        lv.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if sem.static_reuse || sem.operate_type.as_deref() == Some("toggle") {
        return false;
    }
    let has_timed_effect = sem.duration_ms.or(sem.seed_duration_ms).unwrap_or(f64::from(def.buff)) > 0.0
        || sem.self_effect.is_some_and(|se| se.duration_ms.unwrap_or(0) > 0)
        || (sem.skill_type == "effect" && sem.effect.is_some());
    if !has_timed_effect {
        return false;
    }
    let (mastery_base, mastery_mul, actor_str, actor_class_id, mods) = match state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            let a = s.actor.as_ref()?;
            let mods = super::effects::compute_modifiers(&s.effects, now_ms);
            Some((
                a.combat.skill_mastery,
                a.combat.skill_mastery_mul,
                a.combat.str,
                a.class_id,
                mods,
            ))
        }) {
        Some(v) => v,
        None => return false,
    };
    if mastery_base * mastery_mul <= 0.0 {
        return false;
    }
    let stat_factor = if magic_skill {
        let base_int = world_data
            .static_world
            .get_class_template(actor_class_id as u32)
            .map(|t| t.base_int as i32)
            .unwrap_or(20);
        let eff_int = l2_hot_combat_core::effects::apply_base_stat_mod(
            base_int,
            mods.int_add,
            mods.int_mul,
        );
        l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_INT, eff_int.clamp(1, 99))
    } else {
        l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_STR, actor_str.clamp(1, 99))
    };
    let chance_pct =
        l2_hot_combat_core::skill_mastery_chance_pct(stat_factor, mastery_base, mastery_mul);
    chance_pct > 0.0 && state.npc_world.rng.next_f64() * 100.0 < chance_pct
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
        if !eff.dispellable {
            return false;
        }
        semantic.cleanse.iter().any(|entry| {
            l2_skills_core::lifecycle::cleanse_matches(
                &eff.key,
                &eff.category,
                eff.id as i32,
                i32::try_from(super::effects::effect_slot_level(world_data, eff)).unwrap_or(i32::MAX),
                entry.category,
                entry.skill_id,
                entry.max_level,
            )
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

#[cfg(test)]
pub(super) fn target_gain_hp_mul_for_test(state: &WorldState, target_id: u32, now_ms: u64) -> f64 {
    target_gain_hp_mul(state, target_id, now_ms)
}

pub(super) fn target_gain_hp_mul(state: &WorldState, target_id: u32, now_ms: u64) -> f64 {
    let (effs, gear_mul) = if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        match state.sessions.get(&tconn) {
            Some(s) => {
                let g = s
                    .actor
                    .as_ref()
                    .map(|a| a.gear_stats.gain_hp_mul)
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(1.0);
                (Some(s.effects.as_slice()), g)
            }
            None => (None, 1.0),
        }
    } else if super::bots::is_bot_id(state, target_id) {
        #[cfg(feature = "bots")]
        {
            // The bot profile already combines gear, passives and active
            // effects. Applying active multipliers again would double them.
            if let Some(mul) = super::bots::aid::gain_hp(state, target_id) {
                return mul;
            }
            (super::bots::aid::active(state, target_id), 1.)
        }
        #[cfg(not(feature = "bots"))]
        { (None, 1.) }
    } else {
        (state.npc_world.npc_effects.get(&target_id).map(Vec::as_slice), 1.0)
    };
    let eff_mul = effs
        .into_iter()
        .flat_map(|list| list.iter())
        .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > now_ms))
        .flat_map(|e| e.stats.iter())
        .filter(|(k, _)| k == "gainHpMul" || k == "gainHp")
        .fold(1.0_f64, |acc, (_, v)| {
            if v.is_finite() && *v > 0.0 {
                acc * v
            } else {
                acc
            }
        });
    let mul = eff_mul * gear_mul;
    if mul.is_finite() && mul > 0.0 {
        mul
    } else {
        1.0
    }
}

pub(super) fn reflects_hostile(
    state: &mut WorldState,
    target: u32,
    magic: bool,
    now_ms: u64,
) -> bool {
    let refl_m = target_reflect_skill_chance(state, target, true, now_ms);
    let refl_p = target_reflect_skill_chance(state, target, false, now_ms);
    if refl_m <= 0.0 && refl_p <= 0.0 {
        return false;
    }
    let roll = state.npc_world.rng.next_f64() * 100.0;
    c4_skill_reflect_applies_bucket(true, u8::from(magic), refl_p, refl_m, 0., roll)
}

fn target_reflect_skill_chance(
    state: &WorldState,
    target_id: u32,
    is_magic: bool,
    now_ms: u64,
) -> f64 {
    target_reflect_skill_chance_for_bucket(state, target_id, u8::from(is_magic), now_ms)
}

/// Three-bucket C4 skill reflection chance (`0` = phys, `1` = magic, `2` = other/song/dance)
/// with overwrite semantics (last active value per bucket wins, never summed).
fn target_reflect_skill_chance_for_bucket(
    state: &WorldState,
    target_id: u32,
    bucket: u8,
    now_ms: u64,
) -> f64 {
    let is_raid_boss = state
        .hot_world
        .get_entity(target_id)
        .is_some_and(|s| (s.flags & l2_hot_world_core::FLAG_RAID_BOSS) != 0);
    if !l2_hot_combat_core::skill_reflect_allowed(is_raid_boss) {
        return 0.0;
    }
    #[cfg(feature = "bots")]
    if !state.char_to_conn.contains_key(&i64::from(target_id))
        && let Some((effs, _, magic, physical)) =
            super::bots::aid::hostile::dispel_view(&state.sim.living, target_id)
    {
        let gear = match bucket { 0 => physical, 1 => magic, _ => 0. };
        return reflect_total(gear.max(0.), effs, bucket, state.epoch_now_ms().max(0) as u64);
    }
    let (gear_reflect, effs) = if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        let Some(session) = state.sessions.get(&tconn) else {
            return 0.0;
        };
        let gear = session.actor.as_ref().map_or(0.0, |a| match bucket {
            0 => a.combat.gear_reflect_skill_physic,
            1 => a.combat.gear_reflect_skill_magic,
            _ => 0.0,
        });
        (gear.max(0.0), session.effects.as_slice())
    } else if let Some(npc_effs) = state.npc_world.npc_effects.get(&target_id) {
        (0.0, npc_effs.as_slice())
    } else {
        return 0.0;
    };
    reflect_total(gear_reflect, effs, bucket, now_ms)
}

fn reflect_total(gear_reflect: f64, effs: &[super::effects::ActiveEffect], bucket: u8, now_ms: u64) -> f64 {
    // Filter strictly by expires_at_ms > now_ms so expired buffs drop immediately even when
    // tick_combat runs before tick_effects in the same tick.
    // C4 p_reflect_skill uses overwrite semantics per bucket (last active value wins, never summed).
    let mut resolved = gear_reflect;
    for eff in effs
        .iter()
        .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > now_ms))
    {
        for (k, v) in &eff.stats {
            if !v.is_finite() {
                continue;
            }
            let matches_bucket = match (bucket, k.as_str()) {
                (0, "reflectSkillPhysic") => true,
                (1, "reflectSkillMagic") => true,
                (2, "reflectSkillOther" | "reflectSkillSong" | "reflectSkillDance") => true,
                (_, "reflectSkill") => true,
                _ => false,
            };
            if matches_bucket {
                resolved = *v;
            }
        }
    }
    resolved.max(0.0)
}

/// Rolls an offensive skill effect's land check against `target_id` FIRST; only if it lands
/// does it roll C4 `p_reflect_skill` (bucket 0/1/2) to redirect the effect onto `caster_id`.
#[allow(clippy::too_many_arguments)]
fn apply_offensive_effect_land_then_reflect(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    magic_skill: bool,
    allow_reflect: bool,
    double_duration: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> (bool, bool) {
    let Some((def, level_def)) = world_data
        .skill_def(skill_id)
        .and_then(|d| d.resolve_level_def(skill_level).map(|ld| (d, ld)))
    else {
        return (false, false);
    };
    let ench_scale = l2_skills_core::skill_enchant::enchant_scaling(skill_level);
    let mut sem = resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if ench_scale.land_rate_add_pct > 0.0
        && let Some(rate) = sem.base_land_rate
    {
        sem.base_land_rate = Some((rate + ench_scale.land_rate_add_pct).min(100.0));
    }
    let magic = sem.uses_magic_formula_effective(def.spell);
    if !super::effects::roll_effect_land(
        world_data,
        state,
        caster_id,
        target_id,
        skill_id as i32,
        skill_level,
        magic,
        &sem,
        level_def.magic_level,
        false,
        now_ms,
        outbound,
    ) {
        return (false, false);
    }
    let reflected = if allow_reflect && target_id != caster_id {
        let bucket = skill_reflect_bucket(skill_id, magic_skill);
        let refl = target_reflect_skill_chance_for_bucket(state, target_id, bucket, now_ms);
        if refl > 0.0 {
            let roll = state.npc_world.rng.next_f64() * 100.0;
            let (rp, rm, ro) = match bucket {
                0 => (refl, 0.0, 0.0),
                1 => (0.0, refl, 0.0),
                _ => (0.0, 0.0, refl),
            };
            c4_skill_reflect_applies_bucket(true, bucket, rp, rm, ro, roll)
        } else {
            false
        }
    } else {
        false
    };
    let effect_tid = if reflected { caster_id } else { target_id };
    let applied = super::effects::apply_landed_skill_effect_to_target_with_mastery(
        world_data,
        store,
        state,
        caster_id,
        effect_tid,
        skill_id,
        skill_level,
        double_duration,
        now_ms,
        state.npc_world.show_monster_level,
        outbound,
    );
    (applied, reflected)
}

/// Dispatches active Soul Crystal skill `2096` (`drainSoul`) against an alive eligible target.
/// Splits skill MP consumption into cast-start (`mp1`) and completion (`mp2`), spilling
/// negative `mp_diff` from `mp2` into `mp1` (clamped at `0.0`).
pub(super) fn split_mp_consume_with_diff(
    raw_mp1: f64,
    raw_mp2: f64,
    total_mp_cost: f64,
    mp_mul: f64,
    mp_diff: f64,
) -> (f64, f64) {
    if raw_mp1 > 0.0 || raw_mp2 > 0.0 {
        let base1 = calc_skill_mp_cost(raw_mp1, mp_mul, 1.0);
        let base2 = calc_skill_mp_cost(raw_mp2, mp_mul, 1.0);
        let after2 = base2 + mp_diff;
        if after2 < 0.0 {
            ((base1 + after2).max(0.0), 0.0)
        } else {
            (base1, after2)
        }
    } else {
        (0.0, total_mp_cost)
    }
}

/// Primes an eligible low-HP (`<= 50%`) target for Soul Crystal absorption on death (`Q350` / skill `2096`).
/// Never rolls or swaps crystals at cast time; emits `SYSMSG_SOUL_CRYSTAL_UNABLE` (`975`) when ineligible.
fn apply_skill_drain_soul(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    use l2_quest_core::soul_crystal::{
        is_soul_crystal_mob, is_soul_crystal_priming_hp, SYSMSG_SOUL_CRYSTAL_UNABLE,
    };
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    let Some((npc_self_id, is_alive)) = state
        .npc_world
        .npcs
        .get(&target_id)
        .map(|n| (n.template.self_id as i32, !n.dead))
    else {
        let pkt = encode_console_text(SYSMSG_SOUL_CRYSTAL_UNABLE, &[]);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        return;
    };
    if !is_alive || !is_soul_crystal_mob(npc_self_id) {
        let pkt = encode_console_text(SYSMSG_SOUL_CRYSTAL_UNABLE, &[]);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        return;
    }
    let hp_ok = state
        .hot_world
        .get_entity(target_id)
        .is_some_and(|s| is_soul_crystal_priming_hp(f64::from(s.hp), f64::from(s.max_hp)));
    if !hp_ok || super::quests::eligible_soul_crystals(store, char_id).is_empty() {
        let pkt = encode_console_text(SYSMSG_SOUL_CRYSTAL_UNABLE, &[]);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        return;
    }
    super::quests::prime_soul_crystal_target(state, target_id, npc_self_id, char_id, now_ms);
}

/// Dispatches Beast Farm spice feeding skills (`2188` Golden, `2189` Crystal).
#[allow(clippy::too_many_arguments)]
fn apply_skill_beast_feed(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    use l2_quest_core::beast_farm::{resolve_beast_feed, BeastEvolution, SpiceKind};
    let Some(spice) = SpiceKind::from_skill_id(skill_id as i32) else {
        return;
    };
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    let Some((npc_self_id, is_alive, blueprint_opt)) = state
        .npc_world
        .npcs
        .get(&target_id)
        .map(|n| (n.template.self_id as i32, !n.dead, n.blueprint.clone()))
    else {
        return;
    };
    if !is_alive {
        return;
    }
    let vr = state.npc_world.rng.next_f64();
    let tr = state.npc_world.rng.next_f64();
    match resolve_beast_feed(npc_self_id, spice, vr, tr) {
        BeastEvolution::Evolve { next_npc_id, tamed } => {
            let Some((x, y, z)) = state
                .hot_world
                .get_entity(target_id)
                .map(|s| (f64_to_i32(f64::from(s.x)), f64_to_i32(f64::from(s.y)), f64_to_i32(f64::from(s.z))))
            else {
                return;
            };
            let spawned = super::npc_world::spawn_quest_npc(
                world_data,
                state,
                char_id,
                if tamed { 20 } else { 631 },
                next_npc_id as u32,
                x,
                y,
                z,
                300_000,
                outbound,
            );
            if spawned.is_some() {
                if let Some(bp) = blueprint_opt
                    && let Some(delay_ms) =
                        state.npc_world.compute_respawn_delay_for_npc(Some(target_id), &bp)
                {
                    state.npc_world.push_scheduled_respawn(
                        Some(target_id),
                        bp,
                        now_ms.saturating_add(delay_ms),
                    );
                }
                super::npc_world::despawn_quest_npc(state, target_id, outbound);
                let _ = store;
            }
        }
        BeastEvolution::Unchanged | BeastEvolution::NotFeedable => {}
    }
}

/// Forces an alive, non-peace-zone player target to select `player_id`, sending `MyTargetSelected`
/// (`0xa6`) to the forced player and broadcasting `TargetSelected` (`0x29`) to viewers.
fn apply_target_me_player_retarget(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    player_id: u32,
    tid: u32,
    skill_id: u32,
    is_enemy_target: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !l2_skills_core::lifecycle::is_target_me_skill(skill_id)
        || !is_enemy_target
        || tid == player_id
    {
        return;
    }
    let Some(&tconn) = state.char_to_conn.get(&i64::from(tid)) else {
        return;
    };
    let Some(tsnap) = state.hot_world.get_entity(tid) else {
        return;
    };
    if tsnap.flags & l2_hot_world_core::FLAG_ALIVE == 0 {
        return;
    }
    let Some(csnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    if super::pvp::is_peace_zone_blocked(
        world_data,
        (f64::from(csnap.x), f64::from(csnap.y), f64::from(csnap.z)),
        (f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z)),
    ) {
        return;
    }
    let caster_lvl = state
        .char_to_conn
        .get(&i64::from(player_id))
        .and_then(|c| state.sessions.get(c))
        .and_then(|s| s.actor.as_ref().map(|a| a.level))
        .unwrap_or(1);
    let target_lvl = state
        .sessions
        .get(&tconn)
        .and_then(|s| s.actor.as_ref().map(|a| a.level))
        .unwrap_or(1);
    let lvl_diff = (target_lvl - caster_lvl).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    if let Some(ts) = state.sessions.get_mut(&tconn) {
        ts.target_id = Some(player_id as i32);
    }
    let dest_pkt = encode_dest_selected(player_id as i32, lvl_diff);
    queue_send(&mut state.sessions, tconn, &dest_pkt, outbound);
    let sel_pkt = encode_target_selected(
        tid as i32,
        player_id as i32,
        f64_to_i32(f64::from(tsnap.x)),
        f64_to_i32(f64::from(tsnap.y)),
        f64_to_i32(f64::from(tsnap.z)),
    );
    super::aoi::broadcast_to_viewers(state, tconn, &sel_pkt, outbound);
}

/// Collects hostile alive targets within `radius` of `origin_id`, excluding self,
/// arena/Olympiad-isolated targets, peace-zone bystanders, and (outside arena duels
/// and active Olympiad matches) party and command-channel members even when `force`
/// is set. Player and player-summon hostility delegates to
/// `pvp::is_aoe_player_target_hostile` so AoE and polearm cleave share one C4 gate.
#[allow(clippy::too_many_arguments)]
fn collect_hostile_aoe_targets(
    world_data: &LoadedWorldData,
    state: &WorldState,
    caster_id: u32,
    origin_id: u32,
    radius: f64,
    force: bool,
    primary_target: Option<u32>,
    now_ms: u64,
) -> Vec<u32> {
    let Some(osnap) = state.hot_world.get_entity(origin_id) else {
        return Vec::new();
    };
    let origin_pos = (f64::from(osnap.x), f64::from(osnap.y), f64::from(osnap.z));
    let attacker_pos = state
        .hot_world
        .get_entity(caster_id)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)))
        .unwrap_or(origin_pos);
    let caster_conn = state.char_to_conn.get(&i64::from(caster_id)).copied();
    let (caster_party_id, caster_clan_id, caster_target_id, known_npcs, known_bots) = caster_conn
        .and_then(|conn| state.sessions.get(&conn))
        .map(|s| {
            let clan_id = s.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
            let tgt = s
                .target_id
                .and_then(|id| u32::try_from(id).ok())
                .filter(|&id| id != caster_id);
            (
                s.party_id,
                clan_id,
                tgt,
                s.known_npcs.iter().copied().collect::<Vec<u32>>(),
                s.known_bots.iter().copied().collect::<Vec<i64>>(),
            )
        })
        .unwrap_or((None, 0, None, Vec::new(), Vec::new()));
    // Self-centered aura casts (e.g. Earthquake 347) rewrite cast.target_id to caster_id,
    // so recover session.target_id as the explicit primary target when force=true.
    let primary_target = primary_target.or_else(|| {
        if origin_id == caster_id && force {
            caster_target_id
        } else {
            None
        }
    });
    let mut ids: Vec<u32> = Vec::new();
    for (&tconn, s) in &state.sessions {
        let Some(actor) = s.actor.as_ref() else {
            continue;
        };
        let tid = actor.char_id as u32;
        if tid == caster_id {
            continue;
        }
        let Some(tsnap) = state.hot_world.get_entity(tid) else {
            continue;
        };
        if tsnap.flags & FLAG_ALIVE == 0 {
            continue;
        }
        let target_pos = (f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z));
        let force_explicit_primary = force && primary_target == Some(tid);
        if !super::pvp::is_aoe_player_target_hostile(
            world_data,
            state,
            caster_id,
            caster_conn,
            caster_party_id,
            tid,
            tconn,
            attacker_pos,
            target_pos,
            force_explicit_primary,
            now_ms,
        ) {
            continue;
        }
        if distance_2d(origin_pos.0, origin_pos.1, target_pos.0, target_pos.1) <= radius {
            ids.push(tid);
        }
    }
    if let Some(duel) = state.arena_duel.as_ref()
        && duel.entered_arena
        && super::arena::check_arena_interaction(state, caster_id, duel.opponent_id).0
        && let Some(os) = state.hot_world.get_entity(duel.opponent_id)
        && os.flags & FLAG_ALIVE != 0
        && distance_2d(origin_pos.0, origin_pos.1, f64::from(os.x), f64::from(os.y)) <= radius
    {
        ids.push(duel.opponent_id);
    }
    for nid in known_npcs {
        let Some(npc) = state.npc_world.npcs.get(&nid) else {
            continue;
        };
        if npc.dead {
            continue;
        }
        let Some(tsnap) = state.hot_world.get_entity(nid) else {
            continue;
        };
        if tsnap.flags & FLAG_ALIVE == 0 {
            continue;
        }
        let target_pos = (f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z));
        if let Some(summon) = state.npc_world.summons.get(&nid) {
            if summon.pet_dead || summon.owner_char_id == i64::from(caster_id) {
                continue;
            }
            let Ok(owner_id) = u32::try_from(summon.owner_char_id) else {
                continue;
            };
            let Some(&owner_conn) = state.char_to_conn.get(&summon.owner_char_id) else {
                continue;
            };
            let force_explicit_primary = force && primary_target == Some(nid);
            if !super::pvp::is_aoe_player_target_hostile(
                world_data,
                state,
                caster_id,
                caster_conn,
                caster_party_id,
                owner_id,
                owner_conn,
                attacker_pos,
                target_pos,
                force_explicit_primary,
                now_ms,
            ) {
                continue;
            }
            if distance_2d(origin_pos.0, origin_pos.1, target_pos.0, target_pos.1) <= radius {
                ids.push(nid);
            }
            continue;
        }
        if !super::siege::is_npc_attackable_by_clan(
            state,
            nid,
            caster_clan_id,
            npc.template.is_attackable(),
        ) {
            continue;
        }
        if !super::arena::check_arena_interaction(state, caster_id, nid).0
            || super::olympiad::check_olympiad_interaction(state, caster_id, nid)
                .is_some_and(|(can_interact, _)| !can_interact)
        {
            continue;
        }
        if distance_2d(origin_pos.0, origin_pos.1, target_pos.0, target_pos.1) <= radius {
            ids.push(nid);
        }
    }
    for bid_i64 in known_bots {
        let Ok(bid) = u32::try_from(bid_i64) else {
            continue;
        };
        if !super::bots::is_bot_id(state, bid) || !super::bots::bot_alive_for_combat(state, bid) {
            continue;
        }
        if caster_party_id.is_some_and(|pid| {
            state
                .sim
                .parties
                .members_of(pid)
                .is_some_and(|ms| ms.contains(&bid_i64))
        }) {
            continue;
        }
        let bot_clan = super::bots::bot_clan_id(&state.sim.living, bid_i64).unwrap_or(0);
        if caster_clan_id != 0 && bot_clan == caster_clan_id {
            continue;
        }
        if !super::arena::check_arena_interaction(state, caster_id, bid).0
            || super::olympiad::check_olympiad_interaction(state, caster_id, bid)
                .is_some_and(|(can_interact, _)| !can_interact)
        {
            continue;
        }
        let Some((bx, by, bz, _)) = super::bots::bot_skill_target(state, bid) else {
            continue;
        };
        if super::pvp::is_peace_zone_blocked(world_data, attacker_pos, (bx, by, bz)) {
            continue;
        }
        let is_explicit_primary = primary_target == Some(bid);
        if !(force && is_explicit_primary)
            && !super::bots::bot_relation_attackable(state, caster_clan_id, bid_i64)
        {
            continue;
        }
        if distance_2d(origin_pos.0, origin_pos.1, bx, by) <= radius {
            ids.push(bid);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Dispatches a weapon on-cast percentage HP heal SA proc (e.g. Infinity Rod/Scepter
/// `6614/6616 -> 3598-1/3596-1`), respecting alive state and `blockHp`, emitting
/// `StatusUpdate`, and refreshing player conditional stats after the HP change.
pub(super) fn apply_sa_heal_percent_proc(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    target_id: u32,
    pct: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return false;
    };
    if (tsnap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    let tconn = state.char_to_conn.get(&i64::from(target_id)).copied();
    let blocked = tconn
        .and_then(|tc| state.sessions.get(&tc))
        .map(|s| super::effects::player_impairments(s, now_ms))
        .unwrap_or_else(|| super::effects::npc_impairments(state, target_id, now_ms))
        .block_hp;
    if blocked {
        return false;
    }
    let max_hp = f64::from(tsnap.max_hp).max(1.0);
    let old_hp = f64::from(tsnap.hp);
    let heal_amt = (max_hp * (pct / 100.0)).round().max(1.0);
    let new_hp = (old_hp + heal_amt).min(max_hp);
    if new_hp <= old_hp {
        return false;
    }
    let _ = state.hot_world.set_vitals(
        target_id,
        new_hp as f32,
        tsnap.max_hp,
        tsnap.mp,
        tsnap.max_mp,
        tsnap.cp,
        tsnap.max_cp,
    );
    let su = encode_status_update(
        target_id as i32,
        &[9, 10],
        &[new_hp.round(), max_hp.round()],
    );
    if let Some(tc) = tconn {
        queue_send(&mut state.sessions, tc, &su, outbound);
        let _ = super::items::refresh_player_conditional_stats_after_hp_change(
            world_data,
            store,
            state,
            tc,
            super::items::HpRefreshChange {
                old_hp,
                new_hp,
                send_status_update: false,
            },
            outbound,
        );
    }
    true
}

/// Dispatches a weapon on-crit cancel SA proc (e.g. Infinity Spear 6621 -> 3592-1)
/// through the shared `apply_skill_dispel` runtime handler.
pub(super) fn apply_sa_cancel_proc(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    let cast = PlayerActiveCast {
        skill_id,
        skill_level,
        target_id,
        magic_skill: false,
        uses_magic_formula: false,
        trait_kind: DamageTrait::None,
        mp_cost: 0.0,
        hp_cost: 0.0,
        power: 0.0,
        base_crit_rate: 0.0,
        magic_level: 80.0,
        level_depend: 0.0,
        rolls_magic_level: false,
        is_enemy_target: true,
        is_damage_skill: false,
        is_effect_skill: false,
        is_spoil: false,
        is_sweep: false,
        is_sow: false,
        is_harvest: false,
        spoil_on_hit: false,
        is_drain_skill: false,
        is_cleanse_skill: false,
        is_create_item_skill: false,
        unlock_door_chance: 0.0,
        landing_kind: CastLandingKind::Cancel,
        area_radius: 0.0,
        is_aura: false,
        force: false,
        target_is_party: false,
        target_is_ally: false,
        cp_damage_percent: 0.0,
        mana_heal_percent: 0.0,
        recall_where: RecallWhere::Town,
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
        land_at_ms: now_ms,
        cool_end_ms: now_ms,
        landed: true,
        is_item_skill: true,
        weapon_self_id: 0,
    };
    apply_skill_dispel(world_data, store, state, caster_id, &cast, now_ms, outbound)
}

/// Dispel runtime handler wired to `l2_skills_core::lifecycle` cancel/bane/negate selectors.
/// Supports C4 skill reflection redirection, real `magic_level` lookup, land-rate roll,
/// `negate_stats` dispatch for `skill_type = "cancel"` skills (342/4094), and NPC viewer refresh.
/// Targeting and cast attributes shared by human and bot dispels.
/// The effect runtime does not need a player connection to release one.
pub(super) struct Dispel {
    pub magic_level: f64,
    pub skill_id: u32,
    pub skill_level: i32,
    pub target_id: u32,
    pub force: bool,
    pub area_radius: f64,
    pub landing_kind: CastLandingKind,
    pub is_enemy_target: bool,
    pub is_seed_skill: bool,
    pub magic_skill: bool,
}

fn apply_skill_dispel(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    dispel(
        world_data,
        store,
        state,
        caster_id,
        Dispel {
            skill_id: cast.skill_id,
            skill_level: cast.skill_level,
            target_id: cast.target_id,
            force: cast.force,
            area_radius: cast.area_radius,
            landing_kind: cast.landing_kind,
            is_enemy_target: cast.is_enemy_target,
            is_seed_skill: cast.is_seed_skill,
            magic_level: cast.magic_level,
            magic_skill: cast.magic_skill,
        },
        now_ms,
        outbound,
    )
}

/// Dispel runtime handler wired to `l2_skills_core::lifecycle` cancel/bane/negate selectors.
/// Supports C4 skill reflection redirection, real `magic_level` lookup, land-rate roll,
/// `negate_stats` dispatch for `skill_type = "cancel"` skills (342/4094), and NPC viewer refresh.
pub(super) fn dispel(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    cast: Dispel,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    let Some(def) = world_data.skill_def(cast.skill_id) else {
        return 0;
    };
    let Some(level_def) = def.resolve_level_def(cast.skill_level) else {
        return 0;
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
    let is_aura_dispel = is_hostile_aura_skill(&semantic);
    let target_ids: Vec<u32> = if is_aura_dispel {
            let radius = if cast.area_radius > 0.0 {
                cast.area_radius
            } else {
                300.0
            };
            collect_hostile_aoe_targets(
                world_data,
                state,
                caster_id,
                caster_id,
                radius,
                cast.force,
                (cast.target_id != caster_id).then_some(cast.target_id),
                now_ms,
            )
        } else {
            vec![cast.target_id]
        };
    if target_ids.is_empty() {
        return 0;
    }
    let has_negate_stats = semantic.negate_stats.is_some_and(|s| !s.is_empty());
    let is_dispel_all = semantic.dispel_all;
    let is_pure_cancel = !is_dispel_all
        && cast.landing_kind != CastLandingKind::Bane
        && cast.landing_kind != CastLandingKind::Negate
        && !has_negate_stats;
    let caster_ml = level_def
        .magic_level
        .map(i64::from)
        .or_else(|| semantic.magic_level.map(|v| v.round() as i64))
        .or_else(|| (cast.magic_level > 0.0).then(|| cast.magic_level.round() as i64));
    let caster_conn = state.char_to_conn.get(&i64::from(caster_id)).copied();
    let mut total_removed = 0usize;
    for raw_target_id in target_ids {
        if is_aura_dispel
            && cast.is_enemy_target
            && !cast.is_seed_skill
            && raw_target_id != caster_id
            && let Some(conn_id) = caster_conn
        {
            let playable_tid = state
                .npc_world
                .summons
                .get(&raw_target_id)
                .and_then(|s| u32::try_from(s.owner_char_id).ok())
                .unwrap_or(raw_target_id);
            super::pvp::mark_attack_on_playable(
                world_data,
                store,
                state,
                conn_id,
                caster_id,
                playable_tid,
                now_ms,
                outbound,
            );
        }
        let landed = match semantic.base_land_rate {
            Some(rate) if !rate.is_finite() || rate <= 0.0 => false,
            Some(_) if (is_pure_cancel || is_dispel_all) && caster_ml.is_some() => true,
            Some(rate) if rate < 100.0 => state.npc_world.rng.next_f64() * 100.0 < rate,
            _ => true,
        };
        if !landed {
            continue;
        }
        // Roll skill reflection after land check succeeds so resisted dispels never reflect.
        let reflected_to_caster = if cast.is_enemy_target && raw_target_id != caster_id {
            let bucket = skill_reflect_bucket(cast.skill_id, cast.magic_skill);
            let refl = target_reflect_skill_chance_for_bucket(state, raw_target_id, bucket, now_ms);
            if refl > 0.0 {
                let roll = state.npc_world.rng.next_f64() * 100.0;
                let (rp, rm, ro) = match bucket {
                    0 => (refl, 0.0, 0.0),
                    1 => (0.0, refl, 0.0),
                    _ => (0.0, 0.0, refl),
                };
                c4_skill_reflect_applies_bucket(true, bucket, rp, rm, ro, roll)
            } else {
                false
            }
        } else {
            false
        };
        let effect_target_id = if reflected_to_caster {
            caster_id
        } else {
            raw_target_id
        };
        let target_conn_opt = state.char_to_conn.get(&i64::from(effect_target_id)).copied();
        #[cfg(feature = "bots")]
        let bot_view = target_conn_opt.is_none().then(||
            super::bots::aid::hostile::dispel_view(&state.sim.living, effect_target_id)
        ).flatten();
        #[cfg(not(feature = "bots"))]
        let bot_view: Option<(&[super::effects::ActiveEffect], f64, f64, f64)> = None;
        // Bot effects are on the persisted simulation clock. Player and
        // NPC effects are on the live combat clock.
        let effect_now = if bot_view.is_some() { state.epoch_now_ms().max(0) as u64 } else { now_ms };
        let removed_keys = {
            let effs: &[super::effects::ActiveEffect] = if let Some(tconn) = target_conn_opt {
                match state.sessions.get(&tconn) {
                    Some(s) => &s.effects,
                    None => continue,
                }
            } else if let Some((effects, ..)) = bot_view {
                effects
            } else {
                match state.npc_world.npc_effects.get(&effect_target_id) {
                    Some(v) => v.as_slice(),
                    None => continue,
                }
            };
            let active_effs: Vec<&super::effects::ActiveEffect> = effs
                .iter()
                .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > effect_now))
                .collect();
            let entries: Vec<CleanEffectEntry<'_>> = active_effs
                .iter()
                .map(|e| {
                    let real_ml = world_data
                        .skill_def(e.id)
                        .and_then(|d| {
                            let lv = d.resolve_level_def(e.level)?;
                            lv.magic_level.map(f64::from).or_else(|| {
                                resolve_rule(
                                    e.id as i32,
                                    lv.level,
                                    &d.name,
                                    lv.power,
                                    f64::from(d.buff),
                                    d.spell,
                                    f64::from(d.distance),
                                )
                                .magic_level
                            })
                        })
                        .map(|ml| ml.round() as i64)
                        .unwrap_or_else(|| i64::from(e.level) * 10);
                    CleanEffectEntry {
                        key: &e.key,
                        category: &e.category,
                        stack_family: e.stack_family.as_deref(),
                        kind_type: if e.kind == l2_hot_combat_core::EffectKind::Debuff {
                            "debuff"
                        } else {
                            "buff"
                        },
                        level: super::effects::effect_slot_level(world_data, e),
                        magic_level: real_ml,
                        dispellable: e.dispellable && !e.toggle,
                        debuff: e.kind == l2_hot_combat_core::EffectKind::Debuff,
                    }
                })
                .collect();
            if is_dispel_all {
                let cml = caster_ml.unwrap_or(0);
                let max_c = semantic.max_cancelled.unwrap_or(0.0).max(0.0) as usize;
                let eff_mods = if let Some(tconn) = target_conn_opt {
                    state
                        .sessions
                        .get(&tconn)
                        .map(|s| {
                            let mut m = super::effects::compute_modifiers(&s.effects, now_ms);
                            if let Some(a) = s.actor.as_ref() {
                                m.cancel_vuln_mul = a.combat.cancel_vuln_mul.max(0.0);
                                m.cancel_debuff_vuln_mul = a.combat.cancel_debuff_vuln_mul.max(0.0);
                            }
                            m
                        })
                        .unwrap_or_default()
                } else {
                    super::effects::compute_modifiers(effs, now_ms)
                };
                let mut keys: Vec<String> = Vec::new();
                for entry in &entries {
                    if !entry.dispellable || entry.magic_level < 0 {
                        continue;
                    }
                    let kind = if entry.debuff {
                        l2_hot_combat_core::EffectKind::Debuff
                    } else {
                        l2_hot_combat_core::EffectKind::Buff
                    };
                    let cat_vuln = eff_mods.dispel_vuln_for_kind(kind);
                    let chance =
                        (c4_dispel_all_chance(cml, entry.magic_level) * cat_vuln).clamp(0.0, 100.0);
                    if chance > 0.0 && state.npc_world.rng.next_f64() * 100.0 < chance {
                        keys.push(entry.key.to_string());
                        if max_c > 0 && keys.len() >= max_c {
                            break;
                        }
                    }
                }
                keys
            } else if cast.landing_kind == CastLandingKind::Bane {
                let mut keys: Vec<String> = Vec::new();
                for fam in semantic.bane_stack_families.unwrap_or(&[]) {
                    let roll = state.npc_world.rng.next_f64();
                    let sel = select_bane_effects(&entries, fam, i64::from(level_def.level), roll);
                    for k in sel.removed {
                        if !keys.iter().any(|existing| existing == k) {
                            keys.push(k.to_string());
                        }
                    }
                }
                keys
            } else if cast.landing_kind == CastLandingKind::Negate || has_negate_stats {
                let stats: &[&str] = semantic.negate_stats.unwrap_or(&[]);
                let sel = select_negate_effects(
                    &entries,
                    stats,
                    semantic.negate_power.unwrap_or(0.0).max(0.0) as i64,
                    landed,
                );
                sel.removed.into_iter().map(str::to_string).collect()
            } else {
                let max_c = semantic.max_cancelled.unwrap_or(0.0).max(0.0) as usize;
                let base_prob = semantic.base_land_rate.unwrap_or(0.0);
                let rem_secs: Vec<f64> = active_effs
                    .iter()
                    .map(|e| {
                        e.expires_at_ms
                            .map(|exp| exp.saturating_sub(effect_now) as f64 / 1000.0)
                            .unwrap_or(0.0)
                    })
                    .collect();
                let eff_mods = if let Some(tconn) = target_conn_opt {
                    state
                        .sessions
                        .get(&tconn)
                        .map(|s| {
                            let mut m = super::effects::compute_modifiers(&s.effects, now_ms);
                            if let Some(a) = s.actor.as_ref() {
                                m.cancel_vuln_mul = a.combat.cancel_vuln_mul.max(0.0);
                                m.cancel_debuff_vuln_mul = a.combat.cancel_debuff_vuln_mul.max(0.0);
                            }
                            m
                        })
                        .unwrap_or_default()
        } else if let Some((_, cancel, ..)) = bot_view {
            let mut mods = super::effects::compute_modifiers(effs, now_ms);
            mods.cancel_vuln_mul = cancel.max(0.);
            mods
                } else {
                    super::effects::compute_modifiers(effs, now_ms)
                };
                let cancel_vuln = eff_mods.dispel_vuln_for_kind(l2_hot_combat_core::EffectKind::Buff);
                if let Some(cml) = caster_ml.filter(|_| base_prob.is_finite() && base_prob > 0.0) {
                    let mut keys: Vec<String> = Vec::new();
                    for (entry, &rem_sec) in entries.iter().zip(rem_secs.iter()) {
                        if entry.debuff || !entry.dispellable || entry.magic_level < 0 {
                            continue;
                        }
                        let kind = if entry.debuff {
                            l2_hot_combat_core::EffectKind::Debuff
                        } else {
                            l2_hot_combat_core::EffectKind::Buff
                        };
                        let cat_vuln = eff_mods.dispel_vuln_for_kind(kind);
                        let chance = (c4_dispel_effect_chance(
                            cml,
                            entry.magic_level,
                            base_prob,
                            rem_sec,
                        ) * cat_vuln)
                            .clamp(0.0, 100.0);
                        if chance > 0.0 && state.npc_world.rng.next_f64() * 100.0 < chance {
                            keys.push(entry.key.to_string());
                            if max_c > 0 && keys.len() >= max_c {
                                break;
                            }
                        }
                    }
                    keys
                } else {
                    let rolls: Vec<f64> = (0..entries.len())
                        .map(|_| state.npc_world.rng.next_f64())
                        .collect();
                    let sel = select_cancel_effects_with_vuln(
                        &entries,
                        max_c,
                        &rolls,
                        landed,
                        base_prob,
                        cancel_vuln,
                    );
                    sel.removed.into_iter().map(str::to_string).collect()
                }
            }
        };
        if removed_keys.is_empty() {
            continue;
        }
        #[cfg(feature = "bots")]
        if bot_view.is_some() {
            total_removed += super::bots::aid::hostile::dispel(
                world_data, state, caster_id, effect_target_id, &removed_keys, outbound,
            );
            continue;
        }
        if let Some(tconn) = target_conn_opt {
            let removed = state
                .sessions
                .get_mut(&tconn)
                .map(|s| {
                    let before = s.effects.len();
                    s.effects
                        .retain(|e| !removed_keys.iter().any(|k| k == &e.key));
                    let count = before - s.effects.len();
                    if count > 0 {
                        s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
                        super::effects::sync_elemental_seeds_with_effects(
                            &mut s.elemental_seeds,
                            &s.effects,
                            now_ms,
                        );
                    }
                    count
                })
                .unwrap_or(0);
            if removed > 0 {
                super::effects::refresh_player_after_effect_change(
                    world_data, store, state, tconn, now_ms, true, outbound,
                );
                total_removed += removed;
            }
        } else {
            let mut removed = 0usize;
            let mut next_ms = None;
            let mut became_empty = false;
            if let Some(effs) = state.npc_world.npc_effects.get_mut(&effect_target_id) {
                let before = effs.len();
                effs.retain(|e| !removed_keys.iter().any(|k| k == &e.key));
                removed = before - effs.len();
                if removed > 0 {
                    next_ms = super::effects::next_expiry_ms(effs);
                    became_empty = effs.is_empty();
                }
            }
            if removed > 0 {
                if became_empty {
                    state.npc_world.npc_effects.remove(&effect_target_id);
                }
                state
                    .npc_world
                    .schedule_effect_expiry(effect_target_id, next_ms);
                let show = state.npc_world.show_monster_level;
                if let (Some(npc), Some(snap)) = (
                    state.npc_world.npcs.get(&effect_target_id),
                    state.hot_world.get_entity(effect_target_id),
                ) {
                    let effs = state
                        .npc_world
                        .npc_effects
                        .get(&effect_target_id)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let npc_pkt =
                        build_npc_info_packet_with_effects(npc, &snap, show, effs, now_ms);
                    broadcast_to_npc_viewers(state, effect_target_id, None, &npc_pkt, outbound);
                }
                total_removed += removed;
            }
        }
    }
    total_removed
}

/// Instills an elemental seed (1285 Fire, 1286 Water, 1287 Wind) on a live
/// player target (or back onto the caster when aimed at an NPC), refreshing all
/// active seeds' expiry to `now_ms + duration_ms` (cap 3) and emitting the
/// short buff icon.
#[allow(clippy::too_many_arguments)]
fn apply_elemental_seed(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    raw_target_id: u32,
    skill_id: u32,
    skill_level: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = world_data.skill_def(skill_id) else {
        return;
    };
    let Some(level_def) = def.resolve_level_def(skill_level) else {
        return;
    };
    let semantic = resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    let recipient_id = if state.char_to_conn.contains_key(&i64::from(raw_target_id)) {
        raw_target_id
    } else {
        caster_id
    };
    let Some(&rconn) = state.char_to_conn.get(&i64::from(recipient_id)) else {
        return;
    };
    let duration_ms = semantic
        .seed_duration_ms
        .unwrap_or(5000.0)
        .round()
        .max(1000.0) as u64;
    let expires_at = now_ms.saturating_add(duration_ms);
    let elem = semantic.trait_name.to_ascii_lowercase();
    let mut visual_changed = false;
    const MAX_ELEMENTAL_SEEDS: usize = 8;
    if let Some(s) = state.sessions.get_mut(&rconn) {
        s.elemental_seeds.retain(|(_, exp)| *exp > now_ms);
        for (_, exp) in &mut s.elemental_seeds {
            *exp = expires_at;
        }
        if s.elemental_seeds.len() >= MAX_ELEMENTAL_SEEDS {
            s.elemental_seeds.remove(0);
        }
        s.elemental_seeds.push((elem, expires_at));
        for e in &mut s.effects {
            if super::effects::seed_element_for_skill(e.id).is_some()
                && e.expires_at_ms.is_none_or(|ee| ee > now_ms)
            {
                e.expires_at_ms = Some(expires_at);
                visual_changed = true;
            }
        }
        if super::effects::remove_consumed_seed_effects(&mut s.effects, &s.elemental_seeds, now_ms) {
            visual_changed = true;
        }
        s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
    }
    let mut visual_sem = semantic;
    visual_sem.effect_type = Some("buff".to_string());
    let applied = if let Some(mut eff) = super::effects::build_effect_from_semantic(
        skill_id,
        level_def.level,
        &def.name,
        duration_ms,
        &visual_sem,
        now_ms,
    ) {
        eff.source_id = caster_id;
        let mut next_seq = state.npc_world.next_effect_seq;
        let res = state
            .sessions
            .get_mut(&rconn)
            .and_then(|s| super::effects::apply_to_store(&mut s.effects, &mut next_seq, eff, now_ms));
        state.npc_world.next_effect_seq = next_seq;
        res.is_some()
    } else {
        false
    };
    if applied || visual_changed {
        if let Some(s) = state.sessions.get_mut(&rconn) {
            s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
        }
        super::effects::refresh_player_after_effect_change(
            world_data, store, state, rconn, now_ms, false, outbound,
        );
    }
}

/// Applies Bluff (`turnBack` turning the target's back to the caster, or flipping
/// 180° when reflected onto self) and/or target clearing (`removeTarget` for
/// Shield Slam 353, Earthquake 347, Bluff 358).
fn apply_target_disruptions(
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    remove_target: bool,
    turn_back: bool,
    allow_self: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if target_id == caster_id && !allow_self {
        return;
    }
    let caster_info = state
        .char_to_conn
        .get(&i64::from(caster_id))
        .and_then(|cid| state.sessions.get(cid))
        .and_then(|s| s.actor.as_ref().map(|a| a.head))
        .and_then(|head| {
            state
                .hot_world
                .get_entity(caster_id)
                .map(|snap| (f64::from(snap.x), f64::from(snap.y), head))
        });
    if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        if let Some(tsnap) = state.hot_world.get_entity(target_id) {
            if (tsnap.flags & FLAG_ALIVE) == 0 {
                return;
            }
            if remove_target {
                let mut cleared = false;
                if let Some(s) = state.sessions.get_mut(&tconn) {
                    if s.target_id.is_some() {
                        s.target_id = None;
                        cleared = true;
                    }
                    s.combat.auto_target_id = None;
                    s.combat.repeat_target_id = None;
                    s.player_approach = None;
                    s.skill_approach = None;
                }
                if cleared {
                    let pkt = l2_c4_protocol::game_responses::encode_dest_deselected(
                        target_id as i32,
                        f64_to_i32(f64::from(tsnap.x)),
                        f64_to_i32(f64::from(tsnap.y)),
                        f64_to_i32(f64::from(tsnap.z)),
                    );
                    queue_send(&mut state.sessions, tconn, &pkt, outbound);
                }
            }
            if turn_back {
                let heads = state
                    .sessions
                    .get_mut(&tconn)
                    .and_then(|s| s.actor.as_mut())
                    .map(|a| {
                        let old_head = a.head;
                        let new_head = if target_id == caster_id {
                            (old_head + 32_768) & 0xffff
                        } else if let Some((cx, cy, ch)) = caster_info {
                            compute_l2_heading(f64::from(tsnap.x) - cx, f64::from(tsnap.y) - cy, ch)
                        } else {
                            (old_head + 32_768) & 0xffff
                        };
                        a.head = new_head;
                        (old_head, new_head)
                    });
                if let Some((old_head, new_head)) = heads {
                    let begin_rot = l2_c4_protocol::game_responses::encode_begin_rotation(
                        target_id as i32,
                        old_head,
                        1,
                        65535,
                    );
                    let stop_rot = l2_c4_protocol::game_responses::encode_stop_rotation(
                        target_id as i32,
                        new_head,
                        65535,
                    );
                    broadcast_to_player_and_viewers(state, tconn, &begin_rot, outbound);
                    broadcast_to_player_and_viewers(state, tconn, &stop_rot, outbound);
                }
            }
        }
        return;
    }
    let npc_pos = state
        .hot_world
        .get_entity(target_id)
        .map(|snap| (f64::from(snap.x), f64::from(snap.y)));
    if let Some(npc) = state.npc_world.npcs.get_mut(&target_id) {
        if npc.dead {
            return;
        }
        if remove_target && npc.combat.is_some() {
            npc.combat = None;
        }
        if turn_back {
            let old_head = npc.head;
            let new_head = if let (Some((cx, cy, ch)), Some((tx, ty))) = (caster_info, npc_pos) {
                compute_l2_heading(tx - cx, ty - cy, ch)
            } else {
                (old_head + 32_768) & 0xffff
            };
            npc.head = new_head;
            let begin_rot = l2_c4_protocol::game_responses::encode_begin_rotation(
                target_id as i32,
                old_head,
                1,
                65535,
            );
            let stop_rot = l2_c4_protocol::game_responses::encode_stop_rotation(
                target_id as i32,
                new_head,
                65535,
            );
            broadcast_to_npc_viewers(state, target_id, None, &begin_rot, outbound);
            broadcast_to_npc_viewers(state, target_id, None, &stop_rot, outbound);
            let show = state.npc_world.show_monster_level;
            if let (Some(npc), Some(snap)) = (
                state.npc_world.npcs.get(&target_id),
                state.hot_world.get_entity(target_id),
            ) {
                let effs = state
                    .npc_world
                    .npc_effects
                    .get(&target_id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let npc_pkt = build_npc_info_packet_with_effects(npc, &snap, show, effs, now_ms);
                broadcast_to_npc_viewers(state, target_id, None, &npc_pkt, outbound);
            }
        }
    }
}

/// Safely converts a finite non-negative float to a rounded non-negative `i64`.
#[inline]
fn round_nonneg_f64_to_i64(value: f64) -> i64 {
    const MAX_EXACT_I64_F64: f64 = f64::from_bits(0x43e0_0000_0000_0000); // exact 2^63
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    let rounded = value.round();
    if rounded >= MAX_EXACT_I64_F64 {
        return i64::MAX;
    }
    #[allow(clippy::cast_possible_truncation)]
    {
        rounded as i64
    }
}

/// Applies C4 hate generation (`aggroDamage`/`aggroHate`), partial hate reduction
/// (`aggroReduce`, e.g. Charm 15), caster-entry removal (`aggroReduceChar`, e.g.
/// Trick 11 / Bluff 358 / Forget 1156), or full hate clear (`aggroRemove`, e.g.
/// Veil 106 / Repose 1034 / Requiem 1049 / Peace 1075 / Serenade of Eva 1273).
#[allow(clippy::too_many_arguments)]
fn apply_skill_aggro(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> (bool, bool) {
    let resolved = world_data.skill_def(cast.skill_id).and_then(|def| {
        let lv = def.resolve_level_def(cast.skill_level)?;
        let ench_scale = l2_skills_core::skill_enchant::enchant_scaling(cast.skill_level);
        let mut sem = resolve_rule(
            i32::try_from(cast.skill_id).ok()?,
            lv.level,
            &def.name,
            lv.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        if ench_scale.land_rate_add_pct > 0.0
            && let Some(rate) = sem.base_land_rate
        {
            sem.base_land_rate = Some((rate + ench_scale.land_rate_add_pct).min(100.0));
        }
        Some((sem, lv.magic_level))
    });
    let (semantic_opt, level_magic_level) = match resolved {
        Some((sem, ml)) => (Some(sem), ml),
        None => (None, None),
    };
    let is_aura = semantic_opt.as_ref().is_some_and(is_hostile_aura_skill);
    let target_ids: Vec<u32> = if is_aura {
        let radius = semantic_opt
            .as_ref()
            .map(|s| if s.radius > 0.0 { s.radius } else { cast.area_radius })
            .unwrap_or(cast.area_radius);
        let radius = if radius > 0.0 { radius } else { 300.0 };
        collect_hostile_aoe_targets(
            world_data,
            state,
            player_id,
            player_id,
            radius,
            cast.force,
            (cast.target_id != player_id).then_some(cast.target_id),
            now_ms,
        )
    } else {
        vec![cast.target_id]
    };
    let power_i64 = round_nonneg_f64_to_i64(cast.power);
    let show_monster_level = state.npc_world.show_monster_level;
    let mut any_effect_landed = false;
    let mut any_reflected = false;

    for tid in target_ids {
        if !super::siege::is_npc_attackable_by_actor(state, tid, player_id, true) {
            continue;
        }
        let npc_level_opt = state
            .npc_world
            .npcs
            .get(&tid)
            .filter(|n| !n.dead && n.template.is_attackable())
            .map(|n| i64::from(n.template.level.max(1)));
        match cast.landing_kind {
            CastLandingKind::AggroHate => {
                let is_debuff = semantic_opt
                    .as_ref()
                    .is_some_and(|s| s.effect_type.as_deref() == Some("debuff"));
                if is_debuff {
                    if let Some(sem) = semantic_opt.as_ref() {
                        if !super::effects::roll_effect_land(
                            world_data,
                            state,
                            player_id,
                            tid,
                            cast.skill_id as i32,
                            cast.skill_level,
                            cast.magic_skill,
                            sem,
                            level_magic_level,
                            false,
                            now_ms,
                            outbound,
                        ) {
                            continue;
                        }
                        if npc_level_opt.is_some() && power_i64 > 0 {
                            let _ = state
                                .npc_world
                                .record_npc_hate(tid, player_id, power_i64 as f64);
                            super::combat::enter_npc_combat_skip_aggro(
                                state, tid, player_id, now_ms, outbound,
                            );
                            super::combat::retarget_npc_after_aggro_change(
                                state, tid, now_ms, outbound,
                            );
                        }
                        apply_target_me_player_retarget(
                            world_data,
                            state,
                            player_id,
                            tid,
                            cast.skill_id,
                            cast.is_enemy_target,
                            outbound,
                        );
                        if sem.effect.is_some() {
                            let _ = super::effects::apply_landed_skill_effect_to_target(
                                world_data,
                                store,
                                state,
                                player_id,
                                tid,
                                cast.skill_id,
                                cast.skill_level,
                                now_ms,
                                show_monster_level,
                                outbound,
                            );
                        }
                    }
                    continue;
                }
                apply_target_me_player_retarget(
                    world_data,
                    state,
                    player_id,
                    tid,
                    cast.skill_id,
                    cast.is_enemy_target,
                    outbound,
                );
                let Some(npc_level) = npc_level_opt else {
                    continue;
                };
                let hate = aggro_hate_for_skill(power_i64, npc_level);
                if hate > 0 {
                    let _ = state
                        .npc_world
                        .record_npc_hate(tid, player_id, hate as f64);
                    super::combat::enter_npc_combat_skip_aggro(
                        state, tid, player_id, now_ms, outbound,
                    );
                    super::combat::retarget_npc_after_aggro_change(
                        state, tid, now_ms, outbound,
                    );
                }
            }
            CastLandingKind::AggroReduce => {
                if npc_level_opt.is_none() {
                    if semantic_opt.as_ref().is_some_and(|s| s.mob_only) {
                        if let Some(&conn_id) = state.char_to_conn.get(&i64::from(player_id)) {
                            let pkt = encode_console_text(CONSOLE_INCORRECT_TARGET, &[]);
                            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                        }
                    }
                    continue;
                }
                let cur_hate = state.npc_world.get_npc_hate(tid, player_id);
                let cur_i64 = round_nonneg_f64_to_i64(cur_hate);
                let next_i64 = aggro_reduce_amount(cur_i64, power_i64);
                let drop_delta = if next_i64 <= 0 {
                    cur_hate
                } else {
                    power_i64 as f64
                };
                let _ = state.npc_world.reduce_npc_hate(tid, player_id, drop_delta);
                super::combat::retarget_npc_after_aggro_change(state, tid, now_ms, outbound);
            }
            CastLandingKind::AggroReduceChar => {
                let has_effect = semantic_opt.as_ref().is_some_and(|s| s.effect.is_some());
                if npc_level_opt.is_none() && !has_effect {
                    continue;
                }
                let is_offensive_debuff = semantic_opt
                    .as_ref()
                    .is_some_and(|s| s.effect_type.as_deref() == Some("debuff"));
                // Roll debuff land check against target FIRST, then roll reflect so resisted
                // debuffs never reflect back onto the caster.
                if let Some(sem) = semantic_opt.as_ref() {
                    if !super::effects::roll_effect_land(
                        world_data,
                        state,
                        player_id,
                        tid,
                        cast.skill_id as i32,
                        cast.skill_level,
                        cast.magic_skill,
                        sem,
                        level_magic_level,
                        false,
                        now_ms,
                        outbound,
                    ) {
                        continue;
                    }
                }
                let mut target_reflected = false;
                if cast.is_enemy_target && tid != player_id && is_offensive_debuff {
                    let bucket = skill_reflect_bucket(cast.skill_id, cast.magic_skill);
                    let refl = target_reflect_skill_chance_for_bucket(state, tid, bucket, now_ms);
                    if refl > 0.0 {
                        let roll = state.npc_world.rng.next_f64() * 100.0;
                        let (rp, rm, ro) = match bucket {
                            0 => (refl, 0.0, 0.0),
                            1 => (0.0, refl, 0.0),
                            _ => (0.0, 0.0, refl),
                        };
                        if c4_skill_reflect_applies_bucket(true, bucket, rp, rm, ro, roll) {
                            target_reflected = true;
                        }
                    }
                }
                let effect_tid = if target_reflected { player_id } else { tid };
                any_effect_landed = true;
                if !is_aura && target_reflected {
                    any_reflected = true;
                }
                if !target_reflected && npc_level_opt.is_some() {
                    let _ = state.npc_world.remove_npc_hate_target(tid, player_id);
                    super::combat::retarget_npc_after_aggro_change(state, tid, now_ms, outbound);
                }
                if has_effect {
                    let _ = super::effects::apply_landed_skill_effect_to_target(
                        world_data,
                        store,
                        state,
                        player_id,
                        effect_tid,
                        cast.skill_id,
                        cast.skill_level,
                        now_ms,
                        show_monster_level,
                        outbound,
                    );
                }
            }
            CastLandingKind::AggroRemove => {
                if npc_level_opt.is_none() {
                    continue;
                }
                if let Some(sem) = semantic_opt.as_ref() {
                    if !super::effects::roll_effect_land(
                        world_data,
                        state,
                        player_id,
                        tid,
                        cast.skill_id as i32,
                        cast.skill_level,
                        cast.magic_skill,
                        sem,
                        level_magic_level,
                        false,
                        now_ms,
                        outbound,
                    ) {
                        continue;
                    }
                }
                state.npc_world.npc_hate.remove(&tid);
                if state
                    .npc_world
                    .npcs
                    .get(&tid)
                    .is_some_and(|n| n.combat.is_some())
                {
                    super::combat::end_npc_fight(state, tid, outbound);
                }
            }
            _ => {}
        }
    }
    (any_effect_landed, any_reflected)
}

struct CombatColdRng<'a>(&'a mut l2_hot_combat_core::CombatRng);

impl l2_cold_world_core::rng::ColdRng for CombatColdRng<'_> {
    #[inline]
    fn next_f64(&mut self) -> f64 {
        self.0.next_f64()
    }
}

/// Returns `true` if a damaging hit reduced either target HP (`applied_hp > 0`
/// or lower snapshot HP) or target CP (e.g. 100% CP absorb in PvP), and
/// `false` for blocked or zero-damage hits.
pub(super) fn damage_hit_landed(
    state: &WorldState,
    target_id: u32,
    before: Option<(f32, f32)>,
    applied_hp: i32,
) -> bool {
    if applied_hp > 0 {
        return true;
    }
    let after = state.hot_world.get_entity(target_id).map(|e| (e.hp, e.cp));
    matches!((before, after), (Some((bhp, bcp)), Some((ahp, acp))) if ahp < bhp || acp < bcp)
}

/// Applies C4 lethal / half-kill (`skill.lethal_strike` / `hit.lethal_strike`)
/// after a normal damaging skill/blow hit leaves the target alive.
pub(super) fn try_apply_lethal_strike(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    player_id: u32,
    cast: &PlayerActiveCast,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<l2_cold_world_core::hit_rules::LethalStrikeOutcome> {
    let lethal = cast.lethal?;
    let attacker_conn = *state.char_to_conn.get(&i64::from(player_id))?;
    let attacker_level = state
        .sessions
        .get(&attacker_conn)
        .and_then(|s| s.actor.as_ref().map(|a| f64::from(a.level.max(1))))?;
    apply_lethal(world_data, store, state, player_id, attacker_level, cast.target_id,
                 cast.magic_level, lethal, outbound)
}

/// Roll only after checking immunity and dealing normal damage. A half-kill
/// is a cap. It cannot heal an injured opponent or replenish spent CP.
#[allow(clippy::too_many_arguments)]
pub(super) fn roll_lethal<R: l2_cold_world_core::rng::ColdRng>(
    lethal: l2_skills_core::skill_rules::LethalDef,
    magic_level: f64,
    attacker_level: f64,
    target_level: f64,
    hp: f64,
    max_hp: f64,
    cp: f64,
    rng: &mut R,
) -> Option<l2_cold_world_core::hit_rules::LethalStrikeOutcome> {
    use l2_skills_core::skill_rules::LethalDef;
    let (source_formula, kill_chance, half_kill_chance) = match lethal {
        LethalDef::Disabled => return None,
        LethalDef::SourceFormula => (true, 0.0, 0.0),
        LethalDef::KillChance(chance) => (false, chance, 0.0),
        LethalDef::HalfKillChance(chance) => (false, 0.0, chance),
    };
    let mut outcome = l2_cold_world_core::hit_rules::lethal_strike_with_cp(
        source_formula, magic_level, kill_chance, half_kill_chance, attacker_level,
        target_level, hp, max_hp, cp, false, rng,
    )?;
    outcome.hp_after = outcome.hp_after.min(hp).max(1.);
    outcome.cp_after = outcome.cp_after.min(cp).max(0.);
    Some(outcome)
}

/// Apply a confirmed skill hit to the surviving target. A bot supplies its
/// authoritative level directly because it owns no player connection.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_lethal(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    player_id: u32,
    attacker_level: f64,
    target_id: u32,
    magic_level: f64,
    lethal: l2_skills_core::skill_rules::LethalDef,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<l2_cold_world_core::hit_rules::LethalStrikeOutcome> {
    let tsnap = state.hot_world.get_entity(target_id)?;
    if (tsnap.flags & FLAG_ALIVE) == 0 || tsnap.hp <= 1.0 {
        return None;
    }
    let now_ms = state.wall_clock.now_ms();
    if player_id != target_id
        && (!super::arena::check_arena_interaction(state, player_id, target_id).0
            || super::olympiad::check_olympiad_interaction(state, player_id, target_id)
                .is_some_and(|(can_interact, _)| !can_interact))
    {
        return None;
    }
    let target_blocked = if let Some(npc_id) = state.npc_world.npcs.contains_key(&target_id).then_some(target_id) {
        let imp = super::effects::npc_impairments(state, npc_id, now_ms);
        !l2_hot_combat_core::can_take_damage(&imp) || !l2_hot_combat_core::can_change_hp(&imp)
    } else if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        state.sessions.get(&tconn).is_some_and(|s| {
            let imp = super::effects::player_impairments(s, now_ms);
            !l2_hot_combat_core::can_take_damage(&imp) || !l2_hot_combat_core::can_change_hp(&imp)
        })
    } else {
        false
    };
    if target_blocked {
        return None;
    }

    enum TargetKind {
        Npc,
        Player { conn_id: u64, char_id: i64 },
        Bot { idx: usize, bot_i64: i64 },
    }
    let (kind, target_level, target_cp, guarded) =
        if let Some(npc) = state.npc_world.npcs.get(&target_id) {
            if npc.dead {
                return None;
            }
            let guarded = (tsnap.flags & l2_hot_world_core::FLAG_RAID_BOSS) != 0
                || npc.template.raid_boss
                || !npc.template.is_killable();
            (
                TargetKind::Npc,
                f64::from(npc.template.level.max(1)),
                0.0,
                guarded,
            )
        } else if let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) {
            let actor = state
                .sessions
                .get(&target_conn)
                .and_then(|s| s.actor.as_ref())?;
            (
                TargetKind::Player {
                    conn_id: target_conn,
                    char_id: actor.char_id,
                },
                f64::from(actor.level.max(1)),
                f64::from(tsnap.cp),
                false,
            )
        } else {
            let (idx, bot_i64, level, cp) =
                super::bots::bot_lethal_target(state, target_id, f64::from(tsnap.cp))?;
            (TargetKind::Bot { idx, bot_i64 }, level, cp, false)
        };
    if guarded {
        return None;
    }

    let mut rng = CombatColdRng(&mut state.npc_world.rng);
    let outcome = roll_lethal(
        lethal,
        magic_level,
        attacker_level,
        target_level,
        f64::from(tsnap.hp),
        f64::from(tsnap.max_hp),
        target_cp,
        &mut rng,
    )?;

    let new_hp = (outcome.hp_after as f32).min(tsnap.hp).max(1.0);
    // Clamp against authoritative target_cp (not stale hot_world snapshot CP for bots).
    let raw_cp_after = if matches!(lethal, l2_skills_core::skill_rules::LethalDef::KillChance(_))
        && matches!(kind, TargetKind::Player { .. } | TargetKind::Bot { .. })
    {
        0.0
    } else {
        outcome.cp_after
    };
    let new_cp = (raw_cp_after as f32).min(target_cp as f32).max(0.0);
    if let Some(&attacker_conn) = state.char_to_conn.get(&i64::from(player_id)) {
        queue_send(&mut state.sessions, attacker_conn, &encode_console_text(1667, &[]), outbound);
        if !matches!(kind, TargetKind::Npc) {
            queue_send(&mut state.sessions, attacker_conn, &encode_console_text(1668, &[]), outbound);
        }
    }
    let _ = state.hot_world.set_vitals(
        target_id,
        new_hp,
        tsnap.max_hp,
        tsnap.mp,
        tsnap.max_mp,
        new_cp,
        tsnap.max_cp,
    );
    match kind {
        TargetKind::Npc => {
            let status_pkt = build_vitals_status_update(
                target_id as i32,
                f64::from(new_hp),
                f64::from(tsnap.max_hp),
                f64::from(tsnap.mp),
                f64::from(tsnap.max_mp),
                0.0,
                0.0,
            );
            broadcast_to_npc_viewers(state, target_id, Some(player_id), &status_pkt, outbound);
        }
        TargetKind::Player { conn_id, char_id } => {
            if let Ok(mut st) = store.lock() {
                let _ = st.record_vitals(
                    char_id,
                    f64::from(new_hp),
                    f64::from(tsnap.max_hp),
                    f64::from(tsnap.mp),
                    f64::from(tsnap.max_mp),
                    f64::from(new_cp),
                    true,
                );
            }
            let status_pkt = build_vitals_status_update(
                target_id as i32,
                f64::from(new_hp),
                f64::from(tsnap.max_hp),
                f64::from(tsnap.mp),
                f64::from(tsnap.max_mp),
                f64::from(new_cp),
                f64::from(tsnap.max_cp),
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
            let _ = super::items::refresh_player_conditional_stats_after_hp_change(
                world_data,
                store,
                state,
                conn_id,
                super::items::HpRefreshChange {
                    old_hp: f64::from(tsnap.hp),
                    new_hp: f64::from(new_hp),
                    send_status_update: false,
                },
                outbound,
            );
        }
        TargetKind::Bot { idx, bot_i64 } => {
            let bot_hp = f64::from(new_hp);
            let bot_cp = f64::from(new_cp);
            let status_pkt = build_vitals_status_update(
                target_id as i32,
                bot_hp,
                f64::from(tsnap.max_hp),
                f64::from(tsnap.mp),
                f64::from(tsnap.max_mp),
                bot_cp,
                f64::from(tsnap.max_cp),
            );
            super::bots::set_bot_vitals_and_broadcast(
                state,
                idx,
                bot_i64,
                bot_hp,
                bot_cp,
                &status_pkt,
                outbound,
            );
        }
    }
    Some(outcome)
}

/// Revives one connected dead player at C4 respawn HP (70% max HP, MP/CP
/// preserved), consumes the pending `character_death_experience` entitlement
/// with `restore_percent`, and emits `UserInfo`, `StatusUpdate`, `Revive` and
/// `SocialAction 9`.
fn revive_connected_player(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    target_id: u32,
    restore_percent: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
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
    if let Some(pos) = state.hot_world.get_entity(target_id) {
        let now_ms = state.wall_clock.now_ms();
        super::movement::sync_environmental_zones(
            world_data,
            store,
            state,
            target_conn,
            f64_to_i32(f64::from(pos.x)),
            f64_to_i32(f64::from(pos.y)),
            f64_to_i32(f64::from(pos.z)),
            now_ms,
            outbound,
        );
    }
}

#[cfg(test)]
pub(super) fn revive_connected_player_for_test(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    target_id: u32,
    restore_percent: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    revive_connected_player(world_data, store, state, target_id, restore_percent, outbound);
}

/// Restorative skills include player companions without inventing connections.
/// Player-only skills such as recall still use party_member_targets.
fn support_party_targets(
    state: &mut WorldState, conn_id: u64, player: u32, radius: f64,
) -> Vec<(u32, Option<u64>)> {
    #[allow(unused_mut)]
    let mut targets = party_member_targets(state, conn_id, player, radius)
        .into_iter().map(|(id, conn)| (id, Some(conn))).collect();
    #[cfg(feature = "bots")]
    super::bots::aid::append_group(state, player, radius, &mut targets);
    targets
}

fn support_targets(
    state: &mut WorldState, conn_id: u64, player: u32, cast: &PlayerActiveCast, default_range: f64,
) -> Vec<(u32, Option<u64>)> {
    if cast.target_is_party || cast.target_is_ally {
        let radius = if cast.area_radius > 0. { cast.area_radius } else { default_range };
        return support_party_targets(state, conn_id, player, radius);
    }
    if let Some(&conn) = state.char_to_conn.get(&i64::from(cast.target_id)) {
        return vec![(cast.target_id, Some(conn))];
    }
    #[cfg(feature = "bots")]
    if super::bots::aid::companion(state, player, cast.target_id) {
        return vec![(cast.target_id, None)];
    }
    Vec::new()
}

fn party_member_targets(
    state: &WorldState,
    conn_id: u64,
    player_id: u32,
    radius: f64,
) -> Vec<(u32, u64)> {
    let mut targets = vec![(player_id, conn_id)];
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return targets;
    };
    let Some(party_id) = state.sessions.get(&conn_id).and_then(|s| s.party_id) else {
        return targets;
    };
    let Some(members) = state.sim.parties.members_of(party_id) else {
        return targets;
    };
    let mut candidates: Vec<TargetCandidate> = Vec::new();
    let mut conn_by_id: Vec<(u32, u64)> = Vec::new();
    for &member_char_id in members {
        let member_id = member_char_id as u32;
        if member_id == player_id {
            continue;
        }
        let Some(&member_conn) = state.char_to_conn.get(&member_char_id) else {
            continue;
        };
        if state
            .sessions
            .get(&member_conn)
            .is_none_or(|s| s.phase != ConnPhase::InWorld)
        {
            continue;
        }
        let Some(msnap) = state.hot_world.get_entity(member_id) else {
            continue;
        };
        candidates.push(TargetCandidate {
            id: i64::from(member_id),
            x: f64::from(msnap.x),
            y: f64::from(msnap.y),
            party: true,
            enemy: false,
            alive: (msnap.flags & FLAG_ALIVE) != 0,
        });
        conn_by_id.push((member_id, member_conn));
    }
    let selected = select_skill_targets(
        "party",
        radius,
        f64::from(psnap.x),
        f64::from(psnap.y),
        0.0,
        &candidates,
    );
    for id in selected {
        if let Some(entry) = conn_by_id.iter().find(|(mid, _)| i64::from(*mid) == id) {
            targets.push(*entry);
        }
    }
    targets
}

fn castle_defender_restart(castle_id: u32) -> Option<RestartDestination> {
    let pos = if GLUDIO_DEF.id == castle_id {
        GLUDIO_DEF.defender_restart
    } else {
        CASTLE_DEFS
            .iter()
            .find(|c| c.id == castle_id)?
            .defender_restart
    };
    Some(RestartDestination {
        loc_x: f64_to_i32(pos.loc_x),
        loc_y: f64_to_i32(pos.loc_y),
        loc_z: f64_to_i32(pos.loc_z),
    })
}

pub(super) fn emit_vitals_status(
    state: &mut WorldState,
    target_conn: u64,
    target_id: u32,
    hp: f32,
    max_hp: f32,
    mp: f32,
    max_mp: f32,
    cp: f32,
    max_cp: f32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = build_vitals_status_update(
        target_id as i32,
        f64::from(hp),
        f64::from(max_hp),
        f64::from(mp),
        f64::from(max_mp),
        f64::from(cp),
        f64::from(max_cp),
    );
    queue_send(&mut state.sessions, target_conn, &pkt, outbound);
}

fn apply_combat_point_heal(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    outbound: &mut Vec<OutboundCmd>,
) {
    let targets = support_targets(state, conn_id, player_id, cast, 400.);
    for (tid, tconn) in targets {
        let Some(snap) = state.hot_world.get_entity(tid) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let new_cp =
            combat_point_heal(cast.power, f64::from(snap.cp), f64::from(snap.max_cp)) as f32;
        if (new_cp - snap.cp).abs() > f32::EPSILON {
            let Some(tconn) = tconn else {
                #[cfg(feature = "bots")]
                super::bots::aid::write_vitals(state, tid,
                    f64::from(snap.hp), f64::from(snap.mp), f64::from(new_cp), outbound);
                continue;
            };
            let _ = state.hot_world.set_vitals(
                tid,
                snap.hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                new_cp,
                snap.max_cp,
            );
            emit_vitals_status(
                state,
                tconn,
                tid,
                snap.hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                new_cp,
                snap.max_cp,
                outbound,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_combat_point_damage(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let radius = if cast.area_radius > 0.0 {
        cast.area_radius
    } else {
        80.0
    };
    let Some(attacker_snap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let attacker_pos = (
        f64::from(attacker_snap.x),
        f64::from(attacker_snap.y),
        f64::from(attacker_snap.z),
    );
    let Some(center_snap) = state
        .hot_world
        .get_entity(cast.target_id)
        .or(Some(attacker_snap))
    else {
        return;
    };
    let (cx, cy) = (f64::from(center_snap.x), f64::from(center_snap.y));

    let (viewer_clan, known_bots, known_npcs, party_id) = match state.sessions.get(&conn_id) {
        Some(s) => (
            s.actor.as_ref().map(|a| a.clan_id).unwrap_or(0),
            s.known_bots.clone(),
            s.known_npcs.clone(),
            s.party_id,
        ),
        None => return,
    };
    let in_caster_party = |cid: i64| -> bool {
        cid == i64::from(player_id)
            || party_id
                .and_then(|pid| state.sim.parties.members_of(pid))
                .is_some_and(|members| members.contains(&cid))
    };

    let mut targets = Vec::new();
    if cast.target_id != player_id && !in_caster_party(i64::from(cast.target_id)) {
        let primary_ok = if !super::arena::check_arena_interaction(state, player_id, cast.target_id).0
            || super::olympiad::check_olympiad_interaction(state, player_id, cast.target_id)
                .is_some_and(|(can_interact, _)| !can_interact)
        {
            false
        } else if super::arena::is_arena_opponent(state, cast.target_id) {
            super::arena::opponent_alive(state, cast.target_id)
        } else if let Some(npc) = state.npc_world.npcs.get(&cast.target_id) {
            !npc.dead
                && super::siege::is_npc_attackable_by_clan(
                    state,
                    cast.target_id,
                    viewer_clan,
                    npc.template.is_attackable(),
                )
        } else if super::bots::is_bot_id(state, cast.target_id)
            || (cast.target_id != player_id
                && state.char_to_conn.contains_key(&i64::from(cast.target_id)))
        {
            state.hot_world.get_entity(cast.target_id).is_some_and(|snap| {
                !super::pvp::is_peace_zone_blocked(
                    world_data,
                    attacker_pos,
                    (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z)),
                )
            })
        } else {
            true
        };
        if primary_ok {
            targets.push(cast.target_id);
        }
    }
    for bot_id in known_bots {
        let tid = bot_id as u32;
        if tid == cast.target_id || in_caster_party(bot_id) {
            continue;
        }
        if !super::arena::check_arena_interaction(state, player_id, tid).0
            || super::olympiad::check_olympiad_interaction(state, player_id, tid)
                .is_some_and(|(can_interact, _)| !can_interact)
        {
            continue;
        }
        if !super::bots::bot_relation_attackable(state, viewer_clan, bot_id) {
            continue;
        }
        if let Some(snap) = state.hot_world.get_entity(tid) {
            let bot_pos = (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z));
            if (snap.flags & FLAG_ALIVE) != 0
                && !super::pvp::is_peace_zone_blocked(world_data, attacker_pos, bot_pos)
                && distance_2d(cx, cy, bot_pos.0, bot_pos.1) <= radius
            {
                targets.push(tid);
            }
        }
    }
    for npc_id in known_npcs {
        if npc_id == cast.target_id {
            continue;
        }
        if !super::arena::check_arena_interaction(state, player_id, npc_id).0
            || super::olympiad::check_olympiad_interaction(state, player_id, npc_id)
                .is_some_and(|(can_interact, _)| !can_interact)
        {
            continue;
        }
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            continue;
        };
        if npc.dead
            || !super::siege::is_npc_attackable_by_clan(
                state,
                npc_id,
                viewer_clan,
                npc.template.is_attackable(),
            )
        {
            continue;
        }
        if let Some(snap) = state.hot_world.get_entity(npc_id) {
            if distance_2d(cx, cy, f64::from(snap.x), f64::from(snap.y)) <= radius {
                targets.push(npc_id);
            }
        }
    }

    for tid in targets {
        let Some(snap) = state.hot_world.get_entity(tid) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let new_cp = combat_point_damage(
            f64::from(snap.cp),
            f64::from(snap.max_cp),
            cast.cp_damage_percent,
        ) as f32;
        if (new_cp - snap.cp).abs() > f32::EPSILON {
            let _ = state.hot_world.set_vitals(
                tid,
                snap.hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                new_cp,
                snap.max_cp,
            );
            super::arena::sync_opponent_cp(state, tid, f64::from(new_cp));
        }
        if let Some(&tconn) = state.char_to_conn.get(&i64::from(tid)) {
            super::pvp::mark_attack_on_playable(
                world_data, store, state, conn_id, player_id, tid, now_ms, outbound,
            );
            emit_vitals_status(
                state,
                tconn,
                tid,
                snap.hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                new_cp,
                snap.max_cp,
                outbound,
            );
        } else if super::bots::is_bot_id(state, tid) {
            super::pvp::mark_attack_on_playable(
                world_data, store, state, conn_id, player_id, tid, now_ms, outbound,
            );
            super::bots::notify_bot_attacked(state, tid, player_id);
        } else if state
            .npc_world
            .npcs
            .get(&tid)
            .is_some_and(|n| !n.dead && n.template.is_attackable())
        {
            enter_npc_combat(state, tid, player_id, now_ms, outbound);
            super::combat::notify_social_aggro(state, tid, player_id, now_ms, outbound);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_balance_life(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let radius = if cast.area_radius > 0.0 {
        cast.area_radius
    } else {
        1000.0
    };
    let targets = support_party_targets(state, conn_id, player_id, radius);
    let mut inputs = Vec::with_capacity(targets.len());
    let mut conn_by_id = Vec::with_capacity(targets.len());
    for (tid, tconn) in targets {
        let Some(snap) = state.hot_world.get_entity(tid) else {
            continue;
        };
        let alive = (snap.flags & FLAG_ALIVE) != 0;
        let blocked_hp = tconn.and_then(|conn| state.sessions.get(&conn))
            .is_some_and(|s| !l2_hot_combat_core::can_change_hp(&super::effects::player_impairments(s, now_ms)));
        if blocked_hp {
            continue;
        }
        inputs.push((i64::from(tid), f64::from(snap.hp), f64::from(snap.max_hp), alive));
        conn_by_id.push((tid, tconn, snap));
    }
    let (_avg, balanced) = balance_life(&inputs);
    for ((tid, tconn, snap), (_, new_hp_f64)) in conn_by_id.into_iter().zip(balanced.into_iter()) {
        if (snap.flags & FLAG_ALIVE) == 0 || snap.max_hp <= 0.0 {
            continue;
        }
        let new_hp = (new_hp_f64 as f32).clamp(0.0, snap.max_hp);
        if (new_hp - snap.hp).abs() > f32::EPSILON {
            let Some(tconn) = tconn else {
                #[cfg(feature = "bots")]
                {
                    super::bots::aid::write_vitals(state, tid,
                        f64::from(new_hp), f64::from(snap.mp), f64::from(snap.cp), outbound);
                    super::bots::aid::memory::healed(state,player_id,tid,f64::from(snap.hp));
                }
                continue;
            };
            let _ = state.hot_world.set_vitals(
                tid,
                new_hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
            );
            emit_vitals_status(
                state,
                tconn,
                tid,
                new_hp,
                snap.max_hp,
                snap.mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
                outbound,
            );
            super::items::refresh_player_conditional_stats_after_hp_change(
                world_data,
                store,
                state,
                tconn,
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

fn apply_mana_restore(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let caster_level = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.level))
        .unwrap_or(1);
    let targets = support_targets(state, conn_id, player_id, cast, 1000.);
    for (tid, tconn) in targets {
        let Some(snap) = state.hot_world.get_entity(tid) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let (target_level, target_gain_mp) = if let Some(conn) = tconn {
            if !state.sessions.get(&conn).is_some_and(|s|
                l2_hot_combat_core::can_change_mp(&super::effects::player_impairments(s, now_ms))
            ) { continue; }
            state.sessions.get(&conn)
                .and_then(|s| s.actor.as_ref().map(|a| (a.level, a.combat.gain_mp)))
                .unwrap_or((1, 0.))
        } else {
            #[cfg(feature = "bots")]
            { super::bots::aid::mana_terms(state, tid) }
            #[cfg(not(feature = "bots"))]
            { continue; }
        };
        let cur_mp = f64::from(snap.mp);
        let max_mp = f64::from(snap.max_mp);
        let new_mp_f64 = match cast.landing_kind {
            CastLandingKind::ManaHeal => mana_heal_amount(cast.power, cur_mp, max_mp),
            CastLandingKind::ManaHealPercent => {
                (cur_mp + mana_heal_percent(max_mp, cast.power)).clamp(0.0, max_mp)
            }
            CastLandingKind::ManaRecharge => {
                let add = mana_recharge_amount(cast.power, target_gain_mp, caster_level, target_level);
                (cur_mp + add).clamp(0.0, max_mp)
            }
            _ => continue,
        };
        let new_mp = new_mp_f64 as f32;
        if (new_mp - snap.mp).abs() > f32::EPSILON {
            let Some(tconn) = tconn else {
                #[cfg(feature = "bots")]
                super::bots::aid::write_vitals(state, tid,
                    f64::from(snap.hp), f64::from(new_mp), f64::from(snap.cp), outbound);
                continue;
            };
            let _ = state.hot_world.set_vitals(
                tid,
                snap.hp,
                snap.max_hp,
                new_mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
            );
            emit_vitals_status(
                state,
                tconn,
                tid,
                snap.hp,
                snap.max_hp,
                new_mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
                outbound,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_skill_heal(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let shots = super::shots::loaded_shots(state, conn_id);
    let boost_allowed = shot_boosts_heal(cast.landing_kind.as_skill_type());
    let mut targets = support_targets(state, conn_id, player_id, cast, 1000.);
    if targets.is_empty() && state.npc_world.npcs.contains_key(&cast.target_id) {
        targets.push((cast.target_id, None));
    }

    for (tid, tconn_opt) in targets {
        let Some(snap) = state.hot_world.get_entity(tid) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let target_imp = match tconn_opt {
            Some(tconn) => state
                .sessions
                .get(&tconn)
                .map(|s| super::effects::player_impairments(s, now_ms))
                .unwrap_or_default(),
            None => super::effects::npc_impairments(state, tid, now_ms),
        };
        let allow_hp = l2_hot_combat_core::can_change_hp(&target_imp);
        let allow_mp = l2_hot_combat_core::can_change_mp(&target_imp);
        if !allow_hp && !(cast.landing_kind == CastLandingKind::HealPercent && cast.mana_heal_percent > 0.0 && allow_mp) {
            continue;
        }
        let max_hp = f64::from(snap.max_hp);
        let cur_hp = f64::from(snap.hp);
        let gain_hp_mul = target_gain_hp_mul(state, tid, now_ms);
        let new_hp = if allow_hp {
            let heal_amount = match cast.landing_kind {
                CastLandingKind::HealPercent => calc_heal_percent(max_hp, cast.power),
                CastLandingKind::HealStatic => calc_heal_amount(cast.power, false, false),
                _ => {
                    let raw = calc_heal_amount(
                        cast.power,
                        boost_allowed && shots.spiritshot,
                        boost_allowed && shots.blessed_active(),
                    );
                    calc_heal_with_gain_mul(raw, gain_hp_mul)
                }
            };
            calc_heal_clamped(cur_hp, max_hp, heal_amount) as f32
        } else {
            snap.hp
        };
        let new_mp = if allow_mp
            && cast.landing_kind == CastLandingKind::HealPercent
            && cast.mana_heal_percent > 0.0
        {
            let mp_add = mana_heal_percent(f64::from(snap.max_mp), cast.mana_heal_percent);
            (f64::from(snap.mp) + mp_add).clamp(0.0, f64::from(snap.max_mp)) as f32
        } else {
            snap.mp
        };
        let hp_changed = (new_hp - snap.hp).abs() > f32::EPSILON;
        let mp_changed = (new_mp - snap.mp).abs() > f32::EPSILON;
        if hp_changed || mp_changed {
            #[cfg(feature = "bots")]
            if tconn_opt.is_none() && super::bots::is_bot_id(state, tid) {
                super::bots::aid::write_vitals(state, tid, f64::from(new_hp), f64::from(new_mp),
                    f64::from(snap.cp), outbound);
                super::bots::aid::memory::healed(state,player_id,tid,f64::from(snap.hp));
                continue;
            }
            let _ = state.hot_world.set_vitals(
                tid,
                new_hp,
                snap.max_hp,
                new_mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
            );
            if let Some(tconn) = tconn_opt {
                emit_vitals_status(
                    state,
                    tconn,
                    tid,
                    new_hp,
                    snap.max_hp,
                    new_mp,
                    snap.max_mp,
                    snap.cp,
                    snap.max_cp,
                    outbound,
                );
                if hp_changed {
                    super::items::refresh_player_conditional_stats_after_hp_change(
                        world_data,
                        store,
                        state,
                        tconn,
                        super::items::HpRefreshChange {
                            old_hp: cur_hp,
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

#[allow(clippy::too_many_arguments)]
fn apply_give_sp_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let char_id = i64::from(player_id);
    let (gained_sp, sp_after) = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        let (gained, after) = apply_give_sp(ch.sp, cast.power);
        if st
            .record_experience(char_id, ch.level, ch.exp, after, true)
            .is_err()
        {
            return;
        }
        (gained, after)
    };
    let text = format!("Your SP has increased by {gained_sp}. (SP: {sp_after})");
    let msg = encode_console_text(
        SYSMSG_S1_S2,
        &[ConsoleParam::Text(&text), ConsoleParam::Text("")],
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
    let Some(mut ch_after) =
        super::progression::load_actor_record_for_refresh(store, state, conn_id, char_id)
    else {
        return;
    };
    if let Some(snap) = state.hot_world.get_entity(player_id) {
        ch_after.hp = f64::from(snap.hp);
        ch_after.max_hp = f64::from(snap.max_hp);
        ch_after.mp = f64::from(snap.mp);
        ch_after.max_mp = f64::from(snap.max_mp);
        ch_after.cp = f64::from(snap.cp);
        ch_after.max_cp = f64::from(snap.max_cp);
    }
    if let Some((user_info_pkt, _, _, _, _)) =
        super::progression::build_actor_user_info_with_effects(
            state, conn_id, world_data, &ch_after, now_ms,
        )
    {
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_skill_recall(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    outbound: &mut Vec<OutboundCmd>,
) {
    let targets = if cast.target_is_party {
        let radius = if cast.area_radius > 0.0 {
            cast.area_radius
        } else {
            1000.0
        };
        party_member_targets(state, conn_id, player_id, radius)
    } else {
        vec![(player_id, conn_id)]
    };

    for (tid, tconn) in targets {
        let Some(snap) = state.hot_world.get_entity(tid) else {
            continue;
        };
        let Some((private_store_type, karma, clan_id, head)) = state
            .sessions
            .get(&tconn)
            .and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (a.private_store_type, a.karma, a.clan_id, a.head))
            })
        else {
            continue;
        };
        let alive = (snap.flags & FLAG_ALIVE) != 0;
        let castle_id = if clan_id > 0 {
            super::siege::castle_owner_id_for_clan(state, clan_id)
        } else {
            0
        };
        let clan_hall_coords = if clan_id > 0 {
            store
                .lock()
                .ok()
                .and_then(|st| super::clan_hall::clan_hall_restart_coords(world_data, &st, clan_id))
        } else {
            None
        };
        let outcome = evaluate_recall_escape(
            cast.recall_where.as_str(),
            RecallEscapeState {
                has_session: true,
                alive,
                private_store: private_store_type != 0,
                olympiad: super::olympiad::is_olympiad_locked(state, i64::from(tid)),
                has_clan_hall: clan_hall_coords.is_some(),
                has_castle: castle_id > 0,
                karma: i64::from(karma),
            },
        );
        if !outcome.allowed {
            let msg = encode_console_text(
                SYSMSG_S1_S2,
                &[
                    ConsoleParam::Text("You cannot teleport right now."),
                    ConsoleParam::Text(""),
                ],
            );
            queue_send(&mut state.sessions, tconn, &msg, outbound);
            continue;
        }
        let x = f64_to_i32(f64::from(snap.x));
        let y = f64_to_i32(f64::from(snap.y));
        let z = f64_to_i32(f64::from(snap.z));
        if l2_skills_core::lifecycle::has_escape_not_territory_cond(cast.skill_id as i32)
            && l2_skills_core::lifecycle::is_in_escape_restricted_territory(x, y, z)
        {
            let msg = encode_console_text(
                SYSMSG_S1_S2,
                &[
                    ConsoleParam::Text("You cannot teleport right now."),
                    ConsoleParam::Text(""),
                ],
            );
            queue_send(&mut state.sessions, tconn, &msg, outbound);
            continue;
        }
        let dest = match outcome.destination {
            Some("town") => {
                if let Some((loc_x, loc_y, loc_z)) =
                    l2_items_core::item_skills::scroll_teleport_coords(
                        cast.skill_id as i32,
                        cast.skill_level,
                    )
                {
                    RestartDestination {
                        loc_x,
                        loc_y,
                        loc_z,
                    }
                } else {
                    respawn_coords(x, y, Some(z))
                }
            }
            Some("clan_hall") => clan_hall_coords
                .map(|(loc_x, loc_y, loc_z)| RestartDestination {
                    loc_x,
                    loc_y,
                    loc_z,
                })
                .unwrap_or_else(|| respawn_coords(x, y, Some(z))),
            Some("pk_point") => {
                let roll = state.npc_world.rng.next_f64();
                chaotic_respawn_coords(x, y, Some(z), roll)
            }
            Some("castle") => castle_defender_restart(castle_id as u32)
                .unwrap_or_else(|| respawn_coords(x, y, Some(z))),
            _ => {
                let msg = encode_console_text(
                    SYSMSG_S1_S2,
                    &[
                        ConsoleParam::Text("You cannot teleport right now."),
                        ConsoleParam::Text(""),
                    ],
                );
                queue_send(&mut state.sessions, tconn, &msg, outbound);
                continue;
            }
        };
        let dest = if state.geodata.has_region_for(dest.loc_x, dest.loc_y)
            && !state
                .geodata
                .is_walkable_stand_point(dest.loc_x, dest.loc_y, dest.loc_z)
        {
            state
                .geodata
                .nearest_walkable_point(dest.loc_x, dest.loc_y, dest.loc_z)
                .map(|(loc_x, loc_y, loc_z)| RestartDestination {
                    loc_x,
                    loc_y,
                    loc_z,
                })
                .unwrap_or(dest)
        } else {
            dest
        };
        let aoi_radius = state.npc_world.aoi_radius;
        let show_monster_level = state.npc_world.show_monster_level;
        let _ = super::teleport::teleport_to_with_deps(
            world_data,
            store,
            state,
            tconn,
            dest.loc_x,
            dest.loc_y,
            dest.loc_z,
            head,
            false,
            aoi_radius,
            show_monster_level,
            outbound,
        );
    }
}

/// Revives a dead persistent pet (`corpse_pet`, skill `2179`), restoring HP and
/// `pet_revive_restored_exp` of its lost death EXP, recomputing level/stats,
/// persisting `pet_data`, broadcasting `Revive`, and updating owner packets.
fn revive_dead_pet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: Option<u32>,
    pet_npc_id: u32,
    recovery_percent: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((owner_char_id, pet_self_id, old_level, cur_exp, lost_exp)) = state
        .npc_world
        .summons
        .get(&pet_npc_id)
        .filter(|s| s.is_pet && s.pet_dead)
        .and_then(|s| {
            let npc = state.npc_world.npcs.get(&pet_npc_id)?;
            if !npc.dead {
                return None;
            }
            Some((
                s.owner_char_id,
                npc.template.self_id,
                s.pet_level,
                s.pet_exp,
                s.pet_lost_exp,
            ))
        })
    else {
        return;
    };
    // C4 mutual exclusion: if the pet's owner already has a pending resurrection
    // proposal, reject pet resurrection with SysMsg 1515 (0x5eb) sent to the caster.
    if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) {
        let owner_has_pending = state
            .sessions
            .get(&owner_conn)
            .and_then(|s| s.pending_resurrect.as_ref())
            .is_some_and(|offer| offer.expires_at_ms > now_ms as i64);
        if owner_has_pending {
            let recipient = caster_id
                .and_then(|cid| state.char_to_conn.get(&i64::from(cid)).copied())
                .unwrap_or(owner_conn);
            let msg = encode_console_text(SYSMSG_RESURRECTION_OWNER_ALREADY_PROPOSED, &[]);
            queue_send(&mut state.sessions, recipient, &msg, outbound);
            return;
        }
    }
    let clamped_recovery =
        l2_cold_world_core::resurrect::clamp_pet_recovery_percent(recovery_percent);
    let restored_exp =
        l2_cold_world_core::resurrect::pet_revive_restored_exp(lost_exp, clamped_recovery);
    let exp_after = cur_exp.saturating_add(restored_exp);
    let new_level = world_data
        .pet_catalog
        .exp_table(pet_self_id)
        .map(|table| l2_c4_rules_core::pet_rules::pet_level_for_exp(table, exp_after) as i32)
        .unwrap_or(old_level)
        .max(1);

    let (exp_this, exp_next) = super::summon::pet_exp_bounds(world_data, pet_self_id, new_level);
    if let Some(s) = state.npc_world.summons.get_mut(&pet_npc_id) {
        s.pet_dead = false;
        s.pet_lost_exp = 0;
        s.pending_resurrect = None;
        s.pet_exp = exp_after;
        s.pet_level = new_level;
        s.pet_exp_this = exp_this;
        s.pet_exp_next = exp_next;
        if new_level != old_level {
            if let Some(stats) = world_data.pet_catalog.stats_for(pet_self_id, new_level) {
                s.pet_max_fed = stats.max_feed;
                s.pet_fed = s.pet_fed.min(stats.max_feed);
            }
        }
    }
    let inv_snapshot = state
        .npc_world
        .summons
        .get(&pet_npc_id)
        .map(|s| s.pet_inventory.clone())
        .unwrap_or_default();
    let max_hp = if let Some(stats) = world_data.pet_catalog.stats_for(pet_self_id, new_level) {
        let collision = world_data.pet_catalog.collision_for(pet_self_id);
        if let Some(npc) = state.npc_world.npcs.get_mut(&pet_npc_id) {
            let mut tmpl = (*npc.template).clone();
            super::summon::apply_pet_stats_to_template(&mut tmpl, stats, collision);
            super::summon::apply_equipped_pet_gear_to_template(
                &mut tmpl,
                pet_self_id,
                &inv_snapshot,
            );
            npc.template = Arc::new(tmpl);
            npc.dead = false;
        }
        stats.max_hp.max(1.0)
    } else if let Some(npc) = state.npc_world.npcs.get_mut(&pet_npc_id) {
        npc.dead = false;
        npc.template.max_hp.max(1.0)
    } else {
        1.0
    };
    let revived_hp = l2_cold_world_core::resurrect::respawn_hp(max_hp) as f32;
    if let Some(snap) = state.hot_world.get_entity(pet_npc_id) {
        let _ = state
            .hot_world
            .set_flags(pet_npc_id, snap.flags | FLAG_ALIVE);
        let max_mp = state
            .npc_world
            .npcs
            .get(&pet_npc_id)
            .map(|n| n.template.max_mp.max(0.0) as f32)
            .unwrap_or(snap.max_mp);
        let _ = state.hot_world.set_vitals(
            pet_npc_id,
            revived_hp.min(max_hp as f32),
            max_hp as f32,
            snap.mp.min(max_mp),
            max_mp,
            0.0,
            0.0,
        );
    }
    super::summon::persist_pet_state(store, state, pet_npc_id);
    state.npc_world.active_decay_at.remove(&pet_npc_id);
    let revive_pkt = encode_revive(pet_npc_id as i32);
    broadcast_to_npc_viewers(state, pet_npc_id, None, &revive_pkt, outbound);
    if let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) {
        if let Some(info) = super::summon::build_pet_info_packet(state, pet_npc_id, now_ms, 0) {
            queue_send(&mut state.sessions, owner_conn, &info, outbound);
        }
        if let Some(status) =
            super::summon::build_pet_status_update_packet(state, pet_npc_id, now_ms)
        {
            queue_send(&mut state.sessions, owner_conn, &status, outbound);
        }
        let show = l2_c4_protocol::game_responses::encode_pet_status_show(2);
        queue_send(&mut state.sessions, owner_conn, &show, outbound);
    }
}

/// Hot resurrection skill (`1016`/`2014`/`2049`/`2062` on `corpse_player`,
/// `1254` Mass Resurrection on `corpse_ally`, or `2179` on `corpse_pet`).
fn apply_resurrection_skill(
    world_data: &LoadedWorldData,
    _store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !is_supported_resurrect_skill(cast.skill_id) {
        return;
    }
    if cast.skill_id == 2179 {
        offer_pet_resurrection_confirm_dlg(
            state,
            player_id,
            cast.target_id,
            cast.resurrect_percent,
            now_ms,
            outbound,
        );
        return;
    }
    let restore_percent = l2_cold_world_core::resurrect::clamp_resurrection_percent(
        cast.resurrect_percent,
    );
    if cast.skill_id == 1254 {
        let targets = collect_mass_resurrect_targets(
            state,
            player_id,
            l2_cold_world_core::resurrect::MASS_RESURRECTION_RADIUS,
        );
        for target_id in targets {
            #[cfg(feature = "bots")]
            if super::bots::is_bot_id(state, target_id) {
                if super::bots::aid::corpse_in_range(state, player_id, target_id,
                    l2_cold_world_core::resurrect::MASS_RESURRECTION_RADIUS)
                {
                    super::bots::revival::revive(world_data, state, player_id, target_id, restore_percent, outbound);
                }
                continue;
            }
            offer_resurrection_confirm_dlg(
                state,
                player_id,
                target_id,
                restore_percent,
                now_ms,
                outbound,
            );
        }
        return;
    }
    #[cfg(feature = "bots")]
    if super::bots::aid::corpse_in_range(state, player_id, cast.target_id, cast.effect_range) {
        super::bots::revival::revive(world_data, state, player_id, cast.target_id, restore_percent, outbound);
        return;
    }
    offer_resurrection_confirm_dlg(
        state,
        player_id,
        cast.target_id,
        restore_percent,
        now_ms,
        outbound,
    );
}

const CONFIRM_DLG_RESURRECT_MSG_ID: i32 = 1510;
const CONFIRM_DLG_RESURRECT_TTL_MS: u64 = 60_000;

/// Checks C4 cast-interrupt chance using `damage / maxHp`, level difference,
/// crit/magic flags, and `cancel_add`, interrupting the active cast on hit.
pub(super) fn maybe_interrupt_player_cast_on_damage(
    state: &mut WorldState,
    attacker_id: u32,
    target_conn: u64,
    hp_lost: i32,
    _is_crit: bool,
    _is_magic: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let info = state.sessions.get(&target_conn).and_then(|s| {
        // C4 `tryBreakCast` applies only to active, un-landed magic casts.
        let cast = s.combat.active_cast?;
        if !cast.magic_skill || cast.landed {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let tsnap = state.hot_world.get_entity(actor.char_id as u32)?;
        Some((
            f64::from(tsnap.max_hp),
            actor.level,
            actor.combat.men,
            actor.combat.cancel_add,
        ))
    });
    let Some((target_max_hp, target_level, target_men, cancel_add)) = info else {
        return;
    };
    let attacker_level = state
        .char_to_conn
        .get(&i64::from(attacker_id))
        .and_then(|&aconn| state.sessions.get(&aconn)?.actor.as_ref().map(|a| a.level))
        .or_else(|| {
            state
                .npc_world
                .npcs
                .get(&attacker_id)
                .map(|n| n.template.level)
        })
        .unwrap_or(target_level);
    let roll = state.npc_world.rng.next_f64() * 100.0;
    if c4_cast_break_rolls(
        f64::from(hp_lost),
        target_max_hp,
        target_level,
        attacker_level,
        target_men,
        1.0,
        cancel_add,
        roll,
    ) {
        let _ = interrupt_player_cast(state, target_conn, outbound);
    }
}

/// Emits `ConfirmDlg (0xed)` for a resurrection offer when allowed by the better-offer guard.
fn collect_mass_resurrect_targets(
    state: &WorldState,
    player_id: u32,
    radius: f64,
) -> Vec<u32> {
    let Some(&caster_conn) = state.char_to_conn.get(&i64::from(player_id)) else {
        return Vec::new();
    };
    let Some(caster_snap) = state.hot_world.get_entity(player_id) else {
        return Vec::new();
    };
    let Some(caster) = state.sessions.get(&caster_conn).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some(l2_cold_world_core::resurrect::MassResurrectCaster {
            id: player_id,
            clan_id: actor.clan_id,
            ally_id: actor.clan_ally_id,
            party_id: s
                .party_id
                .map(|id| id.min(i64::MAX as u64) as i64)
                .unwrap_or(0),
            x: f64::from(caster_snap.x),
            y: f64::from(caster_snap.y),
        })
    }) else {
        return Vec::new();
    };
    let mut candidates: Vec<l2_cold_world_core::resurrect::MassResurrectCandidate> = state
        .sessions
        .values()
        .filter(|s| s.phase == ConnPhase::InWorld)
        .filter_map(|s| {
            let actor = s.actor.as_ref()?;
            let id = u32::try_from(actor.char_id).ok()?;
            let snap = state.hot_world.get_entity(id)?;
            Some(l2_cold_world_core::resurrect::MassResurrectCandidate {
                id,
                clan_id: actor.clan_id,
                ally_id: actor.clan_ally_id,
                party_id: s
                    .party_id
                    .map(|pid| pid.min(i64::MAX as u64) as i64)
                    .unwrap_or(0),
                dead: (snap.flags & FLAG_ALIVE) == 0,
                x: f64::from(snap.x),
                y: f64::from(snap.y),
            })
        })
        .collect();
    #[cfg(feature = "bots")]
    if let Some((_, group)) = state.sim.parties.group_for_char(player_id.into()) {
        for &member in group.roster.members() {
            let Ok(id) = u32::try_from(member) else { continue };
            if !super::bots::aid::corpse(state, player_id, id) {
                continue;
            }
            if let Some(snap) = state.hot_world.get_entity(id) {
                candidates.push(l2_cold_world_core::resurrect::MassResurrectCandidate {
                    id, clan_id: 0, ally_id: 0, party_id: caster.party_id, dead: true,
                    x: f64::from(snap.x), y: f64::from(snap.y),
                });
            }
        }
    }
    candidates.sort_by_key(|c| c.id);
    l2_cold_world_core::resurrect::mass_resurrect_targets(caster, &candidates, radius)
}

pub(super) fn offer_resurrection_confirm_dlg(
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    restore_percent: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) else {
        return;
    };
    let is_dead = state
        .hot_world
        .get_entity(target_id)
        .is_some_and(|s| (s.flags & FLAG_ALIVE) == 0);
    if !is_dead {
        return;
    }
    // C4 mutual exclusion: if the target player's pet already has a pending
    // resurrection proposal, reject player resurrection with SysMsg 1514 (0x5ea).
    // Note: use `owner_to_summon` directly because `active_summon_for_owner` skips dead pets.
    let pet_has_pending = state
        .npc_world
        .owner_to_summon
        .get(&i64::from(target_id))
        .and_then(|sid| state.npc_world.summons.get(sid))
        .and_then(|s| s.pending_resurrect.as_ref())
        .is_some_and(|offer| offer.expires_at_ms > now_ms as i64);
    if pet_has_pending {
        if let Some(&caster_conn) = state.char_to_conn.get(&i64::from(caster_id)) {
            let msg = encode_console_text(SYSMSG_RESURRECTION_PET_ALREADY_PROPOSED, &[]);
            queue_send(&mut state.sessions, caster_conn, &msg, outbound);
        }
        return;
    }
    let caster_name = state
        .char_to_conn
        .get(&i64::from(caster_id))
        .and_then(|&cconn| {
            state
                .sessions
                .get(&cconn)?
                .actor
                .as_ref()
                .map(|a| a.name.clone())
        })
        .or_else(|| {
            #[cfg(feature = "bots")]
            if let Some(&slot) = state.sim.living.by_id.get(&i64::from(caster_id)) {
                return Some(state.sim.living.bots[slot].name.clone());
            }
            None
        })
        .unwrap_or_default();
    let accepted = {
        let Some(target) = state.sessions.get_mut(&target_conn) else {
            return;
        };
        let can_replace = should_replace_resurrect_offer(
            target.pending_resurrect.as_ref(),
            restore_percent,
            now_ms as i64,
        );
        if l2_skills_core::lifecycle::evaluate_resurrection_cond(
            is_dead,
            true,
            false,
            false,
            false,
            !can_replace,
        )
        .is_err()
        {
            false
        } else {
            target.pending_resurrect = Some(PendingResurrectOffer {
                requester_id: caster_id as i32,
                restore_pct: restore_percent,
                expires_at_ms: now_ms.saturating_add(CONFIRM_DLG_RESURRECT_TTL_MS) as i64,
            });
            true
        }
    };
    if !accepted {
        if let Some(&caster_conn) = state.char_to_conn.get(&i64::from(caster_id)) {
            let msg = encode_console_text(SYSMSG_RESURRECTION_ALREADY_PROPOSED, &[]);
            queue_send(&mut state.sessions, caster_conn, &msg, outbound);
        }
        return;
    }
    let pct = restore_percent.round() as i32;
    let dlg = encode_confirm_dlg(
        CONFIRM_DLG_RESURRECT_MSG_ID,
        &[
            ConsoleParam::Text(&caster_name),
            ConsoleParam::Int {
                kind: 1,
                value: pct,
            },
        ],
        CONFIRM_DLG_RESURRECT_TTL_MS as i32,
        caster_id as i32,
    );
    queue_send(&mut state.sessions, target_conn, &dlg, outbound);
}

/// Emits `ConfirmDlg (0xed)` to a dead pet's owner and records `pending_resurrect`
/// on the pet (`SummonState`), enforcing C4 mutual exclusion with owner offers
/// (`SysMsg 1515` to `caster_conn`) and better-offer replacement (`SysMsg 1513`).
fn offer_pet_resurrection_confirm_dlg(
    state: &mut WorldState,
    caster_id: u32,
    pet_npc_id: u32,
    recovery_percent: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(owner_char_id) = state
        .npc_world
        .summons
        .get(&pet_npc_id)
        .filter(|s| s.is_pet && s.pet_dead)
        .filter(|_| state.npc_world.npcs.get(&pet_npc_id).is_some_and(|n| n.dead))
        .map(|s| s.owner_char_id)
    else {
        return;
    };
    let Some(&owner_conn) = state.char_to_conn.get(&owner_char_id) else {
        return;
    };
    let owner_has_pending = state
        .sessions
        .get(&owner_conn)
        .and_then(|s| s.pending_resurrect.as_ref())
        .is_some_and(|offer| offer.expires_at_ms > now_ms as i64);
    if owner_has_pending {
        if let Some(&caster_conn) = state.char_to_conn.get(&i64::from(caster_id)) {
            let msg = encode_console_text(SYSMSG_RESURRECTION_OWNER_ALREADY_PROPOSED, &[]);
            queue_send(&mut state.sessions, caster_conn, &msg, outbound);
        }
        return;
    }
    let clamped_recovery =
        l2_cold_world_core::resurrect::clamp_pet_recovery_percent(recovery_percent);
    let caster_name = state
        .char_to_conn
        .get(&i64::from(caster_id))
        .and_then(|&cconn| {
            state
                .sessions
                .get(&cconn)?
                .actor
                .as_ref()
                .map(|a| a.name.clone())
        })
        .unwrap_or_default();
    let accepted = {
        let Some(summon) = state.npc_world.summons.get_mut(&pet_npc_id) else {
            return;
        };
        let can_replace = should_replace_resurrect_offer(
            summon.pending_resurrect.as_ref(),
            clamped_recovery,
            now_ms as i64,
        );
        if l2_skills_core::lifecycle::evaluate_resurrection_cond(
            true,
            true,
            false,
            false,
            false,
            !can_replace,
        )
        .is_err()
        {
            false
        } else {
            summon.pending_resurrect = Some(PendingResurrectOffer {
                requester_id: caster_id as i32,
                restore_pct: clamped_recovery,
                expires_at_ms: now_ms.saturating_add(CONFIRM_DLG_RESURRECT_TTL_MS) as i64,
            });
            true
        }
    };
    if !accepted {
        if let Some(&caster_conn) = state.char_to_conn.get(&i64::from(caster_id)) {
            let msg = encode_console_text(SYSMSG_RESURRECTION_ALREADY_PROPOSED, &[]);
            queue_send(&mut state.sessions, caster_conn, &msg, outbound);
        }
        return;
    }
    let pct = clamped_recovery.round() as i32;
    let dlg = encode_confirm_dlg(
        CONFIRM_DLG_RESURRECT_MSG_ID,
        &[
            ConsoleParam::Text(&caster_name),
            ConsoleParam::Int {
                kind: 1,
                value: pct,
            },
        ],
        CONFIRM_DLG_RESURRECT_TTL_MS as i32,
        caster_id as i32,
    );
    queue_send(&mut state.sessions, owner_conn, &dlg, outbound);
}

/// Displaces a target away from the caster for `i_fly_away` skills (`4107`/`4688`),
/// clamping the landing position through geodata and broadcasting `FlyToLocation (0xc5)`.
pub(super) fn apply_fly_away_knockback(
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    distance: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(csnap) = state.hot_world.get_entity(caster_id) else {
        return false;
    };
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return false;
    };
    if (tsnap.flags & FLAG_ALIVE) == 0 || target_id == caster_id {
        return false;
    }
    let Some((raw_dx, raw_dy, raw_dz)) = l2_skills_core::lifecycle::compute_fly_away_destination(
        f64::from(csnap.x),
        f64::from(csnap.y),
        f64::from(tsnap.x),
        f64::from(tsnap.y),
        f64::from(tsnap.z),
        distance,
    ) else {
        return false;
    };
    let (start_x, start_y, start_z) = (
        f64_to_i32(f64::from(tsnap.x)),
        f64_to_i32(f64::from(tsnap.y)),
        f64_to_i32(f64::from(tsnap.z)),
    );
    let (_, (dx, dy, dz)) = state
        .geodata
        .walk_straight_end((start_x, start_y, start_z), (raw_dx, raw_dy, raw_dz));
    if !state
        .hot_world
        .set_position(target_id, dx as f32, dy as f32, dz as f32)
    {
        return false;
    }
    state.aoi_grid.upsert(target_id, f64::from(dx), f64::from(dy));
    let _ = state.hot_world.stop_movement(target_id);
    let pkt = l2_c4_protocol::s2c_world_responses::encode_fly_to_location(
        target_id as i32,
        dx,
        dy,
        dz,
        start_x,
        start_y,
        start_z,
    );
    if let Some(&tconn) = state.char_to_conn.get(&i64::from(target_id)) {
        broadcast_to_player_and_viewers(state, tconn, &pkt, outbound);
    } else {
        broadcast_to_npc_viewers(state, target_id, None, &pkt, outbound);
    }
    true
}

/// Handles `DlgAnswer (0xc5)` responses for resurrection confirmation dialogs (`1510`).
pub(super) fn on_dlg_answer(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    message_id: i32,
    answer: i32,
    requester_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    if message_id != CONFIRM_DLG_RESURRECT_MSG_ID {
        return;
    }
    let now_ms = state.wall_clock.now_ms() as i64;
    let player_offer = state.sessions.get_mut(&conn_id).and_then(|s| {
        let cur = s.pending_resurrect?;
        if cur.expires_at_ms <= now_ms {
            s.pending_resurrect = None;
            return None;
        }
        if requester_id != 0 && cur.requester_id != requester_id {
            return None;
        }
        let target_id = s.actor.as_ref()?.char_id as u32;
        s.pending_resurrect = None;
        Some((target_id, cur))
    });
    if let Some((target_id, offer)) = player_offer {
        if answer == 1 {
        #[cfg(feature="bots")]
        let was_dead=state.hot_world.get_entity(target_id).is_some_and(|e|e.flags & l2_hot_world_core::FLAG_ALIVE == 0);
            revive_connected_player(
                world_data,
                store,
                state,
                target_id,
                offer.restore_pct,
                outbound,
            );
        #[cfg(feature="bots")]
        if was_dead && state.hot_world.get_entity(target_id).is_some_and(|e|e.flags & l2_hot_world_core::FLAG_ALIVE != 0 && e.hp>0.) {
            use super::bots::companions::dialogue::{announce,Notice};
            announce(state,requester_id.into(),target_id.into(),Notice::Revived,outbound);
        }
        }
        return;
    }
    let owner_char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id));
    let Some(owner_char_id) = owner_char_id else {
        return;
    };
    let Some(pet_id) = state.npc_world.owner_to_summon.get(&owner_char_id).copied() else {
        return;
    };
    let Some(pet_offer) = state.npc_world.summons.get_mut(&pet_id).and_then(|s| {
        let cur = s.pending_resurrect?;
        if cur.expires_at_ms <= now_ms {
            s.pending_resurrect = None;
            return None;
        }
        if requester_id != 0 && cur.requester_id != requester_id {
            return None;
        }
        s.pending_resurrect = None;
        Some(cur)
    }) else {
        return;
    };
    if answer == 1 {
        let caster_id = u32::try_from(pet_offer.requester_id).ok().filter(|&id| id > 0);
        revive_dead_pet(
            world_data,
            store,
            state,
            caster_id,
            pet_id,
            pet_offer.restore_pct,
            now_ms.max(0) as u64,
            outbound,
        );

    }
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
        super::movement::start_player_move_to(
            state,
            conn_id,
            dst_x,
            dst_y,
            dst_z,
            &world_data.water_zones,
            outbound,
        );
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
pub(super) fn base_test_cast_for_siege(
    target_id: u32,
    skill_id: u32,
    consume_item_id: u32,
    consume_item_count: i64,
) -> PlayerActiveCast {
    PlayerActiveCast {
        skill_id,
        magic_skill: false,
        consume_item_id,
        consume_item_count,
        launch_at_ms: Some(0),
        land_at_ms: 0,
        ..tests::base_test_cast(target_id, CastLandingKind::None, 0.0)
    }
}

/// Filters a skill's `aggro_points` (`EffectPoint`) for `SEE_SPELL` forwarding,
/// preserving both positive (heal/buff) and negative (offensive) finite values.
#[inline]
pub(super) fn see_spell_effect_point_from_aggro(aggro_points: f64) -> f64 {
    if aggro_points.is_finite() && aggro_points != 0.0 {
        aggro_points
    } else {
        0.0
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
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
            passive_abnormal_mods: Default::default(),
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
        // Parallel fixtures can receive the same Windows clock reading.
        static NEXT_DB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = NEXT_DB.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let db_path = std::env::temp_dir().join(format!(
            "l2_skills_unit_{}_{nanos}_{serial}.sqlite",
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
        assert_eq!(ops, vec![0x48, 0x0e, 0x6d, 0x64]);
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

        // 2. Enemy skill targeting another white/unflagged player without ctrl is rejected with ActionFailed(0x25).
        state.sessions.get_mut(&1).unwrap().target_id = Some(other_player_id as i32);
        let mut other_actor = state.sessions.get(&1).unwrap().actor.clone().unwrap();
        other_actor.char_id = i64::from(other_player_id);
        other_actor.name = "HeadlessChar2".to_string();
        let mut other_session = ConnSession::new([0u8; 8]);
        other_session.phase = ConnPhase::InWorld;
        other_session.actor = Some(other_actor);
        state.sessions.insert(2, other_session);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // 3. With ctrl = true outside peace zones, Layer-1 PvP accepts the enemy skill cast.
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_some());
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
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
            levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1,
                power,
                mp: 10.0,
                mp_consume1: 0.0,
                mp_consume2: 0.0,
                hp: 0.0,
                magic_level: None,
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
                source_playable: false,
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
            source_playable: false,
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
        // caster receives SystemMessage 139 ($c1 has resisted your $s2.).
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
        let expected_npc_name = state.npc_world.npcs.get(&mob_id).unwrap().template.name.clone();
        assert!(
            pkts.iter().any(|p| {
                if p[0] != 0x64 {
                    return false;
                }
                let mut r = PacketReader::new(p);
                let msg_id = r.read_d().unwrap_or(0);
                let argc = r.read_d().unwrap_or(0);
                let p0_kind = r.read_d().unwrap_or(-1);
                let p0_name = r.read_s().unwrap_or_default();
                let p1_kind = r.read_d().unwrap_or(-1);
                let p1_sid = r.read_d().unwrap_or(0);
                let p1_slv = r.read_d().unwrap_or(0);
                msg_id == 139
                    && argc == 2
                    && p0_kind == 0
                    && p0_name == expected_npc_name
                    && p1_kind == 4
                    && p1_sid == 129
                    && p1_slv == 1
            }),
            "caster must get SystemMessage 139 (target, skill 129 lv1) on a resisted effect"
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
            critical: false,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 0,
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
            critical: false,
            critical_anger_hp_cost: 0.0,
            reflected: 0,
            weapon_self_id: 0,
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
            uses_magic_formula: true,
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
            unlock_door_chance: 0.0,
            landing_kind: CastLandingKind::None,
            area_radius: 0.0,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_aura: false,
            force: false,
            is_seed_skill: false,
            lethal: None,
            is_resurrect_skill: false,
            resurrect_percent: 0.0,
            effect_range: 0.0,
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
            is_item_skill: false,
            weapon_self_id: 0,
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
            &world_data, &store, &mut state, 1, player_id, &drain_cast(target, 10.0), now, &mut false, &mut out,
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
            &world_data, &store, &mut state, 1, player_id, &drain_cast(target, 10.0), now + 10, &mut false, &mut out2,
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
    fn cleanse_filters_by_abnormal_slot_level_not_raw_skill_level() {
        let (mut world_data, store, mut state, player_id, _mob_id) = mystic_test_world(500.0, -90400);
        let target = add_second_player(&mut state, &store, &world_data, 2, "SlotLvlTgt", 1000.0, 0.0);
        let purify_defs: Vec<crate::data_loader::SkillLevelDef> = (1..=3)
            .map(|level| crate::data_loader::SkillLevelDef {
                level,
                power: 1.0,
                mp: 40.0,
                mp_consume1: 0.0,
                mp_consume2: 40.0,
                hp: 0.0,
                magic_level: None,
                item_id: 0,
                item_count: 0,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            })
            .collect();
        world_data.add_test_skill(SkillDef {
            self_id: 1018,
            name: "Purify".to_string(),
            passive: false,
            spell: true,
            distance: 600,
            hit_time: 4000,
            reuse: 15000,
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
            levels: vec![1, 2, 3],
            level_defs: purify_defs,
        });
        // Sting (223) has 49 skill levels; lv 13 maps to slot level 3 while lv 49 maps to slot level 9.
        let sting_levels: Vec<i32> = (1..=49).collect();
        let sting_defs: Vec<crate::data_loader::SkillLevelDef> = sting_levels
            .iter()
            .map(|&level| crate::data_loader::SkillLevelDef {
                level,
                power: 80.0 + f64::from(level) * 20.0,
                mp: 30.0,
                mp_consume1: 0.0,
                mp_consume2: 30.0,
                hp: 0.0,
                magic_level: None,
                item_id: 0,
                item_count: 0,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            })
            .collect();
        world_data.add_test_skill(SkillDef {
            self_id: 223,
            name: "Sting".to_string(),
            passive: false,
            spell: false,
            distance: 40,
            hit_time: 1080,
            reuse: 7000,
            buff: 20000,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
            summon_activation_time_s: 0,
            summon_activation_chance: 0,
            summon_save_cubic_on_exit: false,
            levels: sting_levels,
            level_defs: sting_defs,
        });
        state.sessions.get_mut(&1).unwrap().known_actors.insert(i64::from(target));
        state.sessions.get_mut(&1).unwrap().target_id = Some(target as i32);

        // Positive control: raw Sting lv 13 (slot 3) is cleansed by Purify lv 1 (cap 3).
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1018, (1, false));
        inject_player_effect(&mut state, 2, "bleed", "bleed", 13, vec![], vec![], 30_000);
        if let Some(e) = state.sessions.get_mut(&2).unwrap().effects.last_mut() {
            e.id = 223;
        }
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1018, false, &mut out);
        let land_ms = state.sessions.get(&1).unwrap().combat.active_cast.as_ref().expect("purify lv1 starts").land_at_ms;
        tick_combat(&world_data, &store, &mut state, land_ms, &mut out);
        assert!(
            state.sessions.get(&2).unwrap().effects.is_empty(),
            "Purify lv1 (cap 3) must cleanse Sting lv 13 because its abnormal slot level is 3"
        );

        // Negative control: Sting lv 49 (slot 9) survives Purify lv 2 (cap 7).
        if let Some(sn) = state.hot_world.get_entity(player_id) {
            let _ = state.hot_world.set_vitals(player_id, sn.max_hp, sn.max_hp, sn.max_mp, sn.max_mp, sn.cp, sn.max_cp);
        }
        state.sessions.get_mut(&1).unwrap().combat.active_cast = None;
        state.sessions.get_mut(&1).unwrap().skill_reuse_until.clear();
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1018, (2, false));
        inject_player_effect(&mut state, 2, "bleed", "bleed", 49, vec![], vec![], 30_000);
        if let Some(e) = state.sessions.get_mut(&2).unwrap().effects.last_mut() {
            e.id = 223;
        }
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1018, false, &mut out);
        let land_ms = state.sessions.get(&1).unwrap().combat.active_cast.as_ref().expect("purify lv2 starts").land_at_ms;
        tick_combat(&world_data, &store, &mut state, land_ms, &mut out);
        assert_eq!(
            state.sessions.get(&2).unwrap().effects.len(),
            1,
            "Purify lv2 (cap 7) must keep Sting lv 49 because its abnormal slot level is 9"
        );

        // Positive control: Purify lv 3 (cap 9) cleanses Sting lv 49 (slot 9, not raw level 49).
        if let Some(sn) = state.hot_world.get_entity(player_id) {
            let _ = state.hot_world.set_vitals(player_id, sn.max_hp, sn.max_hp, sn.max_mp, sn.max_mp, sn.cp, sn.max_cp);
        }
        state.sessions.get_mut(&1).unwrap().combat.active_cast = None;
        state.sessions.get_mut(&1).unwrap().skill_reuse_until.clear();
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1018, (3, false));
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1018, false, &mut out);
        let land_ms = state.sessions.get(&1).unwrap().combat.active_cast.as_ref().expect("purify lv3 starts").land_at_ms;
        tick_combat(&world_data, &store, &mut state, land_ms, &mut out);
        assert!(
            state.sessions.get(&2).unwrap().effects.is_empty(),
            "Purify lv3 (cap 9) must cleanse Sting lv 49 because its abnormal slot level is 9"
        );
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
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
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
            target_is_valid(&state, 1, player_id, 1129, player_id, &semantic, false),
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
            target_is_valid(&state, 1, player_id, 1129, other_player_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));
        state.hot_world.set_flags(other_player_id, 0);
        assert!(matches!(
            target_is_valid(&state, 1, player_id, 1129, other_player_id, &semantic, false),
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
            target_is_valid(&state, 1, player_id, 1129, bot_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));

        // Dead summons/pets are killable but not attackable, so they must never be
        // consumed as corpse_mob targets (JS SkillExec requires attackable && dead).
        let dead_summon_id = insert_dead_summon_for_test(&mut state, mob_id);
        assert!(matches!(
            target_is_valid(&state, 1, player_id, 1129, dead_summon_id, &semantic, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        ));

        // Positive control: a dead attackable monster corpse is a valid corpse_mob target.
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = true;
        state.hot_world.set_flags(mob_id, 0);
        assert!(target_is_valid(&state, 1, player_id, 1129, mob_id, &semantic, false).is_ok());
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
            false,
            def,
            level_def,
            &semantic,
            true,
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
            false,
            def,
            level_def,
            &semantic,
            true,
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

    pub(super) fn base_test_cast(target_id: u32, landing_kind: CastLandingKind, power: f64) -> PlayerActiveCast {
        PlayerActiveCast {
            skill_id: 1011,
            skill_level: 1,
            target_id,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power,
            base_crit_rate: 0.0,
            magic_level: 0.0,
            level_depend: 0.0,
            rolls_magic_level: false,
            is_enemy_target: false,
            is_damage_skill: false,
            is_effect_skill: false,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            unlock_door_chance: 0.0,
            landing_kind,
            area_radius: 0.0,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_aura: false,
            force: false,
            is_seed_skill: false,
            lethal: None,
            is_resurrect_skill: false,
            resurrect_percent: 0.0,
            effect_range: 0.0,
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
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        }
    }

    #[cfg(feature = "bots")]
    #[test]
    fn incoming_companion_aid_obeys_roster_range_and_life_and_updates_both_worlds() {
        let (_, store, mut state, player, _) = mystic_test_world(500., -90400);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&root).unwrap();
        let mut b = bots::living_world::make_bot(&world, &[], &store, 888, "human", 0, Some(40), 1_000, 78).unwrap();
        let id = b.id;
        let target = id as u32;
        b.activity = "party_companion".into();
        b.phase = "hot".into();
        b.dead = false;
        b.hp = 20.;
        b.mp = 10.;
        let actor = state.hot_world.get_entity(player).unwrap();
        let mut spec = EntitySpec {
            entity_id: target, flags: FLAG_ALIVE, hp: 20., max_hp: b.max_hp as f32, mp: 10.,
            max_mp: b.max_mp as f32, cp: 5., max_cp: 100., hp_regen: 0., mp_regen: 0., cp_regen: 0.,
            x: actor.x+40., y: actor.y, z: actor.z, move_speed: 120., aggro_radius: 0.,
            aggro_eligible_at_ms: 0, lod_tier: 0,
        };
        state.hot_world.upsert_entity(spec).unwrap();
        state.sim.living.add_bot(b);
        let slot = state.sim.living.by_id[&id];
        state.sessions.get_mut(&1).unwrap().known_bots.insert(id);
        let rule = resolve_rule(1011, 1, "Heal", 50., 0., true, 600.);
        assert!(target_is_valid(&state, 1, player, 1011, target, &rule, true).is_err());
        let party_id = state.sim.parties.insert_test_party(player.into(), 0, &[(player.into(), "Player"), (id, "Companion")]);
        state.sessions.get_mut(&1).unwrap().party_id = Some(party_id);
        assert!(target_is_valid(&state, 1, player, 1011, target, &rule, false).is_ok());
        let mut out = Vec::new();
        let now = state.wall_clock.now_ms() + 100;
        let epoch=state.epoch_now_ms();
        bots::aid::memory::damaged(&mut state, 55555, id, epoch);
        // This first genuine cast must clear the five percent threshold.
        state.sim.living.bots[slot].max_hp = 1000.;
        state.hot_world.set_vitals(target,20.,1000.,10.,spec.max_mp,5.,100.);
        let mut cast = base_test_cast(target, CastLandingKind::HealStatic, 70.);
        cast.effect_range = 600.;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
        tick_player_skill_cast(&world, &store, &mut state, 1, player, true, now, &mut out);
        assert_eq!(state.sim.living.bots[slot].hp, 90.);
        assert_eq!(state.hot_world.get_entity(target).unwrap().hp, 90.);
        assert_eq!(state.sim.living.bots[slot].last_interaction(player.into()).map(|e|e.0),
            Some(bots::living_world::Interaction::Healed));

        let mut group = base_test_cast(player, CastLandingKind::ManaHeal, 35.);
        group.target_is_party = true;
        group.area_radius = 200.;
        apply_mana_restore(&mut state, 1, player, &group, now, &mut out);
        assert_eq!(state.sim.living.bots[slot].mp, 45.);
        assert_eq!(state.hot_world.get_entity(target).unwrap().mp, 45.);
        assert!(apply_skill_effect_to_target(&world, &store, &mut state, player, target, 1068, 3, now, false, &mut out));
        let effects = bots::aid::active(&state, target).unwrap();
        assert_eq!((effects[0].id, effects[0].level, effects[0].source_id), (1068, 3, player));
        assert!(!apply_skill_effect_to_target(&world, &store, &mut state, player, target, 1068, 1, now, false, &mut out));
        spec.x = actor.x + 800.;
        state.hot_world.set_position(target, spec.x, spec.y, spec.z);
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
        tick_player_skill_cast(&world, &store, &mut state, 1, player, true, now + 100, &mut out);
        assert_eq!(state.sim.living.bots[slot].hp, 90.);
        apply_mana_restore(&mut state, 1, player, &group, now, &mut out);
        assert_eq!(state.sim.living.bots[slot].mp, 45.);
        state.hot_world.set_position(target, actor.x, actor.y, actor.z);
        let chant = resolve_rule(1229, 1, "Chant of Life", 12., 15000., true, 1000.);
        assert!(bots::aid::allowed(&chant));
        assert!(apply_skill_effect_to_target(&world, &store, &mut state, player, target, 1229, 1, now, false, &mut out));
        let pulse = bots::aid::active(&state,target).unwrap().iter().find(|e|e.id==1229).unwrap().hot.unwrap();
        assert_eq!((pulse.amount,pulse.remaining), (12.,15));
        assert_eq!(state.sim.living.bots[slot].hp,90., "no immediate payment of a full HoT");
        state.hot_world.set_flags(target, 0);
        assert!(!bots::aid::in_range(&mut state,player,target,1000.));
        assert!(target_is_valid(&state, 1, player, 1011, target, &rule, true).is_err());
    }

    #[cfg(feature = "bots")]
    #[test]
    fn companion_death_and_resurrection_are_single_use_and_survive_checkpoint() {
        let (_, store, mut state, player, npc) = mystic_test_world(500., -90400);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&root).unwrap();
        let mut b = bots::living_world::make_bot(&world, &[], &store, 890, "human", 0,
            Some(40), 1_000, 78).unwrap();
        let id = b.id;
        let target = id as u32;
        b.phase = "hot".into();
        b.activity = "party_companion".into();
        b.hp = 20.;
        b.mp = 10.;
        b.karma = 100;
        let before = b.exp;
        let actor = state.hot_world.get_entity(player).unwrap();
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: target, flags: FLAG_ALIVE, hp: 20., max_hp: b.max_hp as f32, mp: 10.,
            max_mp: b.max_mp as f32, cp: 5., max_cp: 100., hp_regen: 0., mp_regen: 0., cp_regen: 0.,
            x: actor.x+40., y: actor.y, z: actor.z, move_speed: 120., aggro_radius: 0.,
            aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        state.sim.living.initialized = true;
        state.sim.living.add_bot(b);
        let slot = state.sim.living.by_id[&id];
        state.sessions.get_mut(&1).unwrap().known_bots.insert(id);
        let mut out = Vec::new();
        let now = state.wall_clock.now_ms() + 100;
        let epoch = state.epoch_now_ms();
        let rule = resolve_rule(1016, 1, "Resurrection", 50., 0., true, 600.);
        assert!(target_is_valid(&state, 1, player, 1016, target, &rule, false).is_err());
        assert_eq!(bots::apply_damage_to_bot(&mut state, npc, target, 1000, now,
            &mut out, Some((&world, &store)), None), 20);
        let b = &state.sim.living.bots[slot];
        assert!(b.dead && b.deaths == 1 && b.hp == 0.);
        assert!(b.respawn_at_ms >= epoch + 60_000);
        assert!(b.exp < before);
        let after = b.exp;
        let karma = b.karma;
        assert!(target_is_valid(&state, 1, player, 1016, target, &rule, false).is_err());
        let party = state.sim.parties.insert_test_party(player.into(), 0,
            &[(player.into(), "Player"), (id, "Companion")]);
        state.sessions.get_mut(&1).unwrap().party_id = Some(party);
        assert!(target_is_valid(&state, 1, player, 1016, target, &rule, false).is_ok());
        assert!(collect_mass_resurrect_targets(&state, player, 200.).contains(&target));
        state.sim.living.save_on_close(&world, &store, epoch);
        {
            let st = store.lock().unwrap();
            let d = st.fetch_character_death_experience(id).unwrap().unwrap();
            assert!(d.pending_restoration);
            assert_eq!((d.exp_before_death, d.exp_lost, d.exp_after_death), (before, before-after, after));
            let ch = st.character_by_id(id).unwrap();
            assert_eq!((ch.exp, ch.karma), (after, karma));
        }
        let mut cast = base_test_cast(target, CastLandingKind::None, 50.);
        cast.is_corpse_target = true;
        cast.is_resurrect_skill = true;
        cast.skill_id = 1016;
        cast.effect_range = 600.;
        cast.resurrect_percent = 50.;
        state.hot_world.set_position(target, actor.x + 800., actor.y, actor.z);
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
        tick_player_skill_cast(&world, &store, &mut state, 1, player, true, now, &mut out);
        assert!(state.sim.living.bots[slot].dead);
        state.hot_world.set_position(target, actor.x + 40., actor.y, actor.z);
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
        tick_player_skill_cast(&world, &store, &mut state, 1, player, true, now + 1, &mut out);
        let b = &state.sim.living.bots[slot];
        let expected = after + (before-after+1) / 2;
        assert!(!b.dead);
        assert_eq!(b.exp, expected);
        assert_eq!(b.hp, l2_cold_world_core::resurrect::respawn_hp(b.max_hp));
        let snap = state.hot_world.get_entity(target).unwrap();
        assert!(snap.flags & FLAG_ALIVE != 0);
        assert_eq!((snap.hp, snap.mp, snap.cp), (b.hp as f32, 10., 0.));
        assert_eq!(b.last_interaction(player.into()).map(|e|e.0), Some(bots::living_world::Interaction::Resurrected));
        assert!(!bots::revival::revive(&world, &mut state, player, target, 100., &mut out));
        for _ in 0..2 {
            state.sim.living.save_on_close(&world, &store, epoch + 20);
            let st = store.lock().unwrap();
            let d = st.fetch_character_death_experience(id).unwrap().unwrap();
            assert!(!d.pending_restoration && d.resolved_at.is_some());
            assert_eq!(d.resolution_reason, "resurrection");
            assert_eq!(d.death_sequence, 1);
            assert_eq!(st.character_by_id(id).unwrap().exp, expected);
        }
    }

    #[cfg(feature = "bots")]
    #[test]
    fn cp_heal_cp_damage_and_balance_life_party_contract() {
        use l2_world_data::zones::{TownZone, ZoneIndex, ZonePoint};
        let (mut world_data, store, mut state, p1, mob_id) = mystic_test_world(500.0, -90400);
        // Peace zone covering x in [-90380, -90300], y in [248000, 248100] (outside Giran Arena).
        let base_y = state.hot_world.get_entity(p1).unwrap().y as i32;
        let base_z = state.hot_world.get_entity(p1).unwrap().z as i32;
        world_data.zones = ZoneIndex {
            towns: vec![TownZone::new(
                "Test Peace Town".to_string(),
                1,
                true,
                None,
                None,
                false,
                vec![
                    ZonePoint { x: -90380, y: base_y - 50 },
                    ZonePoint { x: -90300, y: base_y - 50 },
                    ZonePoint { x: -90300, y: base_y + 50 },
                    ZonePoint { x: -90380, y: base_y + 50 },
                ],
            )],
            peace_zones: Vec::new(),
        };

        let p2 = add_second_player(&mut state, &store, &world_data, 2, "PartyTwo", 1000.0, 500.0);
        let p3 = add_second_player(&mut state, &store, &world_data, 3, "Outsider", 1000.0, 500.0);
        let p4 = add_second_player(&mut state, &store, &world_data, 4, "DeadMate", 1000.0, 500.0);
        let party_id = state.sim.parties.insert_test_party(
            i64::from(p1),
            0,
            &[
                (i64::from(p1), "Caster"),
                (i64::from(p2), "PartyTwo"),
                (i64::from(p4), "DeadMate"),
            ],
        );
        state.sessions.get_mut(&1).unwrap().party_id = Some(party_id);
        state.sessions.get_mut(&2).unwrap().party_id = Some(party_id);
        state.sessions.get_mut(&4).unwrap().party_id = Some(party_id);

        let now = state.wall_clock.now_ms() + 100;
        let _ = state.hot_world.set_vitals(p1, 200.0, 1000.0, 500.0, 500.0, 100.0, 500.0);
        let _ = state.hot_world.set_vitals(p2, 800.0, 1000.0, 500.0, 500.0, 100.0, 500.0);
        let _ = state.hot_world.set_vitals(p3, 100.0, 1000.0, 500.0, 500.0, 400.0, 500.0);
        let _ = state.hot_world.set_vitals(p4, 0.0, 1000.0, 500.0, 500.0, 0.0, 500.0);
        let p4_flags = state.hot_world.get_entity(p4).unwrap().flags;
        let _ = state.hot_world.set_flags(p4, p4_flags & !FLAG_ALIVE);
        // Position party member p2 right next to primary mob (-90400, base_y)
        let _ = state.hot_world.set_position(p2, -90400.0, base_y as f32, base_z as f32);
        let _ = state.hot_world.set_position(p4, -90400.0, base_y as f32, base_z as f32);

        // 1. combatPointHeal on self clamped to max_cp
        let mut out = Vec::new();
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p1, CastLandingKind::CombatPointHeal, 250.0));
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().cp, 350.0);

        // 2a. combatPointDamage AoE around attackable NPC (mob_id at -90400, base_y):
        //     - in-range (dist 50) peace-zone bot (karma 0, clan-war) MUST be skipped (no CP drain, no PvP flag)
        //     - in-range (dist 30) hostile PK bot (outside peace zone) MUST be splashed
        //     - out-of-range (dist 120) hostile PK bot MUST stay untouched
        //     - party member p2 (dist 0) MUST stay untouched
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 100;
        state.sim.player_clan_wars.insert((100, 200));
        let bot_peace: i64 = 900_001;
        let bot_near: i64 = 900_002;
        let bot_far: i64 = 900_003;
        super::bots::bot_visibility::insert_test_bot_with_cp(
            &mut state, &world_data, bot_peace, -90350, base_y, base_z, 400.0, 500.0, 0, 200,
        );
        super::bots::bot_visibility::insert_test_bot_with_cp(
            &mut state, &world_data, bot_near, -90430, base_y, base_z, 400.0, 500.0, 100, 0,
        );
        super::bots::bot_visibility::insert_test_bot_with_cp(
            &mut state, &world_data, bot_far, -90520, base_y, base_z, 400.0, 500.0, 100, 0,
        );
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.known_bots.insert(bot_peace);
            s.known_bots.insert(bot_near);
            s.known_bots.insert(bot_far);
        }
        // Set mob_id CP so primary attackable target also verifies CP damage.
        let _ = state.hot_world.set_vitals(mob_id, 500.0, 500.0, 0.0, 0.0, 500.0, 500.0);

        let mut dmg_cast = base_test_cast(mob_id, CastLandingKind::CombatPointDamage, 0.0);
        dmg_cast.skill_id = 320;
        dmg_cast.magic_skill = false;
        dmg_cast.is_enemy_target = true;
        dmg_cast.cp_damage_percent = 20.0;
        dmg_cast.area_radius = 80.0;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(dmg_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(mob_id).unwrap().cp, 400.0, "primary attackable target CP drained");
        assert_eq!(state.hot_world.get_entity(bot_near as u32).unwrap().cp, 300.0, "in-radius hostile bot splashed");
        assert_eq!(state.hot_world.get_entity(bot_far as u32).unwrap().cp, 400.0, "out-of-radius bot untouched");
        assert_eq!(state.hot_world.get_entity(p1).unwrap().cp, 350.0, "caster untouched");
        assert_eq!(state.hot_world.get_entity(p2).unwrap().cp, 100.0, "party member within 80 untouched");
        assert_eq!(
            state.hot_world.get_entity(bot_peace as u32).unwrap().cp,
            400.0,
            "peace-zone bot must be skipped by AoE CP damage"
        );
        assert_eq!(
            state.sessions.get(&1).unwrap().pvp_flag_until_ms,
            0,
            "peace-zone bot skip and PK bot splash must not set PvP flag"
        );

        // 2b. Non-attackable NPC as primary target must be ignored (no CP drain).
        let npc_id: u32 = 910_001;
        let mut friendly_tmpl = (*state.npc_world.npcs.get(&mob_id).unwrap().template).clone();
        friendly_tmpl.kind = "Npc".to_string();
        friendly_tmpl.name = "GuardlessNpc".to_string();
        state.npc_world.npcs.insert(
            npc_id,
            crate::game_server::npc_world::NpcInstance {
                id: npc_id,
                template: Arc::new(friendly_tmpl),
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
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_id,
                flags: FLAG_ALIVE,
                hp: 500.0,
                max_hp: 500.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 500.0,
                max_cp: 500.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: -90400.0,
                y: base_y as f32,
                z: base_z as f32,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let mut non_atk_cast = dmg_cast;
        non_atk_cast.target_id = npc_id;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(non_atk_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(
            state.hot_world.get_entity(npc_id).unwrap().cp,
            500.0,
            "non-attackable NPC primary target must not lose CP"
        );

        // 3. balanceLife balances living p1 (200/1000) & p2 (800/1000) -> 500 each;
        //    dead party member p4 stays at 0 and does NOT skew the living average;
        //    non-party player p3 stays at 100.
        let mut bal_cast = base_test_cast(p1, CastLandingKind::BalanceLife, 0.0);
        bal_cast.skill_id = 1335;
        bal_cast.target_is_party = true;
        bal_cast.area_radius = 1000.0;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(bal_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 500.0);
        assert_eq!(state.hot_world.get_entity(p2).unwrap().hp, 500.0);
        assert_eq!(
            state.hot_world.get_entity(p4).unwrap().hp,
            0.0,
            "dead party member must remain at 0 HP"
        );
        assert_eq!(
            state.hot_world.get_entity(p3).unwrap().hp,
            100.0,
            "non-party player must be excluded from balanceLife"
        );
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(2, frame) if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x0e))),
            "balanceLife must emit StatusUpdate to balanced party members"
        );
    }

    #[test]
    fn mana_restore_variants_and_gain_mp_contract() {
        let (world_data, store, mut state, p1, _mob_id) = mystic_test_world(500.0, -90400);
        let p2 = add_second_player(&mut state, &store, &world_data, 2, "ManaTarget", 1000.0, 500.0);
        let now = state.wall_clock.now_ms() + 100;
        let _ = state.hot_world.set_vitals(p1, 1000.0, 1000.0, 100.0, 500.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(p2, 1000.0, 1000.0, 100.0, 500.0, 0.0, 0.0);

        // manaHeal
        let mut out = Vec::new();
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p1, CastLandingKind::ManaHeal, 40.4));
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().mp, 140.0);

        // manaHealPercent (20% of 500 = 100)
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p1, CastLandingKind::ManaHealPercent, 20.0));
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().mp, 240.0);

        // manaRecharge without gain_mp (negative control)
        {
            let a1 = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a1.level = 20;
            let a2 = state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap();
            a2.level = 20;
            a2.combat.gain_mp = 0.0;
        }
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p2, CastLandingKind::ManaRecharge, 50.0));
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p2).unwrap().mp, 150.0);

        // manaRecharge with gain_mp = 22.0 (positive control)
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().combat.gain_mp = 22.0;
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p2, CastLandingKind::ManaRecharge, 50.0));
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p2).unwrap().mp, 222.0);

        // manaRecharge level-diff penalty when target_level - caster_level > 5 (diff=10 -> 50% of 50 = 25)
        {
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 10;
            let a2 = state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap();
            a2.level = 20;
            a2.combat.gain_mp = 0.0;
        }
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p2, CastLandingKind::ManaRecharge, 50.0));
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p2).unwrap().mp, 247.0);

        // manaHeal clamps to max_mp
        let _ = state.hot_world.set_vitals(p1, 1000.0, 1000.0, 490.0, 500.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p1, CastLandingKind::ManaHeal, 50.0));
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().mp, 500.0);

        // Passive skill 285 (gainMp) flows through stat_sources::compute_stat_additions
        let mut ch = store.lock().unwrap().character_by_id(i64::from(p2)).unwrap();
        ch.passive_skills.push((285, 1));
        let additions = super::super::stat_sources::compute_stat_additions(
            &world_data,
            &ch,
            &l2_hot_combat_core::EffectStatModifiers::default(),
            &[],
            now,
            &super::super::stat_sources::StatSituation::default(),
        );
        assert_eq!(additions.mods.gain_mp, 22.0);
    }

    #[test]
    fn heal_shot_multipliers_and_static_negative_control() {
        let (mut world_data, store, mut state, p1, _mob_id) = mystic_test_world(500.0, -90400);
        let now = state.wall_clock.now_ms() + 100;
        let mut out = Vec::new();

        // Plain heal (no shot)
        let _ = state.hot_world.set_vitals(p1, 100.0, 2000.0, 500.0, 500.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p1, CastLandingKind::Heal, 100.0));
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 200.0);

        // Spiritshot heal (1.3x) and consumes loaded shot
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.spiritshot_loaded = true;
            s.blessed_spiritshot_loaded = false;
            s.combat.active_cast = Some(base_test_cast(p1, CastLandingKind::Heal, 100.0));
        }
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 330.0);
        assert!(!state.sessions.get(&1).unwrap().spiritshot_loaded);

        // Blessed spiritshot heal (1.5x)
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.spiritshot_loaded = true;
            s.blessed_spiritshot_loaded = true;
            s.combat.active_cast = Some(base_test_cast(p1, CastLandingKind::Heal, 100.0));
        }
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 480.0);
        assert!(!state.sessions.get(&1).unwrap().blessed_spiritshot_loaded);

        // healStatic with blessed spiritshot MUST NOT be shot-boosted (negative control),
        // and the loaded shot is still cleared at landing.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.spiritshot_loaded = true;
            s.blessed_spiritshot_loaded = true;
            s.combat.active_cast = Some(base_test_cast(p1, CastLandingKind::HealStatic, 100.0));
        }
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 580.0);
        assert!(!state.sessions.get(&1).unwrap().blessed_spiritshot_loaded);

        // healPercent heals 10% of 2000 = 200 (not boosted) and clamps to max_hp
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.spiritshot_loaded = true;
            s.blessed_spiritshot_loaded = true;
            s.combat.active_cast = Some(base_test_cast(p1, CastLandingKind::HealPercent, 10.0));
        }
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 780.0);

        let _ = state.hot_world.set_vitals(p1, 1950.0, 2000.0, 500.0, 500.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(base_test_cast(p1, CastLandingKind::HealPercent, 10.0));
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 2000.0);

        // healCleanse (skill 1020) boosts instant heal with spiritshot AND removes matching poison debuff
        // Note: apply_skill_cleanse calls refresh_player_after_effect_change, which re-derives
        // max_hp from the persisted actor record, so start below the real max_hp to assert exact HP.
        add_test_skill(&mut world_data, 1020, "Vitalize", true, 600, 4000, 15000, 0, 1.0, (0, 0));
        let real_max_hp = state.hot_world.get_entity(p1).unwrap().max_hp;
        let _ = state
            .hot_world
            .set_vitals(p1, 10.0, real_max_hp, 500.0, 500.0, 0.0, 0.0);
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects.push(ActiveEffect {
                key: "poison".to_string(),
                category: "poison".to_string(),
                id: 1168,
                level: 1,
                kind: l2_hot_combat_core::EffectKind::Debuff,
                toggle: false,
                dispellable: true,
                stack_family: None,
                stack_order: 1.0,
                sequence: 1,
                expires_at_ms: Some(now + 60_000),
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                mana_dot: None,
                hot: None,
                mana_hot: None,
                name: "Poison".to_string(),
                source_id: p1,
                source_playable: false,
            });
            s.spiritshot_loaded = true;
            s.blessed_spiritshot_loaded = false;
            let mut hc_cast = base_test_cast(p1, CastLandingKind::HealCleanse, 10.0);
            hc_cast.skill_id = 1020;
            hc_cast.skill_level = 1;
            hc_cast.is_cleanse_skill = true;
            s.combat.active_cast = Some(hc_cast);
        }
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().hp, 23.0);
        assert!(
            state.sessions.get(&1).unwrap().effects.is_empty(),
            "healCleanse must still remove matching poison debuff"
        );
    }

    #[test]
    fn give_sp_skill_grants_and_saturates_sp_contract() {
        let (world_data, store, mut state, p1, _mob_id) = mystic_test_world(500.0, -90400);
        let now = state.wall_clock.now_ms() + 100;
        let before = store.lock().unwrap().character_by_id(i64::from(p1)).unwrap().sp;

        let mut sp_cast = base_test_cast(p1, CastLandingKind::GiveSp, 500.0);
        sp_cast.skill_id = 2167;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(sp_cast);
        let mut out = Vec::new();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);

        let after = store.lock().unwrap().character_by_id(i64::from(p1)).unwrap().sp;
        assert_eq!(after, before + 500);
        let pkts: Vec<Vec<u8>> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect();
        assert!(
            pkts.iter().any(|p| p.first() == Some(&0x04)),
            "giveSp must emit UserInfo"
        );
        assert!(
            pkts.iter().any(|p| p.first() == Some(&0x64)),
            "giveSp must emit system message"
        );

        // Saturation negative control
        {
            let mut st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(p1)).unwrap();
            st.record_experience(ch.id, ch.level, ch.exp, i64::MAX - 10, true).unwrap();
        }
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(sp_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(
            store.lock().unwrap().character_by_id(i64::from(p1)).unwrap().sp,
            i64::MAX
        );
    }

    #[test]
    fn recall_escape_town_pk_and_private_store_refusal() {
        let (world_data, store, mut state, p1, _mob_id) = mystic_test_world(500.0, -90400);
        let now = state.wall_clock.now_ms() + 100;
        let orig = state.hot_world.get_entity(p1).unwrap();
        let town_dest = respawn_coords(
            f64_to_i32(f64::from(orig.x)),
            f64_to_i32(f64::from(orig.y)),
            Some(f64_to_i32(f64::from(orig.z))),
        );

        // Negative control: private store blocks recall
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        let mut recall_cast = base_test_cast(p1, CastLandingKind::Recall, 0.0);
        recall_cast.skill_id = 1050;
        recall_cast.recall_where = RecallWhere::Town;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(recall_cast);
        let mut out = Vec::new();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        let after_refuse = state.hot_world.get_entity(p1).unwrap();
        assert_eq!(after_refuse.x, orig.x);
        assert_eq!(after_refuse.y, orig.y);
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(1, frame) if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x64))),
            "refused recall must send system message"
        );

        // Negative control: Olympiad spectator cannot cast self-skills or be recalled (Return / Party Return)
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        let self_sem = l2_skills_core::skill_rules::resolve_rule(1050, 1, "Return", 1.0, 0.0, false, -1.0);
        assert_eq!(self_sem.target, "self", "Return (1050) must be self-targeted");
        assert!(
            target_is_valid(&state, 1, p1, 1050, p1, &self_sem, false).is_ok(),
            "positive control: non-spectator self skill target must be valid"
        );
        state.sim.olympiad.spectators.insert(
            i64::from(p1),
            super::olympiad::OlympiadSpectator {
                match_id: Some(1),
                stadium_idx: 0,
                return_pos: (147_472, -55_232, -2_728, 0),
                observation_mode: true,
            },
        );
        assert_eq!(
            target_is_valid(&state, 1, p1, 1050, p1, &self_sem, false),
            Err(None),
            "spectator must be blocked from self-skills"
        );
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(recall_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        let after_spec = state.hot_world.get_entity(p1).unwrap();
        assert_eq!(after_spec.x, orig.x, "spectator must not be recalled out of stadium");
        assert_eq!(after_spec.y, orig.y, "spectator must not be recalled out of stadium");
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(1, frame) if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x64))),
            "refused spectator recall must send system message"
        );
        // Party Return (1255) targeting spectator must also skip teleporting the spectator.
        let mut party_spec_recall = recall_cast;
        party_spec_recall.skill_id = 1255;
        party_spec_recall.target_is_party = true;
        party_spec_recall.area_radius = 1000.0;
        out.clear();
        apply_skill_recall(&world_data, &store, &mut state, 1, p1, &party_spec_recall, &mut out);
        let after_party_spec = state.hot_world.get_entity(p1).unwrap();
        assert_eq!(after_party_spec.x, orig.x, "party recall must not pull spectator out of stadium");
        assert_eq!(after_party_spec.y, orig.y, "party recall must not pull spectator out of stadium");
        state.sim.olympiad.spectators.clear();
        assert!(
            target_is_valid(&state, 1, p1, 1050, p1, &self_sem, false).is_ok(),
            "cleared spectator must regain self skill validity"
        );

        // Positive control: normal Town recall teleports to town_dest
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(recall_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        let after_town = state.hot_world.get_entity(p1).unwrap();
        assert_eq!(after_town.x, town_dest.loc_x as f32);
        assert_eq!(after_town.y, town_dest.loc_y as f32);
        assert_eq!(after_town.z, town_dest.loc_z as f32);

        // Positive control: karma > 0 routes to a chaotic PK point (not town_dest)
        let _ = state.hot_world.set_position(p1, orig.x, orig.y, orig.z);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 500;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(recall_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        let after_pk = state.hot_world.get_entity(p1).unwrap();
        assert!(
            after_pk.x != town_dest.loc_x as f32 || after_pk.y != town_dest.loc_y as f32,
            "karma > 0 recall must route to a chaotic PK point"
        );

        // Positive + negative controls: Party Return (1255, radius 1000)
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;
        let _ = state.hot_world.set_position(p1, orig.x, orig.y, orig.z);
        let p2 = add_second_player(&mut state, &store, &world_data, 2, "ReturnMate", 1000.0, 500.0);
        let p3 = add_second_player(&mut state, &store, &world_data, 3, "FarMate", 1000.0, 500.0);
        let p4 = add_second_player(&mut state, &store, &world_data, 4, "StoreMate", 1000.0, 500.0);
        let _ = state.hot_world.set_position(p2, orig.x + 100.0, orig.y, orig.z);
        let _ = state.hot_world.set_position(p3, orig.x + 1500.0, orig.y, orig.z);
        let _ = state.hot_world.set_position(p4, orig.x + 50.0, orig.y, orig.z);
        state.sessions.get_mut(&4).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        let party_id = state.sim.parties.insert_test_party(
            i64::from(p1),
            0,
            &[
                (i64::from(p1), "Caster"),
                (i64::from(p2), "ReturnMate"),
                (i64::from(p3), "FarMate"),
                (i64::from(p4), "StoreMate"),
            ],
        );
        for cid in [1u64, 2, 3, 4] {
            state.sessions.get_mut(&cid).unwrap().party_id = Some(party_id);
        }
        let mut party_recall = recall_cast;
        party_recall.skill_id = 1255;
        party_recall.target_is_party = true;
        party_recall.area_radius = 1000.0;
        party_recall.cool_end_ms = now + 500;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(party_recall);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().x, town_dest.loc_x as f32);
        assert_eq!(state.hot_world.get_entity(p2).unwrap().x, town_dest.loc_x as f32);
        assert_eq!(state.hot_world.get_entity(p3).unwrap().x, orig.x + 1500.0);
        assert_eq!(state.hot_world.get_entity(p4).unwrap().x, orig.x + 50.0);
        assert!(
            state.sessions.get(&1).unwrap().combat.active_cast.is_none(),
            "recall reset must not be overwritten by cool_end_ms cast restore"
        );
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(4, frame) if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x64))),
            "private-store party member must receive refusal message"
        );

        // Negative control (op_not_territory): caster moving into a restricted territory mid-cast
        // is rejected at landing with a 0x64 system message and stays put.
        let _ = state.hot_world.set_position(p1, -114500.0, -249900.0, -2950.0);
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(recall_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        let after_jail = state.hot_world.get_entity(p1).unwrap();
        assert_eq!((after_jail.x, after_jail.y, after_jail.z), (-114500.0, -249900.0, -2950.0));
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(1, frame) if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x64))),
            "restricted territory recall refusal must send system message"
        );

        // Party Recall (1255) skips a party member inside a restricted territory while recalling an outside member.
        let _ = state.hot_world.set_position(p1, orig.x, orig.y, orig.z);
        let _ = state.hot_world.set_position(p2, orig.x + 100.0, orig.y, orig.z);
        let _ = state.hot_world.set_position(p4, -114500.0, -249900.0, -2950.0);
        state.sessions.get_mut(&4).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        let mut party_jail_recall = party_recall;
        party_jail_recall.area_radius = 1_000_000.0;
        out.clear();
        apply_skill_recall(&world_data, &store, &mut state, 1, p1, &party_jail_recall, &mut out);
        assert_eq!(state.hot_world.get_entity(p1).unwrap().x, town_dest.loc_x as f32);
        assert_eq!(state.hot_world.get_entity(p2).unwrap().x, town_dest.loc_x as f32);
        let after_p4 = state.hot_world.get_entity(p4).unwrap();
        assert_eq!((after_p4.x, after_p4.y, after_p4.z), (-114500.0, -249900.0, -2950.0));
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(4, frame) if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x64))),
            "restricted party member must receive refusal system message"
        );
    }

    #[test]
    fn mass_resurrect_1254_revives_dead_allies_within_200u_only() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real_world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let (_, store, mut state, caster_id, _mob_id) = mystic_test_world(500.0, -90400);
        let caster_snap = state.hot_world.get_entity(caster_id).unwrap();
        let (cx, cy, cz) = (caster_snap.x, caster_snap.y, caster_snap.z);
        let _ = state
            .hot_world
            .set_vitals(caster_id, caster_snap.hp, caster_snap.max_hp, 1000.0, 1000.0, 0.0, 500.0);
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.known_skills.insert(1254, (2, false));
            s.party_id = Some(30);
            let actor = s.actor.as_mut().unwrap();
            actor.clan_id = 10;
            actor.clan_ally_id = 20;
        }
        let add_dead = |state: &mut WorldState,
                        conn_id: u64,
                        name: &str,
                        clan_id: i64,
                        ally_id: i64,
                        party_id: Option<u64>,
                        dx: f32,
                        dy: f32|
         -> u32 {
            let pid = add_second_player(state, &store, &real_world, conn_id, name, 1000.0, 0.0);
            let snap = state.hot_world.get_entity(pid).unwrap();
            let _ = state.hot_world.set_flags(pid, snap.flags & !FLAG_ALIVE);
            let _ = state.hot_world.set_vitals(pid, 0.0, 1000.0, 200.0, 500.0, 0.0, 500.0);
            let _ = state.hot_world.set_position(pid, cx + dx, cy + dy, cz);
            let s = state.sessions.get_mut(&conn_id).unwrap();
            s.party_id = party_id;
            let a = s.actor.as_mut().unwrap();
            a.clan_id = clan_id;
            a.clan_ally_id = ally_id;
            pid
        };
        let same_party = add_dead(&mut state, 2, "HeadlessParty", 0, 0, Some(30), 100.0, 0.0);
        let same_clan = add_dead(&mut state, 3, "HeadlessClan", 10, 0, None, 0.0, 150.0);
        let same_ally = add_dead(&mut state, 4, "HeadlessAlly", 0, 20, None, -100.0, 0.0);
        let stranger = add_dead(&mut state, 5, "HeadlessOther", 99, 99, Some(99), 50.0, 50.0);
        let far_party = add_dead(&mut state, 6, "HeadlessFar", 0, 0, Some(30), 250.0, 0.0);
        // Living same-party player within 200u must stay untouched (no Revive packet).
        let living_party = add_second_player(&mut state, &store, &real_world, 7, "HeadlessAlive", 1000.0, 0.0);
        let _ = state.hot_world.set_vitals(living_party, 450.0, 1000.0, 200.0, 500.0, 0.0, 500.0);
        let _ = state.hot_world.set_position(living_party, cx + 60.0, cy, cz);
        state.sessions.get_mut(&7).unwrap().party_id = Some(30);

        let mut out = Vec::new();
        handle_skill_use_request(&real_world, &store, &mut state, 1, 1254, false, &mut out);
        let cast = state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .clone()
            .expect("mass resurrect 1254 must start casting");
        assert!(cast.is_resurrect_skill);
        assert_eq!(cast.target_id, caster_id);
        let land_ms = cast.land_at_ms;
        out.clear();
        tick_player_skill_cast(&real_world, &store, &mut state, 1, caster_id, true, land_ms, &mut out);
        // Accept ConfirmDlg (0xed) on eligible dead allies so the test verifies target selection.
        for pid in [same_party, same_clan, same_ally, stranger, far_party] {
            if let Some(&tconn) = state.char_to_conn.get(&i64::from(pid)) {
                if let Some(offer) = state.sessions.get(&tconn).and_then(|s| s.pending_resurrect) {
                    on_dlg_answer(
                        &real_world,
                        &store,
                        &mut state,
                        tconn,
                        CONFIRM_DLG_RESURRECT_MSG_ID,
                        1,
                        offer.requester_id,
                        &mut out,
                    );
                }
            }
        }

        for (label, pid) in [
            ("same_party", same_party),
            ("same_clan", same_clan),
            ("same_ally", same_ally),
        ] {
            let snap = state.hot_world.get_entity(pid).unwrap();
            assert_ne!(snap.flags & FLAG_ALIVE, 0, "{label} within 200u must revive");
            assert!((snap.hp - 700.0).abs() < 1.0, "{label} must revive at 70% HP");
        }
        for (label, pid) in [("stranger", stranger), ("far_party", far_party)] {
            let snap = state.hot_world.get_entity(pid).unwrap();
            assert_eq!(snap.flags & FLAG_ALIVE, 0, "{label} must remain dead");
        }
        let living_snap = state.hot_world.get_entity(living_party).unwrap();
        assert_ne!(living_snap.flags & FLAG_ALIVE, 0, "living party member stays alive");
        assert!((living_snap.hp - 450.0).abs() < 1.0, "living party member HP must not change");
        let revived_ids: Vec<u32> = out
            .iter()
            .filter_map(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else {
                    return None;
                };
                let body = &frame[2..];
                if body.first() == Some(&0x07) && body.len() >= 5 {
                    Some(u32::from_le_bytes([body[1], body[2], body[3], body[4]]))
                } else {
                    None
                }
            })
            .collect();
        assert!(revived_ids.contains(&same_party));
        assert!(revived_ids.contains(&same_clan));
        assert!(revived_ids.contains(&same_ally));
        assert!(!revived_ids.contains(&stranger));
        assert!(!revived_ids.contains(&far_party));
        assert!(!revived_ids.contains(&living_party));
    }

    #[cfg(feature = "bots")]
    #[test]
    fn lethal_strike_procs_on_normal_npc_and_player_and_is_guarded_on_raid_boss() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(10_000.0, -90400);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 76;
        // Find a deterministic seed where the first next_f64() roll is < 0.005 so SourceFormula procs.
        let winning_seed = (1u64..10_000)
            .find(|&seed| {
                let mut r = l2_hot_combat_core::CombatRng::new(seed);
                r.next_f64() < 0.005
            })
            .expect("winning seed");
        let mut lethal_cast = drain_cast(mob_id, 10.0);
        lethal_cast.skill_id = 344;
        lethal_cast.magic_skill = false;
        lethal_cast.uses_magic_formula = false;
        lethal_cast.is_drain_skill = false;
        lethal_cast.is_damage_skill = true;
        lethal_cast.magic_level = 76.0;
        lethal_cast.lethal = Some(l2_skills_core::skill_rules::LethalDef::SourceFormula);

        // Positive control 1: normal killable NPC drops to 1 HP.
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        let mut out = Vec::new();
        let outcome = try_apply_lethal_strike(
            &world_data,
            &store,
            &mut state,
            player_id,
            &lethal_cast,
            &mut out,
        )
        .expect("normal NPC must proc lethal strike");
        assert_eq!(outcome.hp_after, 1.0);
        assert_eq!(state.hot_world.get_entity(mob_id).unwrap().hp, 1.0);
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, f) if f.get(2) == Some(&0x0e))),
            "lethal strike must emit StatusUpdate"
        );

        // Negative control: guarded Raid Boss never suffers lethal even with winning RNG.
        let snap = state.hot_world.get_entity(mob_id).unwrap();
        let _ = state.hot_world.set_flags(mob_id, snap.flags | l2_hot_world_core::FLAG_RAID_BOSS);
        let _ = state.hot_world.set_vitals(mob_id, 10_000.0, 10_000.0, 0.0, 0.0, 0.0, 0.0);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        out.clear();
        assert!(
            try_apply_lethal_strike(&world_data, &store, &mut state, player_id, &lethal_cast, &mut out)
                .is_none(),
            "raid boss must be immune to lethal strike"
        );
        assert_eq!(state.hot_world.get_entity(mob_id).unwrap().hp, 10_000.0);

        // Positive control 2: player target drops both HP and CP to 1.0.
        let victim = add_second_player(&mut state, &store, &world_data, 2, "HeadlessVictim", 5000.0, 2000.0);
        lethal_cast.target_id = victim;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        out.clear();
        let p_outcome = try_apply_lethal_strike(
            &world_data,
            &store,
            &mut state,
            player_id,
            &lethal_cast,
            &mut out,
        )
        .expect("player must proc lethal strike");
        assert_eq!(p_outcome.hp_after, 1.0);
        assert_eq!(p_outcome.cp_after, 1.0);
        let vsnap = state.hot_world.get_entity(victim).unwrap();
        assert_eq!(vsnap.hp, 1.0);
        assert_eq!(vsnap.cp, 1.0);

        // Positive control 3: HalfKillChance on bot clamps CP against authoritative tracked.cp
        // rather than a stale lower hot_world snapshot CP.
        let bot_id = 300_001u32;
        super::bots::bot_visibility::seed_bot_with_tracked_cp_for_test(
            &world_data,
            &mut state,
            bot_id,
            70,
            4000.0,
            4000.0,
            50.0,
            500.0,
        );
        let mut half_cast = lethal_cast;
        half_cast.target_id = bot_id;
        half_cast.lethal = Some(l2_skills_core::skill_rules::LethalDef::HalfKillChance(5.0));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        out.clear();
        let h_outcome = try_apply_lethal_strike(
            &world_data,
            &store,
            &mut state,
            player_id,
            &half_cast,
            &mut out,
        )
        .expect("bot must proc HalfKillChance lethal");
        assert_eq!(h_outcome.hp_after, 2000.0);
        assert_eq!(h_outcome.cp_after, 500.0);
        let bsnap = state.hot_world.get_entity(bot_id).unwrap();
        assert_eq!(bsnap.hp, 2000.0);
        assert_eq!(
            bsnap.cp, 500.0,
            "bot lethal CP must preserve authoritative tracked CP (not stale snapshot CP)"
        );
        assert_eq!(
            super::bots::bot_visibility::bot_tracked_cp(&state, i64::from(bot_id)),
            Some(500.0)
        );
    }

    #[test]
    fn d3_heal_dispel_aggro_reflect_and_party_targets_contract() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let real_data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        if let Ok(full) = LoadedWorldData::load_from_dir(&real_data_dir) {
            world_data = full;
        }
        let now = state.wall_clock.now_ms();

        // 1. apply_skill_heal respects gainHpMul, healPercent, and clamp.
        let _ = state.hot_world.set_vitals(player_id, 500.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "test_gain_hp".to_string(),
            id: 9901,
            level: 1,
            name: "Gain HP Test".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![("gainHpMul".to_string(), 1.2)],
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
        let mut heal_cast = PlayerActiveCast {
            skill_id: 1011,
            skill_level: 1,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::None,
            target_id: player_id,
            hp_cost: 0.0,
            mp_cost: 0.0,
            power: 100.0,
            base_crit_rate: 0.0,
            magic_level: 1.0,
            level_depend: 0.0,
            rolls_magic_level: false,
            is_enemy_target: false,
            is_damage_skill: false,
            is_effect_skill: false,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            unlock_door_chance: 0.0,
            landing_kind: CastLandingKind::Heal,
            area_radius: 0.0,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_aura: false,
            force: false,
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
            land_at_ms: now,
            cool_end_ms: now,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        };
        let mut out = Vec::new();
        apply_skill_heal(&world_data, &store, &mut state, 1, player_id, &heal_cast, now, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 620.0, "gainHpMul 1.2 boosts 100 -> 120");

        // Negative control: HealStatic ignores gainHpMul and clamps to maxHp.
        heal_cast.landing_kind = CastLandingKind::HealStatic;
        heal_cast.power = 100.0;
        apply_skill_heal(&world_data, &store, &mut state, 1, player_id, &heal_cast, now, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 720.0, "healStatic ignores gainHpMul");
        heal_cast.landing_kind = CastLandingKind::HealPercent;
        heal_cast.power = 50.0;
        apply_skill_heal(&world_data, &store, &mut state, 1, player_id, &heal_cast, now, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 1000.0, "healPercent clamps to maxHp");

        // 2. target_reflect_skill_chance matches magic vs physic and excludes raid bosses.
        state.sessions.get_mut(&1).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "test_reflect".to_string(),
            id: 9902,
            level: 1,
            name: "Reflect Test".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: false,
            toggle: false,
            stats: vec![("reflectSkillMagic".to_string(), 30.0), ("reflectSkillPhysic".to_string(), 10.0)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: player_id,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: 2,
        });
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now), 30.0);
        assert_eq!(target_reflect_skill_chance(&state, player_id, false, now), 10.0);
        // Real equipped Infinity Cleaver (6612 -> skill 3582: +10% magic & physic) stacks on top of active buff
        let saved_slot = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().paperdoll[7];
        let saved_gear_refl = {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            let prev = (a.combat.gear_reflect_skill_magic, a.combat.gear_reflect_skill_physic);
            a.paperdoll[7] = PaperdollSlot {
                id: 99_6612,
                self_id: 6612,
                enchant: 0,
            };
            let sk = l2_items_core::equipment_skills::resolve_item(6612).expect("Infinity Cleaver");
            let res = l2_items_core::equipment_skills::stats_for(
                sk.skill_id,
                sk.level,
                l2_items_core::equipment_skills::EvalContext::default(),
            ).expect("3582 stats");
            for (k, v) in res.stats {
                if k == "reflectSkillMagic" { a.combat.gear_reflect_skill_magic = v; }
                if k == "reflectSkillPhysic" { a.combat.gear_reflect_skill_physic = v; }
            }
            prev
        };
        // Overwrite semantics: active buff (30% magic / 10% physic) overwrites equipped gear (10% / 10%).
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now), 30.0);
        assert_eq!(target_reflect_skill_chance(&state, player_id, false, now), 10.0);
        // Tick-order expiry: once now_ms >= expires_at_ms, buff drops immediately and reverts to gear (10%).
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now + 60_000), 10.0);
        assert_eq!(target_reflect_skill_chance(&state, player_id, false, now + 60_000), 10.0);
        // Gear-only reflect (no buff effects) still applies from paperdoll
        let saved_effs = std::mem::take(&mut state.sessions.get_mut(&1).unwrap().effects);
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now), 10.0);
        assert_eq!(target_reflect_skill_chance(&state, player_id, false, now), 10.0);
        // Multiple untyped reflectSkill buffs overwrite (last wins, overriding gear).
        for (idx, val) in [(9903, 15.0), (9904, 5.0)] {
            state.sessions.get_mut(&1).unwrap().effects.push(super::super::effects::ActiveEffect {
                key: format!("untyped_reflect_{idx}"),
                id: idx,
                level: 1,
                name: "Untyped Reflect".to_string(),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: false,
                toggle: false,
                stats: vec![("reflectSkill".to_string(), val)],
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: player_id,
                source_playable: false,
                expires_at_ms: Some(now + 60_000),
                sequence: idx as u64,
            });
        }
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now), 5.0);
        assert_eq!(target_reflect_skill_chance(&state, player_id, false, now), 5.0);
        assert_eq!(target_reflect_skill_chance_for_bucket(&state, player_id, 2, now), 5.0);
        let pflags = state.hot_world.get_entity(player_id).unwrap().flags;
        let _ = state.hot_world.set_flags(player_id, pflags | l2_hot_world_core::FLAG_RAID_BOSS);
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now), 0.0, "raid boss excluded from skill reflect");
        let _ = state.hot_world.set_flags(player_id, pflags);
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects = saved_effs;
            if let Some(a) = s.actor.as_mut() {
                a.paperdoll[7] = saved_slot;
                a.combat.gear_reflect_skill_magic = saved_gear_refl.0;
                a.combat.gear_reflect_skill_physic = saved_gear_refl.1;
            }
        }

        // 3. apply_skill_dispel (cancel) removes dispellable buffs and keeps non-dispellable ones.
        let mut cancel_cast = heal_cast.clone();
        cancel_cast.skill_id = 1056; // Cancel
        cancel_cast.skill_level = 1;
        cancel_cast.landing_kind = CastLandingKind::Cancel;
        // Ensure winning rolls for both cancel's land check (if < 100%) and the dispellable buff (75%).
        let mut cancel_seed = 1u64;
        for s in 1..2000u64 {
            let mut rng = l2_hot_combat_core::CombatRng::new(s);
            let r1 = rng.next_f64();
            let r2 = rng.next_f64();
            if r1 * 100.0 < 20.0 && r2 * 100.0 < 75.0 {
                cancel_seed = s;
                break;
            }
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(cancel_seed);
        let removed_cancel =
            apply_skill_dispel(&world_data, &store, &mut state, player_id, &cancel_cast, now, &mut out);
        assert!(removed_cancel >= 1, "cancel must remove dispellable buff (positive control)");
        assert!(
            !state.sessions.get(&1).unwrap().effects.iter().any(|e| e.key == "test_gain_hp"),
            "dispellable buff test_gain_hp must be removed by cancel"
        );
        assert!(
            state.sessions.get(&1).unwrap().effects.iter().any(|e| e.key == "test_reflect"),
            "non-dispellable effect must survive cancel"
        );

        // 3b. Real skill 342 (Touch of Death) has skill_type="cancel" with negate_stats
        // and must dispatch to deterministic negate (removing matching debuff).
        let mut shock_eff = state.sessions.get(&1).unwrap().effects[0].clone();
        shock_eff.key = "shock".to_string();
        shock_eff.category = "SHOCK".to_string();
        shock_eff.kind = l2_hot_combat_core::EffectKind::Debuff;
        shock_eff.dispellable = true;
        shock_eff.id = 100;
        state.sessions.get_mut(&1).unwrap().effects.push(shock_eff);
        let mut negate_cast = heal_cast.clone();
        negate_cast.skill_id = 342;
        negate_cast.skill_level = 1;
        negate_cast.landing_kind = CastLandingKind::Cancel;
        let mut negate_seed = 1u64;
        for s in 1..200u64 {
            let mut rng = l2_hot_combat_core::CombatRng::new(s);
            if rng.next_f64() * 100.0 < 40.0 {
                negate_seed = s;
                break;
            }
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(negate_seed);
        let removed_negate =
            apply_skill_dispel(&world_data, &store, &mut state, player_id, &negate_cast, now, &mut out);
        assert!(removed_negate >= 1, "skill 342 negate must remove matching shock debuff (positive control)");
        assert!(
            !state.sessions.get(&1).unwrap().effects.iter().any(|e| e.key == "shock"),
            "matching shock debuff must be removed by skill 342 negate"
        );
        // Non-dispellable reflect must still survive 342.
        assert!(
            state.sessions.get(&1).unwrap().effects.iter().any(|e| e.key == "test_reflect"),
            "non-dispellable effect must survive negate"
        );

        // 4. apply_skill_aggro applies scaled hate, partial reduce, caster removal, and full clear.
        let mut aggro_cast = heal_cast.clone();
        aggro_cast.target_id = mob_id;
        aggro_cast.landing_kind = CastLandingKind::AggroHate;
        aggro_cast.power = 100.0;
        apply_skill_aggro(&world_data, &store, &mut state, player_id, &aggro_cast, now, &mut out);
        let mob_lv = i64::from(state.npc_world.npcs.get(&mob_id).unwrap().template.level.max(1));
        let expected_hate = aggro_hate_for_skill(100, mob_lv) as f64;
        assert!(
            state.npc_world.npcs.get(&mob_id).unwrap().combat.is_some(),
            "aggro hate engages NPC"
        );
        assert!(
            (state.npc_world.get_npc_hate(mob_id, player_id) - expected_hate).abs() < 1e-6,
            "aggro hate must equal aggro_hate_for_skill(100, {mob_lv})={expected_hate}"
        );
        aggro_cast.landing_kind = CastLandingKind::AggroReduce;
        aggro_cast.power = 50.0;
        apply_skill_aggro(&world_data, &store, &mut state, player_id, &aggro_cast, now, &mut out);
        assert!(
            state.npc_world.npcs.get(&mob_id).unwrap().combat.is_some(),
            "partial aggro reduce keeps combat when hate remains > 0"
        );
        assert!(
            (state.npc_world.get_npc_hate(mob_id, player_id) - (expected_hate - 50.0)).abs() < 1e-6,
            "partial aggro reduce must subtract exactly 50 hate"
        );
        aggro_cast.power = 0.0;
        apply_skill_aggro(&world_data, &store, &mut state, player_id, &aggro_cast, now, &mut out);
        assert!(
            state.npc_world.npcs.get(&mob_id).unwrap().combat.is_none(),
            "aggro reduce 0 clears caster hate and ends solo NPC combat"
        );
        assert!(!state.npc_world.npc_hate.contains_key(&mob_id));
        // Re-engage, verify AggroRemove clears full hate table & FLAG_COMBAT.
        aggro_cast.landing_kind = CastLandingKind::AggroHate;
        aggro_cast.power = 100.0;
        apply_skill_aggro(&world_data, &store, &mut state, player_id, &aggro_cast, now, &mut out);
        aggro_cast.landing_kind = CastLandingKind::AggroRemove;
        aggro_cast.skill_id = 0;
        apply_skill_aggro(&world_data, &store, &mut state, player_id, &aggro_cast, now, &mut out);
        assert!(state.npc_world.npcs.get(&mob_id).unwrap().combat.is_none());
        assert!(!state.npc_world.npc_hate.contains_key(&mob_id));
        assert_eq!(
            state.hot_world.get_entity(mob_id).unwrap().flags & FLAG_COMBAT,
            0,
            "AggroRemove must clear FLAG_COMBAT via end_npc_fight"
        );

        // 4b. Bluff (358, AggroReduceChar + stun debuff) must still roll and land stun on an enemy player.
        let pvp_target = add_second_player(&mut state, &store, &world_data, 9, "HeadlessPvpBluff", 40.0, 0.0);
        let pvp_conn = *state.char_to_conn.get(&i64::from(pvp_target)).unwrap();
        let mut bluff_cast = heal_cast.clone();
        bluff_cast.skill_id = 358;
        bluff_cast.skill_level = 1;
        bluff_cast.target_id = pvp_target;
        bluff_cast.landing_kind = CastLandingKind::AggroReduceChar;
        bluff_cast.magic_skill = false;
        let mut bluff_seed = 1u64;
        for s in 1..256u64 {
            let mut rng = l2_hot_combat_core::CombatRng::new(s);
            if rng.next_f64() * 100.0 < 5.0 {
                bluff_seed = s;
                break;
            }
        }
        let saved_caster_lv = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().level;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 77;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(bluff_seed);
        apply_skill_aggro(&world_data, &store, &mut state, player_id, &bluff_cast, now, &mut out);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = saved_caster_lv;
        assert!(
            state
                .sessions
                .get(&pvp_conn)
                .unwrap()
                .effects
                .iter()
                .any(|e| e.key == "stun" || e.id == 358),
            "Bluff (358) must land its stun debuff on an enemy player in PvP"
        );

        // 5. party_member_targets includes caster and excludes out-of-range and dead party members.
        let ally = add_second_player(&mut state, &store, &world_data, 2, "HeadlessAlly", 500.0, 0.0);
        let ally_conn = *state.char_to_conn.get(&i64::from(ally)).unwrap();
        let pid = state.sim.parties.insert_test_party(
            i64::from(player_id),
            0,
            &[
                (i64::from(player_id), "HeadlessCaster"),
                (i64::from(ally), "HeadlessAlly"),
            ],
        );
        state.sessions.get_mut(&1).unwrap().party_id = Some(pid);
        state.sessions.get_mut(&ally_conn).unwrap().party_id = Some(pid);
        let psnap = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_position(ally, psnap.x + 50.0, psnap.y, psnap.z);
        assert_eq!(party_member_targets(&state, 1, player_id, 200.0).len(), 2);
        let _ = state.hot_world.set_position(ally, psnap.x + 500.0, psnap.y, psnap.z);
        assert_eq!(party_member_targets(&state, 1, player_id, 200.0).len(), 1);
        let _ = state.hot_world.set_position(ally, psnap.x + 50.0, psnap.y, psnap.z);
        let aflags = state.hot_world.get_entity(ally).unwrap().flags;
        let _ = state.hot_world.set_flags(ally, aflags & !FLAG_ALIVE);
        assert_eq!(party_member_targets(&state, 1, player_id, 200.0).len(), 1, "dead party member excluded");

        // 6. C4 p_reflect_skill does NOT reflect raw skill HP damage; target takes damage
        // while caster takes 0 reflected HP damage (only abnormal effects reflect).
        let _ = state.hot_world.set_flags(ally, aflags | FLAG_ALIVE);
        let _ = state.hot_world.set_vitals(player_id, 1000.0, 1000.0, 500.0, 500.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(ally, 1000.0, 1000.0, 500.0, 500.0, 0.0, 0.0);
        state.sessions.get_mut(&ally_conn).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "mirror_100".to_string(),
            id: 9906,
            level: 1,
            name: "Mirror 100".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: false,
            toggle: false,
            stats: vec![("reflectSkillMagic".to_string(), 100.0)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: ally,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: 3,
        });
        let mut dmg_cast = heal_cast.clone();
        dmg_cast.skill_id = 1177;
        dmg_cast.skill_level = 1;
        dmg_cast.magic_skill = true;
        dmg_cast.is_damage_skill = true;
        dmg_cast.is_enemy_target = true;
        dmg_cast.target_id = ally;
        dmg_cast.power = 200.0;
        dmg_cast.rolls_magic_level = false;
        let mut dmg_reflected = false;
        let _ = apply_skill_damage(
            &world_data,
            &store,
            &mut state,
            1,
            player_id,
            &dmg_cast,
            now,
            &mut dmg_reflected,
            &mut out,
        );
        assert!(!dmg_reflected, "p_reflect_skill must NOT reflect raw skill damage");
        assert!(state.hot_world.get_entity(ally).unwrap().hp < 1000.0, "target must take unreflected spell damage");
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 1000.0, "caster must take 0 reflected spell damage");

        // 7a. Peace-zone negative control: Mass Warrior Bane (1344) inside Giran peace zone
        // MUST NOT dispel a nearby bystander player's buffs.
        state.sessions.get_mut(&1).unwrap().party_id = None;
        state.sessions.get_mut(&ally_conn).unwrap().party_id = None;
        state.sim.parties = super::party::PartyRegistry::default();
        if let Some(a) = state.sessions.get_mut(&1).unwrap().actor.as_mut() {
            a.clan_id = 0;
            a.clan_ally_id = 0;
        }
        if let Some(a) = state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut() {
            a.clan_id = 0;
            a.clan_ally_id = 0;
        }
        let make_haste = |seq: u64, exp: u64| super::super::effects::ActiveEffect {
            key: "haste_test".to_string(),
            id: 1086,
            level: 2,
            name: "Haste".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: Some("pAtkSpeedUp".to_string()),
            stack_order: 2.0,
            dispellable: true,
            toggle: false,
            stats: vec![("pAtkSpdMul".to_string(), 1.33)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: player_id,
            source_playable: false,
            expires_at_ms: Some(exp),
            sequence: seq,
        };
        let mut mass_bane = heal_cast.clone();
        mass_bane.skill_id = 1344;
        mass_bane.skill_level = 1;
        mass_bane.magic_skill = true;
        mass_bane.is_enemy_target = true;
        mass_bane.target_id = player_id; // self-centered aura!
        mass_bane.area_radius = 300.0;
        mass_bane.landing_kind = CastLandingKind::Bane;
        state.sessions.get_mut(&ally_conn).unwrap().effects.retain(|e| e.key != "mirror_100");
        state.sessions.get_mut(&ally_conn).unwrap().effects.push(make_haste(9, now + 60_000));
        let _ = state.hot_world.set_position(player_id, 83400.0, 147943.0, -3404.0);
        let _ = state.hot_world.set_position(ally, 83440.0, 147943.0, -3404.0);
        assert!(
            super::pvp::is_peace_zone_blocked(
                &world_data,
                (83400.0, 147943.0, -3404.0),
                (83440.0, 147943.0, -3404.0),
            ),
            "Giran town coordinates must be inside a peace zone"
        );
        assert_eq!(
            apply_skill_dispel(&world_data, &store, &mut state, player_id, &mass_bane, now, &mut out),
            0,
            "Mass Warrior Bane must NOT dispel bystanders inside a peace zone"
        );
        assert!(
            state.sessions.get(&ally_conn).unwrap().effects.iter().any(|e| e.key == "haste_test"),
            "peace-zone bystander must keep pAtkSpeedUp"
        );
        state.sessions.get_mut(&ally_conn).unwrap().effects.retain(|e| e.key != "haste_test");

        // 7b. Mass Warrior Bane (1344) aura dispel removes pAtkSpeedUp from nearby enemy
        // outside peace zones without dispelling the caster (or counting expired effects).
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        assert!(
            !super::pvp::is_peace_zone_blocked(
                &world_data,
                (100_000.0, 100_000.0, -3500.0),
                (100_040.0, 100_000.0, -3500.0),
            ),
            "wilderness coordinates must be outside peace zones"
        );
        state.sessions.get_mut(&1).unwrap().effects.push(make_haste(10, now + 60_000));
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = now + 20_000;
        state.sessions.get_mut(&ally_conn).unwrap().effects.push(make_haste(11, now + 60_000));
        // Also attach an already-expired buff to verify expired filtering.
        let mut expired_buff = make_haste(12, now.saturating_sub(1));
        expired_buff.key = "expired_dummy".to_string();
        expired_buff.stack_family = Some("SpeedUp".to_string());
        state.sessions.get_mut(&ally_conn).unwrap().effects.push(expired_buff);
        let mut bane_removed = 0usize;
        for _ in 0..32 {
            bane_removed = apply_skill_dispel(
                &world_data, &store, &mut state, player_id, &mass_bane, now, &mut out,
            );
            if bane_removed > 0 {
                break;
            }
        }
        assert_eq!(bane_removed, 1, "Mass Warrior Bane must remove exactly the 1 active pAtkSpeedUp (ignoring expired buff)");
        assert!(
            state.sessions.get(&1).unwrap().effects.iter().any(|e| e.key == "haste_test"),
            "Mass Warrior Bane must NOT dispel the caster"
        );
        assert!(
            !state.sessions.get(&ally_conn).unwrap().effects.iter().any(|e| e.key == "haste_test"),
            "Mass Warrior Bane must dispel nearby enemy pAtkSpeedUp"
        );

        // 8. Bluff (358) has RemoveTarget + TurnBack and clears both player target and NPC attacking an ally.
        let sem_358 = resolve_rule(358, 1, "Bluff", 90.0, 9000.0, false, 40.0);
        assert!(sem_358.remove_target && sem_358.turn_back);
        state.sessions.get_mut(&ally_conn).unwrap().target_id = Some(player_id as i32);
        apply_target_disruptions(&mut state, player_id, ally, true, true, false, now, &mut out);
        assert_eq!(state.sessions.get(&ally_conn).unwrap().target_id, None, "Bluff clears player target");
        let mob_id = *state.npc_world.npcs.keys().next().expect("at least one npc");
        if let Some(npc) = state.npc_world.npcs.get_mut(&mob_id) {
            npc.dead = false;
            npc.combat = Some(super::npc_world::NpcCombatState {
                target_id: ally,
                combat_start_at_ms: now,
                combat_active_at_ms: now,
                swing_end_ms: 0,
                pending_hit: None,
                unreachable_since_ms: None,
            });
        }
        apply_target_disruptions(&mut state, player_id, mob_id, true, false, false, now, &mut out);
        assert!(state.npc_world.npcs.get(&mob_id).unwrap().combat.is_none(), "Bluff/Shield Slam clears NPC attacking ally");

        // 9. collect_hostile_aoe_targets respects peace zone, party, hostility/force, arena opponents, and summons.
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_600.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&1).unwrap().party_id = None;
        state.sessions.get_mut(&ally_conn).unwrap().party_id = None;
        // Unflagged white bystander is excluded unless force=true on explicit primary target.
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = 0;
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, ally, 150.0, false, Some(ally), now).contains(&ally),
            "unflagged white player must not be hit by non-forced AoE"
        );
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, ally, 150.0, true, None, now).contains(&ally),
            "unflagged white bystander must not be splashed even with force=true on another target"
        );
        assert!(
            collect_hostile_aoe_targets(&world_data, &state, player_id, ally, 150.0, true, Some(ally), now).contains(&ally),
            "forced explicit primary target must be included"
        );
        // Self-centered aura (origin_id == caster_id) with force=true recovers session.target_id.
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&1).unwrap().target_id = Some(ally as i32);
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&ally),
            "non-forced aura must NOT hit unflagged selected target"
        );
        assert!(
            collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, true, None, now).contains(&ally),
            "forced aura must hit unflagged selected target via session.target_id"
        );
        state.sessions.get_mut(&1).unwrap().target_id = None;
        let _ = state.hot_world.set_position(ally, 100_600.0, 100_000.0, -3500.0);
        // Flagged hostile target: excluded outside aura radius, included at ranged area origin (361).
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = now + 20_000;
        assert!(!collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&ally));
        assert!(collect_hostile_aoe_targets(&world_data, &state, player_id, ally, 150.0, false, Some(ally), now).contains(&ally));
        // Party protection excludes party member even when flagged at origin.
        state.sessions.get_mut(&1).unwrap().party_id = Some(77);
        state.sessions.get_mut(&ally_conn).unwrap().party_id = Some(77);
        assert!(!collect_hostile_aoe_targets(&world_data, &state, player_id, ally, 150.0, true, Some(ally), now).contains(&ally));
        state.sessions.get_mut(&1).unwrap().party_id = None;
        state.sessions.get_mut(&ally_conn).unwrap().party_id = None;
        // Enemy player summon is included when owner is hostile; caster's own summon is excluded.
        let summon_id = mob_id;
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(summon_id);
        let _ = state.hot_world.set_position(summon_id, 100_040.0, 100_000.0, -3500.0);
        let mk_summon = |owner: i64| {
            super::summon::SummonState::new_servitor(
                owner,
                1276,
                super::summon::SummonControlMode::Idle,
                true,
                60_000,
                60_000,
                1000,
                1000,
                0,
                0,
                0,
                0,
                0,
                0,
            )
        };
        state.npc_world.summons.insert(summon_id, mk_summon(i64::from(ally)));
        assert!(
            collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&summon_id),
            "hostile player's summon must be included in hostile AoE targets"
        );
        state.npc_world.summons.insert(summon_id, mk_summon(i64::from(player_id)));
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, true, Some(summon_id), now).contains(&summon_id),
            "caster's own summon must never be targeted by hostile AoE"
        );
        state.npc_world.summons.remove(&summon_id);
        // Ephemeral arena duel opponent is included inside AoE radius when entered_arena is true.
        let opp_id = 0x7000_0001u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: opp_id,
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
            x: 73_000.0,
            y: 142_660.0,
            z: -3_700.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let _ = state.hot_world.set_position(player_id, 73_000.0, 142_620.0, -3_700.0);
        state.arena_duel = Some(super::arena::ActiveArenaDuel {
            state: l2_hot_world_core::arena::ArenaDuelState::Fighting,
            player_id,
            char_id: i64::from(player_id),
            opponent_id: opp_id,
            opponent_name: "DuelBot".to_string(),
            opponent_level: 40,
            opponent_class_id: 0,
            opponent_race: 0,
            opponent_sex: 0,
            opponent_max_hp: 1000.0,
            opponent_max_mp: 100.0,
            opponent_max_cp: 0.0,
            opponent_cp: 0.0,
            entered_arena: true,
            prepared_at_ms: now,
            buff_mode: super::arena::ArenaBuffMode::None,
            arena_death: false,
            return_pos: None,
        });
        assert!(
            collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&opp_id),
            "entered Giran Arena duel opponent must be included in hostile AoE targets"
        );
        state.arena_duel = None;
        // Aura AoE splashing a flagged player must PvP-flag the caster.
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&1).unwrap().pvp_flag_until_ms = 0;
        let mut aura_dmg = heal_cast.clone();
        aura_dmg.skill_id = 347;
        aura_dmg.skill_level = 1;
        aura_dmg.target_id = player_id;
        aura_dmg.magic_skill = false;
        aura_dmg.is_enemy_target = true;
        aura_dmg.is_damage_skill = true;
        aura_dmg.is_aura = true;
        aura_dmg.area_radius = 150.0;
        aura_dmg.power = 50.0;
        let _ = apply_skill_damage(&world_data, &store, &mut state, 1, player_id, &aura_dmg, now, &mut false, &mut out);
        assert!(
            state.sessions.get(&1).unwrap().pvp_flag_until_ms > now,
            "aura AoE hitting a flagged secondary player must PvP-flag the caster"
        );
        // Open Giran Arena PvP (white players, no active duel) includes both opponent and opponent's summon.
        // Revive the reused mob_id first because the preceding aura_dmg test hit it in the field.
        if let Some(npc) = state.npc_world.npcs.get_mut(&summon_id) {
            npc.dead = false;
        }
        if let Some(snap) = state.hot_world.get_entity(summon_id) {
            let _ = state.hot_world.set_flags(summon_id, snap.flags | FLAG_ALIVE);
            let _ = state
                .hot_world
                .set_vitals(summon_id, snap.max_hp, snap.max_hp, snap.mp, snap.max_mp, 0.0, 0.0);
        }
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = 0;
        let _ = state.hot_world.set_position(player_id, 73_000.0, 142_620.0, -3_700.0);
        let _ = state.hot_world.set_position(ally, 73_000.0, 142_660.0, -3_700.0);
        let _ = state.hot_world.set_position(summon_id, 73_000.0, 142_660.0, -3_700.0);
        state.npc_world.summons.insert(summon_id, mk_summon(i64::from(ally)));
        let arena_targets = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now);
        assert!(arena_targets.contains(&ally), "open Giran Arena white opponent must be hit by non-forced AoE");
        assert!(arena_targets.contains(&summon_id), "open Giran Arena white opponent summon must be hit by non-forced AoE");
        // Mutual clan war includes unflagged white opponent & summon; one-sided war excludes them.
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(summon_id, 100_040.0, 100_000.0, -3500.0);
        let prev_clan_a = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().clan_id;
        let prev_clan_b = state.sessions.get(&ally_conn).unwrap().actor.as_ref().unwrap().clan_id;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 9101;
        state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut().unwrap().clan_id = 9102;
        state.sim.player_clan_wars.insert((9101, 9102));
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&ally),
            "one-sided clan war must NOT make white opponent auto-targetable by non-forced AoE"
        );
        state.sim.player_clan_wars.insert((9102, 9101));
        let war_targets = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now);
        assert!(war_targets.contains(&ally), "mutual clan war opponent must be hit by non-forced AoE");
        assert!(war_targets.contains(&summon_id), "mutual clan war opponent summon must be hit by non-forced AoE");
        state.sim.player_clan_wars.remove(&(9101, 9102));
        state.sim.player_clan_wars.remove(&(9102, 9101));
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = prev_clan_a;
        state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut().unwrap().clan_id = prev_clan_b;
        // Active Olympiad match checks opponent owner_id (not summon entity id nid).
        state.sim.olympiad.matches.push(super::olympiad::OlympiadMatch {
            id: 777,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 0,
            char_a_id: i64::from(player_id),
            char_b_id: i64::from(ally),
            return_a: (100_000, 100_000, -3500, 0),
            return_b: (100_040, 100_000, -3500, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: now,
            started_epoch_ms: 0,
            phase: super::olympiad::OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        });
        let oly_targets = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now);
        assert!(oly_targets.contains(&ally), "active Olympiad opponent must be hit by non-forced AoE");
        assert!(oly_targets.contains(&summon_id), "active Olympiad opponent summon must be hit using owner_id");
        // Same-clan/same-ally opponents (and their summons) remain targetable in active Olympiad
        // and open Giran Arena (matching is_auto_attackable / target_is_valid), while staying
        // protected from non-forced AoE and forced splash outside arena/Olympiad.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 9201;
        state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut().unwrap().clan_id = 9201;
        state.sessions.get_mut(&1).unwrap().party_id = Some(88);
        state.sessions.get_mut(&ally_conn).unwrap().party_id = Some(88);
        let oly_same_clan_targets = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now);
        assert!(oly_same_clan_targets.contains(&ally), "active Olympiad must allow hitting same-clan/same-party opponent");
        assert!(oly_same_clan_targets.contains(&summon_id), "active Olympiad must allow hitting same-clan/same-party opponent summon");
        state.sim.olympiad.matches.retain(|m| m.id != 777);
        // Open Giran Arena: same clan & same ally are targetable (white), same party stays protected.
        let _ = state.hot_world.set_position(player_id, 73_000.0, 142_620.0, -3_700.0);
        let _ = state.hot_world.set_position(ally, 73_000.0, 142_660.0, -3_700.0);
        let _ = state.hot_world.set_position(summon_id, 73_000.0, 142_660.0, -3_700.0);
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&ally),
            "open Giran Arena must still protect same-party member"
        );
        state.sessions.get_mut(&1).unwrap().party_id = None;
        state.sessions.get_mut(&ally_conn).unwrap().party_id = None;
        let arena_same_clan = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now);
        assert!(arena_same_clan.contains(&ally), "open Giran Arena must allow hitting same-clan opponent");
        assert!(arena_same_clan.contains(&summon_id), "open Giran Arena must allow hitting same-clan opponent summon");
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 9201;
        state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut().unwrap().clan_id = 9202;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_ally_id = 555;
        state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut().unwrap().clan_ally_id = 555;
        let arena_same_ally = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now);
        assert!(arena_same_ally.contains(&ally), "open Giran Arena must allow hitting same-ally opponent");
        assert!(arena_same_ally.contains(&summon_id), "open Giran Arena must allow hitting same-ally opponent summon");
        // Wilderness: same-ally flagged player is excluded from non-forced AoE and forced splash,
        // yet included as an explicit Ctrl-forced primary target (matching target_is_valid).
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(summon_id, 100_040.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = now + 20_000;
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&ally),
            "wilderness non-forced AoE must protect flagged same-ally member"
        );
        assert!(
            !collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, true, None, now).contains(&ally),
            "wilderness forced splash must protect flagged same-ally member"
        );
        assert!(
            collect_hostile_aoe_targets(&world_data, &state, player_id, ally, 150.0, true, Some(ally), now).contains(&ally),
            "wilderness explicit Ctrl-forced primary same-ally target must be included"
        );
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = 0;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = prev_clan_a;
        state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut().unwrap().clan_id = prev_clan_b;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_ally_id = 0;
        state.sessions.get_mut(&ally_conn).unwrap().actor.as_mut().unwrap().clan_ally_id = 0;
        state.npc_world.summons.remove(&summon_id);
        // Peace zone excludes bystander.
        let _ = state.hot_world.set_position(player_id, 83400.0, 147943.0, -3404.0);
        let _ = state.hot_world.set_position(ally, 83440.0, 147943.0, -3404.0);
        assert!(!collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, false, None, now).contains(&ally));

        // 10. apply_skill_dispel reads player actor.combat.cancel_vuln_mul (passive/gear, even with empty buff vuln).
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&ally_conn).unwrap().effects.clear();
        state.sessions.get_mut(&ally_conn).unwrap().effects.push(make_haste(99, now + 60_000));
        if let Some(a) = state.sessions.get_mut(&ally_conn).and_then(|s| s.actor.as_mut()) {
            a.combat.cancel_vuln_mul = 0.0;
        }
        let mut cancel_cast = heal_cast.clone();
        cancel_cast.skill_id = 1056;
        cancel_cast.skill_level = 1;
        cancel_cast.magic_skill = true;
        cancel_cast.is_enemy_target = true;
        cancel_cast.target_id = ally;
        cancel_cast.area_radius = 0.0;
        cancel_cast.landing_kind = CastLandingKind::Cancel;
        assert_eq!(apply_skill_dispel(&world_data, &store, &mut state, player_id, &cancel_cast, now, &mut out), 0);
        assert!(state.sessions.get(&ally_conn).unwrap().effects.iter().any(|e| e.key == "haste_test"));

        // 11. Bluff heading turns target back to caster (both behind & front casts), emits 0x62+0x63,
        // and reflected self disruption clears target & flips heading when allow_self=true.
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.head = 0;
        }
        if let Some(a) = state.sessions.get_mut(&ally_conn).and_then(|s| s.actor.as_mut()) {
            a.head = 0;
        }
        out.clear();
        apply_target_disruptions(&mut state, player_id, ally, false, true, false, now, &mut out);
        assert_eq!(state.sessions.get(&ally_conn).unwrap().actor.as_ref().unwrap().head, 0, "behind Bluff keeps back to caster");
        let pkts = packets_of(&out);
        let sent_opcodes: Vec<u8> = pkts.iter().filter_map(|d| d.first().copied()).collect();
        assert!(sent_opcodes.contains(&0x62) && sent_opcodes.contains(&0x63), "must emit BeginRotation(0x62) + StopRotation(0x63)");
        let stop_pkt = pkts.iter().find(|d| d.first() == Some(&0x63)).unwrap().clone();
        assert_eq!(i32::from_le_bytes([stop_pkt[5], stop_pkt[6], stop_pkt[7], stop_pkt[8]]), 0);
        assert_eq!(i32::from_le_bytes([stop_pkt[9], stop_pkt[10], stop_pkt[11], stop_pkt[12]]), 65535);
        // Front cast: target faces caster (32768) -> turns back to caster (0).
        if let Some(a) = state.sessions.get_mut(&ally_conn).and_then(|s| s.actor.as_mut()) {
            a.head = 32_768;
        }
        out.clear();
        apply_target_disruptions(&mut state, player_id, ally, false, true, false, now, &mut out);
        assert_eq!(state.sessions.get(&ally_conn).unwrap().actor.as_ref().unwrap().head, 0, "front Bluff turns back to caster");
        let begin_pkt = packets_of(&out).into_iter().find(|d| d.first() == Some(&0x62)).unwrap();
        assert_eq!(i32::from_le_bytes([begin_pkt[5], begin_pkt[6], begin_pkt[7], begin_pkt[8]]), 32_768);
        assert_eq!(i32::from_le_bytes([begin_pkt[13], begin_pkt[14], begin_pkt[15], begin_pkt[16]]), 65535);
        // Reflected self disruption: allow_self=false no-ops; allow_self=true clears target & flips heading.
        state.sessions.get_mut(&1).unwrap().target_id = Some(ally as i32);
        apply_target_disruptions(&mut state, player_id, player_id, true, true, false, now, &mut out);
        assert_eq!(state.sessions.get(&1).unwrap().target_id, Some(ally as i32));
        apply_target_disruptions(&mut state, player_id, player_id, true, true, true, now, &mut out);
        assert_eq!(state.sessions.get(&1).unwrap().target_id, None);
        assert_eq!(state.sessions.get(&1).unwrap().actor.as_ref().unwrap().head, 32_768);

        // 12. Elemental Seed cross-element refresh keeps earlier effect alive & 4th-seed eviction removes stale icon.
        let mut seed_world = LoadedWorldData::minimal_builtin();
        for (sid, name) in [(1285u32, "Seed of Fire"), (1286, "Seed of Water"), (1287, "Seed of Wind")] {
            seed_world.add_test_skill(
                crate::data_loader::SkillDef {
                    self_id: sid,
                    name: name.to_string(),
                    passive: false,
                    spell: true,
                    distance: 600,
                    hit_time: 4000,
                    reuse: 3_600_000,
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
                    level_defs: vec![crate::data_loader::SkillLevelDef {
                        level: 1,
                        power: 1.0,
                        mp: 250.0,
                        mp_consume1: 50.0,
                        mp_consume2: 200.0,
                        hp: 0.0,
                        magic_level: None,
                        item_id: 0,
                        item_count: 0,
                        item_count_ot: 0,
                        npc_id: 0,
                        reuse: None,
                    }],
                },
            );
        }
        state.sessions.get_mut(&1).unwrap().elemental_seeds.clear();
        state.sessions.get_mut(&1).unwrap().effects.clear();
        apply_elemental_seed(&seed_world, &store, &mut state, player_id, player_id, 1285, 1, 10_000, &mut out);
        apply_elemental_seed(&seed_world, &store, &mut state, ally, player_id, 1286, 1, 14_000, &mut out);
        {
            let s = state.sessions.get(&1).unwrap();
            assert_eq!(s.elemental_seeds.iter().map(|(_, e)| *e).collect::<Vec<_>>(), vec![19_000, 19_000]);
            let fire_exp = s.effects.iter().find(|e| e.id == 1285).and_then(|e| e.expires_at_ms);
            assert_eq!(fire_exp, Some(19_000), "cross-element seed refresh must extend 1285 visual expiry");
        }
        // At t=15_000 (past original 1285 expiry of 15_000), sync must keep both fire and water.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            super::effects::sync_elemental_seeds_with_effects(&mut s.elemental_seeds, &s.effects, 15_000);
            assert_eq!(s.elemental_seeds.len(), 2);
        }
        // Stack up to 8 elemental seeds (required for Symphony of Noblesse 1327);
        // the 9th seed evicts the oldest fire seed and drops the 1285 icon.
        apply_elemental_seed(&seed_world, &store, &mut state, player_id, player_id, 1287, 1, 14_100, &mut out);
        for step in 0..5u64 {
            apply_elemental_seed(
                &seed_world,
                &store,
                &mut state,
                player_id,
                player_id,
                1286,
                1,
                14_200 + step * 50,
                &mut out,
            );
        }
        assert_eq!(state.sessions.get(&1).unwrap().elemental_seeds.len(), 8);
        assert!(
            l2_skills_core::lifecycle::elemental_seeds_satisfied(
                &state.sessions.get(&1).unwrap().elemental_seeds,
                14_500,
                &[("any", 4)],
            ),
            "Harmony of Noblesse (1326) must accept 4+ live seeds"
        );
        assert!(
            l2_skills_core::lifecycle::elemental_seeds_satisfied(
                &state.sessions.get(&1).unwrap().elemental_seeds,
                14_500,
                &[("any", 8)],
            ),
            "Symphony of Noblesse (1327) must accept 8 live seeds"
        );
        apply_elemental_seed(&seed_world, &store, &mut state, player_id, player_id, 1286, 1, 14_500, &mut out);
        {
            let s = state.sessions.get(&1).unwrap();
            assert_eq!(s.elemental_seeds.len(), 8);
            assert!(s.elemental_seeds.iter().all(|(el, _)| el != "fire"));
            assert!(s.effects.iter().all(|e| e.id != 1285), "9th-seed eviction must remove 1285 icon");
        }
    }

    #[test]
    fn skill_mastery_and_focus_multiplier_reset_reuse_when_triggered() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(500.0, -90400);
        world_data.add_test_skill(SkillDef {
            self_id: 1177,
            name: "Wind Strike".to_string(),
            passive: false,
            spell: true,
            distance: 600,
            hit_time: 1200,
            reuse: 6000,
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
                power: 12.0,
                mp: 9.0,
                mp_consume1: 2.0,
                mp_consume2: 7.0,
                hp: 0.0,
                magic_level: Some(1),
                item_id: 0,
                item_count: 0,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            }],
        });
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.known_skills.insert(1177, (1, false));
            s.target_id = Some(mob_id as i32);
            s.known_npcs.insert(mob_id);
        }
        let mut out = Vec::new();
        // Negative control: mastery 0 keeps positive reuse.
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.skill_mastery = 0.0;
            a.combat.skill_mastery_mul = 1.0;
        }
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        assert!(
            state.sessions.get(&1).unwrap().skill_reuse_duration_ms.get(&1177).copied().unwrap_or(0) > 0,
            "without skill mastery, reuse must remain positive"
        );

        // Positive control: mastery_base=50, mastery_mul=2 saturates chance to 100% -> reuse resets to 0.
        if let Some(sn) = state.hot_world.get_entity(player_id) {
            let _ = state.hot_world.set_vitals(player_id, sn.max_hp, sn.max_hp, sn.max_mp, sn.max_mp, sn.cp, sn.max_cp);
        }
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.combat.active_cast = None;
            s.skill_reuse_until.clear();
            let a = s.actor.as_mut().unwrap();
            a.combat.skill_mastery = 50.0;
            a.combat.skill_mastery_mul = 2.0;
        }
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        assert_eq!(
            state.sessions.get(&1).unwrap().skill_reuse_duration_ms.get(&1177).copied(),
            Some(0),
            "skill mastery + Focus Skill Mastery multiplier must zero reuse when triggered"
        );
    }

    #[test]
    fn r1_approach_seed_expiry_peace_seed_and_same_cc_aoe_guards() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let ally = player_id + 1;
        let ally_conn = 2u64;
        let mut ally_actor = state.sessions.get(&1).unwrap().actor.clone().unwrap();
        ally_actor.char_id = i64::from(ally);
        ally_actor.name = "headless-cc-ally".to_string();
        ally_actor.clan_id = 0;
        ally_actor.clan_ally_id = 0;
        let mut ally_sess = ConnSession::new([0u8; 8]);
        ally_sess.actor = Some(ally_actor);
        ally_sess.phase = ConnPhase::InWorld;
        state.sessions.insert(ally_conn, ally_sess);
        state.char_to_conn.insert(i64::from(ally), ally_conn);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: ally,
            flags: FLAG_ALIVE,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 1000.0,
            max_mp: 1000.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 100_040.0,
            y: 100_000.0,
            z: -3500.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sessions.get_mut(&1).unwrap().known_actors.insert(i64::from(ally));
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        if let Some(ps) = state.hot_world.get_entity(player_id) {
            let _ = state.hot_world.set_vitals(player_id, ps.max_hp, ps.max_hp, 2000.0, 2000.0, ps.cp, ps.max_cp);
        }

        // Register Seed of Fire (1285), Aura Symphony (1288), and Wind Strike (1177).
        add_test_skill(&mut world_data, 1285, "Seed of Fire", true, 600, 4000, 1000, 0, 1.0, (0, 0));
        add_test_skill(&mut world_data, 1288, "Aura Symphony", true, 900, 7000, 1000, 0, 100.0, (0, 0));
        add_test_skill(&mut world_data, 1177, "Wind Strike", true, 600, 4000, 1000, 0, 50.0, (0, 0));
        for sid in [1285i32, 1288, 1177] {
            state.sessions.get_mut(&1).unwrap().known_skills.insert(sid, (1, false));
        }

        // 1. Out-of-range Aura Symphony (1288): seeds expiring during approach must reject cast (no 0x48).
        let now = state.wall_clock.now_ms();
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = now + 60_000;
        state.sessions.get_mut(&1).unwrap().elemental_seeds = vec![
            ("fire".to_string(), now.saturating_sub(1)),
            ("water".to_string(), now.saturating_sub(1)),
        ];
        state.sessions.get_mut(&1).unwrap().skill_approach = Some(PlayerSkillApproach {
            skill_id: 1288,
            target_id: ally,
            cast_range: 900.0,
            ctrl: false,
            next_repath_ms: 0,
        });
        let mut out = Vec::new();
        tick_player_skill_approach(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().filter_map(|p| p.first().copied()).collect();
        assert!(!ops.contains(&0x48), "expired seeds after approach must NOT start Aura Symphony cast: {ops:?}");
        assert!(ops.contains(&0x25), "expired seeds after approach must send ActionFailed: {ops:?}");

        // Also verify begin_skill_cast itself blocks seeds expired between wall_clock and synthetic now_ms.
        state.sessions.get_mut(&1).unwrap().elemental_seeds = vec![
            ("fire".to_string(), now + 5_000),
            ("water".to_string(), now + 5_000),
        ];
        state.sessions.get_mut(&1).unwrap().skill_approach = Some(PlayerSkillApproach {
            skill_id: 1288,
            target_id: ally,
            cast_range: 900.0,
            ctrl: false,
            next_repath_ms: 0,
        });
        out.clear();
        tick_player_skill_approach(&world_data, &store, &mut state, 1, player_id, true, now + 6_000, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().filter_map(|p| p.first().copied()).collect();
        assert!(!ops.contains(&0x48), "begin_skill_cast must reject seeds expired at now_ms: {ops:?}");
        assert!(ops.contains(&0x25), "begin_skill_cast expired seeds must send ActionFailed: {ops:?}");

        // Positive control: live seeds after approach DO start Aura Symphony cast (0x48).
        state.sessions.get_mut(&1).unwrap().elemental_seeds = vec![
            ("fire".to_string(), now + 10_000),
            ("water".to_string(), now + 10_000),
        ];
        state.sessions.get_mut(&1).unwrap().skill_approach = Some(PlayerSkillApproach {
            skill_id: 1288,
            target_id: ally,
            cast_range: 900.0,
            ctrl: false,
            next_repath_ms: 0,
        });
        out.clear();
        tick_player_skill_approach(&world_data, &store, &mut state, 1, player_id, true, now + 6_000, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().filter_map(|p| p.first().copied()).collect();
        assert!(ops.contains(&0x48), "live seeds after approach must start Aura Symphony cast: {ops:?}");
        state.sessions.get_mut(&1).unwrap().combat.reset();
        state.sessions.get_mut(&1).unwrap().skill_reuse_until.clear();

        // 2. Out-of-range Seed of Fire (1285) on an ally inside Giran peace zone must succeed after approaching.
        let _ = state.hot_world.set_position(player_id, 83_400.0, 147_943.0, -3404.0);
        let _ = state.hot_world.set_position(ally, 83_440.0, 147_943.0, -3404.0);
        state.sessions.get_mut(&1).unwrap().skill_approach = Some(PlayerSkillApproach {
            skill_id: 1285,
            target_id: ally,
            cast_range: 600.0,
            ctrl: false,
            next_repath_ms: 0,
        });
        out.clear();
        tick_player_skill_approach(&world_data, &store, &mut state, 1, player_id, true, now + 6_100, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().filter_map(|p| p.first().copied()).collect();
        assert!(ops.contains(&0x48), "Seed of Fire (1285) on peace-zone ally must NOT be rejected after approach: {ops:?}");
        state.sessions.get_mut(&1).unwrap().combat.reset();
        state.sessions.get_mut(&1).unwrap().skill_reuse_until.clear();

        // 3. Same-Command-Channel protection blocks forced aura (347) and forced/direct ranged AoE on CC mate summon.
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&1).unwrap().party_id = None;
        state.sessions.get_mut(&ally_conn).unwrap().party_id = None;
        state.sessions.get_mut(&1).unwrap().target_id = Some(ally as i32);
        state.sessions.get_mut(&ally_conn).unwrap().pvp_flag_until_ms = now + 60_000;
        let summon_id = mob_id;
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(summon_id);
        let _ = state.hot_world.set_position(summon_id, 100_040.0, 100_000.0, -3500.0);
        state.npc_world.summons.insert(
            summon_id,
            super::summon::SummonState::new_servitor(
                i64::from(ally), 1276, super::summon::SummonControlMode::Idle,
                true, 60_000, 60_000, 1000, 1000, 0, 0, 0, 0, 0, 0,
            ),
        );
        let dummy_a = i64::from(player_id + 100);
        let dummy_b = i64::from(player_id + 101);
        state.sim.parties = super::party::PartyRegistry::default();
        state.sim.parties.insert_test_party(i64::from(player_id), 0, &[(i64::from(player_id), "p1a"), (dummy_a, "p1b")]);
        state.sim.parties.insert_test_party(i64::from(ally), 0, &[(i64::from(ally), "p2a"), (dummy_b, "p2b")]);
        assert!(state.sim.parties.create_command_channel(i64::from(player_id), true, 5).is_ok());
        assert!(state.sim.parties.add_party_to_command_channel(i64::from(player_id), i64::from(ally)).is_ok());
        assert!(super::pvp::actors_in_same_command_channel(&state, i64::from(player_id), i64::from(ally)));
        // Forced self-centered aura with CC mate selected -> MUST exclude CC mate.
        let cc_aura = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, true, None, now);
        assert!(!cc_aura.contains(&ally), "forced aura must NOT hit same-CC mate");
        // Forced ranged AoE targeting CC mate summon -> MUST exclude CC mate summon.
        let cc_summon = collect_hostile_aoe_targets(&world_data, &state, player_id, summon_id, 150.0, true, Some(summon_id), now);
        assert!(!cc_summon.contains(&summon_id), "forced ranged AoE must NOT hit same-CC mate summon");
        // Direct enemy skill cast on CC mate summon -> refused immediately with no 0x48.
        state.sessions.get_mut(&1).unwrap().target_id = Some(summon_id as i32);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out);
        assert!(!packets_of(&out).iter().any(|p| p.first() == Some(&0x48)), "direct enemy skill on same-CC summon must be refused");
        // Positive control: once Command Channel is cleared, both CC mate and summon are hit.
        state.sim.parties = super::party::PartyRegistry::default();
        state.sessions.get_mut(&1).unwrap().target_id = Some(ally as i32);
        let non_cc_aura = collect_hostile_aoe_targets(&world_data, &state, player_id, player_id, 150.0, true, None, now);
        assert!(non_cc_aura.contains(&ally), "positive control: flagged non-CC player must be hit");
        let non_cc_summon = collect_hostile_aoe_targets(&world_data, &state, player_id, summon_id, 150.0, true, Some(summon_id), now);
        assert!(non_cc_summon.contains(&summon_id), "positive control: flagged non-CC player summon must be hit");
    }

    #[test]
    fn skill_use_checks_geodata_los_and_applies_raid_curse_4215() {
        let (_wd, store, mut state, player_id, npc_id) = mystic_test_world(1000.0, 50);
        let real_data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            LoadedWorldData::load_from_dir(&real_data_dir).expect("load real data dir");
        let ally_id: u32 = 999_001;
        let (idx, bytes) =
            super::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1177, (1, false));
        state.sessions.get_mut(&1).unwrap().target_id = Some(npc_id as i32);
        state
            .hot_world
            .set_vitals(player_id, 500.0, 500.0, 500.0, 500.0, 0.0, 0.0);

        // 1. Wall-blocked Wind Strike (1177) rejects with SysMsg 181 + ActionFailed (0x25), no 0x48, no MP drop.
        state.hot_world.set_position(player_id, 100.0, 100.0, -200.0);
        state.hot_world.set_position(npc_id, 500.0, 100.0, -200.0);
        let mp_before = state.hot_world.get_entity(player_id).unwrap().mp;
        let mut out_blocked = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out_blocked);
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
            ops_blocked.contains(&0x64) && ops_blocked.contains(&0x25) && !ops_blocked.contains(&0x48),
            "LOS-blocked skill must emit SysMsg 181 + ActionFailed and no MagicSkillUse, got {ops_blocked:?}"
        );
        let saw_181 = out_blocked.iter().any(|cmd| {
            let OutboundCmd::Send(_, frame) = cmd else { return false };
            l2_c4_protocol::unframe_body(frame).ok().is_some_and(|b| {
                b.len() >= 5 && b[0] == 0x64 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 181
            })
        });
        assert!(saw_181, "LOS-blocked skill must emit SystemMessage 181");
        assert!(
            (state.hot_world.get_entity(player_id).unwrap().mp - mp_before).abs() < 0.01,
            "LOS-blocked skill must not deduct MP"
        );

        // Positive control: clear LOS on y=400 emits MagicSkillUse (0x48).
        state.hot_world.set_position(player_id, 100.0, 400.0, -200.0);
        state.hot_world.set_position(npc_id, 500.0, 400.0, -200.0);
        let mut out_clear = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out_clear);
        assert!(
            out_clear.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x48)
            }),
            "clear-LOS skill must emit MagicSkillUse (0x48)"
        );

        // 2. Raid boss curse 4215: == +8 succeeds; +9 applies 4215 Silence (no 0x48, no MP drop).
        if let Some(s) = state.sessions.get_mut(&1) {
            s.combat.active_cast = None;
            s.skill_reuse_until.clear();
        }
        let mut tmpl = (*state.npc_world.npcs.get(&npc_id).unwrap().template).clone();
        tmpl.raid_boss = true;
        tmpl.level = 25;
        state.npc_world.npcs.get_mut(&npc_id).unwrap().template = Arc::new(tmpl);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 33; // +8
        let mut out_eq8 = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out_eq8);
        assert!(
            !state
                .sessions
                .get(&1)
                .unwrap()
                .effects
                .iter()
                .any(|e| e.id == super::effects::RAID_CURSE_SKILL_ID),
            "level gap == 8 must not apply 4215"
        );
        assert!(
            out_eq8.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x48)
            }),
            "level gap == 8 must emit MagicSkillUse (0x48)"
        );

        if let Some(s) = state.sessions.get_mut(&1) {
            s.combat.active_cast = None;
            s.skill_reuse_until.clear();
        }
        state
            .hot_world
            .set_vitals(player_id, 500.0, 500.0, 20.0, 500.0, 0.0, 0.0);
        let mp_before_curse = state.hot_world.get_entity(player_id).unwrap().mp;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 34; // +9
        let mut out_gt8 = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out_gt8);
        assert!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .effects
                .iter()
                .any(|e| e.id == super::effects::RAID_CURSE_SKILL_ID),
            "level gap > 8 must apply 4215 Silence"
        );
        assert!(
            !out_gt8.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x48)
            }),
            "cursed skill must not emit MagicSkillUse (0x48)"
        );
        let mp_after_curse = state.hot_world.get_entity(player_id).unwrap().mp;
        assert!(
            (mp_after_curse - mp_before_curse).abs() < 0.01,
            "cursed skill must not deduct MP (before={mp_before_curse}, after={mp_after_curse})"
        );

        // 3. Support-on-engaged-ally helper returns boss_id for non-offensive skill only.
        state.npc_world.record_npc_hate(npc_id, ally_id, 10.0);
        let heal_sem = resolve_rule(1011, 1, "Heal", 50.0, 0.0, true, 600.0);
        let nuke_sem = resolve_rule(1177, 1, "Wind Strike", 12.0, 0.0, true, 600.0);
        assert_eq!(raid_curse_boss_for_skill(&state, 1, player_id, ally_id, 34, &heal_sem), Some(npc_id));
        assert_eq!(raid_curse_boss_for_skill(&state, 1, player_id, ally_id, 33, &heal_sem), None);
        assert_eq!(raid_curse_boss_for_skill(&state, 1, player_id, ally_id, 34, &nuke_sem), None);

        // 4. Dead raid boss corpse does not trigger 4215 Silence on direct cast.
        let mut dead_tmpl = (*state.npc_world.npcs.get(&npc_id).unwrap().template).clone();
        dead_tmpl.raid_boss = true;
        dead_tmpl.level = 25;
        let dead_npc = state.npc_world.npcs.get_mut(&npc_id).unwrap();
        dead_npc.template = Arc::new(dead_tmpl);
        dead_npc.dead = true;
        assert_eq!(raid_curse_boss_for_skill(&state, 1, player_id, npc_id, 34, &nuke_sem), None);
        state.npc_world.npcs.get_mut(&npc_id).unwrap().dead = false;

        // 5. Aura/area offensive skill overlapping an alive raid boss triggers 4215.
        state.aoi_grid.upsert(npc_id, 500.0, 400.0);
        let mut aura_sem = nuke_sem;
        aura_sem.source_target = Some("aura".to_string());
        aura_sem.radius = 600.0;
        state.hot_world.set_position(npc_id, 500.0, 400.0, -200.0 - 1_500.0);
        assert_eq!(
            raid_curse_boss_for_skill(&state, 1, player_id, player_id, 34, &aura_sem),
            None,
            "aura/area skill must not trigger 4215 from raid boss on a distant Z floor"
        );
        state.hot_world.set_position(npc_id, 500.0, 400.0, -200.0);
        assert_eq!(raid_curse_boss_for_skill(&state, 1, player_id, player_id, 34, &aura_sem), Some(npc_id));
        assert_eq!(raid_curse_boss_for_skill(&state, 1, player_id, player_id, 33, &aura_sem), None);

        // 6. Purify (1018) must NOT cleanse undispellable Raid Petrification (4515),
        //    but MUST cleanse a dispellable paralyze effect (positive control).
        let now = state.wall_clock.now_ms();
        let make_paralyze = |id: u32, key: &str, dispellable: bool, seq: u64| super::super::effects::ActiveEffect {
            key: key.to_string(),
            id,
            level: 1,
            name: key.to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "paralyze".to_string(),
            stack_family: None,
            stack_order: 0.0,
            dispellable,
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
            expires_at_ms: Some(now + 120_000),
            sequence: seq,
        };
        let sess = state.sessions.get_mut(&1).unwrap();
        sess.effects.retain(|e| e.id != super::effects::RAID_PETRIFICATION_SKILL_ID && e.id != 9991);
        sess.effects.push(make_paralyze(super::effects::RAID_PETRIFICATION_SKILL_ID, "raid_petrification", false, 50));
        sess.effects.push(make_paralyze(9991, "paralyze", true, 51));
        let purify_cast = PlayerActiveCast {
            unlock_door_chance: 0.0,
            skill_id: 1018,
            skill_level: 3,
            target_id: player_id,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power: 0.0,
            base_crit_rate: 0.0,
            magic_level: 0.0,
            level_depend: 0.0,
            rolls_magic_level: false,
            is_enemy_target: false,
            is_damage_skill: false,
            is_effect_skill: false,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: true,
            is_create_item_skill: false,
            landing_kind: CastLandingKind::None,
            area_radius: 0.0,
            is_aura: false,
            force: false,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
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
            land_at_ms: now,
            cool_end_ms: now,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        };
        let mut out_purify = Vec::new();
        assert!(apply_skill_cleanse(&world_data, &store, &mut state, &purify_cast, now, &mut out_purify));
        let effs_after = &state.sessions.get(&1).unwrap().effects;
        assert!(
            effs_after.iter().any(|e| e.id == super::effects::RAID_PETRIFICATION_SKILL_ID),
            "undispellable 4515 must survive Purify (1018)"
        );
        assert!(
            !effs_after.iter().any(|e| e.id == 9991),
            "dispellable paralyze must be cleansed by Purify (1018)"
        );

        // 7. begin_skill_approach clamps across a solid geodata wall (no MoveToPawn 0x60)
        //    and emits MoveToPawn (0x60) on open terrain (positive control).
        state.sessions.get_mut(&1).unwrap().effects.clear();
        state.sessions.get_mut(&1).unwrap().skill_approach = None;
        state.hot_world.set_position(player_id, 100.0, 100.0, -200.0);
        state.hot_world.set_position(npc_id, 500.0, 100.0, -200.0);
        let mut out_sk_wall = Vec::new();
        begin_skill_approach(&mut state, 1, player_id, 1177, npc_id, 40.0, false, now + 100, &mut out_sk_wall);
        let sk_wall_snap = state.hot_world.get_entity(player_id).unwrap();
        assert!(
            sk_wall_snap.dest_x > 100.0 && sk_wall_snap.dest_x < 256.0,
            "begin_skill_approach must clamp destination before wall x=256, got {}",
            sk_wall_snap.dest_x
        );
        assert!(
            !out_sk_wall.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x60)
            }),
            "wall-clamped skill approach must not emit MoveToPawn (0x60)"
        );
        assert!(
            out_sk_wall.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x01)
            }),
            "wall-clamped skill approach must emit clamped MoveToLocation (0x01)"
        );
        state.hot_world.set_position(player_id, 100.0, 400.0, -200.0);
        state.hot_world.set_position(npc_id, 500.0, 400.0, -200.0);
        let mut out_sk_open = Vec::new();
        begin_skill_approach(&mut state, 1, player_id, 1177, npc_id, 40.0, false, now + 200, &mut out_sk_open);
        assert!(
            out_sk_open.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else { return false };
                l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x60)
            }),
            "open-LOS skill approach must emit MoveToPawn (0x60)"
        );

        // 8. corpse_ally (Mass Resurrection 1254) checks dead clan/party allies in npc_hate.
        let dead_conn: u64 = 2;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 77;
        let dead_clan_id = add_second_player(&mut state, &store, &world_data, dead_conn, "HeadlessDead", 500.0, 0.0);
        state.sessions.get_mut(&dead_conn).unwrap().actor.as_mut().unwrap().clan_id = 77;
        state.sessions.get_mut(&dead_conn).unwrap().party_id = None;
        let _ = state.hot_world.set_position(dead_clan_id, 150.0, 400.0, -200.0);
        let dflags = state.hot_world.get_entity(dead_clan_id).unwrap().flags;
        let _ = state.hot_world.set_flags(dead_clan_id, dflags & !FLAG_ALIVE);
        state.npc_world.record_npc_hate(npc_id, dead_clan_id, 50.0);
        let mass_res_sem = resolve_rule(1254, 1, "Mass Resurrection", 0.0, 0.0, true, 0.0);
        assert_eq!(
            raid_curse_boss_for_skill(&state, 1, player_id, player_id, 34, &mass_res_sem),
            Some(npc_id),
            "Mass Resurrection (1254) covering a dead clanmate engaged with low-level raid boss must trigger 4215"
        );
        assert_eq!(
            raid_curse_boss_for_skill(&state, 1, player_id, player_id, 33, &mass_res_sem),
            None,
            "Mass Resurrection (1254) at exact +8 level gap must not trigger 4215"
        );
    }

    #[test]
    fn start_recall_cast_blocks_seated_and_active_trade() {
        let (mut world_data, store, mut state, _p1, _mob_id) = mystic_test_world(500.0, -90400);
        add_test_skill(&mut world_data, 2099, "Escape: 5 minutes", true, 0, 300_000, 0, 0, 0.0, (0, 0));
        let p2 = add_second_player(&mut state, &store, &world_data, 2, "TradeMate", 520.0, 500.0);
        let mut out = Vec::new();

        // 1. Seated player must not start recall cast or run pre_consume.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().seated = true;
        let mut consumed = false;
        let started_seated = start_recall_cast(
            &world_data,
            &store,
            &mut state,
            1,
            2099,
            1,
            || {
                consumed = true;
                true
            },
            &mut out,
        );
        assert!(!started_seated, "seated player must be blocked from starting recall cast");
        assert!(!consumed, "pre_consume must not run when seated");
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().seated = false;

        // 2. Player in active P2P trade must not start recall cast or run pre_consume.
        state.sessions.get_mut(&1).unwrap().active_trade = Some(super::trade::ActiveTrade {
            partner_char_id: i64::from(p2),
            items: Vec::new(),
            confirmed: false,
        });
        let started_trade = start_recall_cast(
            &world_data,
            &store,
            &mut state,
            1,
            2099,
            1,
            || {
                consumed = true;
                true
            },
            &mut out,
        );
        assert!(!started_trade, "active_trade must block starting recall cast");
        assert!(!consumed, "pre_consume must not run during active trade");
        state.sessions.get_mut(&1).unwrap().active_trade = None;

        // 3. Restricted territory (op_not_territory) blocks recall without pre_consume.
        let saved_pos = state.hot_world.get_entity(_p1).map(|e| (e.x, e.y, e.z)).unwrap();
        let _ = state.hot_world.set_position(_p1, -114500.0, -249900.0, -2950.0);
        let started_restricted = start_recall_cast(
            &world_data,
            &store,
            &mut state,
            1,
            2099,
            1,
            || {
                consumed = true;
                true
            },
            &mut out,
        );
        assert!(!started_restricted, "restricted territory must block recall cast");
        assert!(!consumed, "pre_consume must not run inside restricted territory");
        let _ = state.hot_world.set_position(_p1, saved_pos.0, saved_pos.1, saved_pos.2);

        // 4. Positive control: standing player with no active trade outside restricted area starts recall cast cleanly.
        let started_ok = start_recall_cast(
            &world_data,
            &store,
            &mut state,
            1,
            2099,
            1,
            || {
                consumed = true;
                true
            },
            &mut out,
        );
        assert!(started_ok, "standing player without trade should start recall cast 2099");
        assert!(consumed, "pre_consume must run once guards pass");
    }

    #[test]
    fn infinity_weapon_reflect_skill_applies_to_players_and_excludes_raid_bosses() {
        let (world_data, store, mut state, player_id, _mob_id) = mystic_test_world(10_000.0, -90400);
        let now = state.wall_clock.now_ms();
        let make_mirror = |key: &str, id: u32, magic: f64, physic: f64, expires_at_ms: Option<u64>, seq: u64| {
            super::super::effects::ActiveEffect {
                key: key.to_string(),
                id,
                level: 1,
                name: "Mirror Test".to_string(),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: false,
                toggle: false,
                stats: vec![
                    ("reflectSkillMagic".to_string(), magic),
                    ("reflectSkillPhysic".to_string(), physic),
                ],
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: player_id,
                source_playable: false,
                expires_at_ms,
                sequence: seq,
            }
        };
        let recompute_combat = |state: &mut WorldState, at_ms: u64| {
            let (ch, effs) = {
                let s = state.sessions.get(&1).unwrap();
                let ch = store.lock().unwrap().character_by_id(i64::from(player_id)).unwrap();
                (ch, s.effects.clone())
            };
            let base_mods = super::super::effects::compute_modifiers(&effs, at_ms);
            let sit = super::super::stat_sources::StatSituation {
                hp: ch.hp,
                max_hp: ch.max_hp,
                moving: false,
                walking: false,
                seated: false,
                night: false,
            };
            let additions = super::super::stat_sources::compute_stat_additions(
                &world_data,
                &ch,
                &base_mods,
                &effs,
                at_ms,
                &sit,
            );
            let mut combat = l2_hot_combat_core::compute_player_combat_stats_with_effects(
                &l2_hot_combat_core::PlayerGearInputs {
                    level: ch.level,
                    is_spellcaster: false,
                    base_str: 40,
                    base_dex: 30,
                    base_con: 43,
                    base_int: 21,
                    base_wit: 11,
                    base_men: 25,
                    tmpl_p_atk: 4.0,
                    tmpl_m_atk: 6.0,
                    tmpl_p_def: 80.0,
                    tmpl_m_def: 41.0,
                    tmpl_crit: 40.0,
                    tmpl_atk_spd: 300.0,
                    tmpl_walk_spd: 80,
                    tmpl_run_spd: 115,
                    tmpl_swim_spd: 50,
                    weapon_equipped: true,
                    weapon_kind: l2_hot_combat_core::WeaponKind::Sword,
                    weapon_p_atk: 100.0,
                    weapon_p_atk_rnd: 10.0,
                    weapon_m_atk: 50.0,
                    weapon_atk_spd: 300.0,
                    weapon_crit: 80.0,
                    weapon_accur: 0.0,
                    weapon_attack_range: 0.0,
                    weapon_reuse_delay: 1500.0,
                    head_p_def: None,
                    chest_p_def: None,
                    pants_p_def: None,
                    full_armor_p_def: None,
                    hands_p_def: None,
                    feet_p_def: None,
                    underwear_p_def: None,
                    cloak_p_def: None,
                    shield_p_def: 0.0,
                    shield_rate: 0.0,
                    neck_m_def: None,
                    ear_r_m_def: None,
                    ear_l_m_def: None,
                    ring_r_m_def: None,
                    ring_l_m_def: None,
                    armor_evasion: 0.0,
                },
                &additions.mods,
            );
            combat.gear_reflect_skill_magic = additions.gear_reflect_skill_magic;
            combat.gear_reflect_skill_physic = additions.gear_reflect_skill_physic;
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat = combat;
            additions
        };

        // 1. Unarmed/no-Infinity player with Magical Mirror 351 (30% magic / 10% physic):
        //    must drop immediately to 0% when expired BEFORE a.combat is refreshed.
        state.sessions.get_mut(&1).unwrap().effects.push(make_mirror("mirror_351", 351, 30.0, 10.0, Some(now + 10_000), 1));
        let plain_add = recompute_combat(&mut state, now);
        assert!((plain_add.mods.reflect_skill_magic - 30.0).abs() < 1e-9);
        assert!((plain_add.gear_reflect_skill_magic - 0.0).abs() < 1e-9);
        assert!((target_reflect_skill_chance(&state, player_id, true, now) - 30.0).abs() < 1e-9);
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now + 10_000), 0.0,
            "expired mirror buff must not leak stale 30% from cached PlayerCombatStats");
        assert_eq!(target_reflect_skill_chance(&state, player_id, false, now + 10_000), 0.0);

        // Lower overwrite buff added before stats refresh must take precedence over cached 30%.
        state.sessions.get_mut(&1).unwrap().effects.push(make_mirror("mirror_low", 9910, 20.0, 5.0, Some(now + 10_000), 2));
        assert!((target_reflect_skill_chance(&state, player_id, true, now) - 20.0).abs() < 1e-9);
        state.sessions.get_mut(&1).unwrap().effects.clear();

        // 2. Equip Infinity Cleaver (6612 -> skill 3582: 10% magic & 10% physic) via real stat_sources path.
        {
            let mut st = store.lock().unwrap();
            let created = st
                .add_item(
                    i64::from(player_id),
                    crate::persistence::AddItemSpec {
                        self_id: 6612,
                        name: "Infinity Cleaver".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            let item_id = created[0].id;
            st.set_item_equip_state(i64::from(player_id), item_id, true, 7)
                .unwrap();
        }
        let gear_add = recompute_combat(&mut state, now);
        assert!((gear_add.gear_reflect_skill_magic - 10.0).abs() < 1e-9);
        assert!((gear_add.gear_reflect_skill_physic - 10.0).abs() < 1e-9);
        assert!((target_reflect_skill_chance(&state, player_id, true, now) - 10.0).abs() < 1e-9);
        assert!((target_reflect_skill_chance(&state, player_id, false, now) - 10.0).abs() < 1e-9);

        // 3. Mirror 351 (30% magic / 10% physic) + Infinity Cleaver (10%):
        //    equipment skills must NOT overwrite active buff 30% down to 10%.
        state.sessions.get_mut(&1).unwrap().effects.push(make_mirror("mirror_351", 351, 30.0, 10.0, Some(now + 10_000), 3));
        let both_add = recompute_combat(&mut state, now);
        assert!((both_add.mods.reflect_skill_magic - 30.0).abs() < 1e-9,
            "Infinity weapon (10%) must not overwrite active Mirror buff (30%) down to 10%");
        assert!((both_add.gear_reflect_skill_magic - 10.0).abs() < 1e-9);
        assert!((target_reflect_skill_chance(&state, player_id, true, now) - 30.0).abs() < 1e-9);
        assert!((target_reflect_skill_chance(&state, player_id, false, now) - 10.0).abs() < 1e-9);
        // After buff expiry BEFORE stats refresh, Infinity weapon (10%) remains without stale 30%.
        assert!((target_reflect_skill_chance(&state, player_id, true, now + 10_000) - 10.0).abs() < 1e-9);

        // 4. Negative control: raid boss flag suppresses reflection even with equipped + active reflect.
        let prev_flags = state.hot_world.get_entity(player_id).unwrap().flags;
        let _ = state.hot_world.set_flags(player_id, prev_flags | l2_hot_world_core::FLAG_RAID_BOSS);
        assert_eq!(target_reflect_skill_chance(&state, player_id, true, now), 0.0);
        assert_eq!(target_reflect_skill_chance(&state, player_id, false, now), 0.0);
    }

    #[test]
    fn aura_offensive_cast_does_not_self_proc_weapon_sa_and_procs_suppress_loaded_shots() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, player_id, _mob_id) = mystic_test_world(1000.0, 50);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        state.sim.weapon_sa_procs = Arc::new(super::super::combat::load_weapon_sa_proc_catalog(&data_dir));
        let now = state.wall_clock.now_ms();
        let enemy_id = add_second_player(&mut state, &store, &world_data, 2, "HeadlessFoe", 1000.0, 500.0);
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(enemy_id, 100_050.0, 100_000.0, -3500.0);
        let hp_before = state.hot_world.get_entity(player_id).unwrap().hp;
        let mut out = Vec::new();

        // 1. Self-centered offensive aura cast (cast.target_id == player_id && is_enemy_target == true)
        //    with 5606 (Branch of The Mother Tree - Magic Damage) must NEVER deal bonus damage to caster.
        let mut aura_cast = PlayerActiveCast {
            unlock_door_chance: 0.0,
            skill_id: 1171,
            skill_level: 1,
            target_id: player_id,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::Fire,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power: 0.0,
            base_crit_rate: 0.0,
            magic_level: 38.0,
            level_depend: 0.0,
            rolls_magic_level: true,
            is_enemy_target: true,
            is_damage_skill: true,
            is_effect_skill: false,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            landing_kind: CastLandingKind::None,
            area_radius: 200.0,
            is_aura: true,
            force: false,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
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
            land_at_ms: now,
            cool_end_ms: now,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 5606,
        };
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.paperdoll[7] = PaperdollSlot { id: 99_5606, self_id: 5606, enchant: 0 };
        }
        for i in 0..32u64 {
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(aura_cast.clone());
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now + i, &mut out);
        }
        assert_eq!(
            state.hot_world.get_entity(player_id).unwrap().hp,
            hp_before,
            "aura spell with weapon 5606 must never deal bonus SA damage to caster"
        );
        // Friendly cast with 5606 must never fall through to apply 3049-1 as an effect.
        let mut friendly_cast = aura_cast.clone();
        friendly_cast.is_enemy_target = false;
        friendly_cast.target_id = player_id;
        for i in 0..32u64 {
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(friendly_cast.clone());
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now + 50 + i, &mut out);
        }
        assert_eq!(
            state.hot_world.get_entity(player_id).unwrap().hp,
            hp_before,
            "friendly cast with weapon 5606 must never proc 3049-1"
        );
        assert!(
            !state.sessions.get(&1).unwrap().effects.iter().any(|e| e.id == 3049),
            "friendly cast with weapon 5606 must never fall through to apply 3049 effect"
        );

        // 2. Self-centered offensive aura cast with offensive on-cast SA weapon 5639 (Magic Paralyze 3075)
        //    must NEVER apply paralyze debuff to caster.
        aura_cast.weapon_self_id = 5639;
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.paperdoll[7] = PaperdollSlot { id: 99_5639, self_id: 5639, enchant: 0 };
        }
        for i in 0..32u64 {
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(aura_cast.clone());
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now + 100 + i, &mut out);
        }
        assert!(
            !state.sessions.get(&1).unwrap().effects.iter().any(|e| e.id == 3075),
            "aura spell with weapon 5639 must never apply Magic Paralyze to caster"
        );

        // 3. Loaded shot suppression check: apply_semantic_effect_to_target with suppress_loaded_shot=true
        //    must match un-boosted land chance even when blessed spiritshot is armed.
        let mut sem = state
            .sim
            .weapon_sa_procs
            .procs
            .get(&(3075, 1))
            .expect("3075-1 proc")
            .semantic
            .clone();
        sem.base_land_rate = Some(50.0);
        // Set matched M.Atk/M.Def and level so unshot chance lands cleanly in mid-range (~40-50%)
        // and blessed spiritshot boosts it measurably above unshot.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.m_atk = 100.0;
        let enemy_conn = *state.char_to_conn.get(&i64::from(enemy_id)).unwrap();
        state.sessions.get_mut(&enemy_conn).unwrap().actor.as_mut().unwrap().level = 1;
        state.sessions.get_mut(&enemy_conn).unwrap().actor.as_mut().unwrap().combat.m_def = 100.0;
        state.sessions.get_mut(&1).unwrap().spiritshot_loaded = true;
        state.sessions.get_mut(&1).unwrap().blessed_spiritshot_loaded = true;
        let mut run_trials = |state: &mut WorldState, suppress: bool| -> usize {
            let mut landed = 0usize;
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(0x1234_5678);
            for t in 0..200u64 {
                if let Some(s) = state.sessions.get_mut(&enemy_conn) {
                    s.effects.clear();
                }
                if super::super::effects::apply_semantic_effect_to_target(
                    &world_data,
                    &store,
                    state,
                    player_id,
                    enemy_id,
                    3075,
                    1,
                    "Magic Paralyze",
                    true,
                    15_000.0,
                    Some(1),
                    &sem,
                    suppress,
                    now + 500 + t,
                    false,
                    &mut out,
                ) {
                    landed += 1;
                }
            }
            landed
        };
        let boosted_landed = run_trials(&mut state, false);
        let suppressed_landed = run_trials(&mut state, true);
        state.sessions.get_mut(&1).unwrap().spiritshot_loaded = false;
        state.sessions.get_mut(&1).unwrap().blessed_spiritshot_loaded = false;
        let unshot_landed = run_trials(&mut state, false);
        assert_eq!(
            suppressed_landed, unshot_landed,
            "suppress_loaded_shot=true must yield exact un-boosted land outcomes (boosted={boosted_landed}, suppressed={suppressed_landed}, unshot={unshot_landed})"
        );
        assert!(
            boosted_landed > suppressed_landed,
            "positive control: blessed spiritshot must raise land rate when not suppressed (boosted={boosted_landed}, suppressed={suppressed_landed})"
        );
    }

    #[test]
    fn friendly_oncast_weapon_sa_proc_skips_dead_player_corpse() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, player_id, _) = mystic_test_world(1000.0, 50);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let mut cat = super::super::combat::load_weapon_sa_proc_catalog(&data_dir);
        if let Some(t) = cat.oncast.get_mut(&7711) {
            t.chance = 100.0;
        }
        state.sim.weapon_sa_procs = Arc::new(cat);
        let now = state.wall_clock.now_ms();
        let target_id = add_second_player(&mut state, &store, &world_data, 2, "HeadlessAlly", 1000.0, 500.0);
        let target_conn = *state.char_to_conn.get(&i64::from(target_id)).unwrap();
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(target_id, 100_050.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().paperdoll[7] =
            PaperdollSlot { id: 99_7711, self_id: 7711, enchant: 0 };

        let make_cast = |skill_id: u32, is_corpse_target: bool, landing_kind: CastLandingKind, is_res: bool| PlayerActiveCast {
            unlock_door_chance: 0.0,
            skill_id,
            skill_level: 1,
            target_id,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power: 0.0,
            base_crit_rate: 0.0,
            magic_level: 20.0,
            level_depend: 0.0,
            rolls_magic_level: true,
            is_enemy_target: false,
            is_damage_skill: false,
            is_effect_skill: false,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            landing_kind,
            area_radius: 0.0,
            is_aura: false,
            force: false,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_seed_skill: false,
            is_resurrect_skill: is_res,
            resurrect_percent: if is_res { 10.0 } else { 0.0 },
            effect_range: if is_res { 600.0 } else { 0.0 },
            lethal: None,
            is_summon_skill: false,
            absorb_part: 0.0,
            absorb_abs: 0.0,
            consume_item_id: 0,
            consume_item_count: 0,
            summon_npc_template_id: 0,
            summon_item_id: 0,
            summon_item_count: 0,
            is_corpse_target,
            launch_at_ms: None,
            launched: true,
            land_at_ms: now,
            cool_end_ms: now,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 7711,
        };
        let mut out = Vec::new();

        // Negative control: Resurrection (1016) on a dead player corpse leaves target dead and must NOT proc Mental Shield (1035).
        let t_flags = state.hot_world.get_entity(target_id).unwrap().flags & !FLAG_ALIVE;
        let _ = state.hot_world.set_flags(target_id, t_flags);
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(make_cast(1016, true, CastLandingKind::None, true));
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
        assert!(
            !state.sessions.get(&target_conn).unwrap().effects.iter().any(|e| e.id == 1035),
            "friendly on-cast SA proc must never buff a dead player corpse"
        );

        // Positive control: friendly cast on an alive ally with 7711 equipped MUST proc Mental Shield (1035).
        let _ = state.hot_world.set_flags(target_id, t_flags | FLAG_ALIVE);
        state.sessions.get_mut(&1).unwrap().combat.active_cast =
            Some(make_cast(1015, false, CastLandingKind::Heal, false));
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now + 10, &mut out);
        assert!(
            state.sessions.get(&target_conn).unwrap().effects.iter().any(|e| e.id == 1035),
            "positive control: friendly on-cast SA proc must buff an alive ally"
        );
    }

    #[test]
    fn wyvern_allows_aegis_327_and_blocks_fishing_toggle_activation_and_regular_skills() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, player_id, _) = mystic_test_world(1000.0, 55);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        store
            .lock()
            .unwrap()
            .add_items_atomic(&[(
                i64::from(player_id),
                crate::persistence::AddItemSpec {
                    self_id: 3031,
                    name: "Spirit Ore".to_string(),
                    amount: 20,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )])
            .expect("grant Spirit Ore for Wyvern Aegis 327");
        let _ = state
            .hot_world
            .set_vitals(player_id, 500.0, 500.0, 500.0, 500.0, 200.0, 200.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_skills.insert(196, (1, false));
            s.known_skills.insert(1312, (1, false));
            s.known_skills.insert(327, (1, false));
            s.known_skills.insert(1177, (1, false));
        }
        let saw_opcode = |out: &[OutboundCmd], op: u8| -> bool {
            out.iter().any(|cmd| match cmd {
                OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.first() == Some(&op)),
                _ => false,
            })
        };
        let saw_wyvern_block_msg = |out: &[OutboundCmd]| -> bool {
            out.iter().any(|cmd| match cmd {
                OutboundCmd::Send(1, f) => {
                    l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| {
                        b.first() == Some(&0x4a)
                            && String::from_utf8_lossy(b)
                                .replace('\0', "")
                                .contains("while riding a wyvern")
                    })
                }
                _ => false,
            })
        };

        // 1. Activate Holy Blade (196) toggle on foot.
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 196, false, &mut out);
        assert!(
            state.sessions[&1].effects.iter().any(|e| e.toggle && e.id == 196),
            "positive control: Holy Blade (196) activates on foot"
        );

        // 2. Mount Wyvern (12621): deactivating active toggle (196) remains allowed.
        if let Some(s) = state.sessions.get_mut(&1) {
            s.mount_npc_id = l2_siege_core::rules::WYVERN_NPC_ID;
            if let Some(a) = s.actor.as_mut() {
                a.mount_npc_id = l2_siege_core::rules::WYVERN_NPC_ID;
            }
        }
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 196, false, &mut out);
        assert!(
            !state.sessions[&1].effects.iter().any(|e| e.toggle && e.id == 196),
            "active toggle (196) must still deactivate while riding a wyvern"
        );

        // 3. Re-activating toggle (196), fishing skill (1312), and regular magic (1177) are blocked.
        for blocked_skill in [196, 1312, 1177] {
            out.clear();
            handle_skill_use_request(&world_data, &store, &mut state, 1, blocked_skill, false, &mut out);
            assert!(saw_opcode(&out, 0x25), "skill {blocked_skill} must emit ActionFailed on wyvern");
            assert!(saw_wyvern_block_msg(&out), "skill {blocked_skill} must emit wyvern block message");
            assert!(!saw_opcode(&out, 0x48), "skill {blocked_skill} must not start casting on wyvern");
        }
        assert!(!state.sessions[&1].effects.iter().any(|e| e.toggle && e.id == 196));

        // 4. Wyvern Aegis (327) passes the Wyvern mount gate and starts casting (0x48).
        // Top up vitals after toggle refresh reset Lv1 Mystic max_mp back to 58.4 (< 69 MP cost).
        assert!(
            state
                .hot_world
                .set_vitals(player_id, 500.0, 500.0, 500.0, 500.0, 200.0, 200.0)
        );
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 327, false, &mut out);
        let ops: Vec<(u8, String)> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f).ok().map(|b| {
                    (
                        b.first().copied().unwrap_or(0),
                        String::from_utf8_lossy(b).replace('\0', ""),
                    )
                }),
                _ => None,
            })
            .collect();
        assert!(!saw_wyvern_block_msg(&out), "Wyvern Aegis (327) must not be blocked by wyvern mount gate: {ops:?}");
        assert!(saw_opcode(&out, 0x48), "Wyvern Aegis (327) must emit MagicSkillUse (0x48) on wyvern: {ops:?}");
    }

    #[test]
    fn bluff_358_via_tick_player_skill_cast_rolls_once_and_handles_reflection() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, player_id, _mob_id) = mystic_test_world(1000.0, 50);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let now = state.wall_clock.now_ms();
        let target_id = add_second_player(&mut state, &store, &world_data, 2, "HeadlessBluffT", 1000.0, 500.0);
        let tconn = *state.char_to_conn.get(&i64::from(target_id)).unwrap();
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(target_id, 100_040.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 77;
        state.sessions.get_mut(&tconn).unwrap().actor.as_mut().unwrap().level = 77;

        let make_bluff = |land_at_ms: u64| PlayerActiveCast {
            unlock_door_chance: 0.0,
            skill_id: 358,
            skill_level: 1,
            target_id,
            magic_skill: false,
            uses_magic_formula: false,
            trait_kind: DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power: 90.0,
            base_crit_rate: 0.0,
            magic_level: 77.0,
            level_depend: 1.0,
            rolls_magic_level: true,
            is_enemy_target: true,
            is_damage_skill: false,
            is_effect_skill: true,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            landing_kind: CastLandingKind::AggroReduceChar,
            area_radius: 0.0,
            is_aura: false,
            force: true,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: true,
            remove_target: true,
            is_seed_skill: false,
            is_resurrect_skill: false,
            resurrect_percent: 0.0,
            effect_range: 40.0,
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
            land_at_ms,
            cool_end_ms: land_at_ms,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        };
        let count_resist_msgs = |out: &[OutboundCmd]| -> usize {
            out.iter()
                .filter(|cmd| match cmd {
                    OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f)
                        .ok()
                        .is_some_and(|b| {
                            b.len() >= 5
                                && b[0] == 0x64
                                && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 139
                        }),
                    _ => false,
                })
                .count()
        };

        // Pick deterministic seeds where first roll fails (> 99%) vs succeeds (< 1%).
        let mut fail_seed = 0u64;
        let mut pass_seed = 0u64;
        for s in 1..2048u64 {
            let mut rng = l2_hot_combat_core::CombatRng::new(s);
            let r0 = rng.next_f64() * 100.0;
            if fail_seed == 0 && r0 > 99.0 {
                fail_seed = s;
            }
            if pass_seed == 0 && r0 < 1.0 {
                pass_seed = s;
            }
            if fail_seed != 0 && pass_seed != 0 {
                break;
            }
        }
        assert!(fail_seed != 0 && pass_seed != 0);

        // 1. Failed roll: EXACTLY 1 resist message, NO stun, NO remove_target, NO turn_back.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 77;
        state.sessions.get_mut(&tconn).unwrap().actor.as_mut().unwrap().level = 77;
        state.sessions.get_mut(&tconn).unwrap().target_id = Some(player_id as i32);
        state.sessions.get_mut(&tconn).unwrap().actor.as_mut().unwrap().head = 1234;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(make_bluff(now));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(fail_seed);
        let mut out = Vec::new();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
        assert_eq!(count_resist_msgs(&out), 1, "Bluff must perform exactly one land roll on miss");
        assert!(state.sessions[&tconn].effects.iter().all(|e| e.key != "stun" && e.id != 358));
        assert_eq!(state.sessions[&tconn].target_id, Some(player_id as i32));
        assert_eq!(state.sessions[&tconn].actor.as_ref().unwrap().head, 1234);

        // 2. Passing roll: 0 resist messages, Stun + remove_target + turn_back all apply together.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 77;
        state.sessions.get_mut(&tconn).unwrap().actor.as_mut().unwrap().level = 77;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(make_bluff(now + 10));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(pass_seed);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now + 10, &mut out);
        assert_eq!(count_resist_msgs(&out), 0);
        assert!(state.sessions[&tconn].effects.iter().any(|e| e.key == "stun" || e.id == 358));
        assert_eq!(state.sessions[&tconn].target_id, None);
        assert_ne!(state.sessions[&tconn].actor.as_ref().unwrap().head, 1234);

        // 3. Reflection: 100% physical skill reflect stuns & flips ONLY the caster, NEVER both.
        state.sessions.get_mut(&tconn).unwrap().effects.clear();
        state.sessions.get_mut(&tconn).unwrap().target_id = Some(player_id as i32);
        state.sessions.get_mut(&tconn).unwrap().actor.as_mut().unwrap().head = 1234;
        state.sessions.get_mut(&tconn).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "reflect_phys".to_string(),
            id: 9999,
            level: 1,
            name: "Reflect Phys".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![("reflectSkillPhysic".to_string(), 100.0)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: target_id,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: 50,
        });
        state.sessions.get_mut(&1).unwrap().target_id = Some(target_id as i32);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().head = 0;
        // Pick a seed where roll 0 (stun land) < 1.0 and roll 1 (reflection) < 100 (always true).
        let mut reflect_pass_seed = 0u64;
        for s in 1..2048u64 {
            let mut rng = l2_hot_combat_core::CombatRng::new(s);
            if rng.next_f64() * 100.0 < 1.0 && rng.next_f64() * 100.0 < 100.0 {
                reflect_pass_seed = s;
                break;
            }
        }
        assert!(reflect_pass_seed != 0);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 77;
        state.sessions.get_mut(&tconn).unwrap().actor.as_mut().unwrap().level = 77;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(make_bluff(now + 20));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(reflect_pass_seed);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now + 20, &mut out);
        assert!(
            state.sessions[&1].effects.iter().any(|e| e.key == "stun" || e.id == 358),
            "reflected Bluff must stun caster"
        );
        assert_eq!(state.sessions[&1].target_id, None, "reflected Bluff must clear caster target");
        assert_eq!(state.sessions[&1].actor.as_ref().unwrap().head, 32_768, "reflected Bluff must flip caster 180 deg");
        assert!(
            state.sessions[&tconn].effects.iter().all(|e| e.key != "stun" && e.id != 358),
            "reflected Bluff must NOT also stun the original target"
        );
        assert_eq!(state.sessions[&tconn].target_id, Some(player_id as i32));
        assert_eq!(state.sessions[&tconn].actor.as_ref().unwrap().head, 1234);
    }

    #[test]
    fn thunder_storm_48_and_ranged_aoe_debuff_hit_hostile_targets_only_never_caster() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, _p0, _mob_id) = mystic_test_world(1000.0, 50);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let now = state.wall_clock.now_ms();
        // Use a DB-backed Lv70 caster so mark_attack_on_playable DB refresh keeps level=70 vs Lv70 enemies.
        let player_id = add_second_player(&mut state, &store, &world_data, 9, "HeadlessTsCast", 5000.0, 500.0);
        let c_conn = *state.char_to_conn.get(&i64::from(player_id)).unwrap();
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3500.0);

        let make_aoe = |skill_id: u32, skill_level: i32, target_id: u32, is_aura: bool, is_damage: bool, radius: f64, land_at_ms: u64| PlayerActiveCast {
            unlock_door_chance: 0.0,
            skill_id,
            skill_level,
            target_id,
            magic_skill: !is_aura,
            uses_magic_formula: !is_aura,
            trait_kind: DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power: if is_damage { 100.0 } else { 0.0 },
            base_crit_rate: 0.0,
            magic_level: 74.0,
            level_depend: 1.0,
            rolls_magic_level: true,
            is_enemy_target: true,
            is_damage_skill: is_damage,
            is_effect_skill: true,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            landing_kind: CastLandingKind::None,
            area_radius: radius,
            is_aura,
            force: false,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_seed_skill: false,
            is_resurrect_skill: false,
            resurrect_percent: 0.0,
            effect_range: 600.0,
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
            land_at_ms,
            cool_end_ms: land_at_ms,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        };
        let mut low_seed = 0u64;
        for s in 1..200_000u64 {
            let mut rng = l2_hot_combat_core::CombatRng::new(s);
            if (0..6).all(|_| rng.next_f64() * 100.0 < 20.0) {
                low_seed = s;
                break;
            }
        }
        assert!(low_seed != 0);

        // 1. Empty aura (0 enemies nearby): Thunder Storm (48) must NEVER stun caster.
        state.sessions.get_mut(&c_conn).unwrap().combat.active_cast = Some(make_aoe(48, 37, player_id, true, true, 150.0, now));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let mut out = Vec::new();
        tick_player_skill_cast(&world_data, &store, &mut state, c_conn, player_id, true, now, &mut out);
        assert!(
            state.sessions[&c_conn].effects.iter().all(|e| e.key != "stun" && e.id != 48),
            "Thunder Storm (48) with 0 enemies must never stun caster"
        );

        // 2. Enemy + party ally in 150u aura: ONLY flagged enemy is stunned, never caster or party ally.
        let enemy1 = add_second_player(&mut state, &store, &world_data, 2, "HeadlessTsE1", 5000.0, 500.0);
        let e1_conn = *state.char_to_conn.get(&i64::from(enemy1)).unwrap();
        let ally = add_second_player(&mut state, &store, &world_data, 3, "HeadlessTsAlly", 5000.0, 500.0);
        let a_conn = *state.char_to_conn.get(&i64::from(ally)).unwrap();
        let _ = state.hot_world.set_position(enemy1, 100_060.0, 100_000.0, -3500.0);
        let _ = state.hot_world.set_position(ally, 100_040.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&e1_conn).unwrap().pvp_flag_until_ms = now + 20_000;
        state.sessions.get_mut(&c_conn).unwrap().party_id = Some(42);
        state.sessions.get_mut(&a_conn).unwrap().party_id = Some(42);
                state.sessions.get_mut(&c_conn).unwrap().combat.active_cast = Some(make_aoe(48, 37, player_id, true, true, 150.0, now + 10));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, c_conn, player_id, true, now + 10, &mut out);
        assert!(
            state.sessions[&e1_conn].effects.iter().any(|e| e.key == "stun" || e.id == 48),
            "Thunder Storm (48) must stun hostile enemy in aura"
        );
        assert!(
            state.sessions[&a_conn].effects.iter().all(|e| e.key != "stun" && e.id != 48),
            "Thunder Storm (48) must not stun party ally"
        );
        assert!(
            state.sessions[&c_conn].effects.iter().all(|e| e.key != "stun" && e.id != 48),
            "Thunder Storm (48) must not stun caster"
        );

        // 3. Ranged hostile AoE debuff (Poison Cloud 1167 -> area_radius=200 around enemy1):
        //    both primary enemy1 and secondary flagged enemy2 within 200u of enemy1 receive the debuff.
        let enemy2 = add_second_player(&mut state, &store, &world_data, 4, "HeadlessAoeE2", 5000.0, 500.0);
        let e2_conn = *state.char_to_conn.get(&i64::from(enemy2)).unwrap();
        let _ = state.hot_world.set_position(enemy2, 100_180.0, 100_000.0, -3500.0);
        state.sessions.get_mut(&e2_conn).unwrap().pvp_flag_until_ms = now + 20_000;
        state.sessions.get_mut(&e1_conn).unwrap().effects.clear();
        state.sessions.get_mut(&e2_conn).unwrap().effects.clear();
                let mut cloud_seed = 0u64;
        for s in 1..2_000_000u64 {
            let mut rng = l2_hot_combat_core::CombatRng::new(s);
            if rng.next_f64() * 100.0 < 1.0 && rng.next_f64() * 100.0 < 1.0 {
                cloud_seed = s;
                break;
            }
        }
        assert!(cloud_seed != 0);
        state.sessions.get_mut(&c_conn).unwrap().combat.active_cast = Some(make_aoe(1167, 6, enemy1, false, false, 200.0, now + 20));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(cloud_seed);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, c_conn, player_id, true, now + 20, &mut out);
        assert!(
            state.sessions[&e1_conn].effects.iter().any(|e| e.id == 1167),
            "ranged AoE debuff must land on primary enemy"
        );
        assert!(
            state.sessions[&e2_conn].effects.iter().any(|e| e.id == 1167),
            "ranged AoE debuff must land on secondary hostile enemy in radius"
        );
        assert!(
            state.sessions[&a_conn].effects.iter().all(|e| e.id != 1167),
            "ranged AoE debuff must not land on party ally"
        );
        assert!(
            state.sessions[&c_conn].effects.iter().all(|e| e.id != 1167),
            "ranged AoE debuff must not land on caster"
        );
    }

    #[test]
    fn offensive_bow_skill_consumes_equipped_arrow_stack_first_and_rejects_empty() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let (_, store, mut state, player_id, target_id) = mystic_test_world(1000.0, 55);
        let char_id = i64::from(player_id);
        let _ = state
            .hot_world
            .set_vitals(player_id, 1000.0, 1000.0, 1000.0, 1000.0, 200.0, 200.0);

        // Equip Short Bow (13, Weapon.Bow, no-grade, slot 14) and ONLY an equipped Wooden Arrow (17) stack (amount 1).
        let eq_arrow_only_id = {
            let mut st = store.lock().unwrap();
            let bow = st
                .add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 13,
                        name: "Short Bow".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            st.set_item_equip_state(char_id, bow[0].id, true, 14).unwrap();
            let arrow = st
                .add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 17,
                        name: "Wooden Arrow".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            st.set_item_equip_state(char_id, arrow[0].id, true, 8).unwrap();
            arrow[0].id
        };
        let mut out = Vec::new();
        super::items::refresh_actor_equipment_and_stats(
            &world_data, &store, &mut state, 1, false, false, false, &mut out,
        );
        let ps = state.hot_world.get_entity(player_id).unwrap();
        let _ = state.hot_world.set_position(target_id, ps.x + 50.0, ps.y, ps.z);
        let _ = state
            .hot_world
            .set_vitals(player_id, 1000.0, 1000.0, 1000.0, 1000.0, 200.0, 200.0);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_skills.insert(19, (1, false));
            s.target_id = Some(target_id as i32);
        }
        let saw_opcode = |cmds: &[OutboundCmd], op: u8| -> bool {
            cmds.iter().any(|cmd| match cmd {
                OutboundCmd::Send(1, f) => {
                    l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.first() == Some(&op))
                }
                _ => false,
            })
        };

        // 1. Equipped-only arrow stack passes pre-cast AND lands Double Shot (19), consuming 1 -> 0.
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 19, false, &mut out);
        let dbg: Vec<_> = out.iter().filter_map(|c| match c { OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f).ok().map(|b| (b.first().copied(), String::from_utf8_lossy(b).replace(char::from(0), ""))), _ => None }).collect(); assert!(saw_opcode(&out, 0x48), "Double Shot must start with equipped-only arrow stack: {dbg:?}");
        assert!(!saw_opcode(&out, 0x25), "Double Shot must not fail pre-cast with equipped arrow");
        let land_at = state.sessions[&1].combat.active_cast.expect("active cast").land_at_ms;
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, land_at, &mut out);
        assert!(!saw_opcode(&out, 0x25), "Double Shot must not abort at landing on equipped-only arrow stack");
        assert!(saw_opcode(&out, 0x1b), "landing arrow consume must emit ItemsList (0x1b)");
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            assert!(
                ch.items.iter().all(|it| it.id != eq_arrow_only_id),
                "last equipped arrow stack must be consumed and deleted"
            );
        }

        // 2. Negative control: with 0 matching arrows, Double Shot fails pre-cast without spending MP or cooldown.
        let mp_before = state.hot_world.get_entity(player_id).unwrap().mp;
        if let Some(s) = state.sessions.get_mut(&1) {
            s.skill_reuse_until.clear();
            s.combat.active_cast = None;
        }
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 19, false, &mut out);
        assert!(saw_opcode(&out, 0x25), "Double Shot with 0 arrows must emit ActionFailed");
        assert!(saw_opcode(&out, 0x4a), "Double Shot with 0 arrows must emit Speak refusal");
        assert!(!saw_opcode(&out, 0x48), "Double Shot with 0 arrows must not start cast");
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().mp, mp_before);
        assert!(state.sessions[&1].skill_reuse_until.is_empty());

        // 3. Grade/equipped control: unequipped D-grade stack (1341) stays untouched while equipped NG stack (17) is consumed.
        //    (Note: `add_item` merges same-selfId stacks even when equipped, matching `siege.rs`.)
        let (other_grade_id, eq_ng_id) = {
            let mut st = store.lock().unwrap();
            let other = st
                .add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 1341,
                        name: "Bone Arrow".to_string(),
                        amount: 5,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let eq = st
                .add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: 17,
                        name: "Wooden Arrow".to_string(),
                        amount: 2,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            st.set_item_equip_state(char_id, eq[0].id, true, 8).unwrap();
            (other[0].id, eq[0].id)
        };
        assert!(
            super::combat::consume_bow_arrow_stack(&store, player_id, 17, 1).is_some(),
            "equipped NG arrow consume must succeed"
        );
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            assert_eq!(ch.items.iter().find(|it| it.id == other_grade_id).unwrap().amount, 5);
            assert_eq!(ch.items.iter().find(|it| it.id == eq_ng_id).unwrap().amount, 1);
        }
    }

    #[test]
    fn vengeance_368_aggros_nearby_npc_and_swings() {
        let (_wd, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let real_data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&real_data_dir).expect("load real data");
        let now = state.wall_clock.now_ms();
        let ps = state.hot_world.get_entity(player_id).unwrap();
        let keltir_tpl = Arc::clone(world_data.npc_templates.get(&545).expect("Young Keltir 545"));
        state.npc_world.npcs.get_mut(&mob_id).unwrap().template = keltir_tpl;
        let _ = state.hot_world.set_position(mob_id, ps.x + 5.0, ps.y, ps.z);
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(mob_id);
        let mut out = Vec::new();
        let mut v_cast = base_test_cast(player_id, CastLandingKind::AggroHate, 3994.0);
        v_cast.skill_id = 368;
        v_cast.skill_level = 1;
        v_cast.area_radius = 80.0;
        apply_skill_aggro(&world_data, &store, &mut state, player_id, &v_cast, now, &mut out);
        assert!(
            state.npc_world.npcs[&mob_id].combat.is_some(),
            "Vengeance must engage mob within 80u"
        );
        assert!(
            state.npc_world.active_combat_npcs.contains(&mob_id),
            "Vengeance must register mob in active_combat_npcs"
        );
        out.clear();
        tick_combat(&world_data, &store, &mut state, now + 1_500, &mut out);
        let ops: Vec<u8> = out.iter().filter_map(|c| match c {
            OutboundCmd::Send(_, f) => l2_c4_protocol::unframe_body(f).ok().and_then(|b| b.first().copied()),
            _ => None,
        }).collect();
        assert!(
            ops.contains(&0x05) || ops.contains(&0x60),
            "aggroed mob must swing (0x05) or chase (0x60), got ops={ops:x?}, combat={:?}, nsnap={:?}, psnap={:?}",
            state.npc_world.npcs[&mob_id].combat,
            state.hot_world.get_entity(mob_id),
            state.hot_world.get_entity(player_id),
        );
    }

    #[test]
    fn fortune_of_noblesse_1325_buffs_party_member_in_range() {
        let (_wd, store, mut state, player_id, _mob_id) = mystic_test_world(1000.0, 50);
        let real_data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&real_data_dir).expect("load real data");
        let now = state.wall_clock.now_ms();
        let ps = state.hot_world.get_entity(player_id).unwrap();
        let ally_id = 990_002u32;
        state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: ally_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
            hp: 500.0, max_hp: 500.0, mp: 200.0, max_mp: 200.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: ps.x + 100.0, y: ps.y, z: ps.z,
            move_speed: 115.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        }).unwrap();
        let mut ally_sess = ConnSession::new([0u8; 8]);
        ally_sess.phase = ConnPhase::InWorld;
        let mut ally_actor = state.sessions[&1].actor.clone().unwrap();
        ally_actor.char_id = i64::from(ally_id);
        ally_actor.name = "HeadlessAlly".to_string();
        ally_sess.actor = Some(ally_actor);
        state.sessions.insert(2, ally_sess);
        state.char_to_conn.insert(i64::from(ally_id), 2);
        let gid = state.sim.parties.insert_test_party(
            i64::from(player_id),
            0,
            &[
                (i64::from(player_id), "HeadlessCaster"),
                (i64::from(ally_id), "HeadlessAlly"),
            ],
        );
        state.sessions.get_mut(&1).unwrap().party_id = Some(gid);
        state.sessions.get_mut(&2).unwrap().party_id = Some(gid);
        let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
        cast.skill_id = 1325;
        cast.skill_level = 1;
        cast.is_effect_skill = true;
        cast.target_is_party = true;
        cast.area_radius = 1000.0;
        cast.land_at_ms = now;
        cast.cool_end_ms = now;
        cast.launched = true;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
        let mut out = Vec::new();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now + 10, &mut out);
        assert!(
            state.sessions[&1].effects.iter().any(|e| e.id == 1325),
            "caster must receive Fortune of Noblesse (1325)"
        );
        assert!(
            state.sessions[&2].effects.iter().any(|e| e.id == 1325),
            "party member within 1000u must receive Fortune of Noblesse (1325)"
        );
    }
    #[test]
    fn seed_skills_bypass_offensive_debuff_resist_while_debuffs_roll() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, caster_id, _) = mystic_test_world(1000.0, 50);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let target_id = add_second_player(&mut state, &store, &world_data, 2, "HeadlessSeedTgt", 1000.0, 500.0);
        let now_ms = state.wall_clock.now_ms();
        // Give the target extreme M.Def (and caster level 68 vs target 78) so any offensive debuff roll fails.
        let target_conn = *state.char_to_conn.get(&i64::from(target_id)).unwrap();
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 68;
        let t_actor = state.sessions.get_mut(&target_conn).unwrap().actor.as_mut().unwrap();
        t_actor.level = 78;
        t_actor.combat.m_def = 50_000.0;
        let mut out = Vec::new();
        for seed_id in [1285_u32, 1286, 1287] {
            let def = world_data.skill_def(seed_id).expect("seed def");
            let lv = def.resolve_level_def(1).expect("seed lv1");
            let sem = resolve_rule(
                seed_id as i32,
                lv.level,
                &def.name,
                lv.power,
                f64::from(def.buff),
                def.spell,
                f64::from(def.distance),
            );
            assert!(
                super::super::effects::roll_effect_land(
                    &world_data,
                    &mut state,
                    caster_id,
                    target_id,
                    seed_id as i32,
                    1,
                    true,
                    &sem,
                    lv.magic_level,
                    false,
                    now_ms,
                    &mut out,
                ),
                "seed skill {seed_id} must bypass offensive debuff resist roll"
            );
        }
        // Negative control: offensive debuff 1201 (Dryad Root) must still be resisted under the same stats.
        let root_def = world_data.skill_def(1201).expect("1201 def");
        let root_lv = root_def.resolve_level_def(1).expect("1201 lv1");
        let root_sem = resolve_rule(
            1201,
            root_lv.level,
            &root_def.name,
            root_lv.power,
            f64::from(root_def.buff),
            root_def.spell,
            f64::from(root_def.distance),
        );
        assert!(
            !super::super::effects::roll_effect_land(
                &world_data,
                &mut state,
                caster_id,
                target_id,
                1201,
                1,
                true,
                &root_sem,
                root_lv.magic_level,
                false,
                now_ms,
                &mut out,
            ),
            "offensive debuff 1201 must still fail roll_effect_land against extreme M.Def"
        );
    }

    #[test]
    fn block_hp_and_mp_gate_heals_balance_life_mana_restore_and_drain_self_heal() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let now_ms = state.wall_clock.now_ms() + 100;
        let _ = state.hot_world.set_vitals(player_id, 400.0, 1000.0, 300.0, 1000.0, 0.0, 0.0);
        let mk_flag = |key: &str, flag: &str| super::super::effects::ActiveEffect {
            key: key.to_string(), id: 9020, level: 1, name: key.to_string(),
            kind: l2_hot_combat_core::effects::EffectKind::Buff, category: key.to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: Vec::new(), conditional_stats: Vec::new(),
            bool_stats: vec![(flag.to_string(), true)],
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: player_id, source_playable: false, expires_at_ms: Some(now_ms + 60_000), sequence: 1,
        };
        let mut heal_cast = drain_cast(player_id, 200.0);
        heal_cast.is_drain_skill = false;
        heal_cast.is_enemy_target = false;
        heal_cast.landing_kind = CastLandingKind::Heal;
        let mut mana_cast = heal_cast.clone();
        mana_cast.landing_kind = CastLandingKind::ManaHeal;
        mana_cast.power = 150.0;
        let mut out = Vec::new();

        // blockHp blocks heal + drain self-heal, allows ManaHeal.
        state.sessions.get_mut(&1).unwrap().effects = vec![mk_flag("hp_blk", "blockHp")];
        apply_skill_heal(&world_data, &store, &mut state, 1, player_id, &heal_cast, now_ms, &mut out);
        apply_mana_restore(&mut state, 1, player_id, &mana_cast, now_ms, &mut out);
        apply_skill_drain(&world_data, &store, &mut state, 1, player_id, &drain_cast(mob_id, 50.0), now_ms, &mut false, &mut out);
        let s1 = state.hot_world.get_entity(player_id).unwrap();
        assert_eq!(s1.hp, 400.0, "blockHp must block skill heal and drain self-heal");
        assert_eq!(s1.mp, 450.0, "blockHp must still allow ManaHeal");

        // blockMp blocks ManaHeal, allows skill heal.
        state.sessions.get_mut(&1).unwrap().effects = vec![mk_flag("mp_blk", "blockMp")];
        apply_skill_heal(&world_data, &store, &mut state, 1, player_id, &heal_cast, now_ms, &mut out);
        apply_mana_restore(&mut state, 1, player_id, &mana_cast, now_ms, &mut out);
        let s2 = state.hot_world.get_entity(player_id).unwrap();
        assert!(s2.hp > 400.0, "blockMp must still allow skill heal");
        assert_eq!(s2.mp, 450.0, "blockMp must block ManaHeal");

        // apply_balance_life excludes blockHp party member from receiving or donating HP.
        let ally = player_id + 1;
        let mut ally_actor = state.sessions[&1].actor.clone().unwrap();
        ally_actor.char_id = i64::from(ally);
        ally_actor.name = "headless-bal-ally".to_string();
        let mut ally_sess = ConnSession::new([0u8; 8]);
        ally_sess.actor = Some(ally_actor);
        ally_sess.phase = ConnPhase::InWorld;
        state.sessions.insert(2, ally_sess);
        state.char_to_conn.insert(i64::from(ally), 2);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: ally, flags: FLAG_ALIVE,
            hp: 900.0, max_hp: 1000.0, mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0, x: 0.0, y: 0.0, z: 0.0,
            move_speed: 115.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let _party_id = state.sim.parties.insert_test_party(
            i64::from(player_id),
            0,
            &[(i64::from(player_id), "headless-char-1"), (i64::from(ally), "headless-bal-ally")],
        );
        let _ = state.hot_world.set_vitals(player_id, 200.0, 1000.0, 450.0, 1000.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().effects = vec![mk_flag("hp_blk", "blockHp")];
        let mut bal_cast = heal_cast.clone();
        bal_cast.landing_kind = CastLandingKind::BalanceLife;
        bal_cast.target_is_party = true;
        bal_cast.area_radius = 1000.0;
        apply_balance_life(&world_data, &store, &mut state, 1, player_id, &bal_cast, now_ms, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 200.0, "blockHp member must stay at 200 HP in Balance Life");
        assert_eq!(state.hot_world.get_entity(ally).unwrap().hp, 900.0, "ally must not donate HP to blockHp member");
    }

    #[test]
    fn harvest_2098_leaves_corpse_intact() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let now_ms = state.wall_clock.now_ms() + 100;
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = true;
        let _ = state.hot_world.set_vitals(mob_id, 0.0, 1000.0, 0.0, 0.0, 0.0, 0.0);
        let mut harvest_cast = drain_cast(mob_id, 0.0);
        harvest_cast.skill_id = 2098;
        harvest_cast.skill_level = 1;
        harvest_cast.is_drain_skill = false;
        harvest_cast.is_damage_skill = false;
        harvest_cast.is_effect_skill = false;
        harvest_cast.is_harvest = true;
        harvest_cast.is_corpse_target = true;
        harvest_cast.land_at_ms = now_ms;
        harvest_cast.cool_end_ms = now_ms;
        harvest_cast.launched = true;
        harvest_cast.landed = false;
        let mut out = Vec::new();
        // Failure path (unsown corpse).
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(harvest_cast.clone());
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now_ms, &mut out);
        assert!(state.hot_world.get_entity(mob_id).is_some(), "failed harvest must leave corpse intact");

        // Spoiled corpse path (also sown).
        state.npc_world.npcs.get_mut(&mob_id).unwrap().spoil = Some(super::super::npc_world::NpcSpoilState {
            spoiled: true,
            swept: false,
            spoiler_id: i64::from(player_id),
            spoiled_at_ms: now_ms,
        });
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(harvest_cast);
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now_ms + 10, &mut out);
        assert!(state.hot_world.get_entity(mob_id).is_some(), "harvest on spoiled corpse must leave corpse intact");
    }

    #[test]
    fn corpse_drain_consumes_corpse_and_distance_magic_scales_damage() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let now_ms = state.wall_clock.now_ms() + 100;
        // 1. Live drain negative control: target survives and is not consumed.
        let mut live_drain = drain_cast(mob_id, 10.0);
        live_drain.is_corpse_target = false;
        let mut out = Vec::new();
        apply_skill_drain(&world_data, &store, &mut state, 1, player_id, &live_drain, now_ms, &mut false, &mut out);
        assert!(state.hot_world.get_entity(mob_id).is_some(), "live drain must not consume target");

        // 2. Corpse drain positive control (1151): heals caster and consumes dead mob corpse.
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = true;
        let _ = state.hot_world.set_vitals(mob_id, 0.0, 1000.0, 0.0, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(player_id, 300.0, 1000.0, 500.0, 500.0, 0.0, 0.0);
        let mut corpse_drain = drain_cast(mob_id, 0.0);
        corpse_drain.skill_id = 1151;
        corpse_drain.is_corpse_target = true;
        corpse_drain.absorb_abs = 260.0;
        corpse_drain.absorb_part = 0.0;
        apply_skill_drain(&world_data, &store, &mut state, 1, player_id, &corpse_drain, now_ms, &mut false, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 560.0);
        assert!(state.hot_world.get_entity(mob_id).is_none(), "corpse drain must consume NPC corpse");

        // 3. Distance magic scaling (4289 Wyvern Breath): point-blank > max-range damage.
        let (mut wd2, st2, mut state2, p2, m2) = mystic_test_world(10_000.0, 50);
        wd2.add_test_skill(SkillDef {
            self_id: 4289, name: "Wyvern Breath".to_string(), passive: false, spell: true,
            distance: 700, hit_time: 1000, reuse: 6000, buff: 0, summon_total_life_time: 0,
            summon_time_lost_idle: 0, summon_time_lost_active: 0, summon_item_id_ot: 0,
            summon_item_consume_steps: 0, summon_is_cubic: false, summon_activation_time_s: 0,
            summon_activation_chance: 0, summon_save_cubic_on_exit: false, levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1, power: 379.0, mp: 0.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0,
                magic_level: Some(70), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None,
            }],
        });
        let mut w_cast = drain_cast(m2, 379.0);
        w_cast.skill_id = 4289;
        w_cast.is_drain_skill = false;
        w_cast.is_damage_skill = true;
        w_cast.magic_skill = true;
        w_cast.area_radius = 0.0;
        let _ = state2.hot_world.set_position(p2, 0.0, 0.0, 0.0);
        let _ = state2.hot_world.set_position(m2, 0.0, 0.0, 0.0);
        let mut out2 = Vec::new();
        assert!(apply_skill_damage(&wd2, &st2, &mut state2, 1, p2, &w_cast, now_ms, &mut false, &mut out2));
        let dmg_close = 10_000.0 - state2.hot_world.get_entity(m2).unwrap().hp;

        let _ = state2.hot_world.set_vitals(m2, 10_000.0, 10_000.0, 0.0, 0.0, 0.0, 0.0);
        let _ = state2.hot_world.set_position(m2, 700.0, 0.0, 0.0);
        assert!(apply_skill_damage(&wd2, &st2, &mut state2, 1, p2, &w_cast, now_ms + 10, &mut false, &mut out2));
        let dmg_far = 10_000.0 - state2.hot_world.get_entity(m2).unwrap().hp;
        assert!(
            dmg_close > dmg_far * 2.5,
            "Wyvern Breath point-blank ({dmg_close}) must be ~3.3x max-range ({dmg_far})"
        );
    }

    #[test]
    fn skill_mastery_landing_roll_doubles_buff_duration() {
        let (mut world_data, store, mut state, player_id, _mob_id) = mystic_test_world(1000.0, 50);
        world_data.add_test_skill(SkillDef {
            self_id: 1068, name: "Might".to_string(), passive: false, spell: true,
            distance: 400, hit_time: 1000, reuse: 6000, buff: 1_200_000, summon_total_life_time: 0,
            summon_time_lost_idle: 0, summon_time_lost_active: 0, summon_item_id_ot: 0,
            summon_item_consume_steps: 0, summon_is_cubic: false, summon_activation_time_s: 0,
            summon_activation_chance: 0, summon_save_cubic_on_exit: false, levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1, power: 0.0, mp: 10.0, mp_consume1: 2.0, mp_consume2: 8.0, hp: 0.0,
                magic_level: Some(7), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None,
            }],
        });
        world_data.add_test_skill(SkillDef {
            self_id: 1177, name: "Wind Strike".to_string(), passive: false, spell: true,
            distance: 600, hit_time: 1200, reuse: 6000, buff: 0, summon_total_life_time: 0,
            summon_time_lost_idle: 0, summon_time_lost_active: 0, summon_item_id_ot: 0,
            summon_item_consume_steps: 0, summon_is_cubic: false, summon_activation_time_s: 0,
            summon_activation_chance: 0, summon_save_cubic_on_exit: false, levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1, power: 12.0, mp: 9.0, mp_consume1: 2.0, mp_consume2: 7.0, hp: 0.0,
                magic_level: Some(1), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None,
            }],
        });
        let now_ms = state.wall_clock.now_ms() + 100;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.skill_mastery = 0.0;
        assert!(!roll_player_skill_mastery_double_duration(&world_data, &mut state, 1, 1068, 1, true, now_ms));

        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.skill_mastery = 50.0;
            a.combat.skill_mastery_mul = 2.0;
        }
        assert!(roll_player_skill_mastery_double_duration(&world_data, &mut state, 1, 1068, 1, true, now_ms));
        // Negative control: instant damage skill without timed effect returns false.
        assert!(!roll_player_skill_mastery_double_duration(&world_data, &mut state, 1, 1177, 1, true, now_ms));
        let _ = (store, player_id);
    }

    #[test]
    fn dispel_all_removes_buffs_and_debuffs_respects_immunity_and_category_vuln() {
        let (mut wd, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, -90550);
        wd.add_test_skill(SkillDef {
            self_id: 4094, name: "NPC Cancel".to_string(), passive: false, spell: true,
            distance: 600, hit_time: 1000, reuse: 6000, buff: 0, summon_total_life_time: 0,
            summon_time_lost_idle: 0, summon_time_lost_active: 0, summon_item_id_ot: 0,
            summon_item_consume_steps: 0, summon_is_cubic: false, summon_activation_time_s: 0,
            summon_activation_chance: 0, summon_save_cubic_on_exit: false, levels: vec![12],
            level_defs: vec![SkillLevelDef {
                level: 12, power: 0.0, mp: 0.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0,
                magic_level: Some(95), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None,
            }],
        });
        let now = 50_000u64;
        let mk = |id: u32, key: &str, kind: l2_hot_combat_core::EffectKind, dispellable: bool, toggle: bool, stats: Vec<(&str, f64)>| {
            super::super::effects::ActiveEffect {
                key: key.to_string(), id, level: 1, name: key.to_string(), kind,
                category: "buff".to_string(), stack_family: None, stack_order: 1.0,
                dispellable, toggle,
                stats: stats.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                conditional_stats: Vec::new(), bool_stats: Vec::new(),
                dot: None, hot: None, mana_dot: None, mana_hot: None,
                source_id: 0, source_playable: false, expires_at_ms: Some(now + 60_000), sequence: u64::from(id),
            }
        };
        let mut dispel_cast = drain_cast(player_id, 0.0);
        dispel_cast.skill_id = 4094;
        dispel_cast.skill_level = 12;
        dispel_cast.landing_kind = CastLandingKind::Cancel;
        dispel_cast.is_drain_skill = false;
        dispel_cast.is_damage_skill = false;
        dispel_cast.magic_level = 95.0;

        // Positive: removes dispellable buff and debuff, keeps toggle and non-dispellable.
        state.sessions.get_mut(&1).unwrap().effects = vec![
            mk(1068, "might", l2_hot_combat_core::EffectKind::Buff, true, false, vec![]),
            mk(1168, "poison", l2_hot_combat_core::EffectKind::Debuff, true, false, vec![]),
            mk(312, "toggle_eff", l2_hot_combat_core::EffectKind::Buff, true, true, vec![]),
            mk(4082, "undispellable", l2_hot_combat_core::EffectKind::Debuff, false, false, vec![]),
        ];
        // Set cancel_vuln_mul/cancel_debuff_vuln_mul to 1.0 on actor combat stats.
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.cancel_vuln_mul = 1.0;
            a.combat.cancel_debuff_vuln_mul = 1.0;
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(1);
        let mut out = Vec::new();
        let removed = apply_skill_dispel(&wd, &store, &mut state, mob_id, &dispel_cast, now, &mut out);
        assert_eq!(removed, 2, "i_dispel_all must dispel both buff and debuff");
        let kept: Vec<&str> = state.sessions[&1].effects.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(kept, vec!["toggle_eff", "undispellable"]);

        // Negative control: category-scoped cancelVuln=0 protects buffs while debuffs remain dispellable.
        state.sessions.get_mut(&1).unwrap().effects = vec![
            mk(1068, "might", l2_hot_combat_core::EffectKind::Buff, true, false, vec![]),
            mk(1168, "poison", l2_hot_combat_core::EffectKind::Debuff, true, false, vec![]),
        ];
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.cancel_vuln_mul = 0.0;
            a.combat.cancel_debuff_vuln_mul = 1.0;
        }
        let removed2 = apply_skill_dispel(&wd, &store, &mut state, mob_id, &dispel_cast, now, &mut out);
        assert_eq!(removed2, 1, "cancelVuln=0 must protect buff while debuff is dispelled");
        assert_eq!(state.sessions[&1].effects[0].key, "might");

        // Cap enforcement: 4177 caps at 5, 4334 caps at 25, and magic_level == -1 (4082) stays immune.
        wd.add_test_skill(SkillDef {
            self_id: 4177, name: "BOSS Cancel Magic".to_string(), passive: false, spell: true,
            distance: -1, hit_time: 1500, reuse: 6000, buff: 0, summon_total_life_time: 0,
            summon_time_lost_idle: 0, summon_time_lost_active: 0, summon_item_id_ot: 0,
            summon_item_consume_steps: 0, summon_is_cubic: false, summon_activation_time_s: 0,
            summon_activation_chance: 0, summon_save_cubic_on_exit: false, levels: vec![12],
            level_defs: vec![SkillLevelDef {
                level: 12, power: 0.0, mp: 0.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0,
                magic_level: Some(99), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None,
            }],
        });
        wd.add_test_skill(SkillDef {
            self_id: 4082, name: "Poison of Death".to_string(), passive: false, spell: true,
            distance: 600, hit_time: 0, reuse: 0, buff: 4_200_000, summon_total_life_time: 0,
            summon_time_lost_idle: 0, summon_time_lost_active: 0, summon_item_id_ot: 0,
            summon_item_consume_steps: 0, summon_is_cubic: false, summon_activation_time_s: 0,
            summon_activation_chance: 0, summon_save_cubic_on_exit: false, levels: vec![1],
            level_defs: vec![SkillLevelDef {
                level: 1, power: 0.0, mp: 0.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0,
                magic_level: Some(-1), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None,
            }],
        });
        let mut many_effs: Vec<_> = (0..8u32)
            .map(|i| mk(1068 + i, &format!("b{i}"), l2_hot_combat_core::EffectKind::Buff, true, false, vec![]))
            .collect();
        many_effs.push(mk(4082, "ml_neg1", l2_hot_combat_core::EffectKind::Debuff, true, false, vec![]));
        state.sessions.get_mut(&1).unwrap().effects = many_effs;
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.cancel_vuln_mul = 1.0;
            a.combat.cancel_debuff_vuln_mul = 1.0;
        }
        let mut boss_cancel = dispel_cast.clone();
        boss_cancel.skill_id = 4177;
        boss_cancel.skill_level = 12;
        boss_cancel.magic_level = 99.0;
        boss_cancel.area_radius = 200.0;
        let removed_cap = apply_skill_dispel(&wd, &store, &mut state, mob_id, &boss_cancel, now, &mut out);
        assert_eq!(removed_cap, 5, "4177 must enforce max_cancelled=5 cap (got {removed_cap})");
        assert!(state.sessions[&1].effects.iter().any(|e| e.key == "ml_neg1"), "magic_level == -1 effect must survive i_dispel_all");
        assert_eq!(resolve_rule(4334, 1, "SSQ Cancel", 0.0, 0.0, false, 1000.0).magic_level, Some(99.0));
        assert_eq!(resolve_rule(4334, 1, "SSQ Cancel", 0.0, 0.0, false, 1000.0).max_cancelled, Some(25.0));
        assert!(resolve_rule(4147, 1, "Area Dispel", 0.0, 0.0, false, 200.0).dispel_all);
    }

    #[test]
    fn i_death_kill_chance_sets_player_cp_zero_and_emits_sysmsg_and_overhit_flags() {
        // Verify C4 skill rules for magic overhit (1264, 1292, 1339), i_death (343, 344), and hp_link (314).
        for sid in [1264, 1265, 1266, 1267, 1292, 1293, 1294, 1339, 1340, 1341] {
            let sem = resolve_rule(sid, 1, "", 0.0, 0.0, true, 900.0);
            assert!(sem.over_hit, "magic skill {sid} must enable over_hit");
        }
        assert!(matches!(resolve_rule(343, 1, "", 0.0, 0.0, false, 900.0).lethal, Some(l2_skills_core::skill_rules::LethalDef::KillChance(c)) if (c - 2.0).abs() < 1e-9));
        assert!(matches!(resolve_rule(344, 1, "", 0.0, 0.0, false, 40.0).lethal, Some(l2_skills_core::skill_rules::LethalDef::KillChance(c)) if (c - 6.0).abs() < 1e-9));
        assert!(resolve_rule(314, 1, "", 0.0, 0.0, false, 900.0).hp_link);
        assert!(!resolve_rule(1177, 1, "", 0.0, 0.0, true, 600.0).over_hit);

        let (wd, store, mut state, player_id, mob_id) = mystic_test_world(10_000.0, -90400);
        let winning_seed = (1u64..10_000)
            .find(|&seed| l2_hot_combat_core::CombatRng::new(seed).next_f64() < 0.01)
            .expect("winning seed");
        let victim = add_second_player(&mut state, &store, &wd, 2, "HeadlessLethal", 5000.0, 2000.0);
        let mut lethal_cast = drain_cast(victim, 10.0);
        lethal_cast.skill_id = 344;
        lethal_cast.magic_skill = false;
        lethal_cast.uses_magic_formula = false;
        lethal_cast.is_drain_skill = false;
        lethal_cast.is_damage_skill = true;
        lethal_cast.lethal = Some(l2_skills_core::skill_rules::LethalDef::KillChance(6.0));
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        let mut out = Vec::new();
        let res = try_apply_lethal_strike(&wd, &store, &mut state, player_id, &lethal_cast, &mut out)
            .expect("KillChance(6.0) must proc on low roll");
        assert_eq!(res.hp_after, 1.0);
        let vsnap = state.hot_world.get_entity(victim).unwrap();
        assert_eq!(vsnap.hp, 1.0);
        assert_eq!(vsnap.cp, 0.0, "i_death player hit must zero CP");
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == 1 && f.get(2) == Some(&0x64) && f.len() >= 7 && i32::from_le_bytes([f[3], f[4], f[5], f[6]]) == 1668)),
            "i_death on player must send SystemMessage 1668"
        );
        // Negative control: high roll > 6% does not proc.
        let losing_seed = (1u64..10_000)
            .find(|&seed| l2_hot_combat_core::CombatRng::new(seed).next_f64() > 0.5)
            .expect("losing seed");
        let _ = state.hot_world.set_vitals(victim, 5000.0, 5000.0, 100.0, 100.0, 2000.0, 2000.0);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(losing_seed);
        out.clear();
        assert!(try_apply_lethal_strike(&wd, &store, &mut state, player_id, &lethal_cast, &mut out).is_none());
        // Negative control: blockHp protects player from lethal strike even on winning roll.
        state.sessions.get_mut(&2).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "blk_hp".to_string(), id: 9010, level: 1, name: "blk_hp".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff, category: "buff".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: vec![], conditional_stats: vec![], bool_stats: vec![("blockHp".to_string(), true)],
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: 0, source_playable: false, expires_at_ms: Some(state.wall_clock.now_ms() + 60_000), sequence: 1,
        });
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        out.clear();
        assert!(try_apply_lethal_strike(&wd, &store, &mut state, player_id, &lethal_cast, &mut out).is_none(), "blockHp must block i_death");
        assert_eq!(state.hot_world.get_entity(victim).unwrap().hp, 5000.0);
        let _ = mob_id;
    }

    #[test]
    fn i_death_apply_skill_damage_procs_on_full_cp_absorb_and_respects_block_hp() {
        let (wd, store, mut state, player_id, _mob_id) = mystic_test_world(10_000.0, -90400);
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.p_atk = 100.0;
            a.combat.p_atk_rnd = 0.0;
            a.combat.crit_damage_mul = 1.0;
            a.combat.crit_damage_add = 0.0;
        }
        let victim = add_second_player(&mut state, &store, &wd, 2, "HeadlessCpLethal", 5000.0, 2000.0);
        // Physical skill with base_crit_rate = 0 draws 1 RNG value (spread) in
        // compute_skill_damage, then 1 RNG value in try_apply_lethal_strike.
        let winning_seed = (1u64..100_000)
            .find(|&seed| {
                let mut rng = l2_hot_combat_core::CombatRng::new(seed);
                let _spread = rng.next_f64();
                rng.next_f64() < 0.01
            })
            .expect("winning seed for post-spread lethal roll");
        let mut lethal_cast = drain_cast(victim, 50.0);
        lethal_cast.skill_id = 344;
        lethal_cast.magic_skill = false;
        lethal_cast.uses_magic_formula = false;
        lethal_cast.is_drain_skill = false;
        lethal_cast.is_damage_skill = true;
        lethal_cast.is_enemy_target = true;
        lethal_cast.base_crit_rate = 0.0;
        lethal_cast.lethal = Some(l2_skills_core::skill_rules::LethalDef::KillChance(6.0));
        let now = state.wall_clock.now_ms();
        let mut reflected = false;
        let mut out = Vec::new();
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        assert!(apply_skill_damage(
            &wd,
            &store,
            &mut state,
            1,
            player_id,
            &lethal_cast,
            now,
            &mut reflected,
            &mut out
        ));
        let vsnap = state.hot_world.get_entity(victim).unwrap();
        assert_eq!(vsnap.cp, 0.0, "full-CP absorbed i_death hit must still zero CP");
        assert_eq!(vsnap.hp, 1.0, "full-CP absorbed i_death hit must still drop HP to 1");
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == 1 && f.get(2) == Some(&0x64) && f.len() >= 7 && i32::from_le_bytes([f[3], f[4], f[5], f[6]]) == 1667)),
            "full-CP i_death proc must send SystemMessage 1667 to attacker"
        );
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == 1 && f.get(2) == Some(&0x64) && f.len() >= 7 && i32::from_le_bytes([f[3], f[4], f[5], f[6]]) == 1668)),
            "full-CP i_death proc on player must send SystemMessage 1668 to attacker"
        );

        // Negative control: blockHp blocks both damage and lethal proc on winning roll.
        let _ = state.hot_world.set_vitals(victim, 5000.0, 5000.0, 100.0, 100.0, 2000.0, 2000.0);
        state.sessions.get_mut(&2).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "blk_hp".to_string(), id: 9010, level: 1, name: "blk_hp".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff, category: "buff".to_string(),
            stack_family: None, stack_order: 1.0, dispellable: true, toggle: false,
            stats: vec![], conditional_stats: vec![], bool_stats: vec![("blockHp".to_string(), true)],
            dot: None, hot: None, mana_dot: None, mana_hot: None,
            source_id: 0, source_playable: false, expires_at_ms: Some(now + 60_000), sequence: 1,
        });
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(winning_seed);
        out.clear();
        assert!(apply_skill_damage(
            &wd,
            &store,
            &mut state,
            1,
            player_id,
            &lethal_cast,
            now,
            &mut reflected,
            &mut out
        ));
        let blocked = state.hot_world.get_entity(victim).unwrap();
        assert_eq!(blocked.cp, 2000.0, "blockHp must prevent CP damage through apply_skill_damage");
        assert_eq!(blocked.hp, 5000.0, "blockHp must prevent HP drop and i_death proc");
        assert!(
            !out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == 1 && f.get(2) == Some(&0x64) && f.len() >= 7 && matches!(i32::from_le_bytes([f[3], f[4], f[5], f[6]]), 1667 | 1668))),
            "blocked i_death hit must not emit 1667 or 1668"
        );
    }

    #[test]
    fn hp_link_skill_314_scales_by_missing_hp_and_zeroes_at_full_hp() {
        let sem = resolve_rule(314, 1, "Fatal Counter", 2908.0, 0.0, false, 900.0);
        assert!(sem.hp_link);
        assert_eq!(effective_skill_power(&sem, 2908.0, 1000.0, 1000.0), 2908.0);
        assert_eq!(effective_skill_power(&sem, 2908.0, 100.0, 1000.0), 2908.0);

        let (wd, store, mut state, player_id, mob_id) = mystic_test_world(50_000.0, 50);
        {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.combat.p_atk = 500.0;
            a.combat.p_atk_rnd = 0.0;
            a.combat.crit_damage_mul = 1.0;
            a.combat.crit_damage_add = 0.0;
        }
        let mut cast = drain_cast(mob_id, 2908.0);
        cast.skill_id = 314;
        cast.skill_level = 1;
        cast.magic_skill = false;
        cast.is_drain_skill = false;
        cast.is_damage_skill = true;
        cast.base_crit_rate = 0.0;
        cast.hp_link = true;
        let now = state.wall_clock.now_ms();
        let mut reflected = false;
        let mut out = Vec::new();

        // Full HP (100%) -> real apply_skill_damage deals 0 damage.
        let _ = state.hot_world.set_vitals(player_id, 1000.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(mob_id, 50_000.0, 50_000.0, 0.0, 0.0, 0.0, 0.0);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(1);
        assert!(apply_skill_damage(&wd, &store, &mut state, 1, player_id, &cast, now, &mut reflected, &mut out));
        let dmg_full = 50_000.0 - state.hot_world.get_entity(mob_id).unwrap().hp;
        assert_eq!(dmg_full, 0.0, "Fatal Counter at 100% HP must deal 0 damage via apply_skill_damage");

        // 40% HP -> deals positive baseline damage.
        let _ = state.hot_world.set_vitals(player_id, 400.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(mob_id, 50_000.0, 50_000.0, 0.0, 0.0, 0.0, 0.0);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(1);
        assert!(apply_skill_damage(&wd, &store, &mut state, 1, player_id, &cast, now, &mut reflected, &mut out));
        let dmg_40 = 50_000.0 - state.hot_world.get_entity(mob_id).unwrap().hp;
        assert!(dmg_40 > 0.0, "Fatal Counter at 40% HP must deal positive damage");

        // 10% HP -> deals ~1.6x the 40% HP damage.
        let _ = state.hot_world.set_vitals(player_id, 100.0, 1000.0, 100.0, 100.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(mob_id, 50_000.0, 50_000.0, 0.0, 0.0, 0.0, 0.0);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(1);
        assert!(apply_skill_damage(&wd, &store, &mut state, 1, player_id, &cast, now, &mut reflected, &mut out));
        let dmg_10 = 50_000.0 - state.hot_world.get_entity(mob_id).unwrap().hp;
        assert!(dmg_10 > dmg_40 * 1.4, "Fatal Counter at 10% HP ({dmg_10}) must exceed 1.4x 40% HP damage ({dmg_40})");
    }

    #[test]
    fn corpse_drain_scales_by_level_and_recipe_skills_and_scroll_teleport_work() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let now_ms = state.wall_clock.now_ms() + 100;
        // 1. i_hp_by_level_self: caster lv55 vs corpse lv50 -> 50% of 260 = 130 HP.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 55;
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = true;
        state.npc_world.npcs.get_mut(&mob_id).unwrap().template = Arc::new(NpcTemplate {
            level: 50,
            ..(*state.npc_world.npcs[&mob_id].template).clone()
        });
        let _ = state.hot_world.set_vitals(mob_id, 0.0, 1000.0, 0.0, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_vitals(player_id, 200.0, 1000.0, 500.0, 500.0, 0.0, 0.0);
        let mut drain = drain_cast(mob_id, 0.0);
        drain.skill_id = 1151;
        drain.is_corpse_target = true;
        drain.absorb_abs = 260.0;
        drain.absorb_part = 0.0;
        let mut out = Vec::new();
        apply_skill_drain(&world_data, &store, &mut state, 1, player_id, &drain, now_ms, &mut false, &mut out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().hp, 330.0);

        // 2. i_open_dwarf_recipebook (1321) and i_open_common_recipebook (1322).
        for (sid, name) in [(1321, "Dwarven Craft"), (1322, "Common Craft"), (172, "Create Item"), (1320, "Create Common Item")] {
            world_data.add_test_skill(SkillDef {
                self_id: sid, name: name.to_string(), passive: matches!(sid, 172 | 1320), spell: false,
                distance: -1, hit_time: 0, reuse: 0, buff: 0, summon_total_life_time: 0,
                summon_time_lost_idle: 0, summon_time_lost_active: 0, summon_item_id_ot: 0,
                summon_item_consume_steps: 0, summon_is_cubic: false, summon_activation_time_s: 0,
                summon_activation_chance: 0, summon_save_cubic_on_exit: false, levels: vec![1],
                level_defs: vec![SkillLevelDef {
                    level: 1, power: 0.0, mp: 0.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0,
                    magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None,
                }],
            });
        }
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1321, (1, false));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(172, (1, true));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1322, (1, false));
        state.sessions.get_mut(&1).unwrap().known_skills.insert(1320, (1, true));
        // 2. i_open_dwarf_recipebook (1321) and i_open_common_recipebook (1322) work while seated.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().seated = true;
        let decode_recipe_book = |cmds: &[OutboundCmd]| -> Option<(i32, i32, Vec<i32>)> {
            let pkt = cmds.iter().find_map(|c| match c {
                OutboundCmd::Send(1, b) if b.len() >= 15 && b[2] == 0xd6 => Some(b),
                _ => None,
            })?;
            let mut r = l2_c4_protocol::wire::PacketReader::new(&pkt[2..]);
            let dwarven_flag = r.read_d().unwrap();
            let max_mp = r.read_d().unwrap();
            let count = r.read_d().unwrap();
            let mut ids = Vec::new();
            for _ in 0..count {
                ids.push(r.read_d().unwrap());
                let _ = r.read_d().unwrap();
            }
            Some((dwarven_flag, max_mp, ids))
        };
        let mut out_dwarf = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1321, false, &mut out_dwarf);
        let (dwarf_flag, dwarf_max_mp, _) =
            decode_recipe_book(&out_dwarf).expect("seated skill 1321 must emit RecipeBookItemList (0xd6)");
        assert_eq!(dwarf_flag, 0);
        assert!(dwarf_max_mp > 0);
        let mut out_common = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1322, false, &mut out_common);
        let (common_flag, common_max_mp, _) =
            decode_recipe_book(&out_common).expect("seated skill 1322 must emit RecipeBookItemList (0xd6)");
        assert_eq!(common_flag, 1);
        assert!(common_max_mp > 0);

        // Negative controls: blocked while private store is open or while stunned.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        let mut out_store = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1321, false, &mut out_store);
        assert!(decode_recipe_book(&out_store).is_none());
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        state.sessions.get_mut(&1).unwrap().effects.push(super::super::effects::ActiveEffect {
            id: 100,
            level: 1,
            key: "stun".to_string(),
            name: "Stun".to_string(),
            category: "stun".to_string(),
            stack_family: None,
            stack_order: 1.0,
            kind: l2_hot_combat_core::effects::EffectKind::Debuff,
            toggle: false,
            dispellable: true,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: vec![("stunned".to_string(), true)],
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: mob_id,
            source_playable: false,
            expires_at_ms: Some(now_ms + 5000),
            sequence: 1,
        });
        let mut out_stun = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1322, false, &mut out_stun);
        assert!(decode_recipe_book(&out_stun).is_none());
        state.sessions.get_mut(&1).unwrap().effects.clear();
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().seated = false;

        // 3. i_teleport (2213:10 -> Giran exact coords 83378, 147999, -3400).
        let mut tp_cast = base_test_cast(player_id, CastLandingKind::Recall, 0.0);
        tp_cast.skill_id = 2213;
        tp_cast.skill_level = 10;
        tp_cast.recall_where = RecallWhere::Town;
        let mut out_tp = Vec::new();
        apply_skill_recall(&world_data, &store, &mut state, 1, player_id, &tp_cast, &mut out_tp);
        let snap_after = state.hot_world.get_entity(player_id).unwrap();
        assert_eq!(
            (snap_after.x.round() as i32, snap_after.y.round() as i32, snap_after.z.round() as i32),
            (83_378, 147_999, -3_400)
        );
    }

    #[test]
    fn duplicate_resurrect_offer_emits_sysmsg_1513_and_better_offer_replaces() {
        let (world_data, store, mut state, caster_id, _mob_id) = mystic_test_world(1000.0, 50);
        let dead_id = add_second_player(&mut state, &store, &world_data, 2, "HeadlessDeadRes", 1000.0, 0.0);
        let dead_conn = *state.char_to_conn.get(&i64::from(dead_id)).unwrap();
        let now = state.wall_clock.now_ms();
        let flags = state.hot_world.get_entity(dead_id).unwrap().flags;
        let _ = state.hot_world.set_flags(dead_id, flags & !FLAG_ALIVE);
        let mut out = Vec::new();

        // First offer (50%) sends ConfirmDlg (0xed).
        offer_resurrection_confirm_dlg(&mut state, caster_id, dead_id, 50.0, now, &mut out);
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == dead_conn && f.get(2) == Some(&0xed))),
            "initial resurrect offer must emit ConfirmDlg (0xed)"
        );

        // Lower/equal offer (50%) is rejected with numeric SysMsg 1513 (0 params) and no ConfirmDlg.
        out.clear();
        offer_resurrection_confirm_dlg(&mut state, caster_id, dead_id, 50.0, now + 100, &mut out);
        assert!(
            out.iter().any(|cmd| match cmd {
                OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f)
                    .ok()
                    .is_some_and(|b| {
                        b.len() >= 9
                            && b[0] == 0x64
                            && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 1513
                            && i32::from_le_bytes([b[5], b[6], b[7], b[8]]) == 0
                    }),
                _ => false,
            }),
            "duplicate/lower resurrect offer must emit SysMsg 1513 with 0 params"
        );
        assert!(
            !out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == dead_conn && f.get(2) == Some(&0xed))),
            "rejected duplicate resurrect offer must not send ConfirmDlg"
        );

        // Positive control: strictly better offer (70%) replaces and emits ConfirmDlg (0xed).
        out.clear();
        offer_resurrection_confirm_dlg(&mut state, caster_id, dead_id, 70.0, now + 200, &mut out);
        assert!(
            out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == dead_conn && f.get(2) == Some(&0xed))),
            "strictly better resurrect offer must emit ConfirmDlg (0xed)"
        );
        assert_eq!(state.sessions[&dead_conn].pending_resurrect.unwrap().restore_pct, 70.0);
    }

    #[test]
    fn slice_6b_operate_conds_fly_away_and_siege_hammer_runtime_controls() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(62.0, -90400);
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(mob_id);

        // 1. target_race (1031 Disrupt Undead): rejects non-undead, accepts undead.
        let disrupt_sem = resolve_rule(1031, 1, "Disrupt Undead", 19.0, 0.0, true, 600.0);
        std::sync::Arc::make_mut(&mut state.npc_world.npcs.get_mut(&mob_id).unwrap().template).undead = false;
        assert_eq!(
            target_is_valid(&state, 1, player_id, 1031, mob_id, &disrupt_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        std::sync::Arc::make_mut(&mut state.npc_world.npcs.get_mut(&mob_id).unwrap().template).undead = true;
        assert!(target_is_valid(&state, 1, player_id, 1031, mob_id, &disrupt_sem, false).is_ok());

        // 2. op_siege_hammer (325) strictly gated to strider + intact castle door;
        //    unrelated damage skill (1) must NEVER accept a castle door.
        let door_oid = 900_777u32;
        let castle_id = 1u32;
        state.npc_world.siege_runtime.active_castles.insert(castle_id);
        state.npc_world.siege_runtime.doors.insert(
            door_oid,
            super::siege::CastleDoorState {
                object_id: door_oid,
                door_id: 19160001,
                castle_id,
                group: "outer",
                x: -90450.0,
                y: 248250.0,
                z: -3568.0,
                hp: 10_000,
                max_hp: 10_000,
                open: false,
                default_open: false,
                invulnerable: false,
                p_def: 100,
            },
        );
        let hammer_sem = resolve_rule(325, 1, "Strider Siege Assault", 15005.0, 0.0, false, 40.0);
        let unrelated_sem = resolve_rule(1, 1, "Triple Slash", 100.0, 0.0, false, 40.0);
        // Set up attacking clan before validating Strider Siege Assault (325)
        // so non-attackers are rejected at target_is_valid before spending MP/reagents.
        let atk_clan = 777i64;
        state.sim.sieges.push(super::siege::CastleState {
            id: castle_id,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 7_200_000,
            active: true,
            owner_clan_id: Some(999),
            attacker_clan_id: None,
            registrations: vec![(atk_clan, "attacker".to_string())],
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        // Unmounted rejected.
        assert_eq!(
            target_is_valid(&state, 1, player_id, 325, door_oid, &hammer_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        // Unrelated skill on castle door stays rejected even on strider.
        state.sessions.get_mut(&1).unwrap().mount_npc_id = 12526;
        assert!(target_is_valid(&state, 1, player_id, 1, door_oid, &unrelated_sem, false).is_err());
        // Non-attacker on strider is rejected before spending MP/Spirit Ore.
        assert_eq!(
            target_is_valid(&state, 1, player_id, 325, door_oid, &hammer_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        // Registration does not permit a siege attack from outside the field.
        assert!(target_is_valid(&state, 1, player_id, 325, door_oid, &hammer_sem, false).is_err());
        let b = l2_siege_core::catalog_data::GLUDIO_DEF.battlefield.bounds;
        assert!(state.hot_world.set_position(
            player_id,
            ((b[0] + b[3]) / 2.) as f32,
            (b[1] + 50.) as f32,
            ((b[2] + b[5]) / 2.) as f32,
        ));
        // Strider + attacking clan + intact door accepted for 325; non-door NPC rejected for 325.
        assert!(target_is_valid(&state, 1, player_id, 325, door_oid, &hammer_sem, false).is_ok());
        assert_eq!(
            target_is_valid(&state, 1, player_id, 325, mob_id, &hammer_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        // op_unlock accepts closed intact door and rejects open door.
        let unlock_sem = resolve_rule(27, 1, "Unlock", 1.0, 0.0, false, 40.0);
        assert!(target_is_valid(&state, 1, player_id, 27, door_oid, &unlock_sem, false).is_ok());
        state.npc_world.siege_runtime.doors.get_mut(&door_oid).unwrap().open = true;
        assert_eq!(
            target_is_valid(&state, 1, player_id, 27, door_oid, &unlock_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        state.npc_world.siege_runtime.doors.get_mut(&door_oid).unwrap().open = false;
        // Strider Siege Assault landing damages the door via apply_damage_to_door using c4_calc_melee_damage.
        let mut hammer_cast = base_test_cast(door_oid, CastLandingKind::None, 15005.0);
        hammer_cast.skill_id = 325;
        hammer_cast.magic_skill = false;
        let mut hammer_out = Vec::new();
        let mut reflected = false;
        let hit = apply_skill_damage(
            &world_data,
            &store,
            &mut state,
            1,
            player_id,
            &hammer_cast,
            10_000,
            &mut reflected,
            &mut hammer_out,
        );
        assert!(hit);
        assert!(state.npc_world.siege_runtime.doors[&door_oid].hp < 10_000);

        // 3. target_my_pledge (target == "clan"): rejects different clan, accepts same non-zero clan.
        let other_id = player_id + 55;
        let mut other_actor = state.sessions[&1].actor.as_ref().unwrap().clone();
        other_actor.char_id = i64::from(other_id);
        other_actor.clan_id = 888;
        let mut other_sess = ConnSession::new([0u8; 8]);
        other_sess.phase = ConnPhase::InWorld;
        other_sess.actor = Some(other_actor);
        state.sessions.insert(2, other_sess);
        state.char_to_conn.insert(i64::from(other_id), 2);
        state.sessions.get_mut(&1).unwrap().known_actors.insert(i64::from(other_id));
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: other_id,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 100.0, max_hp: 100.0, mp: 50.0, max_mp: 50.0, cp: 40.0, max_cp: 40.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 1.0,
            x: -90400.0, y: 248260.0, z: -3568.0, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let clan_sem = resolve_rule(4211, 1, "Clan Buff", 1.0, 0.0, true, 400.0);
        assert_eq!(clan_sem.source_target.as_deref(), Some("clan"));
        assert_eq!(
            target_is_valid(&state, 1, player_id, 4211, other_id, &clan_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        assert!(target_is_valid(&state, 1, player_id, 4211, other_id, &clan_sem, false).is_ok());

        // 4. op_resurrection rejects active Olympiad participant, accepts dead non-Olympiad player.
        let res_sem = resolve_rule(1016, 1, "Resurrection", 20.0, 0.0, true, 400.0);
        let _ = state.hot_world.set_flags(other_id, FLAG_REAL_PLAYER);
        assert!(target_is_valid(&state, 1, player_id, 1016, other_id, &res_sem, false).is_ok());
        state.sim.olympiad.matches.push(super::olympiad::OlympiadMatch {
            id: 99,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 0,
            char_a_id: i64::from(other_id),
            char_b_id: i64::from(other_id + 1),
            return_a: (0, 0, 0, 0),
            return_b: (0, 0, 0, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: 0,
            started_epoch_ms: 0,
            phase: super::olympiad::OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        });
        assert!(target_is_valid(&state, 1, player_id, 1016, other_id, &res_sem, false).is_err());
        state.sim.olympiad.matches.clear();

        // 5. i_fly_away: full aura cast (4107) knocks back a landed non-self target,
        //    leaves caster stationary, decodes full 0xc5 FlyToLocation (incl. cur_z == start_z),
        //    and does NOT knock back a resisted (debuffVuln = 0.0) target.
        world_data.skill_defs.insert(
            4107,
            crate::data_loader::SkillDef {
                self_id: 4107,
                name: "Shock".to_string(),
                passive: false,
                spell: false,
                distance: -1,
                hit_time: 3000,
                reuse: 0,
                buff: 9000,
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
                    power: 11000.0,
                    mp: 0.0,
                    mp_consume1: 0.0,
                    mp_consume2: 0.0,
                    hp: 0.0,
                    magic_level: Some(70),
                    item_id: 0,
                    item_count: 0,
                    item_count_ot: 0,
                    npc_id: 0,
                    reuse: None,
                }],
            },
        );
        let _ = state.hot_world.set_flags(other_id, FLAG_ALIVE | FLAG_REAL_PLAYER);
        let caster_before = state.hot_world.get_entity(player_id).unwrap();
        let start_z = caster_before.z.round() as i32;
        let _ = state.hot_world.set_position(
            mob_id,
            caster_before.x + 100.0,
            caster_before.y,
            caster_before.z,
        );
        state.aoi_grid.upsert(mob_id, f64::from(caster_before.x + 100.0), f64::from(caster_before.y));
        let before_pos = state.hot_world.get_entity(mob_id).unwrap();
        let (bx, by, bz) = (
            before_pos.x.round() as i32,
            before_pos.y.round() as i32,
            before_pos.z.round() as i32,
        );
        // Resisted negative control: debuffVuln = 0.0 blocks 4107 effect and knockback.
        std::sync::Arc::make_mut(&mut state.npc_world.npcs.get_mut(&mob_id).unwrap().template)
            .passive_abnormal_mods
            .debuff_vuln_mul = 0.0;
        let mut aura_cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
        aura_cast.skill_id = 4107;
        aura_cast.skill_level = 1;
        aura_cast.is_effect_skill = true;
        aura_cast.is_damage_skill = false;
        aura_cast.is_enemy_target = true;
        aura_cast.is_aura = true;
        aura_cast.area_radius = 600.0;
        aura_cast.magic_skill = false;
        aura_cast.land_at_ms = 10_000;
        let mut res_out = Vec::new();
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(aura_cast);
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, 10_000, &mut res_out);
        let after_res = state.hot_world.get_entity(mob_id).unwrap();
        assert_eq!(after_res.x.round() as i32, bx, "resisted target must not be knocked back");
        assert!(
            !res_out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, frame)
                if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0xc5))),
            "resisted target must not emit FlyToLocation"
        );
        // Positive control: landed 4107 aura knocks back mob_id, keeps caster still, emits exact 0xc5.
        std::sync::Arc::make_mut(&mut state.npc_world.npcs.get_mut(&mob_id).unwrap().template)
            .passive_abnormal_mods
            .debuff_vuln_mul = 1.0;
        state.npc_world.npcs.get_mut(&mob_id).unwrap().template = {
            let mut t = (*state.npc_world.npcs[&mob_id].template).clone();
            t.base_con = 1;
            std::sync::Arc::new(t)
        };
        let mut low_seed = 1u64;
        for s in 1..500u64 {
            let mut probe = l2_hot_combat_core::CombatRng::new(s);
            if probe.next_f64() < 0.05 {
                low_seed = s;
                break;
            }
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let mut fly_out = Vec::new();
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(aura_cast);
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, 10_000, &mut fly_out);
        let caster_after = state.hot_world.get_entity(player_id).unwrap();
        assert_eq!(caster_after.x, caster_before.x, "aura caster must stay stationary");
        let after_pos = state.hot_world.get_entity(mob_id).unwrap();
        assert!(after_pos.x.round() as i32 > bx, "fly_away aura must displace target away");
        let fly_body = fly_out
            .iter()
            .find_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    let b = l2_c4_protocol::unframe_body(frame).ok()?;
                    (b.first().copied() == Some(0xc5)).then_some(b)
                }
                _ => None,
            })
            .expect("fly_away must emit FlyToLocation (0xc5)");
        assert_eq!(fly_body[0], 0xc5);
        let mut rd = l2_c4_protocol::PacketReader::new(&fly_body);
        assert_eq!(rd.read_d().unwrap(), mob_id as i32);
        let dest_x = rd.read_d().unwrap();
        let dest_y = rd.read_d().unwrap();
        let dest_z = rd.read_d().unwrap();
        let cur_x = rd.read_d().unwrap();
        let cur_y = rd.read_d().unwrap();
        let cur_z = rd.read_d().unwrap();
        assert_eq!((dest_x, dest_y, dest_z), (after_pos.x.round() as i32, after_pos.y.round() as i32, after_pos.z.round() as i32));
        assert_eq!((cur_x, cur_y, cur_z), (bx, by, bz));
        assert_eq!(cur_z, start_z, "cur_z must equal start_z, never 0");
        // Verify 4107 and 4688 preserve canonical C4 abnormal_type = "fly_away".
        assert_eq!(
            resolve_rule(4107, 1, "Shock", 11000.0, 0.0, false, -1.0).stack_family.as_deref(),
            Some("fly_away")
        );
        assert_eq!(
            resolve_rule(4688, 1, "Shock", 21423.0, 0.0, false, -1.0).stack_family.as_deref(),
            Some("fly_away")
        );

        // 6. Mid-cast invalidation controls (seed real reagents so checks are non-vacuous).
        {
            let mut st = store.lock().unwrap();
            let _ = st
                .add_item(
                    i64::from(player_id),
                    crate::persistence::AddItemSpec {
                        self_id: 3031,
                        name: "Spirit Ore".to_string(),
                        amount: 5,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .expect("seed Spirit Ore");
            let _ = st
                .add_item(
                    i64::from(player_id),
                    crate::persistence::AddItemSpec {
                        self_id: 1459,
                        name: "Crystal (C-Grade)".to_string(),
                        amount: 300,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .expect("seed C-crystals");
        }
        let mp_before = state.hot_world.get_entity(player_id).unwrap().mp;
        let spirit_ore_before: i64 = store
            .lock()
            .unwrap()
            .character_by_id(i64::from(player_id))
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == 3031)
            .map(|it| it.amount)
            .sum();
        let crystal_before: i64 = store
            .lock()
            .unwrap()
            .character_by_id(i64::from(player_id))
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == 1459)
            .map(|it| it.amount)
            .sum();
        assert!(spirit_ore_before >= 5, "must seed >= 5 Spirit Ore");
        assert!(crystal_before >= 300, "must seed >= 300 C-crystals");
        state.npc_world.siege_runtime.active_castles.remove(&castle_id);
        if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
            c.active = false;
        }
        let mut mid_hammer = base_test_cast(door_oid, CastLandingKind::None, 15005.0);
        mid_hammer.skill_id = 325;
        mid_hammer.magic_skill = false;
        mid_hammer.mp_cost = 168.0;
        mid_hammer.consume_item_id = 3031;
        mid_hammer.consume_item_count = 5;
        mid_hammer.land_at_ms = 10_000;
        let mut mid_out = Vec::new();
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(mid_hammer);
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, 10_000, &mut mid_out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().mp, mp_before, "mid-cast invalid 325 must not spend MP");
        let spirit_ore_after: i64 = store
            .lock()
            .unwrap()
            .character_by_id(i64::from(player_id))
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == 3031)
            .map(|it| it.amount)
            .sum();
        assert_eq!(spirit_ore_after, spirit_ore_before, "mid-cast invalid 325 must not consume Spirit Ore");
        assert!(
            mid_out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, frame)
                if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x25))),
            "mid-cast invalid 325 must emit ActionFailed"
        );

        let mut mid_golem = base_test_cast(player_id, CastLandingKind::None, 0.0);
        mid_golem.skill_id = 13;
        mid_golem.is_summon_skill = true;
        mid_golem.magic_skill = false;
        mid_golem.mp_cost = 50.0;
        mid_golem.summon_item_id = 1459;
        mid_golem.summon_item_count = 300;
        mid_golem.land_at_ms = 10_000;
        mid_out.clear();
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(mid_golem);
        tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, 10_000, &mut mid_out);
        assert_eq!(state.hot_world.get_entity(player_id).unwrap().mp, mp_before, "mid-cast invalid golem 13 must not spend MP");
        let crystal_after: i64 = store
            .lock()
            .unwrap()
            .character_by_id(i64::from(player_id))
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == 1459)
            .map(|it| it.amount)
            .sum();
        assert_eq!(crystal_after, crystal_before, "mid-cast invalid golem 13 must not consume C-crystals");
        assert!(
            mid_out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, frame)
                if l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x25))),
            "mid-cast invalid golem 13 must emit ActionFailed"
        );
    }

    #[test]
    fn final_three_effect_ops_contribution_summon_npc_and_save_position() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(62.0, -90400);
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(mob_id);

        // 1. i_give_contribution (27, 2065, 2229): rejects normal Monster/Boss, accepts Chest.
        let unlock_sem = resolve_rule(27, 1, "Unlock", 1.0, 0.0, false, 40.0);
        std::sync::Arc::make_mut(&mut state.npc_world.npcs.get_mut(&mob_id).unwrap().template).kind =
            "Monster".to_string();
        assert_eq!(
            target_is_valid(&state, 1, player_id, 27, mob_id, &unlock_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        assert!(!apply_skill_give_contribution(&mut state, player_id, 27, mob_id));
        std::sync::Arc::make_mut(&mut state.npc_world.npcs.get_mut(&mob_id).unwrap().template).kind =
            "Boss".to_string();
        assert_eq!(
            target_is_valid(&state, 1, player_id, 27, mob_id, &unlock_sem, false),
            Err(Some(CONSOLE_INCORRECT_TARGET))
        );
        assert!(!apply_skill_give_contribution(&mut state, player_id, 27, mob_id));

        std::sync::Arc::make_mut(&mut state.npc_world.npcs.get_mut(&mob_id).unwrap().template).kind =
            "Chest".to_string();
        assert!(target_is_valid(&state, 1, player_id, 27, mob_id, &unlock_sem, false).is_ok());
        assert!(!apply_skill_give_contribution(&mut state, player_id, 1, mob_id));
        assert!(apply_skill_give_contribution(&mut state, player_id, 27, mob_id));
        assert!(apply_skill_give_contribution(&mut state, player_id, 2065, mob_id));
        assert!(apply_skill_give_contribution(&mut state, player_id, 2229, mob_id));
        let (total_contrib, _lv) = state.npc_world.npc_damage_contrib[&mob_id][&player_id];
        assert!((total_contrib - 30.0).abs() < 1e-9);
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = true;
        assert!(!apply_skill_give_contribution(&mut state, player_id, 27, mob_id));
        state.npc_world.npcs.get_mut(&mob_id).unwrap().dead = false;

        // 2. i_summon_npc (2003, 2004, 2137, 2138): spawns temporary NPC with despawn scheduled; rejects unknown skill.
        let base_tmpl = std::sync::Arc::clone(&state.npc_world.npcs[&mob_id].template);
        for tmpl_id in [12_774u32, 12_777, 12_619, 12_620] {
            let mut t = (*base_tmpl).clone();
            t.self_id = tmpl_id;
            world_data.npc_templates.insert(tmpl_id, std::sync::Arc::new(t));
        }
        let mut out = Vec::new();
        assert!(apply_skill_summon_npc(&world_data, &mut state, player_id, 1, &mut out).is_empty());
        assert!(!can_apply_skill_summon_npc(&world_data, &state, player_id, 1));
        for (sid, expect_tmpl) in [(2003u32, 12_774u32), (2004, 12_777), (2137, 12_619), (2138, 12_620)] {
            assert!(can_apply_skill_summon_npc(&world_data, &state, player_id, sid));
            let spawned = apply_skill_summon_npc(&world_data, &mut state, player_id, sid, &mut out);
            assert_eq!(spawned.len(), 1, "skill {sid} must spawn 1 NPC");
            let meta = state.npc_world.quest_spawns.get(&spawned[0]).expect("temp spawn metadata");
            assert_eq!(meta.template_id, expect_tmpl);
            assert!(meta.despawn_at_ms < u64::MAX, "summoned NPC must schedule despawn");
            assert_eq!(state.npc_world.skill_summon_owner.get(&spawned[0]), Some(&player_id));
        }
        // Per-player cap (16) blocks 17th summon for player_id without blocking another player.
        for _ in 4..l2_skills_core::lifecycle::MAX_SUMMON_NPCS_PER_PLAYER {
            assert_eq!(apply_skill_summon_npc(&world_data, &mut state, player_id, 2137, &mut out).len(), 1);
        }
        assert!(!can_apply_skill_summon_npc(&world_data, &state, player_id, 2137));
        assert!(apply_skill_summon_npc(&world_data, &mut state, player_id, 2137, &mut out).is_empty());
        assert!(can_apply_skill_summon_npc(&world_data, &state, player_id + 1, 2137));

        // 3. i_save_position (4108/4689): saves caster origin on landing so fear stays anchored after caster moves.
        world_data.add_test_skill(SkillDef {
            self_id: 4108,
            name: "Antharas Fear".to_string(),
            passive: false,
            spell: false,
            distance: 600,
            hit_time: 2300,
            reuse: 0,
            buff: 30000,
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
                power: 0.0,
                mp: 0.0,
                mp_consume1: 0.0,
                mp_consume2: 0.0,
                hp: 0.0,
                magic_level: Some(70),
                item_id: 0,
                item_count: 0,
                item_count_ot: 0,
                npc_id: 0,
                reuse: None,
            }],
        });
        let _ = state.hot_world.set_position(mob_id, 100.0, 200.0, -300.0);
        let _ = state.hot_world.set_position(player_id, 150.0, 250.0, -300.0);
        assert!(super::super::effects::apply_landed_skill_effect_to_target(
            &world_data,
            &store,
            &mut state,
            mob_id,
            player_id,
            4108,
            1,
            10_000,
            true,
            &mut out,
        ));
        // Move caster away after landing; saved origin must remain (100, 200).
        let _ = state.hot_world.set_position(mob_id, 5000.0, 6000.0, -300.0);
        let origin = super::super::effects::player_fear_origin(
            &state,
            state.sessions.get(&1).unwrap(),
            player_id,
            10_500,
        );
        assert_eq!(origin, Some((100.0, 200.0)));
        // Negative control: after fear expires, player_fear_origin returns None and refresh prunes saved_positions.
        assert_eq!(
            super::super::effects::player_fear_origin(
                &state,
                state.sessions.get(&1).unwrap(),
                player_id,
                50_000,
            ),
            None
        );
        super::super::effects::refresh_player_after_effect_change(
            &world_data,
            &store,
            &mut state,
            1,
            50_000,
            false,
            &mut out,
        );
        assert!(!state.npc_world.saved_positions.contains_key(&player_id));

        // NPC target save_position check (4689) + remove_npc_runtime_state cleanup.
        let _ = state.hot_world.set_position(player_id, 300.0, 400.0, -300.0);
        super::super::effects::save_effect_origin_position(&mut state, mob_id, 300.0, 400.0, -300.0);
        state.npc_world.npc_effects.entry(mob_id).or_default().push(super::super::effects::ActiveEffect {
            id: 4689,
            level: 1,
            key: "fear".to_string(),
            name: "Valakas Fear".to_string(),
            category: "fear".to_string(),
            stack_family: Some("turn_flee".to_string()),
            stack_order: 1.0,
            kind: l2_hot_combat_core::effects::EffectKind::Debuff,
            toggle: false,
            dispellable: true,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: vec![("afraid".to_string(), true)],
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: player_id,
            source_playable: false,
            expires_at_ms: Some(40_000),
            sequence: 99,
        });
        assert_eq!(super::super::effects::npc_fear_origin(&state, mob_id, 10_500), Some((300.0, 400.0)));
        assert_eq!(super::super::effects::npc_fear_origin(&state, mob_id, 50_000), None);
        state.npc_world.remove_npc_runtime_state(mob_id);
        assert!(!state.npc_world.saved_positions.contains_key(&mob_id));

        // Logout (despawn_session_actor) and lethal non-combat death must prune saved_positions.
        super::super::effects::save_effect_origin_position(&mut state, player_id, 11.0, 22.0, 33.0);
        assert!(state.npc_world.saved_positions.contains_key(&player_id));
        super::super::movement::apply_lethal_non_combat_death(
            &world_data,
            &store,
            &mut state,
            1,
            i64::from(player_id),
            player_id,
            0,
            FLAG_ALIVE,
            60_000,
            false,
            &mut out,
        );
        assert!(!state.npc_world.saved_positions.contains_key(&player_id));
        super::super::effects::save_effect_origin_position(&mut state, player_id, 44.0, 55.0, 66.0);
        assert!(state.npc_world.saved_positions.contains_key(&player_id));
        super::super::session::despawn_session_actor(&mut state, &store, 1, &mut out);
        assert!(!state.npc_world.saved_positions.contains_key(&player_id));
    }

    #[test]
    fn seal_of_ruler_cast_start_stays_85_while_landing_allows_up_to_400() {
        use l2_siege_core::rules::SEAL;
        let (world_data, store, mut state, player_id, _mob_id) = mystic_test_world(62.0, -90400);
        // Set up an active siege of Gludio (castle 1) with an attacking clan leader (level 4).
        let clan_id = {
            let mut st = store.lock().unwrap();
            let c = st.create_clan("SealTest", i64::from(player_id)).unwrap();
            st.set_clan_level(c.id, 4).unwrap();
            c.id
        };
        if let Some(actor) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            actor.clan_id = clan_id;
        }
        let art_pos = l2_siege_core::catalog_data::GLUDIO_DEF.artifact.position;
        let art_oid = 550_001u32;
        state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: art_oid,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 0.0,
            max_mp: 0.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: art_pos.loc_x as f32,
            y: art_pos.loc_y as f32,
            z: art_pos.loc_z as f32,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        state.sessions.get_mut(&1).unwrap().known_npcs.insert(art_oid);
        state.npc_world.siege_runtime.active_castles.insert(1);
        state.npc_world.siege_runtime.artifact_by_object_id.insert(art_oid, 1);
        state.npc_world.siege_runtime.artifacts.insert(1, vec![super::super::siege::CastleArtifactState {
            object_id: art_oid,
            x: art_pos.loc_x,
            y: art_pos.loc_y,
            z: art_pos.loc_z,
            required_doors: &[],
            seal_owner_clan_id: 0,
        }]);
        state.sim.sieges.push(super::super::siege::CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 999_999,
            active: true,
            owner_clan_id: None,
            attacker_clan_id: Some(clan_id),
            tax_percent: 0,
            treasury: 0,
            registrations: vec![(clan_id, "attacker".to_string())],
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

        // Distance 85: cast-start succeeds.
        state.hot_world.set_position(player_id, (art_pos.loc_x + 85.0) as f32, art_pos.loc_y as f32, art_pos.loc_z as f32);
        assert!(super::super::siege::validate_siege_skill_target(
            &world_data, &store, &mut state, 1, SEAL as u32, art_oid,
        ).is_ok());

        // Distance 200: cast-start fails (> 85), mid-cast landing succeeds (<= 400).
        state.hot_world.set_position(player_id, (art_pos.loc_x + 200.0) as f32, art_pos.loc_y as f32, art_pos.loc_z as f32);
        assert!(super::super::siege::validate_siege_skill_target(
            &world_data, &store, &mut state, 1, SEAL as u32, art_oid,
        ).is_err());
        assert!(super::super::siege::validate_siege_skill_landing_target(
            &world_data, &store, &mut state, 1, SEAL as u32, art_oid,
        ).is_ok());

        // Distance 401: landing fails (> 400).
        state.hot_world.set_position(player_id, (art_pos.loc_x + 401.0) as f32, art_pos.loc_y as f32, art_pos.loc_z as f32);
        assert!(super::super::siege::validate_siege_skill_landing_target(
            &world_data, &store, &mut state, 1, SEAL as u32, art_oid,
        ).is_err());
    }

    #[test]
    fn resurrect_mutual_exclusion_emits_sysmsg_1514_and_1515() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let now = state.wall_clock.now_ms();
        let caster_id = add_second_player(&mut state, &store, &world_data, 2, "HeadlessResCast", 1000.0, 500.0);

        // Reuse `mob_id` as a dead pet owned by `player_id` (NO manual pending_resurrect seeding).
        let pet_id = mob_id;
        let mut s = super::super::summon::SummonState::new_servitor(
            i64::from(player_id), 2046, super::super::summon::SummonControlMode::Idle, false,
            0, 0, 0, 0, 0, 0, 0, -1, u64::MAX, u64::MAX,
        );
        s.is_pet = true;
        s.pet_dead = true;
        s.pet_level = 1;
        s.pet_lost_exp = 100;
        if let Some(npc) = state.npc_world.npcs.get_mut(&pet_id) {
            npc.dead = true;
        }
        state.npc_world.summons.insert(pet_id, s);
        state.npc_world.owner_to_summon.insert(i64::from(player_id), pet_id);

        let has_msg = |cmds: &[OutboundCmd], conn: u64, id: i32| {
            cmds.iter().any(|c| match c {
                OutboundCmd::Send(conn_id, frame) if *conn_id == conn => {
                    l2_c4_protocol::unframe_body(frame).ok().is_some_and(|packet| {
                        packet.len() >= 5
                            && packet[0] == 0x64
                            && i32::from_le_bytes([packet[1], packet[2], packet[3], packet[4]]) == id
                    })
                }
                _ => false,
            })
        };
        let has_dlg = |cmds: &[OutboundCmd], conn: u64| {
            cmds.iter().any(|c| match c {
                OutboundCmd::Send(conn_id, frame) if *conn_id == conn => {
                    l2_c4_protocol::unframe_body(frame)
                        .ok()
                        .is_some_and(|packet| packet.first() == Some(&0xed))
                }
                _ => false,
            })
        };

        // 1. Offer pet resurrection through the real ConfirmDlg path.
        let mut out = Vec::new();
        offer_pet_resurrection_confirm_dlg(&mut state, caster_id, pet_id, 50.0, now, &mut out);
        assert!(has_dlg(&out, 1), "pet resurrect must emit ConfirmDlg (0xed) to owner");
        let pet_dlg = out.iter().find_map(|c| match c {
            OutboundCmd::Send(1, frame) => {
                let pkt = l2_c4_protocol::unframe_body(frame).ok()?;
                (pkt.first() == Some(&0xed)).then_some(pkt)
            }
            _ => None,
        }).unwrap();
        let mut dr = l2_c4_protocol::wire::PacketReader::new(&pet_dlg);
        assert_eq!(dr.read_d().unwrap(), CONFIRM_DLG_RESURRECT_MSG_ID);
        assert_eq!(dr.read_d().unwrap(), 2);
        assert_eq!(dr.read_d().unwrap(), 0);
        let _caster_name = dr.read_s().unwrap();
        assert_eq!(dr.read_d().unwrap(), 1, "resurrect restore pct must use Int kind=1");
        assert_eq!(dr.read_d().unwrap(), 50);
        assert!(state.npc_world.summons[&pet_id].pending_resurrect.is_some());

        // Kill player_id and attempt player resurrection -> SysMsg 1514 to caster_conn (2), no ConfirmDlg.
        let pflags = state.hot_world.get_entity(player_id).unwrap().flags;
        let _ = state.hot_world.set_flags(player_id, pflags & !FLAG_ALIVE);
        out.clear();
        offer_resurrection_confirm_dlg(&mut state, caster_id, player_id, 70.0, now, &mut out);
        assert!(has_msg(&out, 2, 1514), "must emit SysMsg 1514 to caster_conn when pet has pending resurrect");
        assert!(!has_msg(&out, 1, 1514), "SysMsg 1514 must go to caster, not target owner");
        assert!(!has_dlg(&out, 1), "must not emit ConfirmDlg when blocked by 1514");

        // 2. Decline pet offer via DlgAnswer, then offer player resurrection via real path.
        out.clear();
        on_dlg_answer(&world_data, &store, &mut state, 1, CONFIRM_DLG_RESURRECT_MSG_ID, 0, caster_id as i32, &mut out);
        assert!(state.npc_world.summons[&pet_id].pending_resurrect.is_none());
        out.clear();
        offer_resurrection_confirm_dlg(&mut state, caster_id, player_id, 70.0, now, &mut out);
        assert!(has_dlg(&out, 1), "player resurrect must emit ConfirmDlg (0xed)");

        // Attempt pet resurrection -> SysMsg 1515 to caster_conn (2), pet remains dead.
        out.clear();
        offer_pet_resurrection_confirm_dlg(&mut state, caster_id, pet_id, 100.0, now, &mut out);
        assert!(has_msg(&out, 2, 1515), "must emit SysMsg 1515 to caster_conn when owner has pending resurrect");
        assert!(!has_msg(&out, 1, 1515), "SysMsg 1515 must go to caster, not owner");
        assert!(!has_dlg(&out, 1), "must not emit ConfirmDlg when blocked by 1515");
        assert!(state.npc_world.summons[&pet_id].pet_dead, "pet must remain dead when blocked by 1515");

        // 3. Decline player offer, re-offer pet resurrect, accept via DlgAnswer -> pet revives!
        out.clear();
        on_dlg_answer(&world_data, &store, &mut state, 1, CONFIRM_DLG_RESURRECT_MSG_ID, 0, caster_id as i32, &mut out);
        out.clear();
        offer_pet_resurrection_confirm_dlg(&mut state, caster_id, pet_id, 100.0, now, &mut out);
        assert!(has_dlg(&out, 1));
        out.clear();
        on_dlg_answer(&world_data, &store, &mut state, 1, CONFIRM_DLG_RESURRECT_MSG_ID, 1, caster_id as i32, &mut out);
        assert!(!state.npc_world.summons[&pet_id].pet_dead, "accepting ConfirmDlg must revive dead pet");
    }

    #[test]
    fn music_mp_consume_mul_applies_once_without_squaring() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (_, store, mut state, player_id, _) = mystic_test_world(1000.0, 50);
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let now = state.wall_clock.now_ms();
        let skill_id = 271u32; // Dance of the Warrior
        let def = world_data.skill_def(skill_id).expect("skill 271");
        let lv = def.resolve_level_def(1).expect("lv 1");
        let sem = resolve_rule(skill_id as i32, lv.level, &def.name, lv.power, f64::from(def.buff), def.spell, f64::from(def.distance));
        let start_mp = 500.0f32;
        if let Some(s) = state.sessions.get_mut(&1) {
            s.known_skills.insert(skill_id as i32, (1, false));
            if let Some(a) = s.actor.as_mut() {
                a.level = 55;
            }
        }
        let _ = state.hot_world.set_vitals(player_id, 1000.0, 1000.0, start_mp, 1000.0, 0.0, 0.0);
        let mut out = Vec::new();
        begin_skill_cast(&world_data, &store, &mut state, 1, player_id, skill_id, 1, player_id, false, def, lv, &sem, false, now, &mut out);
        let base_cost = state.sessions[&1].combat.active_cast.as_ref().expect("base cast").mp_cost;
        assert!(base_cost > 1.0, "Dance of the Warrior must have positive MP cost, got {base_cost}");

        // Reset and apply a 0.5x musicMpConsumeMul buff -> cost must be halved ONCE (0.5x), not 0.25x.
        state.sessions.get_mut(&1).unwrap().combat.active_cast = None;
        state.sessions.get_mut(&1).unwrap().skill_reuse_until.clear();
        state.sessions.get_mut(&1).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "test_music_mp".to_string(),
            id: 9910,
            level: 1,
            name: "Half Music MP".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: false,
            toggle: false,
            stats: vec![("musicMpConsumeMul".to_string(), 0.5)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: player_id,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: 10,
        });
        let _ = state.hot_world.set_vitals(player_id, 1000.0, 1000.0, start_mp, 1000.0, 0.0, 0.0);
        out.clear();
        begin_skill_cast(&world_data, &store, &mut state, 1, player_id, skill_id, 1, player_id, false, def, lv, &sem, false, now, &mut out);
        let buffed_cost = state.sessions[&1].combat.active_cast.as_ref().expect("buffed cast").mp_cost;
        assert!(
            (buffed_cost - base_cost * 0.5).abs() < 0.01,
            "0.5x musicMpConsumeMul must halve MP cost once ({base_cost} -> {}), got {buffed_cost}",
            base_cost * 0.5
        );
    }

    #[test]
    fn hostile_aura_allowlist_covers_4690_4738_and_excludes_non_hostile_auras() {
        let s4690 = resolve_rule(4690, 1, "Valakas Meteor Storm", 834.0, 0.0, true, -1.0);
        let s4738 = resolve_rule(4738, 1, "BOSS Spinning Slasher", 23.0, 0.0, false, -1.0);
        assert!(is_hostile_aura_skill(&s4690));
        assert!(is_hostile_aura_skill(&s4738));

        let haste_aura = resolve_rule(4644, 1, "Boss Haste Aura", 0.0, 5.0, false, -1.0);
        assert!(!is_hostile_aura_skill(&haste_aura));
        for non_hostile in ["heal", "createItem", "summon", "teleport", "effect"] {
            let mut sem = haste_aura.clone();
            sem.skill_type = non_hostile.to_string();
            sem.effect_type = None;
            assert!(
                !is_hostile_aura_skill(&sem),
                "non-hostile self aura skill_type={non_hostile} must not be classified as hostile"
            );
        }
    }

    #[test]
    fn reflect_bucket2_overwrite_and_land_before_reflect_controls() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        assert!(world_data.skill_def(1201).is_some(), "skill 1201 (Dryad Root) must exist");
        let (_minimal, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let now = 50_000u64;
        // Gear sets magic=10, physic=10; bucket 2 starts at 0.
        if let Some(a) = state.sessions.get_mut(&1).unwrap().actor.as_mut() {
            a.combat.gear_reflect_skill_magic = 10.0;
            a.combat.gear_reflect_skill_physic = 10.0;
        }
        assert_eq!(target_reflect_skill_chance_for_bucket(&state, player_id, 2, now), 0.0);
        // Active bucket-2 reflect overwrites cleanly (last active wins, not summed).
        for (idx, val) in [(9911u32, 35.0), (9912u32, 12.0)] {
            state.sessions.get_mut(&1).unwrap().effects.push(super::super::effects::ActiveEffect {
                key: format!("b2_{idx}"),
                id: idx,
                level: 1,
                name: "Other Reflect".to_string(),
                kind: l2_hot_combat_core::EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: false,
                toggle: false,
                stats: vec![("reflectSkillOther".to_string(), val)],
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: player_id,
                source_playable: false,
                expires_at_ms: Some(now + 10_000),
                sequence: idx as u64,
            });
        }
        assert_eq!(target_reflect_skill_chance_for_bucket(&state, player_id, 2, now), 12.0);
        assert_eq!(target_reflect_skill_chance_for_bucket(&state, player_id, 1, now), 10.0);
        // Land-before-reflect negative control: with extreme M.Def on target mob and 100% reflect,
        // a resisted offensive debuff (1201) must NOT reflect back onto the caster.
        state.npc_world.npc_effects.entry(mob_id).or_default().push(super::super::effects::ActiveEffect {
            key: "refl_100".to_string(),
            id: 9913,
            level: 1,
            name: "100% Reflect".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: false,
            toggle: false,
            stats: vec![("reflectSkillMagic".to_string(), 100.0)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: mob_id,
            source_playable: false,
            expires_at_ms: Some(now + 10_000),
            sequence: 9913,
        });
        if let Some(n) = state.npc_world.npcs.get_mut(&mob_id) {
            std::sync::Arc::make_mut(&mut n.template).m_def = 1_000_000_000.0;
        }
        let mut out = Vec::new();
        let (applied, reflected) = apply_offensive_effect_land_then_reflect(
            &world_data, &store, &mut state, player_id, mob_id, 1201, 1, true, true, false, now, &mut out,
        );
        assert!(!applied && !reflected, "resisted debuff must never reflect onto caster");

        // Positive control: with low M.Def and 100% reflect, a landed debuff (1201) redirects to caster.
        if let Some(n) = state.npc_world.npcs.get_mut(&mob_id) {
            std::sync::Arc::make_mut(&mut n.template).m_def = 1.0;
        }
        state.npc_world.npc_effects.remove(&mob_id);
        state.npc_world.npc_effects.entry(mob_id).or_default().push(super::super::effects::ActiveEffect {
            key: "refl_100".to_string(),
            id: 9913,
            level: 1,
            name: "100% Reflect".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: false,
            toggle: false,
            stats: vec![("reflectSkillMagic".to_string(), 100.0)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: mob_id,
            source_playable: false,
            expires_at_ms: Some(now + 10_000),
            sequence: 9913,
        });
        state.sessions.get_mut(&1).unwrap().effects.clear();
        let mut landed_reflected = false;
        for seed in 1u64..128 {
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            let mut out_pos = Vec::new();
            let (app, refl) = apply_offensive_effect_land_then_reflect(
                &world_data, &store, &mut state, player_id, mob_id, 1201, 1, true, true, false, now, &mut out_pos,
            );
            if app && refl {
                landed_reflected = true;
                break;
            }
        }
        assert!(landed_reflected, "landed debuff against 100% reflect must redirect to caster");
        assert!(
            state.sessions[&1].effects.iter().any(|e| e.id == 1201),
            "reflected debuff must land on caster"
        );
        assert!(
            state.npc_world.npc_effects.get(&mob_id).is_none_or(|es| es.iter().all(|e| e.id != 1201)),
            "reflected debuff must not also land on original target"
        );
    }

    #[test]
    fn mp_consume_diff_negative_spills_into_consume1() {
        assert_eq!(split_mp_consume_with_diff(10.0, 2.0, 7.0, 1.0, -5.0), (7.0, 0.0));
        assert_eq!(split_mp_consume_with_diff(3.0, 2.0, 0.0, 1.0, -10.0), (0.0, 0.0));
        assert_eq!(split_mp_consume_with_diff(10.0, 4.0, 16.0, 1.0, 2.0), (10.0, 6.0));
    }

    #[test]
    fn target_me_4705_retargets_with_0xa6_and_blocks_peace_zone() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        assert!(
            world_data.zones.is_in_peace_zone(82698.0, 148638.0, Some(-3473)),
            "Giran town center must be a peace zone"
        );
        let (_minimal, _store, mut state, player_id, _mob_id) = mystic_test_world(1000.0, 50);
        let tconn = 2u64;
        let target_id = player_id + 100;
        if let Some(a) = state.sessions.get_mut(&1).unwrap().actor.as_mut() {
            a.level = 70;
        }
        let mut ts = ConnSession::new([0u8; 8]);
        ts.phase = ConnPhase::InWorld;
        ts.actor = state.sessions[&1].actor.clone();
        if let Some(a) = ts.actor.as_mut() {
            a.char_id = i64::from(target_id);
            a.level = 50;
        }
        state.sessions.insert(tconn, ts);
        state.char_to_conn.insert(i64::from(target_id), tconn);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: target_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 100.0,
            max_cp: 100.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: 10.0,
            y: 0.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        assert!(
            !world_data.zones.is_in_peace_zone(100_000.0, 100_000.0, Some(-3000)),
            "open-field test coords must not be in a peace zone"
        );
        let _ = state.hot_world.set_position(player_id, 100_000.0, 100_000.0, -3000.0);
        let _ = state.hot_world.set_position(target_id, 100_020.0, 100_000.0, -3000.0);
        let mut out = Vec::new();
        apply_target_me_player_retarget(&world_data, &mut state, player_id, target_id, 4705, true, &mut out);
        assert_eq!(state.sessions[&tconn].target_id, Some(player_id as i32));
        let dest_pkt = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(cid, b) if *cid == tconn && b.get(2) == Some(&0xa6) => Some(b),
                _ => None,
            })
            .expect("forced retarget must send MyTargetSelected (0xa6) to target");
        assert_eq!(
            i32::from_le_bytes(dest_pkt[3..7].try_into().unwrap()),
            player_id as i32
        );
        // C4 MyTargetSelected lvl_diff = viewer_level (50) - target_level (70) = -20.
        assert_eq!(i16::from_le_bytes(dest_pkt[7..9].try_into().unwrap()), -20);
        // Peace-zone negative control (Giran town center).
        state.sessions.get_mut(&tconn).unwrap().target_id = None;
        let _ = state.hot_world.set_position(player_id, 82698.0, 148638.0, -3473.0);
        let _ = state.hot_world.set_position(target_id, 82710.0, 148638.0, -3473.0);
        out.clear();
        apply_target_me_player_retarget(&world_data, &mut state, player_id, target_id, 4706, true, &mut out);
        assert_eq!(state.sessions[&tconn].target_id, None, "peace zone must block forced retarget");
    }

    #[test]
    fn direct_cast_pet_and_summon_utility_skills_dispatch_and_validate() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let real_world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let (mut world_data, store, mut state, player_id, _mob_id) = mystic_test_world(1000.0, -90550);
        world_data.pet_catalog = real_world.pet_catalog;
        if let Some(wolf) = real_world.npc_templates.get(&12077).cloned() {
            world_data.npc_templates.insert(12077, wolf);
        }
        let now = state.wall_clock.now_ms();
        let char_id = i64::from(player_id);
        for (sid, name) in [
            (2033u32, "Beast Soulshot"),
            (2008, "Beast Spiritshot"),
            (2009, "Beast Blessed Spiritshot"),
            (2046, "Summon Pet"),
            (2048, "Wolf Food"),
        ] {
            add_test_skill(&mut world_data, sid, name, false, -1, 0, 0, 0, 0.0, (0, 0));
        }

        // Negative control: direct casts without collar, summon, shots, or food emit ActionFailed (0x25).
        for sid in [2033u32, 2008, 2009, 2046, 2048] {
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = sid;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(
                packets_of(&out).iter().any(|p| p.first() == Some(&0x25)),
                "direct cast {sid} without prerequisites must send ActionFailed"
            );
        }

        // Positive control 1: direct cast 2046 summons wolf from collar 2375 in inventory.
        let _collar_id = {
            let mut st = store.lock().unwrap();
            st.add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 2375,
                    name: "Wolf Collar".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()[0]
                .id
        };
        if !world_data.npc_templates.contains_key(&12077) {
            let mut wolf_tpl = (**world_data.npc_templates.values().next().unwrap()).clone();
            wolf_tpl.self_id = 12077;
            wolf_tpl.name = "Wolf".to_string();
            world_data.npc_templates.insert(12077, Arc::new(wolf_tpl));
        }
        {
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = 2046;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(
                state.npc_world.owner_to_summon.contains_key(&char_id),
                "direct cast 2046 with collar 2375 must summon active pet"
            );
        }
        let pet_oid = state.npc_world.owner_to_summon[&char_id];

        // Positive control 2: direct casts 2033, 2008, and 2009 consume 1 shot each and charge pet.
        {
            let mut st = store.lock().unwrap();
            for (item_id, name) in [
                (6645u32, "Beast Soulshot"),
                (6646, "Beast Spiritshot"),
                (6647, "Blessed Beast Spiritshot"),
            ] {
                st.add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: item_id,
                        name: name.to_string(),
                        amount: 2,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            }
        }
        for (sid, item_id) in [(2033u32, 6645u32), (2008u32, 6646u32), (2009u32, 6647u32)] {
            if sid == 2009 {
                let s = state.npc_world.summons.get_mut(&pet_oid).unwrap();
                s.spiritshot_loaded = false;
                s.blessed_spiritshot_loaded = false;
            }
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = sid;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(
                !packets_of(&out).iter().any(|p| p.first() == Some(&0x25)),
                "direct cast {sid} with active pet and shot must succeed"
            );
            let remaining = store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == item_id)
                .map(|i| i.amount)
                .unwrap_or(0);
            assert_eq!(remaining, 1, "direct cast {sid} must consume exactly 1 shot");
        }
        assert!(state.npc_world.summons[&pet_oid].soulshot_loaded);
        assert!(state.npc_world.summons[&pet_oid].spiritshot_loaded);
        assert!(state.npc_world.summons[&pet_oid].blessed_spiritshot_loaded);

        // Busy-state negative controls for direct-cast beast shots (trade, warehouse, store, dead).
        for mode in ["trade", "warehouse", "store", "dead"] {
            {
                let s = state.npc_world.summons.get_mut(&pet_oid).unwrap();
                s.soulshot_loaded = false;
                let sess = state.sessions.get_mut(&1).unwrap();
                sess.active_trade = None;
                sess.active_warehouse = None;
                if let Some(a) = sess.actor.as_mut() {
                    a.private_store_type = 0;
                }
                match mode {
                    "trade" => sess.active_trade = Some(Default::default()),
                    "warehouse" => {
                        sess.active_warehouse = Some(super::warehouse::ActiveWarehouse {
                            scope: super::warehouse::WarehouseScope::Personal,
                            mode: super::warehouse::WarehouseMode::Deposit,
                        })
                    }
                    "store" => {
                        if let Some(a) = sess.actor.as_mut() {
                            a.private_store_type = 1;
                        }
                    }
                    _ => {}
                }
            }
            let alive = mode != "dead";
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = 2033;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, alive, now, &mut out);
            assert!(
                !state.npc_world.summons[&pet_oid].soulshot_loaded,
                "beast shot direct cast must be blocked during {mode}"
            );
            if alive {
                let fail_count = packets_of(&out)
                    .iter()
                    .filter(|p| p.first() == Some(&0x25))
                    .count();
                assert_eq!(fail_count, 1, "expected single ActionFailed during {mode}");
            }
        }
        {
            let sess = state.sessions.get_mut(&1).unwrap();
            sess.active_trade = None;
            sess.active_warehouse = None;
            if let Some(a) = sess.actor.as_mut() {
                a.private_store_type = 0;
            }
        }

        // Item-skill guard: cast.is_item_skill=true must not double-consume a shot.
        {
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = 2033;
            cast.is_item_skill = true;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.npc_world.summons.get_mut(&pet_oid).unwrap().soulshot_loaded = false;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(!state.npc_world.summons[&pet_oid].soulshot_loaded);
        }

        // Positive control 3: direct cast 2048 feeds wolf; 2180 (wyvern food) rejected on wolf.
        if let Some(s) = state.npc_world.summons.get_mut(&pet_oid) {
            s.pet_inventory.push(crate::persistence::PetInventoryItemRecord {
                id: 9001,
                self_id: 2515,
                name: "Food for Wolves".to_string(),
                amount: 1,
                enchant: 0,
                equipped: false,
            });
            s.pet_max_fed = 1000;
            s.pet_fed = 100;
        }
        super::summon::persist_pet_state(&store, &state, pet_oid);
        for (sid, name) in [(2063u32, "Hatchling Food"), (2101, "Strider Food A"), (2102, "Strider Food B"), (2180, "Wyvern Food")] {
            add_test_skill(&mut world_data, sid, name, false, -1, 0, 0, 0, 0.0, (0, 0));
        }
        {
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = 2180;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert_eq!(state.npc_world.summons[&pet_oid].pet_fed, 100, "2180 must not feed a wolf");
            assert!(packets_of(&out).iter().any(|p| p.first() == Some(&0x25)));
        }
        {
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = 2048;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(
                state.npc_world.summons[&pet_oid].pet_fed > 100,
                "direct cast 2048 must feed active wolf"
            );
        }

        // Single ActionFailed (0x25) check when direct-cast 2046 runs while trading.
        {
            state.sessions.get_mut(&1).unwrap().active_trade = Some(Default::default());
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = 2046;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            let fail_count = packets_of(&out).iter().filter(|p| p.first() == Some(&0x25)).count();
            assert_eq!(fail_count, 1, "direct-cast 2046 busy reject must emit exactly one ActionFailed");
            state.sessions.get_mut(&1).unwrap().active_trade = None;
        }

        // Positive control 4: second direct cast 2046 toggles/recalls active pet.
        {
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = 2046;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(
                !state.npc_world.owner_to_summon.contains_key(&char_id),
                "second direct cast 2046 must recall active pet"
            );
        }

        // Positive controls for hatchling (2063 -> 4038) and strider (2101 -> 5168, 2102 -> 5169) direct food casts.
        for (pet_tpl_id, collar_self_id, food_sid, food_item_id, food_name) in [
            (12311u32, 3500u32, 2063u32, 4038u32, "Food for Hatchling"),
            (12526u32, 4422u32, 2101u32, 5168u32, "Food for Strider"),
            (12526u32, 4422u32, 2102u32, 5169u32, "Star Food"),
        ] {
            let collar_obj_id = store
                .lock()
                .unwrap()
                .add_item(
                    char_id,
                    crate::persistence::AddItemSpec {
                        self_id: collar_self_id,
                        name: "Pet Collar".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()[0]
                .id;
            if let Some(tpl) = real_world.npc_templates.get(&pet_tpl_id).cloned() {
                world_data.npc_templates.insert(pet_tpl_id, tpl);
            }
            let oid = state.npc_world.allocate_id();
            state
                .hot_world
                .upsert_entity(l2_hot_world_core::EntitySpec {
                    entity_id: oid,
                    flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
                    cp_regen: 0.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    move_speed: 120.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            let mut tmpl = (**world_data.npc_templates.get(&pet_tpl_id).unwrap()).clone();
            tmpl.self_id = pet_tpl_id;
            state.npc_world.npcs.insert(
                oid,
                super::npc_world::NpcInstance {
                    id: oid,
                    template: Arc::new(tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: true,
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
            state.npc_world.owner_to_summon.insert(char_id, oid);
            state.npc_world.summons.insert(
                oid,
                super::summon::SummonState {
                    pet_inventory: vec![crate::persistence::PetInventoryItemRecord {
                        id: 9100 + i64::from(food_item_id),
                        self_id: food_item_id,
                        name: food_name.to_string(),
                        amount: 1,
                        enchant: 0,
                        equipped: false,
                    }],
                    pet_max_fed: 1000,
                    pet_fed: 100,
                    is_pet: true,
                    control_item_id: Some(collar_obj_id),
                    ..super::summon::SummonState::new_servitor(
                        char_id, 2046, super::summon::SummonControlMode::Idle, false, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    )
                },
            );
            super::summon::persist_pet_state(&store, &state, oid);
            let mut cast = base_test_cast(player_id, CastLandingKind::None, 0.0);
            cast.skill_id = food_sid;
            cast.is_item_skill = false;
            cast.land_at_ms = now;
            cast.cool_end_ms = now;
            state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(cast);
            let mut out = Vec::new();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(
                state.npc_world.summons[&oid].pet_fed > 100,
                "direct cast {food_sid} must feed pet {pet_tpl_id} with item {food_item_id}"
            );
            state.npc_world.owner_to_summon.remove(&char_id);
            state.npc_world.summons.remove(&oid);
            state.npc_world.npcs.remove(&oid);
            state.hot_world.remove_entity(oid);
        }
    }

    #[test]
    fn recall_landing_stays_exact_without_geodata_and_snaps_off_blocked_cell() {
        let (world_data, store, mut state, p1, _mob_id) = mystic_test_world(500.0, -90400);
        let now = state.wall_clock.now_ms() + 100;
        let psnap = state.hot_world.get_entity(p1).unwrap();
        let dest = respawn_coords(
            psnap.x.round() as i32,
            psnap.y.round() as i32,
            Some(psnap.z.round() as i32),
        );

        // Without loaded geodata, recall lands at exact respawn coords.
        let mut recall_cast = base_test_cast(p1, CastLandingKind::Recall, 0.0);
        recall_cast.skill_id = 2099;
        recall_cast.recall_where = RecallWhere::Town;
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(recall_cast);
        let mut out = Vec::new();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now, &mut out);
        let landed = state.hot_world.get_entity(p1).unwrap();
        assert_eq!(landed.x.round() as i32, dest.loc_x);
        assert_eq!(landed.y.round() as i32, dest.loc_y);

        // With loaded geodata whose target block is closed (nswe=0), recall snaps to a nearby walkable flat cell.
        let rx = l2_geodata_core::region_x_of(dest.loc_x);
        let ry = l2_geodata_core::region_y_of(dest.loc_y);
        let mut index = vec![0i32; 65_536];
        let z_bytes = (dest.loc_z as i16).to_le_bytes();
        // Block 0: flat open cell; block at target: closed wall (complex block with nswe=0).
        let mut bytes = vec![0u8, z_bytes[0], z_bytes[1]];
        let wall_off = bytes.len() as i32;
        bytes.push(1u8); // complex block (64 cells)
        let wall_raw = (((dest.loc_z / 8) as u16) << 4).to_le_bytes(); // nswe = 0
        for _ in 0..64 {
            bytes.extend_from_slice(&wall_raw);
        }
        let lx = (dest.loc_x - ((rx - l2_geodata_core::REGION_OFFSET_X) << 15)) as usize;
        let ly = (dest.loc_y - ((ry - l2_geodata_core::REGION_OFFSET_Y) << 15)) as usize;
        index[((lx >> 7) << 8) + (ly >> 7)] = wall_off;
        state.geodata.register_test_region(rx, ry, index, bytes).unwrap();
        state.sessions.get_mut(&1).unwrap().combat.active_cast = Some(recall_cast);
        out.clear();
        tick_player_skill_cast(&world_data, &store, &mut state, 1, p1, true, now + 50, &mut out);
        let snapped = state.hot_world.get_entity(p1).unwrap();
        let (sx, sy, sz) = (snapped.x.round() as i32, snapped.y.round() as i32, snapped.z.round() as i32);
        assert_ne!((sx, sy), (dest.loc_x, dest.loc_y), "blocked recall cell must snap off wall");
        assert!(state.geodata.is_walkable_stand_point(sx, sy, sz), "snapped recall cell must be walkable");
    }

    #[test]
    fn sysmsg_614_always_binds_both_s1_and_s2() {
        fn strip_non_code_and_cfg_tests(src: &str) -> String {
            let bytes = src.as_bytes();
            let len = bytes.len();
            let mut out = String::with_capacity(len);
            let mut i = 0;
            let mut skip_cfg_test_item = false;
            while i < len {
                if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                    i += 2;
                    while i < len && bytes[i] != b'\n' {
                        i += 1;
                    }
                    out.push('\n');
                    continue;
                }
                if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    i += 2;
                    let mut depth = 1usize;
                    while i + 1 < len && depth > 0 {
                        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                            depth += 1;
                            i += 2;
                        } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                            depth -= 1;
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                    out.push(' ');
                    continue;
                }
                if bytes[i] == b'"' {
                    let start = i;
                    i += 1;
                    while i < len {
                        if bytes[i] == b'\\' {
                            i = (i + 2).min(len);
                        } else if bytes[i] == b'"' {
                            i += 1;
                            break;
                        } else {
                            i += 1;
                        }
                    }
                    if !skip_cfg_test_item {
                        out.push_str(&src[start..i]);
                    }
                    continue;
                }
                if bytes[i] == b'r' && i + 1 < len && (bytes[i + 1] == b'"' || bytes[i + 1] == b'#') {
                    let start = i;
                    let mut j = i + 1;
                    let mut hashes = 0usize;
                    while j < len && bytes[j] == b'#' {
                        hashes += 1;
                        j += 1;
                    }
                    if j < len && bytes[j] == b'"' {
                        j += 1;
                        while j < len {
                            if bytes[j] == b'"'
                                && bytes[j + 1..].len() >= hashes
                                && bytes[j + 1..j + 1 + hashes].iter().all(|&b| b == b'#')
                            {
                                j += 1 + hashes;
                                break;
                            }
                            j += 1;
                        }
                        i = j;
                        if !skip_cfg_test_item {
                            out.push_str(&src[start..i]);
                        }
                        continue;
                    }
                }
                if bytes[i] == b'\'' {
                    let start = i;
                    let mut j = i + 1;
                    if j < len && bytes[j] == b'\\' {
                        j += 1;
                        while j < len && bytes[j] != b'\'' && j - start <= 10 {
                            j += 1;
                        }
                        if j < len && bytes[j] == b'\'' {
                            i = j + 1;
                            if !skip_cfg_test_item {
                                out.push_str(&src[start..i]);
                            }
                            continue;
                        }
                    } else if j + 1 < len && bytes[j + 1] == b'\'' {
                        i = j + 2;
                        if !skip_cfg_test_item {
                            out.push_str(&src[start..i]);
                        }
                        continue;
                    }
                }
                if !skip_cfg_test_item && src[i..].starts_with("#[cfg(test)]") {
                    i += "#[cfg(test)]".len();
                    skip_cfg_test_item = true;
                    continue;
                }
                if skip_cfg_test_item {
                    if bytes[i] == b';' {
                        i += 1;
                        skip_cfg_test_item = false;
                        continue;
                    }
                    if bytes[i] == b'{' {
                        let mut depth = 1usize;
                        i += 1;
                        while i < len && depth > 0 {
                            if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                                i += 2;
                                while i < len && bytes[i] != b'\n' {
                                    i += 1;
                                }
                            } else if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                                i += 2;
                                let mut bd = 1usize;
                                while i + 1 < len && bd > 0 {
                                    if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                                        bd += 1;
                                        i += 2;
                                    } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                                        bd -= 1;
                                        i += 2;
                                    } else {
                                        i += 1;
                                    }
                                }
                            } else if bytes[i] == b'"' {
                                i += 1;
                                while i < len {
                                    if bytes[i] == b'\\' {
                                        i = (i + 2).min(len);
                                    } else if bytes[i] == b'"' {
                                        i += 1;
                                        break;
                                    } else {
                                        i += 1;
                                    }
                                }
                            } else if bytes[i] == b'\'' {
                                if i + 2 < len && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' {
                                    i += 3;
                                } else if i + 3 < len && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' {
                                    i += 4;
                                } else {
                                    i += 1;
                                }
                            } else if bytes[i] == b'{' {
                                depth += 1;
                                i += 1;
                            } else if bytes[i] == b'}' {
                                depth -= 1;
                                i += 1;
                            } else {
                                i += 1;
                            }
                        }
                        skip_cfg_test_item = false;
                        continue;
                    }
                    i += 1;
                    continue;
                }
                let ch = src[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
            out
        }

        fn split_call_args(code: &str, open_paren: usize) -> Option<(Vec<&str>, usize)> {
            let bytes = code.as_bytes();
            let mut depth = 1usize;
            let mut i = open_paren + 1;
            let mut arg_start = i;
            let mut args = Vec::new();
            while i < bytes.len() && depth > 0 {
                match bytes[i] {
                    b'"' => {
                        i += 1;
                        while i < bytes.len() {
                            if bytes[i] == b'\\' {
                                i = (i + 2).min(bytes.len());
                            } else if bytes[i] == b'"' {
                                i += 1;
                                break;
                            } else {
                                i += 1;
                            }
                        }
                    }
                    b'\'' if i + 2 < bytes.len() && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' => i += 3,
                    b'\'' if i + 3 < bytes.len() && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' => i += 4,
                    b'(' | b'[' | b'{' => {
                        depth += 1;
                        i += 1;
                    }
                    b')' | b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            args.push(&code[arg_start..i]);
                            return Some((args, i + 1));
                        }
                        i += 1;
                    }
                    b',' if depth == 1 => {
                        args.push(&code[arg_start..i]);
                        arg_start = i + 1;
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            None
        }

        fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect_rs_files(&path, out);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    out.push(path);
                }
            }
        }

        let pkt = encode_console_text(
            SYSMSG_S1_S2,
            &[ConsoleParam::Text("hello"), ConsoleParam::Text("")],
        );
        let mut r = l2_c4_protocol::wire::PacketReader::new(&pkt);
        assert_eq!(r.read_d().unwrap(), 614);
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_s().unwrap(), "hello");
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_s().unwrap(), "");

        // Guard every production SYSMSG_S1_S2 / 614 call site across game_server against leaving $s2 unbound.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/game_server");
        let mut rs_files = Vec::new();
        collect_rs_files(&root, &mut rs_files);
        rs_files.sort();
        let mut checked = 0usize;
        let marker = "encode_console_text(";
        for path in rs_files {
            let src = std::fs::read_to_string(&path).unwrap();
            let code = strip_non_code_and_cfg_tests(&src);
            let mut offset = 0usize;
            while let Some(rel_pos) = code[offset..].find(marker) {
                let abs_pos = offset + rel_pos;
                let open_paren = abs_pos + marker.len() - 1;
                offset = open_paren + 1;
                let Some((args, _end)) = split_call_args(&code, open_paren) else {
                    continue;
                };
                if args.len() < 2 {
                    continue;
                }
                let id_arg: String = args[0].chars().filter(|c| !c.is_whitespace()).collect();
                if id_arg != "SYSMSG_S1_S2" && id_arg != "614" {
                    continue;
                }
                checked += 1;
                let params_arg: String = args[1].chars().filter(|c| !c.is_whitespace()).collect();
                if params_arg == "&params" {
                    let prefix_start = abs_pos.saturating_sub(256);
                    let window = &code[prefix_start..abs_pos];
                    let def_pos = window
                        .rfind("let params = [")
                        .unwrap_or_else(|| panic!("{}: unresolved &params before {id_arg}", path.display()));
                    let def = &window[def_pos..];
                    let def_end = def.find(';').unwrap_or(def.len());
                    assert!(
                        def[..def_end].matches("ConsoleParam::").count() >= 2,
                        "{}: &params leaves $s2 unbound in {}",
                        path.display(),
                        &def[..def_end]
                    );
                } else {
                    assert!(
                        args[1].matches("ConsoleParam::").count() >= 2,
                        "{}: leaves $s2 unbound in {}",
                        path.display(),
                        args[1].trim()
                    );
                }
            }
        }
        assert!(
            checked >= 18,
            "expected all 18 production SYSMSG_S1_S2/614 call sites to be checked, got {checked}"
        );
    }

    #[test]
    fn mid_cast_hq_guard_blocks_blow_charge_and_aggro() {
        let (mut world_data, store, mut state, player_id, _mob_id) = mystic_test_world(1000.0, 50);
        let real_data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        if let Ok(full) = LoadedWorldData::load_from_dir(&real_data_dir) {
            world_data = full;
        }
        let now = state.wall_clock.now_ms();
        let hq_oid = 940_001u32;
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
                home_x: 10,
                home_y: 0,
                home_z: 0,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: hq_oid,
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
                x: 10.0,
                y: 0.0,
                z: 0.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.siege_runtime.hqs.insert(
            (1, hq_owner_clan),
            super::super::siege::SiegeHqState {
                #[cfg(feature = "bots")]
                fallen_at: None,
                #[cfg(feature = "bots")]
                hit_at: None,
                x: 10.0,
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
        let _ = state.hot_world.set_position(player_id, 0.0, 0.0, 0.0);

        let sys_msg_ids = |cmds: &[OutboundCmd]| -> Vec<i32> {
            cmds.iter()
                .filter_map(|cmd| {
                    let OutboundCmd::Send(_, frame) = cmd else {
                        return None;
                    };
                    let body = l2_c4_protocol::unframe_body(frame).ok()?;
                    if body.first() != Some(&0x62) || body.len() < 5 {
                        return None;
                    }
                    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
                })
                .collect()
        };

        let base_cast = |skill_id: u32, landing_kind: CastLandingKind, power: f64| PlayerActiveCast {
            skill_id,
            skill_level: 1,
            magic_skill: false,
            uses_magic_formula: false,
            trait_kind: DamageTrait::None,
            target_id: hq_oid,
            hp_cost: 0.0,
            mp_cost: 0.0,
            power,
            base_crit_rate: 0.0,
            magic_level: 1.0,
            level_depend: 0.0,
            rolls_magic_level: false,
            is_enemy_target: true,
            is_damage_skill: true,
            is_effect_skill: false,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            unlock_door_chance: 0.0,
            landing_kind,
            area_radius: 0.0,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_aura: false,
            force: false,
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
            land_at_ms: now,
            cool_end_ms: now,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        };

        let sonic_cast = base_cast(6, CastLandingKind::None, 120.0);
        let blow_cast = base_cast(30, CastLandingKind::None, 300.0);
        let mut out = Vec::new();
        // Mid-cast clan departure (clan_id = 0) and owning clan both abort before blow_skills.
        for (clan_id, label) in [(0i64, "departed_clanless"), (hq_owner_clan, "owner_clan")] {
            {
                let s = state.sessions.get_mut(&1).unwrap();
                s.actor.as_mut().unwrap().clan_id = clan_id;
                s.actor.as_mut().unwrap().combat.p_atk = 500.0;
                s.charges = 2;
            }
            out.clear();
            let mut reflected = false;
            let ok = apply_skill_damage(
                &world_data, &store, &mut state, 1, player_id, &sonic_cast, now, &mut reflected, &mut out,
            );
            assert!(!ok, "{label} Sonic Blaster must return false");
            assert_eq!(state.sessions[&1].charges, 2, "{label} Sonic Blaster must not consume charges");
            let msgs = sys_msg_ids(&out);
            assert!(!msgs.contains(&35) && !msgs.contains(&43), "{label} Sonic Blaster must not emit hit/miss msg: {msgs:?}");
            assert!(state.npc_world.npcs[&hq_oid].combat.is_none(), "{label} HQ must not enter combat");
            assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, 50_000.0);

            out.clear();
            let ok = apply_skill_damage(
                &world_data, &store, &mut state, 1, player_id, &blow_cast, now, &mut reflected, &mut out,
            );
            assert!(!ok, "{label} Backstab must return false");
            let msgs = sys_msg_ids(&out);
            assert!(!msgs.contains(&35) && !msgs.contains(&43), "{label} Backstab must not emit hit/miss msg: {msgs:?}");
            assert!(state.npc_world.npcs[&hq_oid].combat.is_none());
            assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, 50_000.0);

            // Direct blow_skills::try_handle_cast_damage guard also rejects cleanly.
            out.clear();
            assert_eq!(
                super::super::blow_skills::try_handle_cast_damage(
                    &world_data, &store, &mut state, 1, player_id, &sonic_cast, now, &mut out,
                ),
                super::super::blow_skills::CastDamageResult::Rejected
            );
            assert_eq!(state.sessions[&1].charges, 2);

            // apply_skill_aggro refuses AggroHate and AggroReduceChar (Bluff 358) without hate/combat/effects.
            for aggro_cast in [
                base_cast(28, CastLandingKind::AggroHate, 200.0),
                base_cast(358, CastLandingKind::AggroReduceChar, 0.0),
            ] {
                out.clear();
                let (landed, reflected_aggro) = apply_skill_aggro(
                    &world_data, &store, &mut state, player_id, &aggro_cast, now, &mut out,
                );
                assert!(!landed && !reflected_aggro, "{label} aggro skill {} must not land on HQ", aggro_cast.skill_id);
                assert_eq!(state.npc_world.get_npc_hate(hq_oid, player_id), 0.0);
                assert!(state.npc_world.npcs[&hq_oid].combat.is_none());
                assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().flags & FLAG_COMBAT, 0);
                assert!(state.npc_world.npc_effects.get(&hq_oid).is_none_or(Vec::is_empty));
            }
        }

        // Rival clan with dead HQ is also refused before blow_skills.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = rival_clan;
        state.sessions.get_mut(&1).unwrap().charges = 2;
        state.npc_world.siege_runtime.hqs.get_mut(&(1, hq_owner_clan)).unwrap().alive = false;
        out.clear();
        let mut reflected = false;
        assert!(!apply_skill_damage(
            &world_data, &store, &mut state, 1, player_id, &sonic_cast, now, &mut reflected, &mut out,
        ));
        assert_eq!(state.sessions[&1].charges, 2, "dead HQ must not consume charges");
        assert!(!sys_msg_ids(&out).contains(&35));
        assert!(state.npc_world.npcs[&hq_oid].combat.is_none());

        // Positive control: rival clan hitting alive HQ consumes charge, deals damage, and records aggro.
        state.npc_world.siege_runtime.hqs.get_mut(&(1, hq_owner_clan)).unwrap().alive = true;
        out.clear();
        assert!(apply_skill_damage(
            &world_data, &store, &mut state, 1, player_id, &sonic_cast, now, &mut reflected, &mut out,
        ));
        assert_eq!(state.sessions[&1].charges, 1, "rival Sonic Blaster must consume 1 charge");
        assert!(state.hot_world.get_entity(hq_oid).unwrap().hp < 50_000.0, "rival Sonic Blaster must damage HQ");
        out.clear();
        apply_skill_aggro(
            &world_data,
            &store,
            &mut state,
            player_id,
            &base_cast(28, CastLandingKind::AggroHate, 200.0),
            now,
            &mut out,
        );
        assert!(state.npc_world.get_npc_hate(hq_oid, player_id) > 0.0, "rival AggroHate must record hate on HQ");
        assert!(state.npc_world.npcs[&hq_oid].combat.is_none(), "passive Siege HQ must never fight back even when hated");
    }

    #[test]
    fn tick_player_skill_cast_hq_guard_blocks_non_damage_effects() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let real_data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        if let Ok(full) = LoadedWorldData::load_from_dir(&real_data_dir) {
            world_data = full;
        }
        let now = state.wall_clock.now_ms();
        let hq_oid = 941_001u32;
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
                home_x: 10,
                home_y: 0,
                home_z: 0,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: hq_oid,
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
                x: 10.0,
                y: 0.0,
                z: 0.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.siege_runtime.hqs.insert(
            (1, hq_owner_clan),
            super::super::siege::SiegeHqState {
                #[cfg(feature = "bots")]
                fallen_at: None,
                #[cfg(feature = "bots")]
                hit_at: None,
                x: 10.0,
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
        let _ = state.hot_world.set_position(player_id, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(mob_id, 15.0, 0.0, 0.0);

        let poison_cast = |target_id: u32, is_enemy_target: bool, now_ms: u64| PlayerActiveCast {
            skill_id: 129,
            skill_level: 1,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::None,
            target_id,
            hp_cost: 0.0,
            mp_cost: 25.0,
            power: 0.0,
            base_crit_rate: 0.0,
            magic_level: 20.0,
            level_depend: 0.0,
            rolls_magic_level: false,
            is_enemy_target,
            is_damage_skill: false,
            is_effect_skill: true,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            unlock_door_chance: 0.0,
            landing_kind: CastLandingKind::None,
            area_radius: 0.0,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_aura: false,
            force: false,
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
            land_at_ms: now_ms,
            cool_end_ms: now_ms,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        };
        let has_action_failed = |cmds: &[OutboundCmd]| {
            cmds.iter().any(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else {
                    return false;
                };
                l2_c4_protocol::unframe_body(frame)
                    .ok()
                    .is_some_and(|body| body.first() == Some(&0x25))
            })
        };

        // Negative controls: clanless and owning clan rejected pre-spend for enemy casts
        // and blocked at the single-target effect branch even when `is_enemy_target` is false.
        // Inject poisonVuln = 10.0 on the HQ so resistance/RNG cannot mask a broken guard.
        inject_npc_effect(&mut state, hq_oid, vec![("poisonVuln", 10.0)], vec![]);
        inject_npc_effect(&mut state, mob_id, vec![("poisonVuln", 10.0)], vec![]);
        let mut out = Vec::new();
        for (clan_id, label) in [(0i64, "clanless"), (hq_owner_clan, "owner_clan")] {
            {
                let s = state.sessions.get_mut(&1).unwrap();
                s.actor.as_mut().unwrap().clan_id = clan_id;
                s.actor.as_mut().unwrap().combat.m_atk = 10_000.0;
                s.combat.active_cast = Some(poison_cast(hq_oid, true, now));
            }
            let p_snap = state.hot_world.get_entity(player_id).unwrap();
            assert!(state.hot_world.set_vitals(
                player_id,
                p_snap.hp,
                p_snap.max_hp,
                1000.0,
                1000.0,
                p_snap.cp,
                p_snap.max_cp,
            ));
            out.clear();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, now, &mut out);
            assert!(
                state.sessions[&1].combat.active_cast.is_none(),
                "{label} rejected non-damage HQ cast must clear active_cast"
            );
            assert!(
                has_action_failed(&out),
                "{label} rejected non-damage HQ cast must emit ActionFailed"
            );
            assert_eq!(
                state.hot_world.get_entity(player_id).unwrap().mp,
                1000.0,
                "{label} rejected non-damage HQ cast must not spend MP"
            );
            assert!(
                !state
                    .npc_world
                    .npc_effects
                    .get(&hq_oid)
                    .is_some_and(|effs| effs.iter().any(|e| e.id == 129)),
                "{label} enemy non-damage cast must not apply Poison (129) to HQ"
            );
            assert!(state.npc_world.npcs[&hq_oid].combat.is_none());

            // Direct single-target effect-branch guard when `is_enemy_target` is false.
            // Loop 200 deterministic steps per clan (matching Positive Control 1) so deleting
            // the guard cannot silently pass against HQ 12024's 10% abnormal rate cap.
            for step in 0..200u64 {
                let t = now + 100 + step * 100;
                let p_snap = state.hot_world.get_entity(player_id).unwrap();
                assert!(state.hot_world.set_vitals(
                    player_id,
                    p_snap.hp,
                    p_snap.max_hp,
                    1000.0,
                    1000.0,
                    p_snap.cp,
                    p_snap.max_cp,
                ));
                state.sessions.get_mut(&1).unwrap().combat.active_cast =
                    Some(poison_cast(hq_oid, false, t));
                out.clear();
                tick_player_skill_cast(
                    &world_data,
                    &store,
                    &mut state,
                    1,
                    player_id,
                    true,
                    t,
                    &mut out,
                );
                assert!(
                    !state
                        .npc_world
                        .npc_effects
                        .get(&hq_oid)
                        .is_some_and(|effs| effs.iter().any(|e| e.id == 129)),
                    "{label} non-enemy single-target effect must not apply Poison (129) to HQ"
                );
                assert!(state.npc_world.npcs[&hq_oid].combat.is_none());
            }
        }

        // Positive control 1: rival clan single-target non-damage debuff spends MP and lands on alive HQ.
        // Real HQ template 12024 carries passive 4045 (`abnormalRateLimit`, 10% debuff cap), so allow
        // enough deterministic attempts for the 10%-capped Poison roll to land.
        let mut rival_landed = false;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = rival_clan;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.m_atk = 10_000.0;
        for step in 0..200u64 {
            let t = now + 30_000 + step * 100;
            let p_snap = state.hot_world.get_entity(player_id).unwrap();
            assert!(state.hot_world.set_vitals(
                player_id,
                p_snap.hp,
                p_snap.max_hp,
                1000.0,
                1000.0,
                p_snap.cp,
                p_snap.max_cp,
            ));
            state.sessions.get_mut(&1).unwrap().combat.active_cast =
                Some(poison_cast(hq_oid, true, t));
            out.clear();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, t, &mut out);
            assert!(
                !has_action_failed(&out),
                "rival clan single-target non-damage cast on alive HQ must not emit ActionFailed"
            );
            assert_eq!(
                state.hot_world.get_entity(player_id).unwrap().mp,
                975.0,
                "rival clan non-damage cast on alive HQ must spend MP"
            );
            if state
                .npc_world
                .npc_effects
                .get(&hq_oid)
                .is_some_and(|effs| effs.iter().any(|e| e.id == 129))
            {
                rival_landed = true;
                break;
            }
        }
        let pkts_info: Vec<(Option<u8>, Option<i32>)> = out
            .iter()
            .filter_map(|cmd| {
                let OutboundCmd::Send(_, frame) = cmd else {
                    return None;
                };
                let body = l2_c4_protocol::unframe_body(frame).ok()?;
                let op = body.first().copied();
                let msg = if op == Some(0x64) && body.len() >= 5 {
                    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
                } else {
                    None
                };
                Some((op, msg))
            })
            .collect();
        assert!(
            rival_landed,
            "rival clan Poison (129) must land on alive HQ (effects={:?}, has_def={}, attackable={}, pkts={pkts_info:?})",
            state.npc_world.npc_effects.get(&hq_oid),
            world_data.skill_def(129).is_some(),
            super::super::siege::is_npc_attackable_by_actor(&state, hq_oid, player_id, true),
        );
        assert!(
            state.npc_world.npcs[&hq_oid].combat.is_none(),
            "passive Siege HQ must not enter combat when debuffed"
        );

        // Positive control 2: clanless player casting the same debuff on a normal non-HQ mob succeeds.
        let mut mob_landed = false;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 0;
        for step in 0..20u64 {
            let t = now + 60_000 + step * 100;
            let p_snap = state.hot_world.get_entity(player_id).unwrap();
            assert!(state.hot_world.set_vitals(
                player_id,
                p_snap.hp,
                p_snap.max_hp,
                1000.0,
                1000.0,
                p_snap.cp,
                p_snap.max_cp,
            ));
            state.sessions.get_mut(&1).unwrap().combat.active_cast =
                Some(poison_cast(mob_id, true, t));
            out.clear();
            tick_player_skill_cast(&world_data, &store, &mut state, 1, player_id, true, t, &mut out);
            assert!(
                !has_action_failed(&out),
                "clanless single-target debuff on normal NPC must not emit ActionFailed"
            );
            assert_eq!(state.hot_world.get_entity(player_id).unwrap().mp, 975.0);
            if state
                .npc_world
                .npc_effects
                .get(&mob_id)
                .is_some_and(|effs| effs.iter().any(|e| e.id == 129))
            {
                mob_landed = true;
                break;
            }
        }
        assert!(mob_landed, "clanless Poison (129) must land on normal non-HQ NPC");
    }

    #[test]
    fn tick_player_skill_cast_hq_guard_blocks_on_cast_weapon_sa_on_aoe() {
        let (mut world_data, store, mut state, player_id, mob_id) = mystic_test_world(1000.0, 50);
        let real_data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        if let Ok(full) = LoadedWorldData::load_from_dir(&real_data_dir) {
            world_data = full;
        }
        let mut sa_cat = super::super::combat::load_weapon_sa_proc_catalog(&real_data_dir);
        let trig = sa_cat
            .oncast
            .get_mut(&5639)
            .expect("weapon 5639 on-cast SA entry");
        assert_eq!(trig.skill_id, 3075);
        assert!(trig.chance > 0.0);
        let proc_def = sa_cat
            .procs
            .get(&(trig.skill_id, trig.level))
            .expect("3075-1 SA proc def");
        assert_ne!(proc_def.semantic.effect_type.as_deref(), Some("buff"));
        // Force the on-cast trigger to 100% on the test clone so negative and positive controls
        // exercise the real 3075-1 debuff path on every cast without 5% trigger RNG noise.
        trig.chance = 100.0;
        state.sim.weapon_sa_procs = Arc::new(sa_cat);

        let now = state.wall_clock.now_ms();
        let hq_oid = 941_002u32;
        let hq_owner_clan = 8011i64;
        let rival_clan = 8012i64;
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
                home_x: 10,
                home_y: 0,
                home_z: 0,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: hq_oid,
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
                x: 10.0,
                y: 0.0,
                z: 0.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.siege_runtime.hqs.insert(
            (1, hq_owner_clan),
            super::super::siege::SiegeHqState {
                #[cfg(feature = "bots")]
                fallen_at: None,
                #[cfg(feature = "bots")]
                hit_at: None,
                x: 10.0,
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
        let _ = state.hot_world.set_position(player_id, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(mob_id, 15.0, 0.0, 0.0);

        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.known_npcs.insert(hq_oid);
            s.known_npcs.insert(mob_id);
            let a = s.actor.as_mut().unwrap();
            a.paperdoll[7] = PaperdollSlot {
                id: 99_5639,
                self_id: 5639,
                enchant: 0,
            };
            a.combat.m_atk = 10_000.0;
        }
        inject_npc_effect(
            &mut state,
            hq_oid,
            vec![("poisonVuln", 10.0), ("paralyzeVuln", 10.0)],
            vec![],
        );
        inject_npc_effect(
            &mut state,
            mob_id,
            vec![("poisonVuln", 10.0), ("paralyzeVuln", 10.0)],
            vec![],
        );

        let poison_cloud_cast = |target_id: u32, now_ms: u64| PlayerActiveCast {
            skill_id: 1167,
            skill_level: 6,
            magic_skill: true,
            uses_magic_formula: true,
            trait_kind: DamageTrait::None,
            target_id,
            hp_cost: 0.0,
            mp_cost: 25.0,
            power: 0.0,
            base_crit_rate: 0.0,
            magic_level: 64.0,
            level_depend: 0.0,
            rolls_magic_level: false,
            is_enemy_target: true,
            is_damage_skill: false,
            is_effect_skill: true,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            unlock_door_chance: 0.0,
            landing_kind: CastLandingKind::None,
            area_radius: 200.0,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_aura: false,
            force: false,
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
            land_at_ms: now_ms,
            cool_end_ms: now_ms,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 5639,
        };

        let mut out = Vec::new();
        for (clan_id, label) in [(0i64, "clanless"), (hq_owner_clan, "owner_clan")] {
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
            if let Some(effs) = state.npc_world.npc_effects.get_mut(&mob_id) {
                effs.retain(|e| e.id != 1167 && e.id != 3075);
            }
            let mut mob_aoe_landed = false;
            for step in 0..200u64 {
                let t = now + 100 + step * 100;
                let p_snap = state.hot_world.get_entity(player_id).unwrap();
                assert!(state.hot_world.set_vitals(
                    player_id,
                    p_snap.hp,
                    p_snap.max_hp,
                    1000.0,
                    1000.0,
                    p_snap.cp,
                    p_snap.max_cp,
                ));
                state.sessions.get_mut(&1).unwrap().combat.active_cast =
                    Some(poison_cloud_cast(hq_oid, t));
                out.clear();
                tick_player_skill_cast(
                    &world_data,
                    &store,
                    &mut state,
                    1,
                    player_id,
                    true,
                    t,
                    &mut out,
                );
                assert!(
                    !state
                        .npc_world
                        .npc_effects
                        .get(&hq_oid)
                        .is_some_and(|effs| effs.iter().any(|e| e.id == 3075 || e.id == 1167)),
                    "{label} targeted AoE aimed at unattackable HQ must not apply 3075 or 1167 to HQ"
                );
                assert!(state.npc_world.npcs[&hq_oid].combat.is_none());
                if state
                    .npc_world
                    .npc_effects
                    .get(&mob_id)
                    .is_some_and(|effs| effs.iter().any(|e| e.id == 1167))
                {
                    mob_aoe_landed = true;
                }
            }
            assert!(
                mob_aoe_landed,
                "{label} targeted AoE aimed at unattackable HQ must still splash nearby mob"
            );
        }

        // Positive control: rival clan targeted AoE aimed at alive HQ lands on-cast SA 3075.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = rival_clan;
        let mut rival_sa_landed = false;
        for step in 0..200u64 {
            let t = now + 50_000 + step * 100;
            let p_snap = state.hot_world.get_entity(player_id).unwrap();
            assert!(state.hot_world.set_vitals(
                player_id,
                p_snap.hp,
                p_snap.max_hp,
                1000.0,
                1000.0,
                p_snap.cp,
                p_snap.max_cp,
            ));
            state.sessions.get_mut(&1).unwrap().combat.active_cast =
                Some(poison_cloud_cast(hq_oid, t));
            out.clear();
            tick_player_skill_cast(
                &world_data,
                &store,
                &mut state,
                1,
                player_id,
                true,
                t,
                &mut out,
            );
            if state
                .npc_world
                .npc_effects
                .get(&hq_oid)
                .is_some_and(|effs| effs.iter().any(|e| e.id == 3075))
            {
                rival_sa_landed = true;
                break;
            }
        }
        assert!(
            rival_sa_landed,
            "rival clan targeted AoE with weapon 5639 must land on-cast SA 3075 on alive HQ"
        );
        assert!(
            state.npc_world.npcs[&hq_oid].combat.is_none(),
            "passive Siege HQ must not enter combat when debuffed by on-cast SA"
        );
    }
}
