#![forbid(unsafe_code)]

//! Canonical C4 combat hit rules & formulas (`Formulas.js` + `HitRules.js`),
//! built directly atop `l2-c4-rules-core` with `#![forbid(unsafe_code)]`.

use crate::rng::{js_round, ColdRng};
use l2_c4_rules_core::{
    base_stat_mod, calc_magic_success_rate, calc_skill_effect_success_rate, STAT_CON, STAT_DEX,
    STAT_MEN, STAT_NONE, STAT_STR, STAT_WIT,
};
use l2_world_data::{RESIST_STAT_CON, RESIST_STAT_MEN, RESIST_STAT_WIT};

pub const REGEN_TICK_MS: f64 = 3000.0;
pub const SHIELD_DEFENSE_FAILED: u8 = 0;
pub const SHIELD_DEFENSE_SUCCEED: u8 = 1;
pub const SHIELD_DEFENSE_PERFECT_BLOCK: u8 = 2;
pub const DEFAULT_PERFECT_SHIELD_BLOCK_RATE: f64 = 5.0;

pub const COND_BEHIND: u32 = 0x0008;
pub const COND_CRIT: u32 = 0x0010;

/// Minimal combatant stat view (`CombatantView.js`).
#[derive(Debug, Clone, Copy, Default)]
pub struct CombatView {
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub crit_rate: f64,
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    pub m_crit_rate: f64,
    pub dex: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct HitResult {
    pub damage: f64,
    pub critical: bool,
    pub shield: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct ReflectionOutcome {
    pub damage: f64,
    pub reflected: f64,
}

#[inline]
fn num_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() && v != 0.0 {
        v
    } else {
        fallback
    }
}

#[inline]
pub fn calc_melee_atk_time(atk_spd: f64) -> f64 {
    let rate = if atk_spd.is_finite() { atk_spd } else { 0.0 };
    if rate < 2.0 {
        2700.0
    } else {
        470000.0 / rate
    }
}

#[inline]
pub fn calc_bow_cycle_ms(atk_spd: f64, reuse_delay: f64, reuse_mod: f64) -> f64 {
    let rate = if atk_spd.is_finite() { atk_spd } else { 0.0 };
    if rate < 2.0 {
        return 5400.0;
    }
    let draw_ms = (1500.0 * 345.0) / rate;
    let base_reuse = if reuse_delay.is_finite() {
        reuse_delay.max(0.0)
    } else {
        0.0
    };
    let modifier = if reuse_mod.is_finite() {
        reuse_mod.max(0.0)
    } else {
        1.0
    };
    let reuse_ms = (base_reuse * modifier * 345.0) / rate;
    draw_ms + reuse_ms
}

#[inline]
pub fn normal_attack_ms(atk_spd: f64, bow: bool) -> f64 {
    if bow {
        calc_bow_cycle_ms(atk_spd, 1500.0, 1.0)
    } else {
        calc_melee_atk_time(atk_spd)
    }
}

#[inline]
pub fn calc_skill_hit_time(
    base_hit_time: f64,
    speed: f64,
    magic: bool,
    spiritshot: bool,
    static_hit_time: bool,
) -> f64 {
    let base = if base_hit_time.is_finite() {
        base_hit_time.max(0.0)
    } else {
        0.0
    };
    if static_hit_time {
        return base;
    }
    let mut hit_time = (base / speed) * 333.0;
    if magic && spiritshot {
        hit_time = (hit_time * 0.70).floor();
    }
    if base >= 500.0 {
        hit_time.max(500.0)
    } else {
        hit_time
    }
}

/// Neutral-context C4 hit probability in `[0.30, 0.98]` (front facing, flat elevation).
#[inline]
pub fn hit_chance(accuracy: f64, evasion: f64) -> f64 {
    let acc = if accuracy.is_finite() { accuracy } else { 0.0 };
    let eva = if evasion.is_finite() { evasion } else { 0.0 };
    let d = ((eva - 23.595812471552115 - acc) * -26811.9).max(0.0);
    let pct = d.cbrt() + 5.0;
    pct.clamp(30.0, 98.0) / 100.0
}

/// Expected hit chance for planning (`ColdCombatProfile.expectedHitChance`):
/// `hit_chance` when both numbers are known/finite, else `1.0`.
#[inline]
pub fn expected_hit_chance(accuracy: f64, evasion: f64) -> f64 {
    if accuracy.is_finite() && evasion.is_finite() {
        hit_chance(accuracy, evasion)
    } else {
        1.0
    }
}

/// Exact `ColdCombatProfile.hitSucceeds(accuracy, evasion, rng)` (`rng() < hitChance`).
#[inline]
pub fn hit_succeeds<R: ColdRng>(accuracy: f64, evasion: f64, rng: &mut R) -> bool {
    rng.next_f64() < hit_chance(accuracy, evasion)
}

#[inline]
pub fn roll_critical<R: ColdRng>(crit_rate: f64, rng: &mut R) -> bool {
    let rate = if crit_rate.is_finite() { crit_rate } else { 0.0 };
    rate > rng.next_f64() * 1000.0
}

#[inline]
pub fn shield_block_rate(shield_rate: f64, dex: f64, facing: bool, bow: bool) -> f64 {
    if !(shield_rate > 0.0) || !facing {
        return 0.0;
    }
    let dex_i = js_round(if dex.is_finite() { dex } else { 0.0 }).clamp(0.0, 99.0) as i32;
    let rate = shield_rate * base_stat_mod(STAT_DEX, dex_i);
    if bow {
        rate * 1.3
    } else {
        rate
    }
}

#[inline]
pub fn shield_chances(shield_rate: f64, dex: f64, facing: bool, bow: bool) -> (f64, f64) {
    let rate = shield_block_rate(shield_rate, dex, facing, bow);
    if !(rate > 0.0) {
        return (0.0, 0.0);
    }
    let perfect = (DEFAULT_PERFECT_SHIELD_BLOCK_RATE / 100.0).clamp(0.0, 1.0);
    let succeed = (1.0 - perfect) * (rate / 100.0).min(1.0);
    (perfect, succeed)
}

#[inline]
pub fn roll_shield_use<R: ColdRng>(
    shield_rate: f64,
    dex: f64,
    facing: bool,
    bow: bool,
    rng: &mut R,
) -> u8 {
    let rate = shield_block_rate(shield_rate, dex, facing, bow);
    if rate <= 0.0 {
        return SHIELD_DEFENSE_FAILED;
    }
    if 100.0 - DEFAULT_PERFECT_SHIELD_BLOCK_RATE < rng.next_f64() * 100.0 {
        return SHIELD_DEFENSE_PERFECT_BLOCK;
    }
    if rate > rng.next_f64() * 100.0 {
        SHIELD_DEFENSE_SUCCEED
    } else {
        SHIELD_DEFENSE_FAILED
    }
}

#[inline]
fn guarded_p_def(defender: &CombatView, shield: u8) -> f64 {
    defender.p_def
        + if shield == SHIELD_DEFENSE_SUCCEED {
            defender.shield_p_def
        } else {
            0.0
        }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub fn calc_melee_damage(
    p_atk: f64,
    p_atk_rnd: f64,
    p_def: f64,
    critical: bool,
    soulshot: bool,
    skill_power: f64,
    crit_damage_mul: f64,
    crit_damage_add: f64,
    spread_roll: f64,
) -> f64 {
    let variation = (spread_roll * (2.0 * p_atk_rnd + 1.0)).floor() - p_atk_rnd;
    let p_atk_rnd_mul = 1.0 + variation / 100.0;
    let sp = if skill_power.is_finite() {
        skill_power
    } else {
        0.0
    };
    let base_damage = (p_atk * if soulshot { 2.0 } else { 1.0 }) + sp;
    let damage = if critical {
        let mul = num_or(crit_damage_mul, 1.0).max(0.0);
        let add = if crit_damage_add.is_finite() {
            crit_damage_add
        } else {
            0.0
        };
        2.0 * mul * (70.0 * base_damage / p_def) + (add * 70.0) / p_def
    } else {
        70.0 * base_damage / p_def
    };
    damage * p_atk_rnd_mul
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub fn calc_blow_damage(
    p_atk: f64,
    p_atk_rnd: f64,
    p_def: f64,
    power: f64,
    soulshot: bool,
    crit_damage_mul: f64,
    crit_damage_add: f64,
    rng_roll: f64,
) -> f64 {
    let sp = if power.is_finite() { power } else { 0.0 };
    let mul = num_or(crit_damage_mul, 1.0).max(0.0);
    let add = if crit_damage_add.is_finite() {
        crit_damage_add
    } else {
        0.0
    };
    let mut damage = (p_atk * if soulshot { 2.0 } else { 1.0 }) + sp;
    damage = (mul * damage) + (add * 6.5);
    let rnd_span = if p_atk_rnd.is_finite() {
        p_atk_rnd.max(0.0)
    } else {
        0.0
    };
    let r = if rng_roll.is_finite() {
        rng_roll.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (70.0 * damage / p_def.max(1.0)) + (rnd_span * r)
}

#[inline]
pub fn calc_magic_damage(
    m_atk: f64,
    power: f64,
    m_def: f64,
    spiritshot: bool,
    blessed_spiritshot: bool,
    magic_critical: bool,
) -> f64 {
    let mut boosted = if m_atk.is_finite() { m_atk } else { 0.0 };
    if blessed_spiritshot {
        boosted *= 4.0;
    } else if spiritshot {
        boosted *= 2.0;
    }
    let mut damage = (91.0 * boosted.sqrt() * power) / m_def;
    if magic_critical {
        damage *= 4.0;
    }
    damage
}

/// Rolled melee hit (`HitRules.melee`).
#[allow(clippy::too_many_arguments)]
pub fn melee_inner<R: ColdRng>(
    attacker: &CombatView,
    defender: &CombatView,
    soulshot: bool,
    facing: bool,
    bow: bool,
    modifier: f64,
    anger: f64,
    use_spread_rng: bool,
    rng: &mut R,
) -> HitResult {
    let shield = roll_shield_use(defender.shield_rate, defender.dex, facing, bow, rng);
    let critical = roll_critical(attacker.crit_rate, rng);
    if shield == SHIELD_DEFENSE_PERFECT_BLOCK {
        return HitResult {
            damage: 1.0,
            critical,
            shield,
        };
    }
    let spread = if use_spread_rng { rng.next_f64() } else { 0.5 };
    let eff_anger = if critical { anger } else { 0.0 };
    let raw = calc_melee_damage(
        attacker.p_atk,
        attacker.p_atk_rnd,
        guarded_p_def(defender, shield),
        critical,
        soulshot,
        0.0,
        attacker.crit_damage_mul,
        attacker.crit_damage_add + eff_anger,
        spread,
    );
    HitResult {
        damage: js_round(raw * modifier),
        critical,
        shield,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn melee<R: ColdRng>(
    attacker: &CombatView,
    defender: &CombatView,
    soulshot: bool,
    facing: bool,
    bow: bool,
    modifier: f64,
    anger: f64,
    rng: &mut R,
) -> HitResult {
    melee_inner(attacker, defender, soulshot, facing, bow, modifier, anger, true, rng)
}

/// Rolled physical skill hit (`HitRules.physicalSkill`).
#[allow(clippy::too_many_arguments)]
pub fn physical_skill<R: ColdRng>(
    attacker: &CombatView,
    defender: &CombatView,
    power: f64,
    blow: bool,
    soulshot: bool,
    facing: bool,
    bow: bool,
    skill_crit_rate: f64,
    modifier: f64,
    rng: &mut R,
) -> HitResult {
    let shield = roll_shield_use(defender.shield_rate, defender.dex, facing, bow, rng);
    if shield == SHIELD_DEFENSE_PERFECT_BLOCK {
        return HitResult {
            damage: 1.0,
            critical: false,
            shield,
        };
    }
    let roll = rng.next_f64();
    let p_def = guarded_p_def(defender, shield);
    let raw = if blow {
        calc_blow_damage(
            attacker.p_atk,
            attacker.p_atk_rnd,
            p_def,
            power,
            soulshot,
            attacker.crit_damage_mul,
            attacker.crit_damage_add,
            roll,
        )
    } else {
        calc_melee_damage(
            attacker.p_atk,
            attacker.p_atk_rnd,
            p_def,
            false,
            soulshot,
            power,
            attacker.crit_damage_mul,
            attacker.crit_damage_add,
            roll,
        )
    };
    let mut damage = js_round(raw * modifier);
    let critical = skill_crit_rate > 0.0 && roll_critical(skill_crit_rate, rng);
    if critical {
        damage *= 2.0;
    }
    HitResult {
        damage,
        critical,
        shield,
    }
}

/// Rolled magic skill hit (`HitRules.magicSkill`).
#[allow(clippy::too_many_arguments)]
pub fn magic_skill<R: ColdRng>(
    attacker: &CombatView,
    defender: &CombatView,
    power: f64,
    spiritshot: bool,
    blessed_spiritshot: bool,
    modifier: f64,
    rng: &mut R,
) -> HitResult {
    let critical = roll_critical(attacker.m_crit_rate, rng);
    let raw = calc_magic_damage(
        attacker.m_atk,
        power,
        defender.m_def,
        spiritshot,
        blessed_spiritshot,
        critical,
    );
    HitResult {
        damage: js_round(raw * modifier),
        critical,
        shield: SHIELD_DEFENSE_FAILED,
    }
}

/// Expected melee damage (`HitRules.expectedMelee`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn expected_melee(
    attacker: &CombatView,
    defender: &CombatView,
    soulshot: bool,
    facing: bool,
    bow: bool,
    modifier: f64,
    hit_chance_val: f64,
) -> f64 {
    let critical = (attacker.crit_rate.max(0.0) / 1000.0).min(1.0);
    let (perfect, succeed) = shield_chances(defender.shield_rate, defender.dex, facing, bow);
    let at_pdef = |p_def: f64| -> f64 {
        let non_crit = calc_melee_damage(
            attacker.p_atk,
            attacker.p_atk_rnd,
            p_def,
            false,
            soulshot,
            0.0,
            attacker.crit_damage_mul,
            attacker.crit_damage_add,
            0.5,
        );
        let crit = calc_melee_damage(
            attacker.p_atk,
            attacker.p_atk_rnd,
            p_def,
            true,
            soulshot,
            0.0,
            attacker.crit_damage_mul,
            attacker.crit_damage_add,
            0.5,
        );
        (1.0 - critical) * non_crit + critical * crit
    };
    let damage = perfect * 1.0
        + succeed * at_pdef(defender.p_def + defender.shield_p_def)
        + (1.0 - perfect - succeed) * at_pdef(defender.p_def);
    damage * modifier * hit_chance_val
}

/// Expected physical skill damage (`HitRules.expectedPhysicalSkill`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn expected_physical_skill(
    attacker: &CombatView,
    defender: &CombatView,
    power: f64,
    blow: bool,
    soulshot: bool,
    facing: bool,
    bow: bool,
    skill_crit_rate: f64,
    modifier: f64,
    land_chance: f64,
) -> f64 {
    let critical = (if skill_crit_rate.is_finite() {
        skill_crit_rate.max(0.0)
    } else {
        0.0
    } / 1000.0)
        .min(1.0);
    let (perfect, succeed) = shield_chances(defender.shield_rate, defender.dex, facing, bow);
    let at_pdef = |p_def: f64| -> f64 {
        let base = if blow {
            calc_blow_damage(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                power,
                soulshot,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
                0.5,
            )
        } else {
            calc_melee_damage(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                false,
                soulshot,
                power,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
                0.5,
            )
        };
        base * (1.0 + critical)
    };
    let damage = perfect * 1.0
        + succeed * at_pdef(defender.p_def + defender.shield_p_def)
        + (1.0 - perfect - succeed) * at_pdef(defender.p_def);
    damage * modifier * land_chance
}

/// Expected magic skill damage (`HitRules.expectedMagicSkill`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn expected_magic_skill(
    attacker: &CombatView,
    defender: &CombatView,
    power: f64,
    spiritshot: bool,
    blessed_spiritshot: bool,
    modifier: f64,
) -> f64 {
    let critical = (attacker.m_crit_rate.max(0.0) / 1000.0).min(1.0);
    let plain = calc_magic_damage(
        attacker.m_atk,
        power,
        defender.m_def,
        spiritshot,
        blessed_spiritshot,
        false,
    );
    let crit = calc_magic_damage(
        attacker.m_atk,
        power,
        defender.m_def,
        spiritshot,
        blessed_spiritshot,
        true,
    );
    ((1.0 - critical) * plain + critical * crit) * modifier
}

/// Physical skill critical rate (`HitRules.physicalSkillCritRate`).
#[inline]
pub fn physical_skill_crit_rate(base_crit_rate: f64, str_val: f64) -> f64 {
    let base = if base_crit_rate.is_finite() {
        base_crit_rate
    } else {
        0.0
    };
    if base <= 0.0 {
        return 0.0;
    }
    let s = js_round(num_or(str_val, 1.0)).max(1.0) as i32;
    base * 10.0 * base_stat_mod(STAT_STR, s)
}

/// Chronicle 4 additive melee Damage Shield reflection (bow attacks never reflect).
/// Target takes full `damage`; attacker receives `floor(damage * clamp(percent, 0, 100) / 100)` capped at `max_hp`.
#[inline]
pub fn melee_reflection(damage: f64, percent: f64, max_hp: f64, bow: bool) -> ReflectionOutcome {
    let reflected_raw = if bow
        || !damage.is_finite()
        || !(damage > 0.0)
        || !percent.is_finite()
        || !(percent > 0.0)
    {
        0.0
    } else {
        let pct = percent.clamp(0.0, 100.0);
        (damage * pct / 100.0).floor()
    };
    let cap = if max_hp.is_finite() {
        max_hp.max(0.0)
    } else {
        0.0
    };
    ReflectionOutcome {
        damage,
        reflected: reflected_raw.min(cap),
    }
}

/// Trait resist multiplier (`HitRules.traitResistModifier`).
#[inline]
pub fn trait_resist_modifier(resist: f64, vulnerability: f64) -> f64 {
    let r = if resist.is_finite() { resist } else { 0.0 };
    let v = if vulnerability.is_finite() {
        vulnerability
    } else {
        1.0
    };
    (1.0 - (r / 100.0)).max(0.0) * v.max(0.0)
}

/// Effect land chance in percent (`HitRules.effectLandChance` -> `l2-c4-rules-core`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn effect_land_chance(
    base_land_rate: f64,
    magic: bool,
    attacker_m_atk: f64,
    target_m_def: f64,
    soulshot: bool,
    spiritshot: bool,
    blessed_spiritshot: bool,
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    eff_level_depend: f64,
    resist_modifier: f64,
    resist_stat_code: u8,
    target_base_stat: Option<f64>,
) -> f64 {
    let (stat_code, stat_val): (u8, i32) = match target_base_stat {
        Some(v) if v.is_finite() && v > 0.0 => {
            let mapped = match resist_stat_code {
                RESIST_STAT_CON => STAT_CON,
                RESIST_STAT_MEN => STAT_MEN,
                RESIST_STAT_WIT => STAT_WIT,
                _ => STAT_NONE,
            };
            (mapped, js_round(v).clamp(0.0, 99.0) as i32)
        }
        _ => (STAT_NONE, 20),
    };
    calc_skill_effect_success_rate(
        if base_land_rate.is_finite() { base_land_rate } else { 0.0 },
        magic,
        if attacker_m_atk.is_finite() { attacker_m_atk } else { 0.0 },
        num_or(target_m_def, 1.0),
        soulshot,
        spiritshot,
        blessed_spiritshot,
        num_or(attacker_level, 1.0),
        num_or(target_level, 1.0),
        if magic_level.is_finite() { magic_level } else { 0.0 },
        // The caller resolves the C4 per-effect default (1 for paralyze/fear,
        // otherwise 2) into eff_level_depend. An explicit finite 0 disables the
        // level penalty; a missing/non-finite value still falls back to 2.
        if eff_level_depend.is_finite() { eff_level_depend } else { 2.0 },
        resist_modifier,
        stat_code,
        stat_val,
    )
}

#[inline]
pub fn magic_level_chance(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
) -> f64 {
    calc_magic_success_rate(attacker_level, target_level, magic_level, level_depend)
}

#[inline]
pub fn magic_level_lands<R: ColdRng>(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
    rng: &mut R,
) -> bool {
    magic_level_chance(attacker_level, target_level, magic_level, level_depend)
        >= rng.next_f64() * 100.0
}

#[inline]
pub fn dot_tick_damage(hp: f64, damage: f64, kills: bool) -> f64 {
    let dealt = if damage.is_finite() {
        damage.max(0.0)
    } else {
        0.0
    };
    if kills {
        dealt
    } else {
        let cur = if hp.is_finite() { hp } else { 0.0 };
        dealt.min(cur - 1.0).max(0.0)
    }
}

#[inline]
pub fn absorbed_hp(percent: f64, hp_damage: f64, hp: f64, max_hp: f64) -> f64 {
    if !(percent > 0.0) {
        return 0.0;
    }
    let dealt = if hp_damage.is_finite() {
        hp_damage.max(0.0)
    } else {
        0.0
    };
    let room = (max_hp - hp).max(0.0);
    room.min((percent / 100.0 * dealt).floor()).max(0.0)
}

/// C4 Death Link skill power scaling (`Formulas.calcDeathLinkPower`).
#[inline]
pub fn calc_death_link_power(power: f64, current_hp: f64, max_hp: f64) -> f64 {
    let max = if max_hp.is_finite() { max_hp } else { 0.0 };
    let cur = if current_hp.is_finite() { current_hp } else { 0.0 };
    let hp_ratio = if max > 0.0 { cur / max } else { 1.0 };
    let p = if power.is_finite() { power } else { 0.0 };
    let d = 1.7165 - hp_ratio;
    p * (d * d) * 0.577
}

/// C4 Fatal skill power scaling (`Formulas.calcFatalPower`).
#[inline]
pub fn calc_fatal_power(power: f64, current_hp: f64, max_hp: f64) -> f64 {
    let max = if max_hp.is_finite() { max_hp } else { 0.0 };
    let cur = if current_hp.is_finite() { current_hp } else { 0.0 };
    let hp_ratio = if max > 0.0 {
        (cur / max).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let p = if power.is_finite() { power } else { 0.0 };
    p * 3.5 * (1.0 - hp_ratio)
}

/// C4 Lethal Strike percentage (`Formulas.calcLethalStrikeChance`).
#[inline]
pub fn calc_lethal_strike_chance(attacker_level: f64, target_level: f64, magic_level: f64) -> f64 {
    let attacker = num_or(attacker_level, 1.0).max(1.0);
    let target = num_or(target_level, 1.0).max(1.0);
    let magic = if magic_level.is_finite() { magic_level } else { 0.0 };
    if magic <= 0.0 {
        return 2.0 * (attacker / target);
    }
    let delta = ((magic + attacker) / 2.0).floor() - 1.0 - target;
    if delta >= -3.0 {
        return 2.0 * (attacker / target);
    }
    if delta >= -9.0 {
        return -3.0 * (2.0 / delta).trunc();
    }
    2.0 / 15.0
}

/// C4 Drain HP heal (`Formulas.calcDrainHeal`).
#[inline]
pub fn calc_drain_heal(damage: f64, target_hp: f64, absorb_part: f64, absorb_abs: f64) -> f64 {
    let d = if damage.is_finite() { damage.max(0.0) } else { 0.0 };
    let t = if target_hp.is_finite() { target_hp.max(0.0) } else { 0.0 };
    let part = if absorb_part.is_finite() { absorb_part } else { 0.0 };
    let abs = if absorb_abs.is_finite() { absorb_abs } else { 0.0 };
    (abs + part * d.min(t)).max(0.0)
}

/// C4 Heal amount (`Formulas.calcHealAmount`).
#[inline]
pub fn calc_heal_amount(power: f64, spiritshot: bool, blessed_spiritshot: bool) -> f64 {
    let mut amount = if power.is_finite() { power } else { 0.0 };
    if blessed_spiritshot {
        amount *= 1.5;
    } else if spiritshot {
        amount *= 1.3;
    }
    crate::rng::js_round(amount.max(0.0))
}

/// Canonical C4 blow land-chance cap (`80%`) for general and rear blows.
pub const BLOW_MAX_LAND_CHANCE_PCT: f64 = 80.0;
/// Canonical C4 Backstab front/side land-chance cap (`3%`).
pub const BLOW_BACKSTAB_FRONT_SIDE_CAP_PCT: f64 = 3.0;

/// C4 Blow land chance in percent (`HitRules.blowLandChance`) with positional caps:
/// - Rear-required blows (`COND_BEHIND`, e.g., Backstab 30) from front/side cap at `3%`.
/// - Other conditional blows (`COND_CRIT` or rear-required from behind) scale `70%`/`60%`/`50%`
///   by DEX and `rate_mul`, capped at `80%`.
/// - Unconditional blows (`(cond & (COND_CRIT | COND_BEHIND)) == 0`) land at `100%`.
#[inline]
pub fn blow_land_chance(cond: u32, dex: f64, rate_mul: f64, behind: bool, front: bool) -> f64 {
    let d = if dex.is_finite() { dex } else { 20.0 };
    let rate = if rate_mul.is_finite() { rate_mul } else { 1.0 };
    if (cond & COND_BEHIND) != 0 && !behind {
        if rate <= 0.0 {
            return 0.0;
        }
        let raw = BLOW_BACKSTAB_FRONT_SIDE_CAP_PCT * (1.0 + (d - 20.0) / 100.0) * rate;
        return if raw.is_finite() {
            raw.clamp(0.0, BLOW_BACKSTAB_FRONT_SIDE_CAP_PCT)
        } else {
            0.0
        };
    }
    if (cond & (COND_CRIT | COND_BEHIND)) == 0 {
        return 100.0;
    }
    let base = if behind {
        70.0
    } else if front {
        50.0
    } else {
        60.0
    };
    let raw = base * (1.0 + (d - 20.0) / 100.0) * rate;
    if raw.is_finite() {
        raw.clamp(0.0, BLOW_MAX_LAND_CHANCE_PCT)
    } else {
        0.0
    }
}

/// C4 Blow land roll (`HitRules.blowLands`): strict `roll * 100.0 < chance` (matching hot combat).
#[inline]
pub fn blow_lands<R: ColdRng>(
    cond: u32,
    dex: f64,
    rate_mul: f64,
    behind: bool,
    front: bool,
    rng: &mut R,
) -> bool {
    let chance = blow_land_chance(cond, dex, rate_mul, behind, front);
    if chance <= 0.0 {
        return false;
    }
    if (cond & (COND_CRIT | COND_BEHIND)) == 0 {
        return true;
    }
    let roll = rng.next_f64();
    roll.is_finite() && roll * 100.0 < chance
}

/// Full C4 lethal strike outcome including CP (`skill.lethal_strike`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LethalStrikeOutcome {
    pub hp_after: f64,
    pub cp_after: f64,
    pub kind: &'static str,
}

/// C4 Lethal strike outcome with CP (`HitRules.lethalStrike` + `sourceFormula` CP=1).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn lethal_strike_with_cp<R: ColdRng>(
    source_formula: bool,
    magic_level: f64,
    kill_chance: f64,
    half_kill_chance: f64,
    attacker_level: f64,
    target_level: f64,
    target_hp: f64,
    target_max_hp: f64,
    target_cp: f64,
    guarded: bool,
    rng: &mut R,
) -> Option<LethalStrikeOutcome> {
    let max_hp = if target_max_hp.is_finite() { target_max_hp } else { 0.0 };
    let hp = if target_hp.is_finite() { target_hp } else { 0.0 };
    let cp = if target_cp.is_finite() {
        target_cp.max(0.0)
    } else {
        0.0
    };
    if max_hp <= 1.0 || hp <= 1.0 {
        return None;
    }
    if source_formula {
        if guarded {
            return None;
        }
        let chance = calc_lethal_strike_chance(attacker_level, target_level, magic_level);
        return if chance > rng.next_f64() * 100.0 {
            Some(LethalStrikeOutcome {
                hp_after: 1.0,
                cp_after: 1.0,
                kind: "lethal",
            })
        } else {
            None
        };
    }
    let kc = if kill_chance.is_finite() { kill_chance } else { 0.0 };
    if kc > 0.0 && kc >= rng.next_f64() * 100.0 {
        return Some(LethalStrikeOutcome {
            hp_after: 1.0,
            cp_after: cp,
            kind: "kill",
        });
    }
    let hc = if half_kill_chance.is_finite() { half_kill_chance } else { 0.0 };
    if hc > 0.0 && hc >= rng.next_f64() * 100.0 {
        return Some(LethalStrikeOutcome {
            hp_after: (max_hp / 2.0).floor().max(1.0),
            cp_after: cp,
            kind: "half",
        });
    }
    None
}

/// C4 Lethal strike outcome (`HitRules.lethalStrike`): returns `Some(target_remaining_hp)` on proc.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn lethal_strike<R: ColdRng>(
    source_formula: bool,
    magic_level: f64,
    kill_chance: f64,
    half_kill_chance: f64,
    attacker_level: f64,
    target_level: f64,
    target_hp: f64,
    target_max_hp: f64,
    guarded: bool,
    rng: &mut R,
) -> Option<f64> {
    lethal_strike_with_cp(
        source_formula,
        magic_level,
        kill_chance,
        half_kill_chance,
        attacker_level,
        target_level,
        target_hp,
        target_max_hp,
        0.0,
        guarded,
        rng,
    )
    .map(|o| o.hp_after)
}

#[cfg(test)]
mod lethal_tests {
    use super::*;

    struct FixedRng(f64);
    impl ColdRng for FixedRng {
        fn next_f64(&mut self) -> f64 {
            self.0
        }
    }

    #[test]
    fn lethal_strike_with_cp_matches_c4_spec_and_guards() {
        let mut r_hit = FixedRng(0.01);
        let out = lethal_strike_with_cp(true, 60.0, 0.0, 0.0, 40.0, 48.0, 500.0, 1000.0, 200.0, false, &mut r_hit).unwrap();
        assert_eq!((out.hp_after, out.cp_after, out.kind), (1.0, 1.0, "lethal"));

        let mut r_zero = FixedRng(0.01);
        let out_zero = lethal_strike_with_cp(true, 60.0, 0.0, 0.0, 40.0, 48.0, 500.0, 1000.0, 0.0, false, &mut r_zero).unwrap();
        assert_eq!((out_zero.hp_after, out_zero.cp_after, out_zero.kind), (1.0, 1.0, "lethal"));

        let mut r_neg = FixedRng(0.01);
        let out_neg = lethal_strike_with_cp(true, 60.0, 0.0, 0.0, 40.0, 48.0, 500.0, 1000.0, -5.0, false, &mut r_neg).unwrap();
        assert_eq!(out_neg.cp_after, 1.0);

        let mut r_guard = FixedRng(0.0);
        assert!(lethal_strike_with_cp(true, 60.0, 0.0, 0.0, 40.0, 48.0, 500.0, 1000.0, 200.0, true, &mut r_guard).is_none());

        let mut r_low_hp = FixedRng(0.0);
        assert!(lethal_strike_with_cp(true, 60.0, 0.0, 0.0, 40.0, 48.0, 1.0, 1000.0, 200.0, false, &mut r_low_hp).is_none());

        let mut r_kill = FixedRng(0.01);
        let kill = lethal_strike_with_cp(false, 0.0, 10.0, 50.0, 40.0, 40.0, 500.0, 1000.0, -3.0, false, &mut r_kill).unwrap();
        assert_eq!((kill.hp_after, kill.cp_after, kill.kind), (1.0, 0.0, "kill"));

        let mut r_half = FixedRng(0.01);
        let half = lethal_strike_with_cp(false, 0.0, 0.0, 50.0, 40.0, 40.0, 800.0, 1000.0, f64::NAN, false, &mut r_half).unwrap();
        assert_eq!((half.hp_after, half.cp_after, half.kind), (500.0, 0.0, "half"));
    }

    #[test]
    fn cold_blow_land_enforces_80_and_3_percent_caps_and_strict_roll() {
        let close = |actual: f64, expected: f64, label: &str| {
            assert!((actual - expected).abs() < 1e-9, "{label}: got {actual}, want {expected}");
        };
        close(blow_land_chance(COND_CRIT, 30.0, 1.0, true, false), 77.0, "behind DEX30");
        close(blow_land_chance(COND_CRIT, 30.0, 1.0, false, false), 66.0, "side DEX30");
        close(blow_land_chance(COND_CRIT, 30.0, 1.0, false, true), 55.0, "front DEX30");
        close(blow_land_chance(COND_CRIT, 20.0, 1.6, true, false), 80.0, "capped 80%");
        close(blow_land_chance(COND_CRIT, 30.0, 0.0, true, false), 0.0, "rateMul 0");
        close(blow_land_chance(COND_BEHIND, 30.0, 1.0, true, false), 77.0, "backstab behind");
        close(blow_land_chance(COND_BEHIND, 40.0, 1.0, true, false), 80.0, "backstab behind cap 80%");
        close(blow_land_chance(COND_BEHIND, 30.0, 1.0, false, true), 3.0, "backstab front cap 3%");
        close(blow_land_chance(COND_BEHIND, 10.0, 1.0, false, true), 2.7, "backstab front low dex");
        close(blow_land_chance(COND_BEHIND | COND_CRIT, 30.0, 1.0, false, false), 3.0, "backstab side cap 3%");
        close(blow_land_chance(COND_BEHIND, 30.0, 0.0, false, true), 0.0, "backstab rateMul 0");
        close(blow_land_chance(0, 20.0, 1.0, false, true), 100.0, "unconditional blow");
        let inf_zero = blow_land_chance(COND_CRIT, 1e300, 0.0, true, false);
        assert!(inf_zero.is_finite() && inf_zero == 0.0, "overflow*0 guarded");

        // Strict `<` roll boundary (matching hot combat): roll == chance/100 misses.
        let mut r_hit = FixedRng(0.7699);
        assert!(blow_lands(COND_CRIT, 30.0, 1.0, true, false, &mut r_hit));
        let mut r_eq = FixedRng(0.77);
        assert!(!blow_lands(COND_CRIT, 30.0, 1.0, true, false, &mut r_eq));
        let mut r_bs_hit = FixedRng(0.0299);
        assert!(blow_lands(COND_BEHIND, 30.0, 1.0, false, true, &mut r_bs_hit));
        let mut r_bs_eq = FixedRng(0.03);
        assert!(!blow_lands(COND_BEHIND, 30.0, 1.0, false, true, &mut r_bs_eq));
        let mut r_unc = FixedRng(0.9999);
        assert!(blow_lands(0, 20.0, 1.0, false, true, &mut r_unc));
        let mut r_nan = FixedRng(f64::NAN);
        assert!(!blow_lands(COND_CRIT, 30.0, 1.0, true, false, &mut r_nan));
    }

    #[test]
    fn melee_reflection_is_additive_and_excludes_bows() {
        let out = melee_reflection(50.0, 10.0, 500.0, false);
        assert_eq!((out.damage, out.reflected), (50.0, 5.0));
        let capped_pct = melee_reflection(100.0, 150.0, 500.0, false);
        assert_eq!((capped_pct.damage, capped_pct.reflected), (100.0, 100.0));
        let capped_hp = melee_reflection(1000.0, 50.0, 150.0, false);
        assert_eq!((capped_hp.damage, capped_hp.reflected), (1000.0, 150.0));
        let bow = melee_reflection(100.0, 50.0, 500.0, true);
        assert_eq!((bow.damage, bow.reflected), (100.0, 0.0));
        let neg = melee_reflection(100.0, -10.0, 500.0, false);
        assert_eq!((neg.damage, neg.reflected), (100.0, 0.0));
        let nan_pct = melee_reflection(100.0, f64::NAN, 500.0, false);
        assert_eq!((nan_pct.damage, nan_pct.reflected), (100.0, 0.0));
        let zero_dmg = melee_reflection(0.0, 20.0, 500.0, false);
        assert_eq!((zero_dmg.damage, zero_dmg.reflected), (0.0, 0.0));
    }
}
