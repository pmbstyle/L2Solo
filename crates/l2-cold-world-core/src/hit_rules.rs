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

/// Exact `Formulas.hitChance(accuracy, evasion)` (cold context: neutral elevation/facing/day).
#[inline]
pub fn hit_chance(accuracy: f64, evasion: f64) -> f64 {
    let acc = if accuracy.is_finite() { accuracy } else { 0.0 };
    let eva = if evasion.is_finite() { evasion } else { 0.0 };
    let chance = (80.0 + 2.0 * (acc - eva)) * 10.0;
    chance.clamp(200.0, 980.0) / 1000.0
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
    let shield = roll_shield_use(defender.shield_rate, defender.dex, facing, bow, rng);
    let critical = roll_critical(attacker.crit_rate, rng);
    if shield == SHIELD_DEFENSE_PERFECT_BLOCK {
        return HitResult {
            damage: 1.0,
            critical,
            shield,
        };
    }
    let spread = rng.next_f64();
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

/// Melee reflection (`HitRules.meleeReflection`).
#[inline]
pub fn melee_reflection(damage: f64, percent: f64, max_hp: f64, bow: bool) -> ReflectionOutcome {
    let redirected = if bow || !(percent > 0.0) || !(damage > 0.0) {
        0.0
    } else {
        damage.min((damage * percent / 100.0).floor())
    };
    let cap = if max_hp.is_finite() {
        max_hp.max(0.0)
    } else {
        0.0
    };
    ReflectionOutcome {
        damage: damage - redirected,
        reflected: redirected.min(cap),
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
        if eff_level_depend.is_finite() { eff_level_depend } else { 0.0 },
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
