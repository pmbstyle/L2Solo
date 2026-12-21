#![forbid(unsafe_code)]

//! Coarse-grained cold solo fight & flee execution engine (`BackgroundResolver.resolveFight`,
//! `coldFlee`, `coldPetStays`, `settleColdTails`), built directly atop
//! `l2-matchup-core::skill_selector::CompiledCombatSkillSet`, `l2-world-data::StaticWorldData`,
//! and `l2-cold-world-core::{hit_rules, mob_action}`.
//!
//! Runs entire solo fights in-process in Rust with zero per-turn FFI crossings and zero
//! heap churn, yielding cleanly back to JS only on rare special-case turns (summon cast,
//! pet heal, SwS/BD music, soul crystal, pet tank wait, or HoT self-heal) or mid-fight
//! timed-buff expirations.

use crate::hit_rules::{
    absorbed_hp, blow_lands, calc_death_link_power, calc_drain_heal, calc_fatal_power,
    calc_heal_amount, calc_skill_hit_time, dot_tick_damage, effect_land_chance, hit_succeeds,
    lethal_strike, magic_level_lands, magic_skill, melee, melee_inner, melee_reflection,
    physical_skill, physical_skill_crit_rate, CombatView,
};
use crate::mob_action::{
    cold_mob_action, reach_of, ColdMobActionInput, IMPAIRMENT_DISABLED, IMPAIRMENT_ROOTED,
    IMPAIRMENT_SILENCED,
};
use crate::npc_choice::TargetImpairments;
use crate::rng::{js_round, ColdRng};
use l2_matchup_core::skill_selector::{
    CompiledCombatSkillSet, CTX_F64_LEN, CTX_I32_LEN, DFLAG_REUSE_BLOCKED, MAX_COMBAT_SKILLS,
    MODE_PVE, OUT_F64_LEN, OUT_I32_LEN, STANCE_BALANCED, TFLAG_PRICE_ENABLED,
    TFLAG_SERVITOR_ACTIVE, TFLAG_TARGET_DEAD, TFLAG_TARGET_UNDEAD, TFLAG_WANT_CHARGE,
    TFLAG_WANT_READY,
};
use l2_world_data::{NpcCombatSkill, StaticWorldData, NUM_VULNS};
use std::sync::Arc;

pub const CHARGE_EXPIRY_MS: f64 = 600_000.0;
pub const POTION_HOT_TICKS: u32 = 7;
pub const POTION_HOT_TICK_MS: f64 = 2000.0;
pub const POTION_HOT_MS: f64 = 14_000.0;
pub const POTION_DESIRED_HP_RATIO: f64 = 0.65;
pub const POTION_QUICK_HP_RATIO: f64 = 0.12;
pub const PET_HEAL_BELOW: f64 = 0.70;
pub const PET_LEFT_ACTIONS: u32 = 400;
pub const EMERGENCY_RETREAT_DISTANCE: f64 = 850.0;

// Bot cold skill bitmask flags (`CompiledColdBotSkills`).
pub const BSK_FLAG_SPELL: u32 = 1 << 0;
pub const BSK_FLAG_BLOW: u32 = 1 << 1;
pub const BSK_FLAG_DRAIN: u32 = 1 << 2;
pub const BSK_FLAG_DEATH_LINK: u32 = 1 << 3;
pub const BSK_FLAG_FATAL: u32 = 1 << 4;
pub const BSK_FLAG_OVERHIT: u32 = 1 << 5;
pub const BSK_FLAG_HITS_AREA: u32 = 1 << 6;
pub const BSK_FLAG_ROLLS_MAGIC_LEVEL: u32 = 1 << 7;
pub const BSK_FLAG_LETHAL_SOURCE: u32 = 1 << 8;
pub const BSK_FLAG_LETHAL_CUSTOM: u32 = 1 << 9;
pub const BSK_FLAG_HARD_CONTROL: u32 = 1 << 10;
pub const BSK_FLAG_HAS_DOT: u32 = 1 << 11;
pub const BSK_FLAG_SELF_INSTANT_HEAL: u32 = 1 << 12;
pub const BSK_FLAG_SELF_HOT_HEAL: u32 = 1 << 13;
pub const BSK_FLAG_HEAL_PERCENT: u32 = 1 << 14;
pub const BSK_FLAG_HEAL_STATIC: u32 = 1 << 15;
pub const BSK_FLAG_HEAL_SHOT_BOOST: u32 = 1 << 16;
pub const BSK_FLAG_SHOT_SOUL: u32 = 1 << 17;
pub const BSK_FLAG_SHOT_SPIRIT: u32 = 1 << 18;

// Shot kind codes matching `ColdCombatProfile.shotSupply`.
pub const SHOT_NONE: u8 = 0;
pub const SHOT_SOUL: u8 = 1;
pub const SHOT_SPIRIT: u8 = 2;
pub const SHOT_BLESSED_SPIRIT: u8 = 3;

// Stop reasons returned by `run_solo_fight`.
pub const STOP_DONE: u8 = 0;
pub const STOP_YIELD_BOT_TURN: u8 = 1;
pub const STOP_YIELD_STAT_BOUNDARY: u8 = 2;
pub const STOP_YIELD_SHOT_REFILL: u8 = 3;

const POTION_SPECS: [(u32, f64, bool); 5] = [
    (1060, 112.0, true),  // Lesser Healing Potion
    (727, 336.0, true),   // Healing Potion
    (1061, 336.0, true),  // Healing Potion
    (1539, 700.0, true),  // Greater Healing Potion
    (1540, 435.0, false), // Quick Healing Potion
];

/// Precompiled per-skill cold combat metadata cached once per fighter profile alongside
/// `Arc<CompiledCombatSkillSet>` so zero `C4SkillRules` lookups occur per turn.
#[derive(Debug, Clone)]
pub struct ColdBotSkill {
    pub self_id: u32,
    pub level: u32,
    pub flags: u32,
    pub req_charges: u32,
    pub charge_on_use: u32,
    pub max_charges: u32,
    pub blow_cond: u32,
    pub vuln_idx: u8,
    pub resist_stat_code: u8,
    pub dot_count: u32,
    pub mp: f64,
    pub reuse_ms: f64,
    pub hit_time_ms: f64,
    pub power: f64,
    pub base_crit_rate: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub eff_level_depend: f64,
    pub base_land_rate: f64,
    pub lethal_magic_level: f64,
    pub lethal_kill_chance: f64,
    pub lethal_half_chance: f64,
    pub absorb_part: f64,
    pub absorb_abs: f64,
    pub duration_ms: f64,
    pub dot_interval_ms: f64,
    pub dot_damage: f64,
    pub heal_power: f64,
    pub heal_hp_limit: f64,
    pub heal_cast_ms: f64,
    pub effect_key: String,
    pub effect_trait: String,
}

/// Immutable compiled bot combat profile skill bundle shared across fights on a profile.
#[derive(Debug, Clone)]
pub struct CompiledColdBotSkills {
    pub selector: Arc<CompiledCombatSkillSet>,
    pub skills: Vec<ColdBotSkill>,
    pub self_heal_indices: Vec<usize>,
    pub effect_skill_indices: Vec<usize>,
}

impl CompiledColdBotSkills {
    pub fn new(
        selector: Arc<CompiledCombatSkillSet>,
        skills: Vec<ColdBotSkill>,
    ) -> Result<Self, &'static str> {
        if skills.len() != selector.len() {
            return Err("cold bot skill count must match CompiledCombatSkillSet length");
        }
        let mut self_heal_indices = Vec::new();
        let mut effect_skill_indices = Vec::new();
        for (i, sk) in skills.iter().enumerate() {
            if (sk.flags & (BSK_FLAG_SELF_INSTANT_HEAL | BSK_FLAG_SELF_HOT_HEAL)) != 0 {
                self_heal_indices.push(i);
            }
            if (sk.flags & (BSK_FLAG_HARD_CONTROL | BSK_FLAG_HAS_DOT)) != 0 {
                effect_skill_indices.push(i);
            }
        }
        Ok(Self {
            selector,
            skills,
            self_heal_indices,
            effect_skill_indices,
        })
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct ActiveDot {
    pub key: String,
    pub next: f64,
    pub left: u32,
    pub damage: f64,
    pub interval_ms: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct PotionHot {
    pub heal: f64,
    pub remaining: u32,
    pub interval_ms: f64,
    pub next_at: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct PartyHot {
    pub heal: f64,
    pub count: u32,
    pub interval_ms: f64,
    pub next_at: f64,
    pub expires_at: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct FightPace {
    pub at: f64,
    pub hp: f64,
    pub mob_hp: f64,
    pub healed: f64,
}

/// Static parameters for one solo fight slice (constant between stat boundaries).
#[derive(Debug, Clone)]
pub struct SoloFightConfig {
    pub timestamp: f64,
    pub fight_limit_ms: f64,
    pub stop_at_time: f64,
    pub max_actions: u32,

    pub bot_view: CombatView,
    pub bot_accur: f64,
    pub bot_evasion: f64,
    pub bot_level: f64,
    pub bot_str: f64,
    pub bot_max_hp: f64,
    pub bot_max_mp: f64,
    pub bot_atk_spd: f64,
    pub bot_cast_spd: f64,
    pub bot_normal_atk_ms: f64,
    pub bot_is_bow: bool,
    pub bot_uses_caster_weapon: bool,
    pub bot_wpn_vuln_idx: u8,
    pub bot_role_code: i32,
    pub bot_weapon_mask: i32,
    pub bot_reserve_ratio: f64,
    pub bot_def_reserve_ratio: f64,
    pub bot_sits_for_mana: bool,
    pub bot_is_servitor_purpose: bool,
    pub bot_seated_mp_per_ms: f64,
    pub bot_bow_mp: f64,
    pub bot_standing_mp_per_ms: f64,
    pub bot_p_atk_undead_mul: f64,
    pub bot_race_bonus_mul: f64,
    pub bot_blow_rate_mul: f64,
    pub bot_absorb_dam: f64,
    pub bot_reflect_dam: f64,
    pub bot_gain_hp_mul: f64,
    pub bot_defender_vulns: [f64; NUM_VULNS],

    pub potion_threshold: f64,
    pub potion_counts: [u32; 5],

    // Rare JS-yield gates (false on >90% of solo fights).
    pub has_summon_skills: bool,
    pub has_pet_heal_skills: bool,
    pub has_music_skills: bool,
    pub pet_tank_binds: bool,
    pub soul_crystal_eligible: bool,

    // Mob static descriptors.
    pub mob_npc_id: u32,
    pub mob_level: f64,
    pub mob_max_hp: f64,
    pub mob_pull: f64,
    pub mob_pack: f64,
    pub mob_is_bow: bool,
    pub mob_wpn_vuln_idx: u8,
    pub mob_ai_type: u8,
    pub mob_explicit_ai: u8,
    pub mob_atk_radius: f64,
    pub mob_run_spd: f64,
    pub mob_guarded: bool,
    pub mob_undead: bool,
    pub mob_is_raid: bool,
    pub mob_max_mp: f64,
    pub mob_rev_mp: f64,
    pub mob_base_p_def: f64,
    pub mob_base_m_def: f64,
    pub mob_vulns: [f64; NUM_VULNS],
    pub mob_has_skills: bool,

    /// Parallel to `CompiledColdBotSkills::effect_skill_indices`: `Profile.npcTraitResist(mob, effTrait)`.
    pub bot_skill_mob_resists: Vec<f64>,
    /// Parallel to mob's `NpcCombatSkill`s in `StaticWorldData`: `(statAdd(res), statMul(vuln))`.
    pub mob_skill_bot_resists: Vec<(f64, f64)>,
    /// Parallel to mob's `NpcCombatSkill`s for pet target (empty if no living summon).
    pub mob_skill_pet_resists: Vec<(f64, f64)>,

    // Optional living summon static stats.
    pub summon_view: CombatView,
    pub summon_accur: f64,
    pub summon_evasion: f64,
    pub summon_level: f64,
    pub summon_max_hp: f64,
    pub summon_atk_ms: f64,
    pub summon_expires_at: f64,
    pub summon_vulns: [f64; NUM_VULNS],
    pub summon_reflect_dam: f64,
}

/// Mutable state carried through a solo fight slice (and returned on done/yield).
#[derive(Debug, Clone)]
pub struct SoloFightState {
    pub time: f64,
    pub actions: u32,
    pub hp: f64,
    pub mp: f64,
    pub bot_ready_at: f64,

    pub mob_hp: f64,
    pub mob_ready_at: f64,
    pub mob_far: f64,
    pub mob_view: CombatView,
    pub mob_accur: f64,
    pub mob_evasion: f64,
    pub mob_atk_spd: f64,
    pub mob_cast_spd: f64,
    pub mob_reflect_dam: f64,
    pub mob_buffed: bool,

    pub mob_mp: f64,
    pub mob_mp_at: f64,
    pub mob_last_debuff_at: f64,
    pub mob_held_until: f64,
    pub mob_disabled_until: f64,
    pub mob_rooted_until: f64,
    pub mob_silenced_until: f64,
    pub pet_disabled_until: f64,
    pub pet_rooted_until: f64,
    pub pet_silenced_until: f64,
    pub pet_ready_at: f64,
    pub mob_cooldowns: Vec<(u32, f64)>,
    pub mob_buffs: Vec<String>,

    /// Indexed parallel to `CompiledColdBotSkills::skills` (`0.0` = ready).
    pub bot_cooldowns: Vec<f64>,
    pub charges: u32,
    pub charge_expires_at: f64,
    pub hate: f64,
    pub pet_hate: f64,

    pub shot_left: u32,
    pub shot_kind: u8,
    pub shot_actions: u32,
    pub shot_depleted: bool,

    pub has_unloaded_saved_summon: bool,
    pub summon_active: bool,
    pub summon_hp: f64,
    pub summon_ready_at: f64,
    pub summon_actions: u32,
    pub summon_deaths: u32,
    pub summon_dropped: bool,

    pub potions_used: u32,
    pub potion_until: f64,
    pub drunk_potion_id: u32,
    pub potion_hot: Option<PotionHot>,
    pub party_hots: Vec<PartyHot>,
    pub bot_dots: Vec<ActiveDot>,
    pub mob_dots: Vec<ActiveDot>,
    pub pace: Option<FightPace>,

    pub skill_uses: u32,
    pub heals: u32,
    pub area_pull_hits: u32,
    pub taken: f64,
    pub spell_taken: f64,
    pub pet_taken: f64,

    pub rule_lethal: u32,
    pub rule_reflect: u32,
    pub rule_drain: u32,
    pub rule_life_steal: u32,
    pub rule_effect_landed: u32,
    pub rule_bow_mp_wait: u32,
    pub mob_skill_counts: [u32; 7],
    pub mob_landed_counts: [u32; 7],
    pub mana_price_rejected: u32,

    pub killed_by_bot: bool,
    pub overhit_skill_idx: i32,
    pub overhit_target_hp_before: f64,
    pub overhit_final_damage: f64,
    pub overhit_at: f64,
    pub stop_reason: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MobHolder {
    None,
    Pet,
    Owner,
}

/// Convert raw damage into non-negative finite hate.
#[inline]
pub fn hate_from_damage(damage: f64) -> f64 {
    if damage.is_finite() && damage > 0.0 {
        damage
    } else {
        0.0
    }
}

/// Add non-negative finite damage hate to an existing hate value.
#[inline]
pub fn add_hate(hate: f64, damage: f64) -> f64 {
    hate + hate_from_damage(damage)
}

/// Select the earliest entry with the highest strictly positive finite hate.
#[inline]
pub fn select_most_hated<'a>(entries: &'a [(&'a str, f64)]) -> (Option<&'a str>, f64) {
    let mut best_id: Option<&'a str> = None;
    let mut best_hate = 0.0f64;
    for &(id, hate) in entries {
        if hate.is_finite() && hate > best_hate {
            best_id = Some(id);
            best_hate = hate;
        }
    }
    (best_id, best_hate)
}

/// C4 hate-table addition (`NpcHate.add`): a `0` aggro delta adds 1 engage point.
#[inline]
pub fn hate_add_with_engage(hate: f64, aggro: f64) -> f64 {
    let h = if hate.is_finite() { hate } else { 0.0 };
    let a = if aggro.is_finite() { aggro } else { 0.0 };
    if a == 0.0 {
        h + 1.0
    } else {
        h + a
    }
}

/// Mutation action for pure C4 hate-table transitions (`aggro.hate_table`).
#[derive(Clone, Debug, PartialEq)]
pub enum HateTableAction<'a> {
    Attack { target: &'a str, aggro: f64 },
    Engage { target: &'a str, skip_aggro: bool },
    Reduce { target: Option<&'a str>, amount: f64 },
    Remove { target: &'a str },
}

/// Applies one C4 hate-table transition and returns `(entries, selected, selected_hate)`.
pub fn apply_hate_table_action(
    initial: &[(String, f64)],
    action: HateTableAction<'_>,
) -> (Vec<(String, f64)>, Option<String>, f64) {
    let mut entries: Vec<(String, f64)> = initial.to_vec();
    match action {
        HateTableAction::Attack { target, aggro } => {
            if let Some(pos) = entries.iter().position(|(id, _)| id == target) {
                entries[pos].1 = hate_add_with_engage(entries[pos].1, aggro);
            } else {
                entries.push((target.to_string(), hate_add_with_engage(0.0, aggro)));
            }
        }
        HateTableAction::Engage { target, skip_aggro } => {
            if let Some(pos) = entries.iter().position(|(id, _)| id == target) {
                if !skip_aggro {
                    entries[pos].1 = hate_add_with_engage(entries[pos].1, 0.0);
                }
            } else {
                entries.push((target.to_string(), if skip_aggro { 0.0 } else { 1.0 }));
            }
        }
        HateTableAction::Reduce { target, amount } => {
            let dec = if amount.is_finite() && amount > 0.0 { amount } else { 0.0 };
            for (id, hate) in &mut entries {
                if target.is_none_or(|t| id == t) {
                    *hate = (*hate - dec).max(0.0);
                }
            }
        }
        HateTableAction::Remove { target } => {
            entries.retain(|(id, _)| id != target);
        }
    }
    let (sel_owned, sel_hate) = {
        let refs: Vec<(&str, f64)> = entries.iter().map(|(id, h)| (id.as_str(), *h)).collect();
        let (sel, sel_hate) = select_most_hated(&refs);
        (sel.map(str::to_string), sel_hate)
    };
    (entries, sel_owned, sel_hate)
}

/// Minimum C4 NPC combat skill reuse in milliseconds (`npc.ai.combat_skill_choice`).
#[inline]
pub const fn npc_skill_reuse_ms(reuse_ms: i64) -> i64 {
    if reuse_ms < 1000 {
        1000
    } else {
        reuse_ms
    }
}

#[inline]
fn mob_holder(state: &SoloFightState) -> MobHolder {
    if !state.summon_active || !(state.summon_hp > 0.0) {
        return MobHolder::Owner;
    }
    // Exact `NpcHate.mostHated([{ side: 'pet', hate: petHate }, { side: 'owner', hate }])`.
    match select_most_hated(&[("pet", state.pet_hate), ("owner", state.hate)]).0 {
        Some("pet") => MobHolder::Pet,
        Some("owner") => MobHolder::Owner,
        _ => MobHolder::None,
    }
}

#[inline]
fn vuln_mul(vulns: &[f64; NUM_VULNS], vuln_idx: u8) -> f64 {
    if vuln_idx >= 1 && (vuln_idx as usize) <= NUM_VULNS {
        vulns[(vuln_idx as usize) - 1]
    } else {
        1.0
    }
}

fn add_dot(dots: &mut Vec<ActiveDot>, key: &str, count: u32, interval_ms: f64, damage: f64, landed_at: f64) {
    if count == 0 || !(damage > 0.0) {
        return;
    }
    let iv = if interval_ms.is_finite() && interval_ms > 0.0 {
        interval_ms.max(1.0)
    } else {
        3000.0
    };
    dots.retain(|d| d.key != key);
    dots.push(ActiveDot {
        key: key.to_string(),
        next: landed_at + iv,
        left: count,
        damage,
        interval_ms: iv,
    });
}

pub fn tick_dots(dots: &mut Vec<ActiveDot>, time: f64, hp: f64) -> f64 {
    if dots.is_empty() {
        return 0.0;
    }
    let mut damage = 0.0_f64;
    let mut ended = false;
    for dot in dots.iter_mut() {
        while dot.left > 0 && dot.next <= time {
            damage += dot.damage;
            dot.left -= 1;
            dot.next += dot.interval_ms;
        }
        if dot.left == 0 {
            ended = true;
        }
    }
    if ended {
        dots.retain(|d| d.left > 0);
    }
    dot_tick_damage(hp, damage, false)
}

pub fn apply_potion_ticks(state: &mut SoloFightState, max_hp: f64, time: f64) {
    let Some(hot) = state.potion_hot.as_mut() else {
        return;
    };
    while hot.remaining > 0 && hot.next_at <= time {
        state.hp = max_hp.min(state.hp + hot.heal);
        hot.remaining -= 1;
        hot.next_at += hot.interval_ms;
    }
    if hot.remaining == 0 {
        state.potion_hot = None;
    }
}

pub fn apply_party_hot_ticks(state: &mut SoloFightState, max_hp: f64, at: f64) {
    if !(state.hp > 0.0) || state.party_hots.is_empty() {
        return;
    }
    for hot in &mut state.party_hots {
        if hot.count == 0 || !hot.next_at.is_finite() || !(hot.interval_ms > 0.0) {
            continue;
        }
        let end = at.min(hot.expires_at);
        let raw_ticks = ((end - hot.next_at) / hot.interval_ms).floor() + 1.0;
        if raw_ticks > 0.0 {
            let ticks = (raw_ticks as u32).min(hot.count);
            state.hp = max_hp.min(state.hp + (ticks as f64) * hot.heal);
            hot.count -= ticks;
            hot.next_at += (ticks as f64) * hot.interval_ms;
        }
    }
}

/// Exact `BackgroundResolver.settleColdTails(fighter)`.
pub fn settle_cold_tails(state: &mut SoloFightState, max_hp: f64) {
    while state.hp > 0.0 && !state.bot_dots.is_empty() {
        let mut next = f64::INFINITY;
        for dot in &state.bot_dots {
            if dot.left > 0 && dot.next < next {
                next = dot.next;
            }
        }
        if !next.is_finite() {
            break;
        }
        apply_potion_ticks(state, max_hp, next);
        let dmg = tick_dots(&mut state.bot_dots, next, state.hp);
        state.hp -= dmg;
        state.taken += dmg;
    }
    if state.hp > 0.0 {
        apply_potion_ticks(state, max_hp, f64::MAX);
    }
}

#[inline]
fn try_start_potion(cfg: &SoloFightConfig, state: &mut SoloFightState, at: f64) -> bool {
    if state.potions_used > 0 || state.potion_hot.is_some() || state.potion_until > at {
        return false;
    }
    let safe_max_hp = cfg.bot_max_hp.max(1.0);
    let safe_hp = state.hp.max(0.0);
    let hp_ratio = safe_hp / safe_max_hp;
    if hp_ratio > cfg.potion_threshold {
        return false;
    }
    // Check Quick Healing Potion (1540) first when <= 12% HP.
    if hp_ratio <= POTION_QUICK_HP_RATIO && cfg.potion_counts[4] > 0 {
        let (id, heal, _) = POTION_SPECS[4];
        state.hp = cfg.bot_max_hp.min(state.hp + heal);
        state.potions_used += 1;
        state.drunk_potion_id = id;
        state.bot_ready_at += 250.0;
        return true;
    }
    let required = (safe_max_hp * POTION_DESIRED_HP_RATIO - safe_hp).max(1.0);
    // POTION_SPECS[0..4] are sorted ascending by heal (112, 336, 336, 700).
    let mut picked: Option<(u32, f64)> = None;
    let mut largest: Option<(u32, f64)> = None;
    for i in 0..4 {
        if cfg.potion_counts[i] == 0 {
            continue;
        }
        let (id, heal, _) = POTION_SPECS[i];
        if picked.is_none() && heal >= required {
            picked = Some((id, heal));
        }
        largest = Some((id, heal));
    }
    let Some((id, heal)) = picked.or(largest) else {
        return false;
    };
    state.potion_hot = Some(PotionHot {
        heal: heal / (POTION_HOT_TICKS as f64),
        remaining: POTION_HOT_TICKS,
        interval_ms: POTION_HOT_TICK_MS,
        next_at: state.time + POTION_HOT_TICK_MS,
    });
    state.potion_until = at + POTION_HOT_MS;
    state.potions_used += 1;
    state.drunk_potion_id = id;
    state.bot_ready_at += 250.0;
    true
}

#[inline]
fn shot_for_skill(shot_left: u32, shot_kind: u8, sk: Option<&ColdBotSkill>) -> (bool, bool, bool) {
    if shot_left == 0 || shot_kind == SHOT_NONE {
        return (false, false, false);
    }
    match sk {
        None => {
            if shot_kind == SHOT_SOUL {
                (true, false, false)
            } else {
                (false, false, false)
            }
        }
        Some(s) => {
            if (s.flags & BSK_FLAG_SHOT_SPIRIT) != 0 {
                if shot_kind == SHOT_BLESSED_SPIRIT {
                    (false, true, true)
                } else if shot_kind == SHOT_SPIRIT {
                    (false, true, false)
                } else {
                    (false, false, false)
                }
            } else if (s.flags & BSK_FLAG_SHOT_SOUL) != 0 && shot_kind == SHOT_SOUL {
                (true, false, false)
            } else {
                (false, false, false)
            }
        }
    }
}

#[inline]
fn spend_shot(state: &mut SoloFightState) {
    if state.shot_left > 0 {
        state.shot_left -= 1;
        state.shot_actions += 1;
        if state.shot_left == 0 {
            state.shot_kind = SHOT_NONE;
            state.shot_depleted = true;
        }
    }
}

#[inline]
fn bot_action_delay_ms(cfg: &SoloFightConfig, sk: Option<&ColdBotSkill>, spiritshot: bool) -> f64 {
    let Some(s) = sk else {
        return cfg.bot_normal_atk_ms;
    };
    let spell = (s.flags & BSK_FLAG_SPELL) != 0;
    if spell {
        let base = if s.hit_time_ms.is_finite() && s.hit_time_ms != 0.0 {
            s.hit_time_ms
        } else {
            1000.0
        };
        calc_skill_hit_time(base, cfg.bot_cast_spd, true, spiritshot, false)
    } else {
        let base = if s.hit_time_ms.is_finite() && s.hit_time_ms != 0.0 {
            s.hit_time_ms
        } else {
            600.0
        };
        calc_skill_hit_time(base, cfg.bot_atk_spd, false, false, false)
    }
}

#[inline]
fn run_selector(
    cfg: &SoloFightConfig,
    bot_skills: &CompiledColdBotSkills,
    state: &mut SoloFightState,
    at: f64,
    want_charge: bool,
    dyn_flags: &mut [u8],
) -> Option<usize> {
    let n = bot_skills.len();
    if n == 0 {
        return None;
    }
    if want_charge && !bot_skills.selector.has_charge_prep() {
        return None;
    }
    for i in 0..n {
        let ready_at = state.bot_cooldowns.get(i).copied().unwrap_or(0.0);
        dyn_flags[i] = if !(ready_at <= at) {
            DFLAG_REUSE_BLOCKED
        } else {
            0
        };
    }

    let p_def = state.mob_view.p_def;
    let m_def = state.mob_view.m_def;
    let target_hp = state.mob_hp;
    let phys_def_ratio = if cfg.mob_base_p_def > 0.0 && p_def > 0.0 {
        cfg.mob_base_p_def / p_def
    } else {
        1.0
    };
    let mag_def_ratio = if cfg.mob_base_m_def > 0.0 && m_def > 0.0 {
        cfg.mob_base_m_def / m_def
    } else {
        1.0
    };
    let has_price = !cfg.mob_is_raid
        && cfg.bot_view.p_atk > 0.0
        && p_def > 0.0
        && m_def > 0.0
        && target_hp > 0.0;

    let mut turn_flags = if want_charge {
        TFLAG_WANT_CHARGE
    } else {
        TFLAG_WANT_READY
    };
    if target_hp <= 0.0 {
        turn_flags |= TFLAG_TARGET_DEAD;
    }
    if cfg.mob_undead {
        turn_flags |= TFLAG_TARGET_UNDEAD;
    }
    if cfg.bot_is_servitor_purpose && state.summon_active && state.summon_hp > 0.0 {
        turn_flags |= TFLAG_SERVITOR_ACTIVE;
    }
    if has_price {
        turn_flags |= TFLAG_PRICE_ENABLED;
    }

    let mut ctx_i32 = [0_i32; CTX_I32_LEN];
    ctx_i32[0] = cfg.bot_role_code;
    ctx_i32[1] = MODE_PVE;
    ctx_i32[2] = STANCE_BALANCED;
    ctx_i32[3] = cfg.bot_weapon_mask;
    ctx_i32[4] = cfg.bot_wpn_vuln_idx as i32;
    ctx_i32[5] = turn_flags;
    ctx_i32[6] = -1;
    ctx_i32[7] = 0;

    let mut ctx_f64 = [0.0_f64; CTX_F64_LEN];
    ctx_f64[0] = state.hp;
    ctx_f64[1] = cfg.bot_max_hp;
    ctx_f64[2] = state.mp;
    ctx_f64[3] = cfg.bot_max_mp;
    ctx_f64[4] = state.charges as f64;
    ctx_f64[5] = 0.0;
    ctx_f64[6] = cfg.bot_reserve_ratio;
    ctx_f64[7] = cfg.bot_def_reserve_ratio;
    ctx_f64[8] = phys_def_ratio;
    ctx_f64[9] = mag_def_ratio;

    if has_price {
        let basic_hit = js_round(70.0 * cfg.bot_view.p_atk / p_def).max(0.0);
        let attack_rate = if cfg.bot_uses_caster_weapon {
            0.0
        } else {
            target_hp.min(basic_hit) / cfg.bot_normal_atk_ms
        };
        let rest_ms_per_mp = if cfg.bot_sits_for_mana && cfg.bot_seated_mp_per_ms > 0.0 {
            let spent = (1.0 - (state.mp / cfg.bot_max_mp.max(1.0))).clamp(0.0, 1.0);
            spent / cfg.bot_seated_mp_per_ms
        } else {
            0.0
        };
        ctx_f64[10] = cfg.bot_view.p_atk;
        ctx_f64[11] = p_def;
        ctx_f64[12] = cfg.bot_view.m_atk;
        ctx_f64[13] = m_def;
        ctx_f64[14] = target_hp;
        ctx_f64[15] = attack_rate;
        ctx_f64[16] = cfg.bot_atk_spd;
        ctx_f64[17] = cfg.bot_cast_spd;
        ctx_f64[18] = 0.0;
        ctx_f64[19] = rest_ms_per_mp;
    } else {
        ctx_f64[16] = 300.0;
        ctx_f64[17] = 333.0;
    }

    let mut out_i32 = [0_i32; OUT_I32_LEN];
    let mut out_f64 = [0.0_f64; OUT_F64_LEN];
    let _ = bot_skills.selector.select_turn(
        &ctx_i32,
        &ctx_f64,
        &cfg.mob_vulns,
        &dyn_flags[..n],
        &[],
        &mut out_i32,
        &mut out_f64,
    );
    if out_i32[10] > 0 {
        state.mana_price_rejected += out_i32[10] as u32;
    }
    let idx = if want_charge { out_i32[5] } else { out_i32[0] };
    if idx >= 0 && (idx as usize) < n {
        Some(idx as usize)
    } else {
        None
    }
}

#[inline]
fn set_bot_cooldown(skills: &[ColdBotSkill], bot_cooldowns: &mut [f64], sk_idx: usize, until: f64) {
    let sid = skills[sk_idx].self_id;
    for (j, s) in skills.iter().enumerate() {
        if s.self_id == sid && j < bot_cooldowns.len() {
            bot_cooldowns[j] = until;
        }
    }
}

#[inline]
fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn execute_mob_strike<R: ColdRng>(
    cfg: &SoloFightConfig,
    mob_skills: &[NpcCombatSkill],
    state: &mut SoloFightState,
    time: f64,
    on_pet: bool,
    rng: &mut R,
) -> (f64, f64, f64, bool) {
    let (defender, def_evasion, def_max_hp, def_level, def_reflect, def_vulns, imp, target_has_vitals) =
        if on_pet {
            (
                cfg.summon_view,
                cfg.summon_evasion,
                cfg.summon_max_hp,
                cfg.summon_level,
                cfg.summon_reflect_dam,
                cfg.summon_vulns,
                TargetImpairments {
                    disabled: state.pet_disabled_until > time,
                    rooted: state.pet_rooted_until > time,
                    silenced: state.pet_silenced_until > time,
                },
                false,
            )
        } else {
            (
                cfg.bot_view,
                cfg.bot_evasion,
                cfg.bot_max_hp,
                cfg.bot_level,
                cfg.bot_reflect_dam,
                cfg.bot_defender_vulns,
                TargetImpairments {
                    disabled: state.mob_disabled_until > time,
                    rooted: state.mob_rooted_until > time,
                    silenced: state.mob_silenced_until > time,
                },
                true,
            )
        };

    let input = ColdMobActionInput {
        mob: state.mob_view,
        defender,
        mob_accur: state.mob_accur,
        defender_evasion: def_evasion,
        defender_max_hp: def_max_hp,
        defender_level: def_level,
        reflect_dam: def_reflect,
        mob_level: cfg.mob_level,
        mob_hp: state.mob_hp,
        mob_max_hp: cfg.mob_max_hp,
        mob_pack: cfg.mob_pack,
        mob_atk_spd: state.mob_atk_spd,
        mob_cast_spd: state.mob_cast_spd,
        mob_is_bow: cfg.mob_is_bow,
        mob_wpn_vuln_idx: cfg.mob_wpn_vuln_idx,
        mob_mp: state.mob_mp,
        mob_mp_at: state.mob_mp_at,
        mob_max_mp: cfg.mob_max_mp,
        mob_rev_mp: cfg.mob_rev_mp,
        mob_last_debuff_at: state.mob_last_debuff_at,
        mob_ai_type: cfg.mob_ai_type,
        time,
        impairments: imp,
        target_has_vitals,
        defender_vulns: def_vulns,
    };

    let resists = if on_pet {
        &cfg.mob_skill_pet_resists
    } else {
        &cfg.mob_skill_bot_resists
    };
    let active_skills: &[NpcCombatSkill] = if cfg.mob_has_skills { mob_skills } else { &[] };

    let out = cold_mob_action(
        &input,
        active_skills,
        |sid| {
            for &(id, until) in &state.mob_cooldowns {
                if id == sid {
                    return until;
                }
            }
            f64::NEG_INFINITY
        },
        |eff| state.mob_buffs.iter().any(|b| b == eff),
        |sk| {
            // Find exact skill index in `active_skills` by pointer offset to look up precomputed resist.
            let base = active_skills.as_ptr() as usize;
            let cur = (sk as *const NpcCombatSkill) as usize;
            let stride = std::mem::size_of::<NpcCombatSkill>();
            let idx = if stride > 0 && cur >= base {
                (cur - base) / stride
            } else {
                usize::MAX
            };
            let (r_add, v_mul) = resists.get(idx).copied().unwrap_or((0.0, 1.0));
            Some((r_add, v_mul, None))
        },
        rng,
    );

    state.mob_mp = out.new_mp;
    state.mob_mp_at = out.new_mp_at;
    state.mob_last_debuff_at = out.new_last_debuff_at;

    if let Some(kind) = out.skill_kind {
        let code = kind.as_code() as usize;
        if code < 7 {
            state.mob_skill_counts[code] += 1;
        }
        // Record skill reuse cooldown.
        if let Some(slot) = state
            .mob_cooldowns
            .iter_mut()
            .find(|(id, _)| *id == out.used_skill_id)
        {
            slot.1 = out.used_skill_reuse_until;
        } else {
            state
                .mob_cooldowns
                .push((out.used_skill_id, out.used_skill_reuse_until));
        }

        if out.buff_applied {
            if let Some(idx) = out.used_skill_idx {
                let sk = &active_skills[idx];
                if !state.mob_buffs.iter().any(|b| b == &sk.effect_name) {
                    state.mob_buffs.push(sk.effect_name.clone());
                }
                let m = sk.buff_muls;
                if m[0] != 1.0 { state.mob_view.p_atk *= m[0]; }
                if m[1] != 1.0 { state.mob_view.p_def *= m[1]; }
                if m[2] != 1.0 { state.mob_view.m_atk *= m[2]; }
                if m[3] != 1.0 { state.mob_view.m_def *= m[3]; }
                if m[4] != 1.0 { state.mob_atk_spd *= m[4]; }
                if m[5] != 1.0 { state.mob_cast_spd *= m[5]; }
                if m[6] != 1.0 { state.mob_view.m_crit_rate *= m[6]; }
                let a = sk.buff_adds;
                if a[0] != 0.0 { state.mob_evasion = finite_or_zero(state.mob_evasion) + a[0]; }
                if a[1] != 0.0 { state.mob_accur = finite_or_zero(state.mob_accur) + a[1]; }
                if a[2] != 0.0 { state.mob_reflect_dam = finite_or_zero(state.mob_reflect_dam) + a[2]; }
                state.mob_buffed = true;
            }
        } else if out.effect_landed {
            if code < 7 {
                state.mob_landed_counts[code] += 1;
            }
            if on_pet {
                match out.impairment_kind {
                    IMPAIRMENT_DISABLED => {
                        state.pet_disabled_until = out.impairment_until;
                        state.pet_ready_at = state.pet_ready_at.max(out.impairment_until);
                    }
                    IMPAIRMENT_ROOTED => state.pet_rooted_until = out.impairment_until,
                    IMPAIRMENT_SILENCED => state.pet_silenced_until = out.impairment_until,
                    _ => {}
                }
            } else {
                match out.impairment_kind {
                    IMPAIRMENT_DISABLED => {
                        state.mob_disabled_until = out.impairment_until;
                        state.bot_ready_at = state.bot_ready_at.max(out.impairment_until);
                    }
                    IMPAIRMENT_ROOTED => state.mob_rooted_until = out.impairment_until,
                    IMPAIRMENT_SILENCED => state.mob_silenced_until = out.impairment_until,
                    _ => {}
                }
                if out.dot_applied {
                    add_dot(
                        &mut state.bot_dots,
                        &out.dot_effect_name,
                        out.dot_count,
                        out.dot_interval_ms,
                        out.dot_damage,
                        out.dot_landed_at,
                    );
                }
            }
        }
    }

    (out.damage, out.reflected, out.delay_ms, out.spell)
}

#[inline]
fn roll_summon_damage<R: ColdRng>(cfg: &SoloFightConfig, state: &SoloFightState, rng: &mut R) -> f64 {
    if !hit_succeeds(cfg.summon_accur, state.mob_evasion, rng) {
        return 0.0;
    }
    melee_inner(&cfg.summon_view, &state.mob_view, false, true, false, 1.0, 0.0, false, rng).damage
}

/// Execute the solo fight loop (`BackgroundResolver.resolveFight`) in-process in Rust.
pub fn run_solo_fight<R: ColdRng>(
    world: &StaticWorldData,
    bot_skills: &CompiledColdBotSkills,
    cfg: &SoloFightConfig,
    state: &mut SoloFightState,
    rng: &mut R,
) {
    let skills_arc: Option<Arc<[NpcCombatSkill]>> = if cfg.mob_has_skills && cfg.mob_npc_id > 0 {
        world
            .read_npc_cold()
            .get(&cfg.mob_npc_id)
            .map(|r| Arc::clone(&r.combat_skills))
    } else {
        None
    };
    let mob_skills: &[NpcCombatSkill] = skills_arc.as_deref().unwrap_or(&[]);
    let mut dyn_flags = [0_u8; MAX_COMBAT_SKILLS];

    state.stop_reason = STOP_DONE;

    while state.hp > 0.0
        && state.mob_hp > 0.0
        && state.time < cfg.fight_limit_ms
        && state.actions < cfg.max_actions
    {
        if rng.aborted() {
            return;
        }
        let summon_ready = if state.summon_active {
            state.summon_ready_at
        } else {
            f64::INFINITY
        };
        let summon_acts = summon_ready <= state.bot_ready_at && summon_ready <= state.mob_ready_at;
        let bot_acts = !summon_acts && state.bot_ready_at <= state.mob_ready_at;
        let next_time = if summon_acts {
            summon_ready
        } else if bot_acts {
            state.bot_ready_at
        } else {
            state.mob_ready_at
        };

        if next_time >= cfg.fight_limit_ms {
            state.time = cfg.fight_limit_ms;
            break;
        }
        if state.shot_depleted && bot_acts {
            state.shot_depleted = false;
            state.stop_reason = STOP_YIELD_SHOT_REFILL;
            return;
        }
        // Pause cleanly before running a turn past a mid-fight timed buff expiry.
        if cfg.stop_at_time.is_finite()
            && cfg.stop_at_time > state.time
            && next_time >= cfg.stop_at_time
        {
            state.time = next_time;
            state.stop_reason = STOP_YIELD_STAT_BOUNDARY;
            return;
        }

        state.time = next_time;
        let at = cfg.timestamp + state.time;

        apply_potion_ticks(state, cfg.bot_max_hp, state.time);
        apply_party_hot_ticks(state, cfg.bot_max_hp, at);
        let dot_taken = tick_dots(&mut state.bot_dots, state.time, state.hp);
        state.hp -= dot_taken;
        state.taken += dot_taken;
        let dot_dealt = tick_dots(&mut state.mob_dots, state.time, state.mob_hp);
        state.mob_hp -= dot_dealt;
        state.hate = add_hate(state.hate, dot_dealt);
        state.actions += 1;

        if summon_acts {
            if cfg.summon_expires_at <= at {
                state.summon_active = false;
                state.summon_ready_at = f64::INFINITY;
                state.pet_hate = 0.0;
                state.summon_dropped = true;
                continue;
            }
            let pet_hit = roll_summon_damage(cfg, state, rng);
            state.mob_hp -= pet_hit;
            state.pet_hate = add_hate(state.pet_hate, pet_hit);
            state.summon_actions += 1;
            state.summon_ready_at = state.time + cfg.summon_atk_ms;
            if state.mob_hp <= 0.0 {
                break;
            }
            continue;
        }

        if bot_acts {
            // Check rare JS-only gates BEFORE touching any bot-turn state so JS `coldBotTurn`
            // runs with exact parity whenever one of these conditions applies.
            let need_summon_js = state.has_unloaded_saved_summon
                || (cfg.has_summon_skills && (!state.summon_active || cfg.summon_expires_at <= at))
                || (state.summon_active && cfg.summon_expires_at <= at);
            let need_pet_heal_js = cfg.has_pet_heal_skills
                && state.summon_active
                && state.summon_hp > 0.0
                && cfg.summon_max_hp > 0.0
                && (state.summon_hp / cfg.summon_max_hp) < PET_HEAL_BELOW;
            let need_crystal_js = cfg.soul_crystal_eligible
                && state.mob_hp > 0.0
                && state.mob_hp <= cfg.mob_max_hp / 2.0;
            let need_pet_wait_js = cfg.pet_tank_binds && state.summon_active && state.summon_hp > 0.0;

            if need_summon_js
                || need_pet_heal_js
                || cfg.has_music_skills
                || need_crystal_js
                || need_pet_wait_js
            {
                state.stop_reason = STOP_YIELD_BOT_TURN;
                return;
            }

            // 1. Charge expiry (`expireCharges`).
            if state.charge_expires_at > 0.0 && state.charge_expires_at <= at {
                state.charges = 0;
                state.charge_expires_at = 0.0;
            }

            // 2. Healing potion (`startColdPotion`).
            if try_start_potion(cfg, state, at) {
                continue;
            }

            // 3. Solo self-heal (`SoloSelfHeal.inFight`).
            if let Some(pace) = state.pace {
                if !bot_skills.self_heal_indices.is_empty() && state.mob_hp > 0.0 {
                    let ms = state.time - pace.at;
                    if ms > 0.0 {
                        let dealt_per_ms = (pace.mob_hp - state.mob_hp).max(0.0) / ms;
                        let taken_per_ms = (pace.hp + pace.healed - state.hp).max(0.0) / ms;
                        if taken_per_ms > 0.0 {
                            let until_dead = if dealt_per_ms > 0.0 {
                                state.mob_hp / dealt_per_ms
                            } else {
                                f64::INFINITY
                            };
                            if taken_per_ms * until_dead >= state.hp {
                                let missing = (cfg.bot_max_hp - state.hp).max(0.0);
                                let hp_pct = state.hp / cfg.bot_max_hp.max(1.0) * 100.0;
                                let mut best_idx: Option<usize> = None;
                                let mut best_gain = 0.0_f64;
                                for &idx in &bot_skills.self_heal_indices {
                                    let sk = &bot_skills.skills[idx];
                                    if !sk.heal_hp_limit.is_nan() && hp_pct > sk.heal_hp_limit {
                                        continue;
                                    }
                                    if sk.mp > state.mp {
                                        continue;
                                    }
                                    let cd = state.bot_cooldowns.get(idx).copied().unwrap_or(0.0);
                                    if !(cd <= at) {
                                        continue;
                                    }
                                    let unboosted = if (sk.flags & BSK_FLAG_HEAL_PERCENT) != 0 {
                                        cfg.bot_max_hp * sk.heal_power / 100.0
                                    } else {
                                        let mult = if (sk.flags & BSK_FLAG_HEAL_STATIC) != 0 {
                                            1.0
                                        } else {
                                            cfg.bot_gain_hp_mul
                                        };
                                        calc_heal_amount(sk.heal_power, false, false) * mult
                                    };
                                    let gain = missing.min(unboosted) - taken_per_ms * sk.heal_cast_ms;
                                    if gain > best_gain {
                                        best_gain = gain;
                                        best_idx = Some(idx);
                                    }
                                }
                                if let Some(h_idx) = best_idx {
                                    let sk = &bot_skills.skills[h_idx];
                                    if (sk.flags & BSK_FLAG_SELF_HOT_HEAL) != 0 {
                                        state.stop_reason = STOP_YIELD_BOT_TURN;
                                        return;
                                    }
                                    let (has_ss, has_sps, has_bsps) =
                                        shot_for_skill(state.shot_left, state.shot_kind, Some(sk));
                                    let _ = has_ss;
                                    let boost_sps = has_sps && (sk.flags & BSK_FLAG_HEAL_SHOT_BOOST) != 0;
                                    let boost_bsps = has_bsps && (sk.flags & BSK_FLAG_HEAL_SHOT_BOOST) != 0;
                                    let amount = if (sk.flags & BSK_FLAG_HEAL_PERCENT) != 0 {
                                        cfg.bot_max_hp * sk.heal_power / 100.0
                                    } else {
                                        let mult = if (sk.flags & BSK_FLAG_HEAL_STATIC) != 0 {
                                            1.0
                                        } else {
                                            cfg.bot_gain_hp_mul
                                        };
                                        calc_heal_amount(sk.heal_power, boost_sps, boost_bsps) * mult
                                    };
                                    let before = state.hp;
                                    state.hp = cfg.bot_max_hp.min(before + amount.max(0.0));
                                    if let Some(p) = state.pace.as_mut() {
                                        p.healed += (state.hp - before).max(0.0);
                                    }
                                    state.mp = (state.mp - sk.mp).max(0.0);
                                    set_bot_cooldown(&bot_skills.skills, &mut state.bot_cooldowns, h_idx, at + sk.reuse_ms.max(0.0));
                                    state.skill_uses += 1;
                                    state.heals += 1;
                                    state.bot_ready_at += bot_action_delay_ms(cfg, Some(sk), has_sps);
                                    if has_ss || has_sps {
                                        spend_shot(state);
                                    }
                                    continue;
                                }
                            }
                        }
                    }
                }
            } else {
                state.pace = Some(FightPace {
                    at: state.time,
                    hp: state.hp,
                    mob_hp: state.mob_hp,
                    healed: 0.0,
                });
            }

            // 4. Charge preparation skill (`chooseChargeSkill`).
            if let Some(c_idx) = run_selector(cfg, bot_skills, state, at, true, &mut dyn_flags) {
                let sk = &bot_skills.skills[c_idx];
                let (has_ss, has_sps, _) = shot_for_skill(state.shot_left, state.shot_kind, Some(sk));
                let prev = state.charges;
                let max_c = sk.max_charges.max(1);
                state.charges = max_c.min(prev.saturating_add(1));
                if prev == 0 && state.charges > 0 {
                    state.charge_expires_at = at + CHARGE_EXPIRY_MS;
                }
                state.mp = (state.mp - sk.mp).max(0.0);
                set_bot_cooldown(&bot_skills.skills, &mut state.bot_cooldowns, c_idx, at + sk.reuse_ms.max(0.0));
                state.skill_uses += 1;
                state.bot_ready_at += bot_action_delay_ms(cfg, Some(sk), has_sps);
                if has_ss || has_sps {
                    spend_shot(state);
                }
                continue;
            }

            // 5. Offensive skill selection (`chooseSkill`).
            let selected_idx = run_selector(cfg, bot_skills, state, at, false, &mut dyn_flags);
            let selected_sk = selected_idx.map(|i| &bot_skills.skills[i]);

            // 6. Bow MP wait (`bowMp > fighter.vitals.mp`).
            let bow_mp = if selected_sk.is_some() { 0.0 } else { cfg.bot_bow_mp };
            if bow_mp > state.mp {
                if cfg.bot_standing_mp_per_ms > 0.0 {
                    state.bot_ready_at += ((bow_mp - state.mp) / cfg.bot_standing_mp_per_ms).ceil();
                    state.mp = bow_mp;
                } else {
                    state.bot_ready_at += cfg.bot_normal_atk_ms;
                }
                state.rule_bow_mp_wait += 1;
                continue;
            }

            // 7. Attack damage (`attackDamage`).
            let (has_ss, has_sps, has_bsps) =
                shot_for_skill(state.shot_left, state.shot_kind, selected_sk);
            let mut damage = 0.0_f64;
            if let Some(sk) = selected_sk {
                let is_spell = (sk.flags & BSK_FLAG_SPELL) != 0;
                let eff_power = if (sk.flags & BSK_FLAG_DEATH_LINK) != 0 {
                    calc_death_link_power(sk.power, state.hp, cfg.bot_max_hp)
                } else if (sk.flags & BSK_FLAG_FATAL) != 0 {
                    calc_fatal_power(sk.power, state.hp, cfg.bot_max_hp)
                } else {
                    sk.power
                };
                if is_spell {
                    let lands = (sk.flags & BSK_FLAG_ROLLS_MAGIC_LEVEL) == 0
                        || magic_level_lands(
                            cfg.bot_level,
                            cfg.mob_level,
                            sk.magic_level,
                            sk.level_depend,
                            rng,
                        );
                    if lands {
                        let modifier = vuln_mul(&cfg.mob_vulns, sk.vuln_idx);
                        damage = magic_skill(
                            &cfg.bot_view,
                            &state.mob_view,
                            eff_power.max(1.0),
                            has_sps,
                            has_bsps,
                            modifier,
                            rng,
                        )
                        .damage;
                    }
                } else {
                    let is_blow = (sk.flags & BSK_FLAG_BLOW) != 0;
                    let blow_ok = !is_blow
                        || blow_lands(
                            sk.blow_cond,
                            cfg.bot_view.dex,
                            cfg.bot_blow_rate_mul,
                            false,
                            true,
                            rng,
                        );
                    if blow_ok {
                        let mut modifier = vuln_mul(&cfg.mob_vulns, sk.vuln_idx);
                        if cfg.mob_undead {
                            modifier *= cfg.bot_p_atk_undead_mul;
                        }
                        modifier *= cfg.bot_race_bonus_mul;
                        let crit_rate = physical_skill_crit_rate(sk.base_crit_rate, cfg.bot_str);
                        damage = physical_skill(
                            &cfg.bot_view,
                            &state.mob_view,
                            eff_power,
                            is_blow,
                            has_ss,
                            true,
                            cfg.bot_is_bow,
                            crit_rate,
                            modifier,
                            rng,
                        )
                        .damage;
                    }
                }
                if sk.req_charges > 0 {
                    damage *= 0.8 + (0.201 * (state.charges as f64));
                }
            } else if hit_succeeds(cfg.bot_accur, state.mob_evasion, rng) {
                let mut modifier = vuln_mul(&cfg.mob_vulns, cfg.bot_wpn_vuln_idx);
                if cfg.mob_undead {
                    modifier *= cfg.bot_p_atk_undead_mul;
                }
                modifier *= cfg.bot_race_bonus_mul;
                damage = melee(
                    &cfg.bot_view,
                    &state.mob_view,
                    has_ss,
                    true,
                    cfg.bot_is_bow,
                    modifier,
                    0.0,
                    rng,
                )
                .damage;
            }

            // 8. Area struck count + post-hit rules (`afterBotHit`).
            let pull = cfg.mob_pull.max(1.0);
            let struck: u32 = match selected_sk {
                Some(sk) if pull > 1.0 && (sk.flags & BSK_FLAG_HITS_AREA) != 0 => pull as u32,
                _ => 1,
            };
            if damage > 0.0 {
                let one_max_hp = cfg.mob_max_hp / pull;
                let one_hp = state.mob_hp
                    - ((state.mob_hp / one_max_hp).ceil() - 1.0).max(0.0) * one_max_hp;
                if let Some(sk) = selected_sk {
                    if (sk.flags & (BSK_FLAG_LETHAL_SOURCE | BSK_FLAG_LETHAL_CUSTOM)) != 0 {
                        if let Some(rem_hp) = lethal_strike(
                            (sk.flags & BSK_FLAG_LETHAL_SOURCE) != 0,
                            sk.lethal_magic_level,
                            sk.lethal_kill_chance,
                            sk.lethal_half_chance,
                            cfg.bot_level,
                            cfg.mob_level,
                            one_hp,
                            one_max_hp,
                            cfg.mob_guarded,
                            rng,
                        ) {
                            damage = damage.max(one_hp - rem_hp);
                            state.rule_lethal += 1;
                        }
                    }
                    if (sk.flags & BSK_FLAG_DRAIN) != 0 {
                        let heal = (struck as f64)
                            * calc_drain_heal(damage, one_hp, sk.absorb_part, sk.absorb_abs);
                        state.hp = cfg.bot_max_hp.min(state.hp + heal);
                        state.rule_drain += 1;
                    }
                    // `landOnMob` for debuff/control/DoT attack skills.
                    let hold = (sk.flags & BSK_FLAG_HARD_CONTROL) != 0
                        && sk.duration_ms > 0.0
                        && (struck as f64) >= pull;
                    let has_dot = (sk.flags & BSK_FLAG_HAS_DOT) != 0
                        && sk.dot_count > 0
                        && sk.dot_damage > 0.0;
                    if hold || has_dot {
                        let sk_idx = selected_idx.unwrap();
                        let res_pos = bot_skills
                            .effect_skill_indices
                            .iter()
                            .position(|&i| i == sk_idx);
                        let resist_mod = res_pos
                            .and_then(|p| cfg.bot_skill_mob_resists.get(p).copied())
                            .unwrap_or(1.0);
                        let chance = effect_land_chance(
                            sk.base_land_rate,
                            (sk.flags & BSK_FLAG_SPELL) != 0,
                            cfg.bot_view.m_atk,
                            state.mob_view.m_def,
                            has_ss,
                            has_sps,
                            has_bsps,
                            cfg.bot_level,
                            cfg.mob_level,
                            sk.magic_level,
                            sk.eff_level_depend,
                            resist_mod,
                            sk.resist_stat_code,
                            None,
                        );
                        if chance >= rng.next_f64() * 100.0 {
                            if hold {
                                state.mob_held_until =
                                    state.mob_held_until.max(state.time + sk.duration_ms);
                            }
                            if has_dot {
                                add_dot(
                                    &mut state.mob_dots,
                                    &sk.effect_key,
                                    sk.dot_count,
                                    sk.dot_interval_ms,
                                    sk.dot_damage,
                                    state.time,
                                );
                            }
                            state.rule_effect_landed += 1;
                        }
                    }
                } else {
                    if state.mob_reflect_dam > 0.0 {
                        let hit = melee_reflection(
                            damage,
                            state.mob_reflect_dam,
                            one_max_hp,
                            cfg.bot_is_bow,
                        );
                        damage = hit.damage;
                        if hit.reflected > 0.0 {
                            state.hp = (state.hp - (struck as f64) * hit.reflected).max(0.0);
                            state.rule_reflect += 1;
                        }
                    }
                    if state.hp > 0.0 && !cfg.bot_is_bow && cfg.bot_absorb_dam > 0.0 {
                        let hp_damage = damage.min(one_hp);
                        let stolen =
                            absorbed_hp(cfg.bot_absorb_dam, hp_damage, state.hp, cfg.bot_max_hp);
                        state.hp += stolen;
                        if stolen > 0.0 {
                            state.rule_life_steal += 1;
                        }
                    }
                }
            }

            // 9. Spend shot, MP, charges, cooldown, advance clock.
            if (has_ss || has_sps) && (selected_sk.is_some() || damage > 0.0) {
                spend_shot(state);
            }
            state.mp -= bow_mp;
            if let (Some(sk_idx), Some(sk)) = (selected_idx, selected_sk) {
                if sk.req_charges > 0 {
                    state.charges = state.charges.saturating_sub(sk.req_charges);
                    if state.charges == 0 {
                        state.charge_expires_at = 0.0;
                    }
                }
                if sk.charge_on_use > 0 {
                    let prev = state.charges;
                    let max_c = sk.max_charges.max(1);
                    state.charges = max_c.min(prev.saturating_add(sk.charge_on_use));
                    if prev == 0 && state.charges > 0 {
                        state.charge_expires_at = at + CHARGE_EXPIRY_MS;
                    }
                }
                state.mp = (state.mp - sk.mp).max(0.0);
                set_bot_cooldown(&bot_skills.skills, &mut state.bot_cooldowns, sk_idx, at + sk.reuse_ms.max(0.0));
                state.skill_uses += 1;
            }
            state.bot_ready_at += bot_action_delay_ms(cfg, selected_sk, has_sps);
            state.mob_ready_at = state.mob_ready_at.max(state.mob_held_until);
            state.hate = add_hate(state.hate, damage);

            let target_hp_before = state.mob_hp;
            if struck > 1 {
                state.area_pull_hits += 1;
            }
            state.mob_hp -= damage.max(0.0) * (struck as f64);
            if target_hp_before - damage.max(0.0) <= 0.0 {
                state.killed_by_bot = true;
            }
            if state.mob_hp <= 0.0 {
                if let (Some(sk_idx), Some(sk)) = (selected_idx, selected_sk) {
                    if (sk.flags & BSK_FLAG_OVERHIT) != 0 {
                        state.overhit_skill_idx = sk_idx as i32;
                        state.overhit_target_hp_before = target_hp_before;
                        state.overhit_final_damage = damage;
                        state.overhit_at = at;
                    }
                }
                break;
            }
            continue;
        }

        // Mob turn.
        let holder = mob_holder(state);
        if holder == MobHolder::None {
            state.actions -= 1;
            let next_side = state.bot_ready_at.min(state.summon_ready_at);
            state.mob_ready_at = (state.time + 1.0).max(next_side);
            continue;
        }
        if holder == MobHolder::Owner && state.mob_far > 0.0 {
            state.actions -= 1;
            state.mob_ready_at = state.time + state.mob_far;
            state.mob_far = 0.0;
            continue;
        }
        let on_pet = holder == MobHolder::Pet;
        let (dmg, reflected, delay_ms, is_spell) =
            execute_mob_strike(cfg, mob_skills, state, state.time, on_pet, rng);
        state.mob_hp = (state.mob_hp - reflected).max(0.0);
        if on_pet {
            if state.pet_ready_at > state.summon_ready_at {
                state.summon_ready_at = state.pet_ready_at;
            }
            let d = dmg.max(0.0);
            state.summon_hp = (state.summon_hp - d).max(0.0);
            state.pet_taken += d;
            if state.summon_hp <= 0.0 {
                state.summon_active = false;
                state.summon_ready_at = f64::INFINITY;
                state.pet_hate = 0.0;
                state.summon_deaths += 1;
                state.summon_dropped = true;
            }
        } else {
            let d = dmg.max(0.0);
            state.hp -= d;
            state.taken += d;
            if is_spell {
                state.spell_taken += d;
            }
        }
        state.mob_ready_at += delay_ms;
    }

    // Settle tails on terminal completion (exact parity with `resolveFight` lines 1976-1977).
    if !rng.aborted() {
        if state.mob_hp <= 0.0 {
            settle_cold_tails(state, cfg.bot_max_hp);
        } else if state.hp > 0.0 {
            apply_potion_ticks(state, cfg.bot_max_hp, f64::MAX);
        }
    }
}

/// Execute `BackgroundResolver.coldFlee` + `coldPetStays` + post-flee `settleColdTails`
/// directly in Rust with zero per-hit NAPI crossings.
pub fn run_cold_flee<R: ColdRng>(
    world: &StaticWorldData,
    cfg: &SoloFightConfig,
    state: &mut SoloFightState,
    bot_run_spd: f64,
    chase_ms: f64,
    rng: &mut R,
) -> f64 {
    let skills_arc: Option<Arc<[NpcCombatSkill]>> = if cfg.mob_has_skills && cfg.mob_npc_id > 0 {
        world
            .read_npc_cold()
            .get(&cfg.mob_npc_id)
            .map(|r| Arc::clone(&r.combat_skills))
    } else {
        None
    };
    let mob_skills: &[NpcCombatSkill] = skills_arc.as_deref().unwrap_or(&[]);

    let leaves_at = |st: &SoloFightState| -> f64 {
        let root_until = if st.mob_rooted_until.is_finite() {
            st.mob_rooted_until
        } else {
            0.0
        };
        st.time.max(st.bot_ready_at).max(root_until)
    };

    let run_ms;
    if mob_holder(state) == MobHolder::Pet {
        // Exact `coldPetStays(fighter, mob, mobFight, flight, ...)`.
        let mut mob_at = state.time.max(state.mob_ready_at);
        for _ in 0..PET_LEFT_ACTIONS {
            if !state.summon_active || !(state.mob_hp > 0.0) || rng.aborted() {
                break;
            }
            let pet_at = state.time.max(state.summon_ready_at);
            let at = pet_at.min(mob_at);
            if cfg.summon_expires_at <= cfg.timestamp + at {
                state.summon_active = false;
                state.summon_ready_at = f64::INFINITY;
                state.pet_hate = 0.0;
                state.summon_dropped = true;
                break;
            }
            if pet_at <= mob_at {
                let hit = roll_summon_damage(cfg, state, rng);
                state.mob_hp -= hit;
                state.summon_actions += 1;
                state.summon_ready_at = at + cfg.summon_atk_ms;
            } else {
                let (dmg, reflected, delay_ms, _) =
                    execute_mob_strike(cfg, mob_skills, state, at, true, rng);
                if state.pet_ready_at > state.summon_ready_at {
                    state.summon_ready_at = state.pet_ready_at;
                }
                let d = dmg.max(0.0);
                state.summon_hp = (state.summon_hp - d).max(0.0);
                state.pet_taken += d;
                state.mob_hp = (state.mob_hp - reflected).max(0.0);
                if state.summon_hp <= 0.0 {
                    state.summon_active = false;
                    state.summon_ready_at = f64::INFINITY;
                    state.pet_hate = 0.0;
                    state.summon_deaths += 1;
                    state.summon_dropped = true;
                }
                mob_at += delay_ms;
            }
        }
        if state.summon_active && state.mob_hp > 0.0 {
            state.summon_active = false;
            state.summon_ready_at = f64::INFINITY;
            state.pet_hate = 0.0;
            state.summon_deaths += 1;
            state.summon_dropped = true;
        }
        let safe_bot_spd = if bot_run_spd.is_finite() && bot_run_spd > 0.0 {
            bot_run_spd
        } else {
            1.0
        };
        run_ms = leaves_at(state) - state.time
            + EMERGENCY_RETREAT_DISTANCE / safe_bot_spd * 1000.0
            + if state.mob_hp > 0.0 && state.hate > 0.0 {
                chase_ms
            } else {
                0.0
            };
    } else {
        let reach = reach_of(
            cfg.mob_atk_radius,
            cfg.mob_explicit_ai,
            if cfg.mob_has_skills { mob_skills } else { &[] },
        );
        let speed_gap = bot_run_spd - cfg.mob_run_spd;
        let raw_exposed = if speed_gap.is_finite() && speed_gap > 0.0 {
            reach / speed_gap * 1000.0
        } else {
            0.0
        };
        let exposed_ms = if raw_exposed.is_finite() { raw_exposed } else { 0.0 };
        let mut at = state.mob_ready_at;
        let mut chase_hits = 0_u32;
        while state.hp > 0.0
            && state.mob_hp > 0.0
            && at <= leaves_at(state) + exposed_ms
            && !(state.mob_far > 0.0)
            && mob_holder(state) == MobHolder::Owner
            && !rng.aborted()
            && chase_hits < 10_000
        {
            let (dmg, reflected, delay_ms, is_spell) =
                execute_mob_strike(cfg, mob_skills, state, at, false, rng);
            let d = dmg.max(0.0);
            state.hp -= d;
            state.mob_hp = (state.mob_hp - reflected).max(0.0);
            state.taken += d;
            if is_spell {
                state.spell_taken += d;
            }
            at += delay_ms;
            chase_hits += 1;
        }
        run_ms = leaves_at(state) - state.time + chase_ms;
    }

    if !rng.aborted() && state.hp > 0.0 {
        settle_cold_tails(state, cfg.bot_max_hp);
    }
    run_ms
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::SliceRng;
    use l2_world_data::{ExperienceTable, StaticWorldData, CHOICE_AI_FIGHTER, CHOICE_AI_NONE};
    use std::collections::HashMap;

    fn sample_combat_view(p_atk: f64, p_def: f64) -> CombatView {
        CombatView {
            p_atk,
            p_atk_rnd: 0.0,
            m_atk: 100.0,
            p_def,
            m_def: 100.0,
            crit_rate: 0.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            m_crit_rate: 0.0,
            dex: 30.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
        }
    }

    #[test]
    fn solo_fight_loop_runs_melee_kill_with_potion_and_tails() {
        let world = StaticWorldData::new(1, HashMap::new(), vec![], ExperienceTable::default());
        let sel = Arc::new(CompiledCombatSkillSet::compile(&[], &[], 0).unwrap());
        let bot_skills = CompiledColdBotSkills::new(sel, vec![]).unwrap();
        let cfg = SoloFightConfig {
            timestamp: 1_000_000.0,
            fight_limit_ms: 12_000.0,
            stop_at_time: f64::INFINITY,
            max_actions: 48,
            bot_view: sample_combat_view(100.0, 100.0),
            bot_accur: 80.0,
            bot_evasion: 80.0,
            bot_level: 20.0,
            bot_str: 40.0,
            bot_max_hp: 500.0,
            bot_max_mp: 200.0,
            bot_atk_spd: 470.0,
            bot_cast_spd: 333.0,
            bot_normal_atk_ms: 1000.0,
            bot_is_bow: false,
            bot_uses_caster_weapon: false,
            bot_wpn_vuln_idx: 0,
            bot_role_code: 0,
            bot_weapon_mask: 0,
            bot_reserve_ratio: 0.0,
            bot_def_reserve_ratio: 0.0,
            bot_sits_for_mana: false,
            bot_is_servitor_purpose: false,
            bot_seated_mp_per_ms: 0.0,
            bot_bow_mp: 0.0,
            bot_standing_mp_per_ms: 0.0,
            bot_p_atk_undead_mul: 1.0,
            bot_race_bonus_mul: 1.0,
            bot_blow_rate_mul: 1.0,
            bot_absorb_dam: 0.0,
            bot_reflect_dam: 0.0,
            bot_gain_hp_mul: 1.0,
            bot_defender_vulns: [1.0; 9],
            potion_threshold: 0.35,
            potion_counts: [2, 0, 0, 0, 0],
            has_summon_skills: false,
            has_pet_heal_skills: false,
            has_music_skills: false,
            pet_tank_binds: false,
            soul_crystal_eligible: false,
            mob_npc_id: 0,
            mob_level: 20.0,
            mob_max_hp: 200.0,
            mob_pull: 1.0,
            mob_pack: 1.0,
            mob_is_bow: false,
            mob_wpn_vuln_idx: 0,
            mob_ai_type: CHOICE_AI_FIGHTER,
            mob_explicit_ai: CHOICE_AI_NONE,
            mob_atk_radius: 40.0,
            mob_run_spd: 100.0,
            mob_guarded: false,
            mob_undead: false,
            mob_is_raid: false,
            mob_max_mp: 0.0,
            mob_rev_mp: 0.0,
            mob_base_p_def: 100.0,
            mob_base_m_def: 100.0,
            mob_vulns: [1.0; 9],
            mob_has_skills: false,
            bot_skill_mob_resists: vec![],
            mob_skill_bot_resists: vec![],
            mob_skill_pet_resists: vec![],
            summon_view: sample_combat_view(0.0, 1.0),
            summon_accur: 0.0,
            summon_evasion: 0.0,
            summon_level: 1.0,
            summon_max_hp: 0.0,
            summon_atk_ms: 1000.0,
            summon_expires_at: 0.0,
            summon_vulns: [1.0; 9],
            summon_reflect_dam: 0.0,
        };
        let mut st = SoloFightState {
            time: 0.0,
            actions: 0,
            hp: 150.0, // <= 35% of 500 -> triggers Lesser Healing Potion (1060) on Turn 1!
            mp: 200.0,
            bot_ready_at: 0.0,
            mob_hp: 200.0,
            mob_ready_at: 500.0,
            mob_far: 0.0,
            mob_view: sample_combat_view(50.0, 100.0),
            mob_accur: 80.0,
            mob_evasion: 80.0,
            mob_atk_spd: 470.0,
            mob_cast_spd: 333.0,
            mob_reflect_dam: 0.0,
            mob_buffed: false,
            mob_mp: 0.0,
            mob_mp_at: 0.0,
            mob_last_debuff_at: f64::NEG_INFINITY,
            mob_held_until: 0.0,
            mob_disabled_until: 0.0,
            mob_rooted_until: 0.0,
            mob_silenced_until: 0.0,
            pet_disabled_until: 0.0,
            pet_rooted_until: 0.0,
            pet_silenced_until: 0.0,
            pet_ready_at: 0.0,
            mob_cooldowns: vec![],
            mob_buffs: vec![],
            bot_cooldowns: vec![],
            charges: 0,
            charge_expires_at: 0.0,
            hate: 0.0,
            pet_hate: 0.0,
            shot_left: 10,
            shot_kind: SHOT_SOUL,
            shot_actions: 0,
            shot_depleted: false,
            has_unloaded_saved_summon: false,
            summon_active: false,
            summon_hp: 0.0,
            summon_ready_at: f64::INFINITY,
            summon_actions: 0,
            summon_deaths: 0,
            summon_dropped: false,
            potions_used: 0,
            potion_until: 0.0,
            drunk_potion_id: 0,
            potion_hot: None,
            party_hots: vec![],
            bot_dots: vec![],
            mob_dots: vec![],
            pace: None,
            skill_uses: 0,
            heals: 0,
            area_pull_hits: 0,
            taken: 0.0,
            spell_taken: 0.0,
            pet_taken: 0.0,
            rule_lethal: 0,
            rule_reflect: 0,
            rule_drain: 0,
            rule_life_steal: 0,
            rule_effect_landed: 0,
            rule_bow_mp_wait: 0,
            mob_skill_counts: [0; 7],
            mob_landed_counts: [0; 7],
            mana_price_rejected: 0,
            killed_by_bot: false,
            overhit_skill_idx: -1,
            overhit_target_hp_before: 0.0,
            overhit_final_damage: 0.0,
            overhit_at: 0.0,
            stop_reason: STOP_DONE,
        };

        let mut rng = SliceRng::new(&[0.5; 32], 0.5);
        run_solo_fight(&world, &bot_skills, &cfg, &mut st, &mut rng);
        assert_eq!(st.stop_reason, STOP_DONE);
        assert!(st.mob_hp <= 0.0, "bot kills 200 HP mob with 2 soulshot hits (140 each)");
        assert!(st.killed_by_bot);
        assert_eq!(st.potions_used, 1);
        assert_eq!(st.drunk_potion_id, 1060);
        assert_eq!(st.shot_actions, 2);
        assert_eq!(st.shot_left, 8);
        // Full 112 HP potion HoT tail settled on win, minus 1 mob hit of 35 dmg.
        assert!((st.hp - (150.0 + 112.0 - 35.0)).abs() < 1e-6);
    }

    fn base_test_cfg_state() -> (StaticWorldData, CompiledColdBotSkills, SoloFightConfig, SoloFightState) {
        let world = StaticWorldData::new(1, HashMap::new(), vec![], ExperienceTable::default());
        let sel = Arc::new(CompiledCombatSkillSet::compile(&[], &[], 0).unwrap());
        let bot_skills = CompiledColdBotSkills::new(sel, vec![]).unwrap();
        let cfg = SoloFightConfig {
            timestamp: 1_000_000.0,
            fight_limit_ms: 12_000.0,
            stop_at_time: f64::INFINITY,
            max_actions: 48,
            bot_view: sample_combat_view(100.0, 100.0),
            bot_accur: 80.0,
            bot_evasion: 80.0,
            bot_level: 20.0,
            bot_str: 40.0,
            bot_max_hp: 500.0,
            bot_max_mp: 200.0,
            bot_atk_spd: 470.0,
            bot_cast_spd: 333.0,
            bot_normal_atk_ms: 1000.0,
            bot_is_bow: false,
            bot_uses_caster_weapon: false,
            bot_wpn_vuln_idx: 0,
            bot_role_code: 0,
            bot_weapon_mask: 0,
            bot_reserve_ratio: 0.0,
            bot_def_reserve_ratio: 0.0,
            bot_sits_for_mana: false,
            bot_is_servitor_purpose: false,
            bot_seated_mp_per_ms: 0.0,
            bot_bow_mp: 0.0,
            bot_standing_mp_per_ms: 0.0,
            bot_p_atk_undead_mul: 1.0,
            bot_race_bonus_mul: 1.0,
            bot_blow_rate_mul: 1.0,
            bot_absorb_dam: 0.0,
            bot_reflect_dam: 0.0,
            bot_gain_hp_mul: 1.0,
            bot_defender_vulns: [1.0; 9],
            potion_threshold: 0.35,
            potion_counts: [0; 5],
            has_summon_skills: false,
            has_pet_heal_skills: false,
            has_music_skills: false,
            pet_tank_binds: false,
            soul_crystal_eligible: false,
            mob_npc_id: 0,
            mob_level: 20.0,
            mob_max_hp: 500.0,
            mob_pull: 1.0,
            mob_pack: 1.0,
            mob_is_bow: false,
            mob_wpn_vuln_idx: 0,
            mob_ai_type: CHOICE_AI_FIGHTER,
            mob_explicit_ai: CHOICE_AI_NONE,
            mob_atk_radius: 40.0,
            mob_run_spd: 100.0,
            mob_guarded: false,
            mob_undead: false,
            mob_is_raid: false,
            mob_max_mp: 0.0,
            mob_rev_mp: 0.0,
            mob_base_p_def: 100.0,
            mob_base_m_def: 100.0,
            mob_vulns: [1.0; 9],
            mob_has_skills: false,
            bot_skill_mob_resists: vec![],
            mob_skill_bot_resists: vec![],
            mob_skill_pet_resists: vec![],
            summon_view: sample_combat_view(80.0, 100.0),
            summon_accur: 80.0,
            summon_evasion: 80.0,
            summon_level: 20.0,
            summon_max_hp: 300.0,
            summon_atk_ms: 1000.0,
            summon_expires_at: 2_000_000.0,
            summon_vulns: [1.0; 9],
            summon_reflect_dam: 0.0,
        };
        let st = SoloFightState {
            time: 0.0,
            actions: 0,
            hp: 500.0,
            mp: 200.0,
            bot_ready_at: 0.0,
            mob_hp: 500.0,
            mob_ready_at: 500.0,
            mob_far: 0.0,
            mob_view: sample_combat_view(50.0, 100.0),
            mob_accur: 80.0,
            mob_evasion: 80.0,
            mob_atk_spd: 470.0,
            mob_cast_spd: 333.0,
            mob_reflect_dam: 0.0,
            mob_buffed: false,
            mob_mp: 0.0,
            mob_mp_at: 0.0,
            mob_last_debuff_at: f64::NEG_INFINITY,
            mob_held_until: 0.0,
            mob_disabled_until: 0.0,
            mob_rooted_until: 0.0,
            mob_silenced_until: 0.0,
            pet_disabled_until: 0.0,
            pet_rooted_until: 0.0,
            pet_silenced_until: 0.0,
            pet_ready_at: 0.0,
            mob_cooldowns: vec![],
            mob_buffs: vec![],
            bot_cooldowns: vec![],
            charges: 0,
            charge_expires_at: 0.0,
            hate: 0.0,
            pet_hate: 0.0,
            shot_left: 0,
            shot_kind: SHOT_NONE,
            shot_actions: 0,
            shot_depleted: false,
            has_unloaded_saved_summon: false,
            summon_active: false,
            summon_hp: 0.0,
            summon_ready_at: f64::INFINITY,
            summon_actions: 0,
            summon_deaths: 0,
            summon_dropped: false,
            potions_used: 0,
            potion_until: 0.0,
            drunk_potion_id: 0,
            potion_hot: None,
            party_hots: vec![],
            bot_dots: vec![],
            mob_dots: vec![],
            pace: None,
            skill_uses: 0,
            heals: 0,
            area_pull_hits: 0,
            taken: 0.0,
            spell_taken: 0.0,
            pet_taken: 0.0,
            rule_lethal: 0,
            rule_reflect: 0,
            rule_drain: 0,
            rule_life_steal: 0,
            rule_effect_landed: 0,
            rule_bow_mp_wait: 0,
            mob_skill_counts: [0; 7],
            mob_landed_counts: [0; 7],
            mana_price_rejected: 0,
            killed_by_bot: false,
            overhit_skill_idx: -1,
            overhit_target_hp_before: 0.0,
            overhit_final_damage: 0.0,
            overhit_at: 0.0,
            stop_reason: STOP_DONE,
        };
        (world, bot_skills, cfg, st)
    }

    #[test]
    fn solo_fight_yields_on_stat_boundary_and_resumes_without_loop() {
        let (world, bot_skills, mut cfg, mut st) = base_test_cfg_state();
        cfg.stop_at_time = 800.0;
        let mut rng = SliceRng::new(&[0.5; 64], 0.5);
        run_solo_fight(&world, &bot_skills, &cfg, &mut st, &mut rng);
        assert_eq!(st.stop_reason, STOP_YIELD_STAT_BOUNDARY);
        assert_eq!(st.time, 1000.0, "stat boundary yield must advance time to next_time");
        // Re-entering even with stale stop_at_time <= state.time must not infinite-loop.
        run_solo_fight(&world, &bot_skills, &cfg, &mut st, &mut rng);
        assert_eq!(st.stop_reason, STOP_DONE);
        assert!(st.mob_hp <= 0.0);
    }

    #[test]
    fn solo_fight_yields_on_shot_depletion_for_refill() {
        let (world, bot_skills, cfg, mut st) = base_test_cfg_state();
        st.shot_left = 1;
        st.shot_kind = SHOT_SOUL;
        let mut rng = SliceRng::new(&[0.5; 64], 0.5);
        run_solo_fight(&world, &bot_skills, &cfg, &mut st, &mut rng);
        assert_eq!(st.stop_reason, STOP_YIELD_SHOT_REFILL);
        assert_eq!(st.shot_actions, 1);
        assert_eq!(st.shot_left, 0);
        // Refill with 10 more soulshots and finish the fight cleanly.
        st.shot_left = 10;
        st.shot_kind = SHOT_SOUL;
        run_solo_fight(&world, &bot_skills, &cfg, &mut st, &mut rng);
        assert_eq!(st.stop_reason, STOP_DONE);
        assert!(st.mob_hp <= 0.0);
        assert!(st.shot_actions > 1);
    }

    #[test]
    fn solo_fight_bow_mp_wait_reflect_lifesteal_and_js_yield() {
        let (world, bot_skills, mut cfg, mut st) = base_test_cfg_state();
        cfg.bot_is_bow = true;
        cfg.bot_bow_mp = 5.0;
        cfg.bot_standing_mp_per_ms = 0.01;
        st.mp = 0.0;
        st.mob_hp = 70.0;
        let mut rng = SliceRng::new(&[0.5; 32], 0.5);
        run_solo_fight(&world, &bot_skills, &cfg, &mut st, &mut rng);
        assert_eq!(st.stop_reason, STOP_DONE);
        assert!(st.rule_bow_mp_wait >= 1, "bow with 0 MP must wait for standing regen");
        assert!(st.mob_hp <= 0.0);

        // Melee lifesteal + mob reflect.
        let (world2, bot_skills2, mut cfg2, mut st2) = base_test_cfg_state();
        cfg2.bot_absorb_dam = 10.0;
        st2.hp = 300.0;
        st2.mob_reflect_dam = 20.0;
        st2.mob_hp = 100.0;
        let mut rng2 = SliceRng::new(&[0.5; 32], 0.5);
        run_solo_fight(&world2, &bot_skills2, &cfg2, &mut st2, &mut rng2);
        assert!(st2.rule_reflect >= 1);
        assert!(st2.rule_life_steal >= 1);

        // Rare gate yields cleanly to JS coldBotTurn.
        let (world3, bot_skills3, mut cfg3, mut st3) = base_test_cfg_state();
        cfg3.has_music_skills = true;
        let mut rng3 = SliceRng::new(&[0.5; 16], 0.5);
        run_solo_fight(&world3, &bot_skills3, &cfg3, &mut st3, &mut rng3);
        assert_eq!(st3.stop_reason, STOP_YIELD_BOT_TURN);
    }

    #[test]
    fn cold_flee_owner_chase_and_pet_stays() {
        let (world, _bot_skills, cfg, mut st) = base_test_cfg_state();
        st.time = 1000.0;
        st.bot_ready_at = 1200.0;
        st.mob_ready_at = 1100.0;
        st.mob_rooted_until = 1500.0;
        let mut rng = SliceRng::new(&[0.5; 64], 0.5);
        let run_ms = run_cold_flee(&world, &cfg, &mut st, 150.0, 2000.0, &mut rng);
        assert!(run_ms > 2000.0, "owner flee run_ms includes root wait + chase");
        assert!(st.taken > 0.0, "mob lands chase hits while owner flees");

        // Pet stays behind while owner flees at emergency retreat distance.
        let (world2, _bs2, cfg2, mut st2) = base_test_cfg_state();
        st2.time = 1000.0;
        st2.bot_ready_at = 1000.0;
        st2.mob_ready_at = 1100.0;
        st2.summon_active = true;
        st2.summon_hp = 300.0;
        st2.summon_ready_at = 1200.0;
        st2.pet_hate = 500.0;
        let mut rng2 = SliceRng::new(&[0.5; 128], 0.5);
        let pet_run_ms = run_cold_flee(&world2, &cfg2, &mut st2, 170.0, 2000.0, &mut rng2);
        assert!((pet_run_ms - (EMERGENCY_RETREAT_DISTANCE / 170.0 * 1000.0)).abs() < 1e-6);
        assert_eq!(st2.taken, 0.0, "owner takes zero chase hits while pet holds mob");
        assert!(st2.summon_actions > 0, "abandoned pet fights until death or kill");
        assert!(st2.pet_taken > 0.0 || st2.mob_hp <= 0.0);
    }
}
