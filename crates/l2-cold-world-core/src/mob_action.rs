#![forbid(unsafe_code)]

//! Cold monster action evaluation (`ColdMobAction.js`): expected incoming DPS
//! (`action_mix`), melee/reach queries (`melee_only`, `reach_of`), and single
//! rolled monster actions (`cold_mob_action`) directly over `NpcCombatSkill`.

use crate::hit_rules::{
    calc_skill_hit_time, effect_land_chance, expected_hit_chance, expected_magic_skill,
    expected_melee, expected_physical_skill, hit_succeeds, magic_level_chance, magic_level_lands,
    magic_skill, melee, melee_reflection, normal_attack_ms, physical_skill, trait_resist_modifier,
    CombatView, REGEN_TICK_MS,
};
use crate::npc_choice::{
    ai_type_for, select_skill, skill_chance, SelectedActionKind, TargetImpairments, DEBUFF_GAP_MS,
};
use crate::rng::ColdRng;
use l2_world_data::{
    NpcCombatSkill, NpcDamageSkill, CHOICE_AI_FIGHTER, NPC_SKILL_FLAG_BLOW, NPC_SKILL_FLAG_HAS_DOT,
    NPC_SKILL_FLAG_DAMAGE_EFFECT, NPC_SKILL_FLAG_ROLLS_MAGIC_LEVEL, NPC_SKILL_FLAG_SPELL,
    NUM_VULNS, SKILL_CAT_DAMAGE,
    SKILL_TARGET_ENEMY,
};

pub const IMPAIRMENT_NONE: u8 = 0;
pub const IMPAIRMENT_DISABLED: u8 = 1;
pub const IMPAIRMENT_ROOTED: u8 = 2;
pub const IMPAIRMENT_SILENCED: u8 = 3;

#[derive(Debug, Clone, Copy)]
pub struct ActionMixInput {
    pub mob: CombatView,
    pub defender: CombatView,
    pub mob_accur: f64,
    pub defender_evasion: f64,
    pub defender_max_hp: f64,
    pub defender_level: f64,
    pub reflect_dam: f64,
    pub mob_level: f64,
    pub mob_pack: f64,
    pub mob_atk_spd: f64,
    pub mob_cast_spd: f64,
    pub mob_atk_radius: f64,
    pub mob_is_bow: bool,
    pub mob_wpn_vuln_idx: u8,
    pub mob_explicit_ai: u8,
    /// True iff `Number(target.profile?.mDef) > 0` before `CombatantView` defaults.
    pub defender_has_m_def: bool,
    /// Defender's 9 vulnerability multipliers `[bow, blunt, dagger, fire, water, wind, earth, holy, dark]`.
    pub defender_vulns: [f64; NUM_VULNS],
}

#[derive(Debug, Clone, Copy)]
pub struct ActionMixOut {
    pub per_action: f64,
    pub square_per_action: f64,
    pub action_ms: f64,
    pub per_second: f64,
    pub actions_per_second: f64,
    pub spell_share: f64,
    pub spell_per_action: f64,
    pub spell_square_per_action: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct ColdMobActionInput {
    pub mob: CombatView,
    pub defender: CombatView,
    pub mob_accur: f64,
    pub defender_evasion: f64,
    pub defender_max_hp: f64,
    pub defender_level: f64,
    pub reflect_dam: f64,
    pub mob_level: f64,
    pub mob_hp: f64,
    pub mob_max_hp: f64,
    pub mob_pack: f64,
    pub mob_atk_spd: f64,
    pub mob_cast_spd: f64,
    pub mob_is_bow: bool,
    pub mob_wpn_vuln_idx: u8,
    pub mob_mp: f64,
    pub mob_mp_at: f64,
    pub mob_max_mp: f64,
    pub mob_rev_mp: f64,
    pub mob_last_debuff_at: f64,
    pub mob_ai_type: u8,
    pub time: f64,
    pub impairments: TargetImpairments,
    pub target_has_vitals: bool,
    /// Defender's 9 vulnerability multipliers `[bow, blunt, dagger, fire, water, wind, earth, holy, dark]`.
    pub defender_vulns: [f64; NUM_VULNS],
}

#[derive(Debug, Clone)]
pub struct ColdMobActionOut {
    pub damage: f64,
    pub reflected: f64,
    pub delay_ms: f64,
    pub spell: bool,
    pub new_mp: f64,
    pub new_mp_at: f64,
    pub new_last_debuff_at: f64,
    pub used_skill_idx: Option<usize>,
    pub used_skill_id: u32,
    pub used_skill_reuse_until: f64,
    /// `Some(SelectedActionKind)` if a skill was cast (`None` on weapon hit).
    pub skill_kind: Option<SelectedActionKind>,
    pub buff_applied: bool,
    pub effect_landed: bool,
    pub impairment_kind: u8,
    pub impairment_until: f64,
    pub dot_applied: bool,
    pub dot_effect_name: String,
    pub dot_count: u32,
    pub dot_interval_ms: f64,
    pub dot_damage: f64,
    pub dot_landed_at: f64,
}

#[inline]
pub fn mob_attack_ms(atk_spd: f64, is_bow: bool) -> f64 {
    normal_attack_ms(atk_spd, is_bow).max(250.0)
}

#[inline]
pub fn mob_skill_cast_ms(mob_cast_spd: f64, mob_atk_spd: f64, skill: &NpcCombatSkill) -> f64 {
    let spell = (skill.flags & NPC_SKILL_FLAG_SPELL) != 0;
    let base = if skill.hit_time_ms.is_finite() && skill.hit_time_ms != 0.0 {
        skill.hit_time_ms
    } else if spell {
        1000.0
    } else {
        600.0
    };
    let speed = if spell { mob_cast_spd } else { mob_atk_spd };
    calc_skill_hit_time(base, speed, spell, false, false).max(250.0)
}

/// Control priority and a direct damage component are independent.
/// Pure poison, sleep and other effect powers are not attack power.
#[inline]
pub fn deals_direct_damage(sk: &NpcCombatSkill) -> bool {
    sk.target_kind == SKILL_TARGET_ENEMY
        && (sk.category == SKILL_CAT_DAMAGE
            || (sk.flags & NPC_SKILL_FLAG_DAMAGE_EFFECT != 0 && sk.power > 0.0))
}

/// Derive canonical `NpcDamageSkill` records and raw hit times directly from
/// process-shared `NpcCombatSkill`s, unifying `l2-matchup-core`, `l2-spot-eval-core`,
/// and `l2-cold-world-core` without duplicate JS skill packing in `WorldDataNative.js`.
pub fn derive_damage_skills(
    skills: &[NpcCombatSkill],
    mob_cast_spd: f64,
    mob_atk_spd: f64,
    mob_atk_radius: f64,
    explicit_ai: u8,
    mob_wpn_vuln_idx: u8,
) -> (bool, Vec<NpcDamageSkill>, Vec<f64>) {
    let ai_type = mob_ai_type(explicit_ai, skills, mob_atk_radius);
    let is_melee_only = mob_atk_radius < 200.0 && ai_type == CHOICE_AI_FIGHTER;
    let mut dmg_skills = Vec::new();
    let mut raw_hits = Vec::new();
    for sk in skills {
        if !deals_direct_damage(sk) {
            continue;
        }
        let spell = (sk.flags & NPC_SKILL_FLAG_SPELL) != 0;
        let vuln_idx = if spell {
            sk.vuln_idx
        } else if sk.vuln_idx == 1 {
            1
        } else if mob_wpn_vuln_idx > 0 {
            mob_wpn_vuln_idx
        } else {
            sk.vuln_idx
        };
        dmg_skills.push(NpcDamageSkill {
            spell,
            blow: !spell && (sk.flags & NPC_SKILL_FLAG_BLOW) != 0,
            rolls_magic_level: (sk.flags & NPC_SKILL_FLAG_ROLLS_MAGIC_LEVEL) != 0,
            vuln_idx,
            power: sk.power,
            cast_ms: mob_skill_cast_ms(mob_cast_spd, mob_atk_spd, sk),
            reuse_ms: sk.reuse_ms,
            chance_pct: skill_chance(sk.distance, sk.category, ai_type, CHOICE_AI_FIGHTER),
            magic_level: sk.magic_level,
            level_depend: sk.level_depend,
        });
        raw_hits.push(sk.hit_time_ms);
    }
    (is_melee_only, dmg_skills, raw_hits)
}

#[inline]
pub fn mob_ai_type(explicit_ai: u8, skills: &[NpcCombatSkill], atk_radius: f64) -> u8 {
    if skills.is_empty() {
        CHOICE_AI_FIGHTER
    } else {
        ai_type_for(explicit_ai, skills, atk_radius)
    }
}

/// Exact `ColdMobAction.meleeOnly(mob)`.
#[inline]
pub fn melee_only(atk_radius: f64, explicit_ai: u8, skills: &[NpcCombatSkill]) -> bool {
    if !(atk_radius < 200.0) {
        return false;
    }
    mob_ai_type(explicit_ai, skills, atk_radius) == CHOICE_AI_FIGHTER
}

/// Exact `ColdMobAction.reachOf(mob, fight)`.
#[inline]
pub fn reach_of(atk_radius: f64, explicit_ai: u8, skills: &[NpcCombatSkill]) -> f64 {
    let weapon = if atk_radius.is_finite() {
        atk_radius
    } else {
        0.0
    };
    if melee_only(atk_radius, explicit_ai, skills) {
        return weapon;
    }
    let mut reach = weapon;
    for sk in skills {
        if sk.raw_distance.is_finite() && sk.raw_distance > reach {
            reach = sk.raw_distance;
        }
    }
    reach
}

#[inline]
fn vuln_mul(vulns: &[f64; NUM_VULNS], vuln_idx: u8) -> f64 {
    if vuln_idx >= 1 && (vuln_idx as usize) <= NUM_VULNS {
        vulns[(vuln_idx as usize) - 1]
    } else {
        1.0
    }
}

/// Exact `ColdMobAction.actionMix(mob, target, at, fight)`.
pub fn action_mix(input: &ActionMixInput, skills: &[NpcCombatSkill]) -> ActionMixOut {
    let ai_type = mob_ai_type(input.mob_explicit_ai, skills, input.mob_atk_radius);
    let melee_ms = mob_attack_ms(input.mob_atk_spd, input.mob_is_bow);
    let hc = expected_hit_chance(input.mob_accur, input.defender_evasion);
    let melee_modifier = vuln_mul(&input.defender_vulns, input.mob_wpn_vuln_idx);
    let critical = (input.mob.crit_rate.max(0.0) / 1000.0).min(1.0);
    let reflect = if input.mob_is_bow {
        0.0
    } else {
        input.reflect_dam
    };

    let eval_melee = |crit_rate: f64| -> f64 {
        let mut att = input.mob;
        att.crit_rate = crit_rate;
        let dmg = expected_melee(
            &att,
            &input.defender,
            false,
            true,
            input.mob_is_bow,
            melee_modifier,
            1.0,
        );
        melee_reflection(dmg, reflect, input.defender_max_hp, input.mob_is_bow).damage
    };
    let plain = eval_melee(0.0);
    let crit = eval_melee(1000.0);
    let p_atk_rnd = if input.mob.p_atk_rnd.is_finite() {
        input.mob.p_atk_rnd
    } else {
        0.0
    };
    let spread = 1.0 + (p_atk_rnd * p_atk_rnd) / 3.0 / 10000.0;

    let mut left = 1.0_f64;
    let mut mean = 0.0_f64;
    let mut square = 0.0_f64;
    let mut ms = 0.0_f64;
    let mut spell_damage = 0.0_f64;
    let mut spell_square = 0.0_f64;

    for sk in skills {
        if !deals_direct_damage(sk) {
            continue;
        }
        let spell = (sk.flags & NPC_SKILL_FLAG_SPELL) != 0;
        if spell && (!input.defender_has_m_def || !(input.defender.m_def > 0.0)) {
            continue;
        }
        let cast_ms = mob_skill_cast_ms(input.mob_cast_spd, input.mob_atk_spd, sk);
        let ch = skill_chance(sk.distance, sk.category, ai_type, CHOICE_AI_FIGHTER) / 100.0;
        let share = left * ch.min((melee_ms + cast_ms) / sk.reuse_ms);
        let skill_mod = if spell {
            vuln_mul(&input.defender_vulns, sk.vuln_idx)
        } else {
            // Exact HitRules.weaponVulnStat precedence: trait 'bow' > mob weapon > trait 'dagger'.
            let idx = if sk.vuln_idx == 1 {
                1
            } else if input.mob_wpn_vuln_idx > 0 {
                input.mob_wpn_vuln_idx
            } else {
                sk.vuln_idx
            };
            vuln_mul(&input.defender_vulns, idx)
        };
        let base_each = if spell {
            expected_magic_skill(&input.mob, &input.defender, sk.power, false, false, skill_mod)
        } else {
            expected_physical_skill(
                &input.mob,
                &input.defender,
                sk.power,
                (sk.flags & NPC_SKILL_FLAG_BLOW) != 0,
                false,
                true,
                input.mob_is_bow,
                0.0,
                skill_mod,
                1.0,
            )
        };
        let lands = if (sk.flags & NPC_SKILL_FLAG_ROLLS_MAGIC_LEVEL) != 0 {
            magic_level_chance(
                input.mob_level,
                input.defender_level,
                sk.magic_level,
                sk.level_depend,
            ) / 100.0
        } else {
            1.0
        };
        let each = input.mob_pack * base_each * lands;
        mean += share * each;
        square += share * each * each;
        ms += share * cast_ms;
        left -= share;
        if spell {
            spell_damage += share * each;
            spell_square += share * each * each;
        }
    }

    mean += left * hc * ((1.0 - critical) * plain + critical * crit);
    square += left * hc * ((1.0 - critical) * plain * plain + critical * crit * crit) * spread;
    ms += left * melee_ms;

    ActionMixOut {
        per_action: mean,
        square_per_action: square,
        action_ms: ms,
        per_second: mean / ms * 1000.0,
        actions_per_second: 1000.0 / ms,
        spell_share: if mean > 0.0 { spell_damage / mean } else { 0.0 },
        spell_per_action: spell_damage,
        spell_square_per_action: spell_square,
    }
}

/// Exact `ColdMobAction.coldMobAction(mob, fight, target, { time, at, rng, mobHp, pAtk })`.
///
/// `cooldown_until(skill_id)` returns the fight time until which `skill_id` is on cooldown
/// (`<= time` or `0.0` if ready). `has_buff(effect_name)` returns true if the mob already holds it.
/// `read_target_resist(skill)` returns `Some((resist_add, vuln_mul, optional_target_base_stat))`
/// only when a control/debuff/DoT skill actually needs resistance lookup (lazy, zero work on
/// melee/damage). Returning `None` aborts the effect roll immediately without drawing from `rng`.
pub fn cold_mob_action<R, FCd, FBuff, FResist>(
    input: &ColdMobActionInput,
    skills: &[NpcCombatSkill],
    mut cooldown_until: FCd,
    mut has_buff: FBuff,
    mut read_target_resist: FResist,
    rng: &mut R,
) -> ColdMobActionOut
where
    R: ColdRng,
    FCd: FnMut(u32) -> f64,
    FBuff: FnMut(&str) -> bool,
    FResist: FnMut(&NpcCombatSkill) -> Option<(f64, f64, Option<f64>)>,
{
    let melee_ms = mob_attack_ms(input.mob_atk_spd, input.mob_is_bow);
    let mut mp = input.mob_mp;
    let mut mp_at = input.mob_mp_at;
    let mut last_debuff_at = input.mob_last_debuff_at;

    if !skills.is_empty() {
        if input.time > mp_at && mp < input.mob_max_mp {
            mp = input
                .mob_max_mp
                .min(mp + input.mob_rev_mp * (input.time - mp_at) / REGEN_TICK_MS);
        }
        mp_at = mp_at.max(input.time);
    }

    let choice = if !skills.is_empty() {
        let debuff_ready = input.time - last_debuff_at >= DEBUFF_GAP_MS;
        let time = input.time;
        select_skill(
            skills,
            input.mob_hp,
            input.mob_max_hp,
            true,
            input.impairments,
            input.mob_ai_type,
            CHOICE_AI_FIGHTER,
            debuff_ready,
            |sk| mp >= sk.consumed_mp && !(cooldown_until(sk.self_id) > time),
            |eff| has_buff(eff),
            rng,
        )
    } else {
        None
    };

    let Some((skill_idx, kind)) = choice else {
        let melee_mod = vuln_mul(&input.defender_vulns, input.mob_wpn_vuln_idx);
        let raw_dmg = if hit_succeeds(input.mob_accur, input.defender_evasion, rng) {
            melee(
                &input.mob,
                &input.defender,
                false,
                true,
                input.mob_is_bow,
                melee_mod,
                0.0,
                rng,
            )
            .damage
        } else {
            0.0
        };
        let reflect = if input.mob_is_bow || raw_dmg <= 0.0 {
            0.0
        } else {
            input.reflect_dam
        };
        let refl = melee_reflection(raw_dmg, reflect, input.defender_max_hp, input.mob_is_bow);
        return ColdMobActionOut {
            damage: refl.damage,
            reflected: refl.reflected,
            delay_ms: melee_ms,
            spell: false,
            new_mp: mp,
            new_mp_at: mp_at,
            new_last_debuff_at: last_debuff_at,
            used_skill_idx: None,
            used_skill_id: 0,
            used_skill_reuse_until: 0.0,
            skill_kind: None,
            buff_applied: false,
            effect_landed: false,
            impairment_kind: IMPAIRMENT_NONE,
            impairment_until: 0.0,
            dot_applied: false,
            dot_effect_name: String::new(),
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            dot_landed_at: 0.0,
        };
    };

    let sk = &skills[skill_idx];
    let spell = (sk.flags & NPC_SKILL_FLAG_SPELL) != 0;
    mp -= sk.consumed_mp;
    let reuse_until =
        input.time + crate::fight_loop::npc_skill_reuse_ms(sk.reuse_ms.round() as i64) as f64;
    let cast_ms = mob_skill_cast_ms(input.mob_cast_spd, input.mob_atk_spd, sk);

    let mut damage = 0.0_f64;
    let mut buff_applied = false;
    let mut effect_landed = false;
    let mut impairment_kind = IMPAIRMENT_NONE;
    let mut impairment_until = 0.0_f64;
    let mut dot_applied = false;
    let mut dot_effect_name = String::new();
    let mut dot_count = 0_u32;
    let mut dot_interval_ms = 0.0_f64;
    let mut dot_damage = 0.0_f64;
    let mut dot_landed_at = 0.0_f64;

    let direct = deals_direct_damage(sk);
    if direct {
        let level_ok = !spell
            || (sk.flags & NPC_SKILL_FLAG_ROLLS_MAGIC_LEVEL) == 0
            || magic_level_lands(
                input.mob_level,
                input.defender_level,
                sk.magic_level,
                sk.level_depend,
                rng,
            );
        if level_ok {
            let skill_mod = if spell {
                vuln_mul(&input.defender_vulns, sk.vuln_idx)
            } else {
                let idx = if sk.vuln_idx == 1 {
                    1
                } else if input.mob_wpn_vuln_idx > 0 {
                    input.mob_wpn_vuln_idx
                } else {
                    sk.vuln_idx
                };
                vuln_mul(&input.defender_vulns, idx)
            };
            let one = if spell {
                magic_skill(
                    &input.mob,
                    &input.defender,
                    sk.power,
                    false,
                    false,
                    skill_mod,
                    rng,
                )
                .damage
            } else {
                physical_skill(
                    &input.mob,
                    &input.defender,
                    sk.power,
                    (sk.flags & NPC_SKILL_FLAG_BLOW) != 0,
                    false,
                    true,
                    input.mob_is_bow,
                    0.0,
                    skill_mod,
                    rng,
                )
                .damage
            };
            damage = input.mob_pack * one;
        }
    }
    match kind {
        SelectedActionKind::Buff => buff_applied = true,
        SelectedActionKind::Damage => {}
        _ => {
            if kind == SelectedActionKind::Debuff {
                last_debuff_at = input.time;
            }
            let imp = match kind {
                SelectedActionKind::HardControl | SelectedActionKind::Sleep => IMPAIRMENT_DISABLED,
                SelectedActionKind::Root => IMPAIRMENT_ROOTED,
                SelectedActionKind::Mute => IMPAIRMENT_SILENCED,
                _ => IMPAIRMENT_NONE,
            };
            let has_imp = imp != IMPAIRMENT_NONE && sk.duration_ms > 0.0;
            let has_dot = input.target_has_vitals && (sk.flags & NPC_SKILL_FLAG_HAS_DOT) != 0;
            if (has_imp || has_dot) && !rng.aborted() {
                if let Some((res_add, vuln_m, target_base_stat)) = read_target_resist(sk) {
                    let resist_mod = trait_resist_modifier(res_add, vuln_m);
                    let chance = effect_land_chance(
                        sk.base_land_rate,
                        spell,
                        input.mob.m_atk,
                        input.defender.m_def,
                        false,
                        false,
                        false,
                        input.mob_level,
                        input.defender_level,
                        sk.magic_level,
                        sk.eff_level_depend,
                        resist_mod,
                        sk.resist_stat_code,
                        target_base_stat,
                    );
                    let roll = rng.next_f64();
                    if chance > 0.0 && chance >= roll * 100.0 {
                        effect_landed = true;
                        if has_imp {
                            let dur = if kind == SelectedActionKind::Sleep {
                                sk.duration_ms.min(melee_ms)
                            } else {
                                sk.duration_ms
                            };
                            impairment_kind = imp;
                            impairment_until = input.time + cast_ms + dur;
                        }
                        if has_dot {
                            dot_applied = true;
                            dot_effect_name = sk.effect_name.clone();
                            dot_count = sk.dot_count;
                            dot_interval_ms = sk.dot_interval_ms;
                            dot_damage = sk.dot_damage;
                            dot_landed_at = input.time + cast_ms;
                        }
                    }
                }
            }
        }
    }

    ColdMobActionOut {
        damage,
        reflected: 0.0,
        delay_ms: cast_ms,
        spell: spell && direct,
        new_mp: mp,
        new_mp_at: mp_at,
        new_last_debuff_at: last_debuff_at,
        used_skill_idx: Some(skill_idx),
        used_skill_id: sk.self_id,
        used_skill_reuse_until: reuse_until,
        skill_kind: Some(kind),
        buff_applied,
        effect_landed,
        impairment_kind,
        impairment_until,
        dot_applied,
        dot_effect_name,
        dot_count,
        dot_interval_ms,
        dot_damage,
        dot_landed_at,
    }
}
