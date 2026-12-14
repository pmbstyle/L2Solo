use l2_matchup_core::{
    calc_magic_success_rate, expected_hit_chance, expected_magic_skill, expected_melee,
    expected_physical_skill, melee_reflection_damage, CombatView, CompiledProfileSet, NpcCatalog,
    NUM_VULNS,
};
use l2_world_data::{NpcEntry, StaticWorldData};
use std::collections::HashMap;

pub const MAX_PULL_SIZE: usize = 32;
pub const MAX_SIM_SKILLS: usize = 32;
pub const MAX_FIGHT_STEPS: usize = 256;
pub const MAX_CACHE_ENTRIES: usize = 65_536;
pub const MAX_DROP_STREAMS: usize = 512;

pub const SHOT_NONE: u8 = 0;
pub const SHOT_PLAIN: u8 = 1;
pub const SHOT_BLESSED: u8 = 2;

#[derive(Debug, Clone, Copy)]
pub struct SimSkill {
    pub magic: bool,
    pub blow: bool,
    pub area: bool,
    pub undead_only: bool,
    pub rolls_magic_level: bool,
    pub vuln_idx: u8, // 0 = none, 1..=NUM_VULNS
    pub power: f64,
    pub mp_cost: f64,
    pub cast_ms: f64,
    pub reuse_ms: f64,
    pub skill_crit_rate: f64,
    pub blow_land_chance: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub drain_ratio: f64,
    pub shots_per_cast: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct PetSpec {
    pub max_hp: f64,
    pub attacker: CombatView,
    pub defender: CombatView,
    pub accuracy: f64,
    pub evasion: f64,
    pub swing_ms: f64,
    pub heal_amount: f64,
    pub heal_mp: f64,
    pub heal_cast_ms: f64,
    pub heal_reuse_ms: f64,
    pub tanks_pull: bool,
}

#[derive(Debug, Clone)]
pub struct BotCombatSpec {
    pub level: f64,
    pub max_hp: f64,
    pub max_mp: f64,
    pub attacker: CombatView,
    pub defender: CombatView,
    pub accuracy: f64,
    pub evasion: f64,
    pub normal_swing_ms: f64,
    pub normal_mp_per_swing: f64,
    pub hp_regen_stand_per_s: f64,
    pub mp_regen_stand_per_s: f64,
    pub hp_regen_sit_per_s: f64,
    pub mp_regen_sit_per_s: f64,
    pub sits_for_mana: bool,
    pub is_bow: bool,
    pub is_mage: bool,
    pub shot_mode: u8,
    pub use_soulshot: bool,
    pub use_spiritshot: bool,
    pub use_blessed: bool,
    pub shots_per_hit: f64,
    pub weapon_vuln_idx: u8,
    pub reflect_dam: f64,
    pub reach: f64,
    pub absorb_dam: f64,
    pub potion_heal: f64,
    pub potion_threshold_ratio: f64,
    pub potion_cooldown_s: f64,
    pub buff_mp_per_hour: f64,
    pub buff_time_s_per_hour: f64,
    pub undead_damage_mul: f64,
    pub skills: Vec<SimSkill>,
    pub pet: Option<PetSpec>,
}

#[derive(Debug, Clone, Copy)]
pub struct MobSpec {
    pub npc_id: u32,
    pub level: f64,
    pub max_hp: f64,
    pub attacker: CombatView,
    pub defender: CombatView,
    pub accuracy: f64,
    pub evasion: f64,
    pub melee_ms: f64,
    pub is_bow: bool,
    pub undead: bool,
    pub melee_only: bool,
    pub atk_radius: f64,
    pub run_spd: f64,
    pub vuln: [f64; NUM_VULNS],
    pub spell_share: f64,
    pub spell_power: f64,
    pub spell_cast_ms: f64,
    pub spell_magic_level: f64,
    pub spell_level_depend: f64,
    pub exp: f64,
    pub sp: f64,
    pub adena_avg: f64,
    pub loot_avg: f64,
    pub spawn_cap_kph: f64,
    pub pull_size: u16,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FightEvalResult {
    pub kph: f64,
    pub busy_share: f64,
    pub deaths_per_hour: f64,
    pub fight_s: f64,
    pub rest_s: f64,
    pub taken_per_kill: f64,
    pub spell_taken_per_kill: f64,
    pub hp_lost_per_kill: f64,
    pub mp_lost_per_kill: f64,
    pub combat_mp_surplus_per_kill: f64,
    pub shots_per_kill: f64,
    pub potions_per_kill: f64,
    pub exp_per_hour: f64,
    pub sp_per_hour: f64,
    pub adena_per_hour: f64,
    pub loot_per_hour: f64,
    pub survived: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct DropStream {
    pub chance_per_kill: f64,
    pub stackable: bool,
    pub is_spoil: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct SpotSpeciesEntry {
    pub weight: f64,
    pub admitted: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SpotEvalRow {
    pub kph: f64,
    pub deaths_per_hour: f64,
    pub exp_per_hour: f64,
    pub sp_per_hour: f64,
    pub adena_per_hour: f64,
    pub loot_per_hour: f64,
    pub shots_per_hour: f64,
    pub potions_per_hour: f64,
    pub stacks_per_hour: f64,
    pub busy_share: f64,
    pub fight_s_per_kill: f64,
    pub rest_s_per_kill: f64,
    pub taken_per_kill: f64,
    pub spell_taken_per_kill: f64,
}

#[inline]
fn finite_nonneg(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn finite_pos(v: f64, min_val: f64) -> f64 {
    if v.is_finite() && v > min_val {
        v
    } else {
        min_val
    }
}

#[inline]
fn finite_clamp(v: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

#[inline]
fn vuln_mod(vuln: &[f64; NUM_VULNS], idx: u8) -> f64 {
    if idx == 0 || (idx as usize) > NUM_VULNS {
        return 1.0;
    }
    let v = vuln[(idx - 1) as usize];
    if v.is_finite() && v > 0.0 {
        v
    } else {
        1.0
    }
}

#[inline]
fn sanitize_view(view: CombatView) -> CombatView {
    CombatView {
        p_atk: finite_nonneg(view.p_atk),
        p_atk_rnd: finite_nonneg(view.p_atk_rnd),
        m_atk: finite_nonneg(view.m_atk),
        crit_rate: finite_nonneg(view.crit_rate),
        crit_damage_mul: if view.crit_damage_mul.is_finite() && view.crit_damage_mul > 0.0 {
            view.crit_damage_mul
        } else {
            1.0
        },
        crit_damage_add: finite_nonneg(view.crit_damage_add),
        m_crit_rate: finite_nonneg(view.m_crit_rate),
        p_def: finite_pos(view.p_def, 1.0),
        m_def: finite_pos(view.m_def, 1.0),
        shield_p_def: finite_nonneg(view.shield_p_def),
        shield_rate: finite_nonneg(view.shield_rate),
        dex: finite_nonneg(view.dex),
    }
}

/// Exact analytical expected distinct inventory stacks occupied per hour.
///
/// Uses exact Poisson occupancy `1 - exp(-lambda * H)` for stackable items and
/// linear `lambda * H` for non-stackable equipment drops, remaining exact at any
/// progression rate `x1..x100`.
pub fn expected_stacks_per_hour(
    kph: f64,
    streams: &[DropStream],
    rate_drop: f64,
    rate_spoil: f64,
    deep_blue_factor: f64,
    hours: f64,
) -> f64 {
    if !kph.is_finite()
        || kph <= 0.0
        || !hours.is_finite()
        || hours <= 0.0
        || !rate_drop.is_finite()
        || rate_drop < 0.0
        || !rate_spoil.is_finite()
        || rate_spoil < 0.0
        || !deep_blue_factor.is_finite()
        || deep_blue_factor <= 0.0
    {
        return 0.0;
    }
    let db = finite_clamp(deep_blue_factor, 0.0, 1.0, 0.0);
    let mut total = 0.0;
    for stream in streams.iter().take(MAX_DROP_STREAMS) {
        let p_base = finite_nonneg(stream.chance_per_kill);
        if p_base <= 0.0 {
            continue;
        }
        let rate = if stream.is_spoil {
            rate_spoil
        } else {
            rate_drop
        };
        let eff_chance = finite_clamp(p_base * rate * db, 0.0, 1.0, 0.0);
        let lambda_h = kph * eff_chance * hours;
        if lambda_h.is_nan() || lambda_h <= 0.0 {
            continue;
        }
        if stream.stackable {
            total += 1.0 - (-lambda_h).exp();
        } else if lambda_h.is_finite() && (total + lambda_h).is_finite() {
            total += lambda_h;
        } else {
            return f64::MAX;
        }
    }
    total
}

/// Deterministic expected-value single-fight simulator (zero RNG).
///
/// Evaluates a solo bot fighting a pull of `mob.pull_size` identical monsters using
/// `l2-matchup-core` expected hit/skill/magic formulas in-process (zero FFI hops),
/// discrete cooldown & MP-aware skill rotations, optional pet tanking & pet heals,
/// mob physical/spell counter-attacks, healing potions, and exact post-fight HP/MP
/// recovery cycles.
pub fn simulate_expected_fight(bot: &BotCombatSpec, mob: &MobSpec) -> FightEvalResult {
    let max_hp = finite_pos(bot.max_hp, 1.0);
    let max_mp = finite_nonneg(bot.max_mp);
    let mob_max_hp = finite_nonneg(mob.max_hp);
    if mob_max_hp <= 0.0 || mob.pull_size == 0 || !bot.level.is_finite() || !mob.level.is_finite() {
        return FightEvalResult::default();
    }
    let pull = (mob.pull_size as usize).min(MAX_PULL_SIZE);
    let bot_atk = sanitize_view(bot.attacker);
    let bot_def = sanitize_view(bot.defender);
    let mob_atk = sanitize_view(mob.attacker);
    let mob_def = sanitize_view(mob.defender);

    let undead_mul = if mob.undead && bot.undead_damage_mul.is_finite() && bot.undead_damage_mul > 0.0 {
        bot.undead_damage_mul
    } else {
        1.0
    };
    let use_soulshot = bot.use_soulshot;
    let use_spiritshot = bot.use_spiritshot;
    let use_blessed = bot.use_blessed;
    let absorb_ratio = if !bot.is_mage && !bot.is_bow {
        finite_clamp(bot.absorb_dam, 0.0, 100.0, 0.0) / 100.0
    } else {
        0.0
    };
    let opening_s = if mob.melee_only
        && bot.reach.is_finite()
        && mob.atk_radius.is_finite()
        && bot.reach > mob.atk_radius
        && mob.run_spd.is_finite()
        && mob.run_spd > 0.0
    {
        ((bot.reach - mob.atk_radius) / mob.run_spd).min(30.0)
    } else {
        0.0
    };

    // Precompute normal weapon hit expected damage.
    let normal_hit_chance = expected_hit_chance(bot.accuracy, mob.evasion);
    let normal_mod = vuln_mod(&mob.vuln, bot.weapon_vuln_idx) * undead_mul;
    let normal_dmg = finite_nonneg(expected_melee(
        &bot_atk,
        &mob_def,
        use_soulshot,
        bot.is_bow,
        normal_mod,
        normal_hit_chance,
    ));
    let normal_swing_s = finite_pos(bot.normal_swing_ms, 100.0) / 1000.0;
    let normal_mp = finite_nonneg(bot.normal_mp_per_swing);
    let normal_shots = if use_soulshot {
        finite_nonneg(bot.shots_per_hit)
    } else {
        0.0
    };

    // Precompute active skill expected damages (capped at MAX_SIM_SKILLS).
    let skill_count = bot.skills.len().min(MAX_SIM_SKILLS);
    let mut skill_dmg = [0.0f64; MAX_SIM_SKILLS];
    let mut skill_cast_s = [1.0f64; MAX_SIM_SKILLS];
    let mut skill_reuse_s = [0.0f64; MAX_SIM_SKILLS];
    let mut skill_cd_ready = [0.0f64; MAX_SIM_SKILLS];
    for (i, sk) in bot.skills.iter().take(skill_count).enumerate() {
        if sk.undead_only && !mob.undead {
            continue;
        }
        let s_mod = vuln_mod(&mob.vuln, sk.vuln_idx) * undead_mul;
        let cast_s = finite_pos(sk.cast_ms, 100.0) / 1000.0;
        skill_cast_s[i] = cast_s;
        skill_reuse_s[i] = finite_nonneg(sk.reuse_ms) / 1000.0;
        let dmg = if sk.magic {
            let land = if sk.rolls_magic_level {
                calc_magic_success_rate(bot.level, mob.level, sk.magic_level, sk.level_depend) / 100.0
            } else {
                1.0
            };
            expected_magic_skill(
                &bot_atk,
                &mob_def,
                finite_nonneg(sk.power),
                use_spiritshot,
                use_blessed,
                s_mod,
            ) * land
        } else {
            let land = if sk.blow {
                finite_clamp(sk.blow_land_chance, 0.0, 1.0, 0.0)
            } else {
                1.0
            };
            expected_physical_skill(
                &bot_atk,
                &mob_def,
                finite_nonneg(sk.power),
                sk.blow,
                bot.is_bow,
                use_soulshot,
                finite_nonneg(sk.skill_crit_rate),
                land,
                s_mod,
            )
        };
        skill_dmg[i] = finite_nonneg(dmg);
    }

    // Precompute mob expected physical + spell DPS against a given defender view.
    let spell_share = finite_clamp(mob.spell_share, 0.0, 1.0, 0.0);
    let mob_melee_s = finite_pos(mob.melee_ms, 100.0) / 1000.0;
    let mob_spell_s = finite_pos(mob.spell_cast_ms, 100.0) / 1000.0;
    let mob_spell_land = calc_magic_success_rate(
        mob.level,
        bot.level,
        mob.spell_magic_level,
        mob.spell_level_depend,
    ) / 100.0;
    let compute_mob_dps = |target_def: &CombatView, target_evasion: f64, reflect_pct: f64| -> (f64, f64) {
        let m_hit = expected_hit_chance(mob.accuracy, target_evasion);
        let raw_phys = expected_melee(&mob_atk, target_def, false, mob.is_bow, 1.0, m_hit);
        let net_phys = melee_reflection_damage(raw_phys, reflect_pct, mob.is_bow);
        let phys_dps = (1.0 - spell_share) * (net_phys / mob_melee_s);
        let spell_dps = if spell_share > 0.0 && mob.spell_power > 0.0 {
            let raw_spell = expected_magic_skill(
                &mob_atk,
                target_def,
                finite_nonneg(mob.spell_power),
                false,
                false,
                1.0,
            ) * mob_spell_land;
            spell_share * (raw_spell / mob_spell_s)
        } else {
            0.0
        };
        (finite_nonneg(phys_dps), finite_nonneg(spell_dps))
    };

    let (mob_phys_dps_bot, mob_spell_dps_bot) =
        compute_mob_dps(&bot_def, bot.evasion, finite_nonneg(bot.reflect_dam));

    // Optional pet setup.
    let mut pet_hp = 0.0f64;
    let mut pet_max_hp = 0.0f64;
    let mut pet_dps = 0.0f64;
    let mut mob_phys_dps_pet = 0.0f64;
    let mut mob_spell_dps_pet = 0.0f64;
    let mut pet_heal_ready = 0.0f64;
    let pet_tanks = bot.pet.as_ref().is_some_and(|p| p.tanks_pull && p.max_hp > 0.0);
    if let Some(pet) = &bot.pet {
        pet_max_hp = finite_nonneg(pet.max_hp);
        pet_hp = pet_max_hp;
        if pet_max_hp > 0.0 {
            let p_atk = sanitize_view(pet.attacker);
            let p_def = sanitize_view(pet.defender);
            let p_hit = expected_hit_chance(pet.accuracy, mob.evasion);
            let p_swing = finite_pos(pet.swing_ms, 100.0) / 1000.0;
            pet_dps = finite_nonneg(
                expected_melee(&p_atk, &mob_def, false, false, undead_mul, p_hit) / p_swing,
            );
            let (pp, ps) = compute_mob_dps(&p_def, pet.evasion, 0.0);
            mob_phys_dps_pet = pp;
            mob_spell_dps_pet = ps;
        }
    }

    // Fight state.
    let mut mob_hps = [0.0f64; MAX_PULL_SIZE];
    for hp in mob_hps.iter_mut().take(pull) {
        *hp = mob_max_hp;
    }
    let mut bot_hp = max_hp;
    let mut min_bot_hp = max_hp;
    // Melee fighters that do not sit for MP cannot sustain full-bar skill dumps
    // every single short fight; start them from 0 MP so active skills fire only
    // as standing MP regen earns them over the fight.
    let starts_at_zero_mp = !bot.is_mage && !bot.sits_for_mana && !bot.is_bow;
    let start_mp = if starts_at_zero_mp { 0.0 } else { max_mp };
    let mut bot_mp = start_mp;
    let mut elapsed_s = 0.0f64;
    let mut total_taken = 0.0f64;
    let mut total_spell_taken = 0.0f64;
    let mut total_shots = 0.0f64;
    let mut total_potions = 0.0f64;
    let mut next_potion_s = 0.0f64;

    let stand_hp_regen = finite_nonneg(bot.hp_regen_stand_per_s);
    let stand_mp_regen = finite_nonneg(bot.mp_regen_stand_per_s);
    let sit_hp_regen = finite_nonneg(bot.hp_regen_sit_per_s);
    let sit_mp_regen = finite_nonneg(bot.mp_regen_sit_per_s);
    let pot_heal = finite_nonneg(bot.potion_heal);
    let pot_ratio = finite_clamp(bot.potion_threshold_ratio, 0.0, 0.99, 0.0);
    let pot_cd = finite_pos(bot.potion_cooldown_s, 0.5);

    for _ in 0..MAX_FIGHT_STEPS {
        let mut living = 0usize;
        let mut primary_idx = 0usize;
        let mut found_primary = false;
        for (idx, &hp) in mob_hps.iter().take(pull).enumerate() {
            if hp > 0.0 {
                living += 1;
                if !found_primary {
                    primary_idx = idx;
                    found_primary = true;
                }
            }
        }
        if living == 0 {
            break;
        }

        // 1. Check pet heal priority when pet is tanking and injured.
        let mut did_pet_heal = false;
        let mut step_dt = normal_swing_s;
        if let Some(pet) = &bot.pet {
            if pet_tanks
                && pet_hp > 0.0
                && pet_hp <= pet_max_hp * 0.65
                && pet.heal_amount > 0.0
                && elapsed_s >= pet_heal_ready
                && bot_mp >= finite_nonneg(pet.heal_mp)
            {
                let h_cast = finite_pos(pet.heal_cast_ms, 100.0) / 1000.0;
                step_dt = h_cast;
                bot_mp -= finite_nonneg(pet.heal_mp);
                pet_hp = (pet_hp + finite_nonneg(pet.heal_amount)).min(pet_max_hp);
                pet_heal_ready = elapsed_s + h_cast + finite_nonneg(pet.heal_reuse_ms) / 1000.0;
                did_pet_heal = true;
            }
        }

        if !did_pet_heal {
            // 2. Pick highest effective-DPS available action (active skill vs normal attack).
            let normal_eff_dps = if bot_mp >= normal_mp {
                normal_dmg / normal_swing_s
            } else {
                0.0
            };
            let mut best_skill: Option<usize> = None;
            let mut best_dps = normal_eff_dps;
            let mut best_magic_skill: Option<usize> = None;
            let mut best_magic_dps = 0.0f64;
            let mut soonest_magic_wait = f64::INFINITY;
            for i in 0..skill_count {
                let sk = &bot.skills[i];
                let cost = finite_nonneg(sk.mp_cost);
                if skill_dmg[i] <= 0.0 || bot_mp < cost {
                    continue;
                }
                if elapsed_s < skill_cd_ready[i] {
                    if bot.is_mage && sk.magic {
                        let wait = skill_cd_ready[i] - elapsed_s;
                        if wait < soonest_magic_wait {
                            soonest_magic_wait = wait;
                        }
                    }
                    continue;
                }
                let mult = if sk.area { living as f64 } else { 1.0 };
                let dps = (skill_dmg[i] * mult) / skill_cast_s[i];
                if bot.is_mage && sk.magic && dps > best_magic_dps {
                    best_magic_dps = dps;
                    best_magic_skill = Some(i);
                }
                if dps > best_dps {
                    best_dps = dps;
                    best_skill = Some(i);
                }
            }
            // Mages prefer their highest-DPS ready nuke over swinging a staff when MP allows,
            // without letting a weak nuke lower the threshold for unrelated physical skills.
            let chosen_skill = if bot.is_mage && best_magic_skill.is_some() {
                best_magic_skill
            } else {
                best_skill
            };

            if let Some(si) = chosen_skill {
                let sk = &bot.skills[si];
                step_dt = skill_cast_s[si];
                bot_mp = (bot_mp - finite_nonneg(sk.mp_cost)).max(0.0);
                skill_cd_ready[si] = elapsed_s + step_dt + skill_reuse_s[si];
                let shots = if sk.magic {
                    if use_spiritshot || use_blessed {
                        finite_nonneg(sk.shots_per_cast).max(1.0)
                    } else {
                        0.0
                    }
                } else if use_soulshot {
                    finite_nonneg(sk.shots_per_cast).max(normal_shots)
                } else {
                    0.0
                };
                total_shots += shots;
                let dmg = skill_dmg[si];
                let dealt = if sk.area {
                    let mut sum = 0.0;
                    for hp in mob_hps.iter_mut().take(pull) {
                        if *hp > 0.0 {
                            let hit = dmg.min(*hp);
                            *hp -= hit;
                            sum += hit;
                        }
                    }
                    sum
                } else {
                    let hit = dmg.min(mob_hps[primary_idx]);
                    mob_hps[primary_idx] -= hit;
                    hit
                };
                let drain = finite_clamp(sk.drain_ratio, 0.0, 1.0, 0.0);
                if drain > 0.0 && dealt > 0.0 {
                    bot_hp = (bot_hp + dealt * drain).min(max_hp);
                }
            } else if bot.is_mage
                && soonest_magic_wait.is_finite()
                && soonest_magic_wait > 0.0
                && !(bot_mp >= normal_mp && normal_dmg > 0.0 && mob_hps[primary_idx] <= normal_dmg * 2.0)
            {
                // Nuker waits for its next affordable spell reuse instead of walking in to staff-melee,
                // except when the target is already low enough to finish cleanly with a staff swing.
                step_dt = soonest_magic_wait.min(10.0);
            } else if bot_mp >= normal_mp && normal_dmg > 0.0 {
                step_dt = normal_swing_s;
                bot_mp = (bot_mp - normal_mp).max(0.0);
                total_shots += normal_shots;
                let dealt = normal_dmg.min(mob_hps[primary_idx]);
                mob_hps[primary_idx] -= dealt;
                if absorb_ratio > 0.0 && dealt > 0.0 {
                    bot_hp = (bot_hp + dealt * absorb_ratio).min(max_hp);
                }
            } else if normal_dmg > 0.0
                && normal_mp > 0.0
                && bot_mp < normal_mp
                && normal_mp <= max_mp
                && stand_mp_regen > 0.0
            {
                // Bow user waiting for standing MP regen to pay next shot.
                step_dt = ((normal_mp - bot_mp) / stand_mp_regen).clamp(0.1, 10.0);
            } else if pet_hp <= 0.0 || pet_dps <= 0.0 {
                // Zero damage possible from both bot and pet -> cannot kill mob.
                return FightEvalResult {
                    survived: false,
                    fight_s: elapsed_s.max(normal_swing_s),
                    ..FightEvalResult::default()
                };
            }
        }

        // Pet melee contribution over step_dt.
        if pet_hp > 0.0 && pet_dps > 0.0 {
            let mut rem = pet_dps * step_dt;
            for hp in mob_hps.iter_mut().take(pull) {
                if *hp > 0.0 && rem > 0.0 {
                    let hit = rem.min(*hp);
                    *hp -= hit;
                    rem -= hit;
                }
            }
        }

        // Count mobs still alive after the strike; a killing blow ends the fight
        // after accounting for the killing action's own swing/cast duration, with
        // no post-death retaliation or recovery swing (BackgroundResolver.js).
        let living_after = mob_hps.iter().take(pull).filter(|&&hp| hp > 0.0).count();
        if living_after == 0 {
            elapsed_s += step_dt;
            bot_hp = (bot_hp + stand_hp_regen * step_dt).min(max_hp);
            bot_mp = (bot_mp + stand_mp_regen * step_dt).min(max_mp);
            break;
        }
        let active_mobs = 0.5 * (living as f64 + living_after as f64);

        // Mob retaliation over step_dt (accounting for ranged opening distance against melee-only mobs).
        let retal_dt = ((elapsed_s + step_dt) - opening_s).clamp(0.0, step_dt);
        if active_mobs > 0.0 && retal_dt > 0.0 {
            if pet_tanks && pet_hp > 0.0 {
                let inc_pet = (mob_phys_dps_pet + mob_spell_dps_pet) * active_mobs * retal_dt;
                if inc_pet <= pet_hp {
                    pet_hp -= inc_pet;
                } else {
                    let overflow_ratio = if !inc_pet.is_finite() {
                        1.0
                    } else {
                        ((inc_pet - pet_hp) / inc_pet.max(1e-9)).clamp(0.0, 1.0)
                    };
                    pet_hp = 0.0;
                    let phys_spill = finite_nonneg(mob_phys_dps_bot * active_mobs * retal_dt * overflow_ratio);
                    let spell_spill = finite_nonneg(mob_spell_dps_bot * active_mobs * retal_dt * overflow_ratio);
                    total_taken += phys_spill + spell_spill;
                    total_spell_taken += spell_spill;
                    bot_hp -= phys_spill + spell_spill;
                }
            } else {
                let phys_in = finite_nonneg(mob_phys_dps_bot * active_mobs * retal_dt);
                let spell_in = finite_nonneg(mob_spell_dps_bot * active_mobs * retal_dt);
                total_taken += phys_in + spell_in;
                total_spell_taken += spell_in;
                bot_hp -= phys_in + spell_in;
            }
        }
        if bot_hp < min_bot_hp {
            min_bot_hp = bot_hp;
        }

        elapsed_s += step_dt;

        if bot_hp <= 0.0 {
            let fight_s = elapsed_s.max(0.1);
            return FightEvalResult {
                kph: 0.0,
                busy_share: 1.0,
                deaths_per_hour: 3600.0 / fight_s,
                fight_s,
                rest_s: 0.0,
                taken_per_kill: total_taken,
                spell_taken_per_kill: total_spell_taken,
                hp_lost_per_kill: max_hp,
                mp_lost_per_kill: (start_mp - bot_mp).max(0.0),
                shots_per_kill: total_shots,
                potions_per_kill: total_potions,
                survived: false,
                ..FightEvalResult::default()
            };
        }

        // Healing potion check.
        if pot_heal > 0.0 && bot_hp <= max_hp * pot_ratio && elapsed_s >= next_potion_s {
            bot_hp = (bot_hp + pot_heal).min(max_hp);
            total_potions += 1.0;
            next_potion_s = elapsed_s + pot_cd;
        }

        // Natural standing regen during combat.
        bot_hp = (bot_hp + stand_hp_regen * step_dt).min(max_hp);
        bot_mp = (bot_mp + stand_mp_regen * step_dt).min(max_mp);
    }

    // Did any mob survive past MAX_FIGHT_STEPS?
    if mob_hps.iter().take(pull).any(|&hp| hp > 0.0) {
        let fight_s = elapsed_s.max(0.1);
        return FightEvalResult {
            kph: 0.0,
            busy_share: 1.0,
            deaths_per_hour: 0.0,
            fight_s,
            survived: false,
            ..FightEvalResult::default()
        };
    }

    let pull_f = pull as f64;
    let fight_s = elapsed_s.max(0.1);
    let hp_lost = (max_hp - bot_hp).max(0.0);
    let mp_lost = (start_mp - bot_mp).max(0.0);
    let combat_mp_surplus = if starts_at_zero_mp {
        bot_mp.max(0.0)
    } else if mp_lost == 0.0 {
        (stand_mp_regen * fight_s).min(max_mp)
    } else {
        0.0
    };
    let hp_rest_s = if hp_lost > 0.0 && sit_hp_regen > 0.0 {
        hp_lost / sit_hp_regen
    } else {
        0.0
    };
    let mp_rest_s = if bot.sits_for_mana && mp_lost > 0.0 && sit_mp_regen > 0.0 {
        mp_lost / sit_mp_regen
    } else {
        0.0
    };
    let rest_s = hp_rest_s.max(mp_rest_s);

    // Solo self-buff uptime amortization.
    let buff_mp_rest_s = if bot.sits_for_mana && sit_mp_regen > 0.0 {
        finite_nonneg(bot.buff_mp_per_hour) / sit_mp_regen
    } else {
        0.0
    };
    let buff_overhead_s = finite_nonneg(bot.buff_time_s_per_hour) + buff_mp_rest_s;
    let uptime_share = ((3600.0 - buff_overhead_s) / 3600.0).clamp(0.0, 1.0);

    let cycle_s = (fight_s + rest_s).max(0.1);
    let raw_kph = (3600.0 * pull_f / cycle_s) * uptime_share;
    let cap = finite_nonneg(mob.spawn_cap_kph);
    let kph = if cap > 0.0 { raw_kph.min(cap) } else { raw_kph };
    let busy_share = if raw_kph > 0.0 {
        (kph / raw_kph).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Analytical tail death risk for dangerous fights whose worst in-fight HP drop
    // approaches lethal territory under C4 crit/miss/consecutive-fight variance.
    let hp_drop_ratio = ((max_hp - min_bot_hp) / max_hp).clamp(0.0, 1.0);
    let deaths_per_hour = if hp_drop_ratio > 0.45 {
        let excess = (hp_drop_ratio - 0.45) / 0.55;
        let p_death_per_kill = (0.08 * excess * excess).min(0.5);
        kph * p_death_per_kill
    } else {
        0.0
    };

    FightEvalResult {
        kph,
        busy_share,
        deaths_per_hour,
        fight_s: fight_s / pull_f,
        rest_s: rest_s / pull_f,
        taken_per_kill: total_taken / pull_f,
        spell_taken_per_kill: total_spell_taken / pull_f,
        hp_lost_per_kill: hp_lost / pull_f,
        mp_lost_per_kill: mp_lost / pull_f,
        combat_mp_surplus_per_kill: combat_mp_surplus / pull_f,
        shots_per_kill: total_shots / pull_f,
        potions_per_kill: total_potions / pull_f,
        exp_per_hour: kph * finite_nonneg(mob.exp),
        sp_per_hour: kph * finite_nonneg(mob.sp),
        adena_per_hour: kph * finite_nonneg(mob.adena_avg),
        loot_per_hour: kph * finite_nonneg(mob.loot_avg),
        survived: true,
    }
}

/// Aggregate admitted species fight evaluations into a single dense spot row.
pub fn evaluate_spot(
    species: &[(SpotSpeciesEntry, FightEvalResult)],
    spot_cap_kph: f64,
    streams: &[DropStream],
    rate_drop: f64,
    rate_spoil: f64,
    deep_blue_factor: f64,
) -> SpotEvalRow {
    let mut weight_sum = 0.0f64;
    for (entry, res) in species {
        if entry.admitted
            && res.survived
            && res.kph.is_finite()
            && res.kph > 0.0
            && entry.weight.is_finite()
            && entry.weight > 0.0
        {
            weight_sum += entry.weight;
        }
    }
    if !weight_sum.is_finite() || weight_sum <= 0.0 {
        return SpotEvalRow::default();
    }

    let mut inv_kph = 0.0f64;
    let mut exp_per_kill = 0.0f64;
    let mut sp_per_kill = 0.0f64;
    let mut adena_per_kill = 0.0f64;
    let mut loot_per_kill = 0.0f64;
    let mut shots_per_kill = 0.0f64;
    let mut potions_per_kill = 0.0f64;
    let mut fight_s = 0.0f64;
    let mut rest_s = 0.0f64;
    let mut taken = 0.0f64;
    let mut spell_taken = 0.0f64;
    let mut deaths = 0.0f64;

    for (entry, res) in species {
        if !entry.admitted
            || !res.survived
            || !res.kph.is_finite()
            || res.kph <= 0.0
            || !entry.weight.is_finite()
            || entry.weight <= 0.0
        {
            continue;
        }
        let share = entry.weight / weight_sum;
        // Harmonic mean of KPH equals exact total time per weighted kill.
        inv_kph += share / res.kph;
        exp_per_kill += share * (finite_nonneg(res.exp_per_hour) / res.kph);
        sp_per_kill += share * (finite_nonneg(res.sp_per_hour) / res.kph);
        adena_per_kill += share * (finite_nonneg(res.adena_per_hour) / res.kph);
        loot_per_kill += share * (finite_nonneg(res.loot_per_hour) / res.kph);
        shots_per_kill += share * finite_nonneg(res.shots_per_kill);
        potions_per_kill += share * finite_nonneg(res.potions_per_kill);
        fight_s += share * finite_nonneg(res.fight_s);
        rest_s += share * finite_nonneg(res.rest_s);
        taken += share * finite_nonneg(res.taken_per_kill);
        spell_taken += share * finite_nonneg(res.spell_taken_per_kill);
        deaths += share * finite_nonneg(res.deaths_per_hour);
    }

    let raw_kph = if inv_kph > 0.0 { 1.0 / inv_kph } else { 0.0 };
    let cap = finite_nonneg(spot_cap_kph);
    let kph = if cap > 0.0 { raw_kph.min(cap) } else { raw_kph };
    let busy_share = if raw_kph > 0.0 {
        (kph / raw_kph).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let stacks_per_hour =
        expected_stacks_per_hour(kph, streams, rate_drop, rate_spoil, deep_blue_factor, 1.0);

    SpotEvalRow {
        kph,
        deaths_per_hour: deaths,
        exp_per_hour: kph * exp_per_kill,
        sp_per_hour: kph * sp_per_kill,
        adena_per_hour: kph * adena_per_kill,
        loot_per_hour: kph * loot_per_kill,
        shots_per_hour: kph * shots_per_kill,
        potions_per_hour: kph * potions_per_kill,
        stacks_per_hour,
        busy_share,
        fight_s_per_kill: fight_s,
        rest_s_per_kill: rest_s,
        taken_per_kill: taken,
        spell_taken_per_kill: spell_taken,
    }
}

/// Dense cache key for memoizing evaluated `(class_line, level, shot_mode, npc_id, pull_size)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EvalCacheKey {
    pub class_line: u32,
    pub level: u16,
    pub shot_mode: u8,
    pub npc_id: u32,
    pub pull_size: u16,
}

/// Bounded O(1) FIFO-ring cache storing evaluated fight metrics in a flat `Vec`.
#[derive(Debug, Clone)]
pub struct SpotEvalCache {
    max_entries: usize,
    index: HashMap<EvalCacheKey, usize>,
    ring_keys: Vec<EvalCacheKey>,
    values: Vec<FightEvalResult>,
    tail: usize,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl SpotEvalCache {
    pub fn new(max_entries: usize) -> Self {
        let cap = max_entries.clamp(1, MAX_CACHE_ENTRIES);
        Self {
            max_entries: cap,
            index: HashMap::new(),
            ring_keys: Vec::new(),
            values: Vec::new(),
            tail: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn stats(&self) -> (u64, u64, u64) {
        (self.hits, self.misses, self.evictions)
    }

    pub fn clear(&mut self) {
        self.index.clear();
        self.ring_keys.clear();
        self.values.clear();
        self.tail = 0;
    }

    pub fn get(&mut self, key: EvalCacheKey) -> Option<FightEvalResult> {
        if let Some(&slot) = self.index.get(&key) {
            self.hits += 1;
            Some(self.values[slot])
        } else {
            self.misses += 1;
            None
        }
    }

    pub fn insert(&mut self, key: EvalCacheKey, value: FightEvalResult) {
        if let Some(&slot) = self.index.get(&key) {
            self.values[slot] = value;
            return;
        }
        if self.values.len() < self.max_entries {
            let slot = self.values.len();
            self.values.push(value);
            self.ring_keys.push(key);
            self.index.insert(key, slot);
        } else {
            let slot = self.tail;
            let evicted = self.ring_keys[slot];
            self.index.remove(&evicted);
            self.ring_keys[slot] = key;
            self.values[slot] = value;
            self.index.insert(key, slot);
            self.tail = (self.tail + 1) % self.max_entries;
            self.evictions += 1;
        }
    }

    pub fn get_or_eval(
        &mut self,
        key: EvalCacheKey,
        bot: &BotCombatSpec,
        mob: &MobSpec,
    ) -> FightEvalResult {
        if let Some(cached) = self.get(key) {
            return cached;
        }
        let result = simulate_expected_fight(bot, mob);
        self.insert(key, result);
        result
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SelfHealSpec {
    pub amount: f64,
    pub mp: f64,
    pub cast_s: f64,
    pub reuse_s: f64,
    pub hot_duration_s: f64,
}

#[derive(Debug, Clone)]
pub struct BotKitSpec {
    pub bot: BotCombatSpec,
    pub uptime_share: f64,
    pub run_spd: f64,
    pub hp_regen_move_per_s: f64,
    pub mp_regen_move_per_s: f64,
    pub self_heal: Option<SelfHealSpec>,
}

#[derive(Debug, Clone, Copy)]
pub struct MobCatalogRecord {
    pub spec: MobSpec,
    pub exp: f64,
    pub sp: f64,
}

/// Build a `MobCatalogRecord` directly from a canonical `l2_world_data::NpcEntry`
/// with exact `SpotEvalNative.packMobSpec` finite/zero sanitization and zero duplicate storage.
#[inline]
pub fn mob_record_from_world_entry(entry: &NpcEntry) -> MobCatalogRecord {
    let m = &entry.matchup;
    let s = &entry.spot;
    let fin_or_zero = |v: f64| if v.is_finite() { v } else { 0.0 };
    let fin_nonzero_or = |v: f64, fb: f64| if v.is_finite() && v != 0.0 { v } else { fb };
    let level = fin_nonzero_or(m.level, 1.0);
    let view = CombatView {
        p_atk: fin_or_zero(m.p_atk),
        p_atk_rnd: fin_or_zero(s.p_atk_rnd),
        m_atk: fin_or_zero(m.m_atk),
        crit_rate: fin_or_zero(m.crit_rate),
        crit_damage_mul: 1.0,
        crit_damage_add: 0.0,
        m_crit_rate: fin_or_zero(m.m_crit_rate),
        p_def: fin_nonzero_or(m.p_def, 1.0),
        m_def: fin_nonzero_or(m.m_def, 1.0),
        shield_p_def: fin_or_zero(m.shield_p_def),
        shield_rate: fin_or_zero(m.shield_rate),
        dex: fin_or_zero(m.dex),
    };
    let mut vuln = [1.0_f64; NUM_VULNS];
    for i in 0..NUM_VULNS {
        let v = m.vuln[i];
        vuln[i] = if v.is_finite() { v } else { 1.0 };
    }
    let exp = if s.spot_exp.is_finite() && s.spot_exp > 0.0 {
        s.spot_exp
    } else {
        0.0
    };
    let sp = if s.spot_sp.is_finite() && s.spot_sp > 0.0 {
        s.spot_sp
    } else {
        0.0
    };
    let spec = MobSpec {
        npc_id: entry.self_id,
        level,
        max_hp: fin_or_zero(m.max_hp),
        attacker: view,
        defender: view,
        accuracy: fin_or_zero(m.accur),
        evasion: fin_or_zero(m.evasion),
        melee_ms: fin_nonzero_or(m.melee_ms, 1400.0),
        is_bow: m.is_bow,
        undead: m.undead,
        melee_only: m.melee_only,
        atk_radius: fin_nonzero_or(m.atk_radius, 40.0),
        run_spd: fin_or_zero(m.run_spd),
        vuln,
        spell_share: fin_or_zero(s.spell_share),
        spell_power: fin_or_zero(s.spell_power),
        spell_cast_ms: fin_nonzero_or(s.spell_cast_ms, 2000.0),
        spell_magic_level: fin_nonzero_or(s.spell_magic_level, level),
        spell_level_depend: fin_or_zero(s.spell_level_depend),
        exp,
        sp,
        adena_avg: 0.0,
        loot_avg: 0.0,
        spawn_cap_kph: 0.0,
        pull_size: 1,
    };
    MobCatalogRecord { spec, exp, sp }
}

/// Compute analytical stacks/hour for a spot directly from `StaticWorldData` rewards
/// and a `kill_mix` (`[npc_id, share, ...]`), eliminating JS drop-stream allocation.
pub fn expected_spot_stacks_per_hour_from_world(
    world: &StaticWorldData,
    kph: f64,
    kill_mix_pairs: &[f64],
    drop_rate: f64,
    spoil_rate: f64,
    db_factor: f64,
    horizon_hours: f64,
) -> f64 {
    if !kph.is_finite() || kph <= 0.0 || !horizon_hours.is_finite() || horizon_hours <= 0.0 {
        return 0.0;
    }
    let combined = world.combine_drop_streams(
        kill_mix_pairs,
        drop_rate,
        spoil_rate,
        db_factor,
        MAX_DROP_STREAMS,
    );
    if combined.is_empty() {
        return 0.0;
    }
    let streams: Vec<DropStream> = combined
        .into_iter()
        .map(|s| DropStream {
            chance_per_kill: s.chance_per_kill,
            stackable: s.stackable,
            is_spoil: false,
        })
        .collect();
    expected_stacks_per_hour(kph, &streams, 1.0, 1.0, 1.0, horizon_hours) / horizon_hours
}

#[derive(Debug, Clone)]
pub struct SpotCombatOut {
    pub kills: f64,
    pub exp_per_kill: f64,
    pub sp_per_kill: f64,
    pub deaths_per_kill: f64,
    pub shots_per_kill: f64,
    pub potions_per_kill: f64,
    pub fight_s: f64,
    pub rest_s: f64,
    pub taken_per_kill: f64,
    pub spell_taken_per_kill: f64,
    pub hp_lost_per_kill: f64,
    pub mp_lost_per_kill: f64,
    pub cap: f64,
    pub busy_share: f64,
    pub production: f64, // f64::NAN when absent
    pub kill_mix: Vec<(u32, f64)>,
}

#[inline]
fn solo_walk_ms(density: f64, run_spd: f64, spawn_area: f64, reach: f64) -> f64 {
    let effective_area = if spawn_area.is_finite() && spawn_area > 0.0 {
        spawn_area
    } else {
        6000.0 * 6000.0
    };
    let d = if density.is_finite() && density > 1.0 {
        density
    } else {
        1.0
    };
    let r = if reach.is_finite() && reach > 0.0 {
        reach
    } else {
        0.0
    };
    let spd = if run_spd.is_finite() && run_spd > 1.0 {
        run_spd
    } else {
        1.0
    };
    let spacing = (effective_area.sqrt() / (2.0 * d.sqrt()) - r).max(0.0);
    // Exact JS `Math.round(x)` for non-negative values (`floor(x + 0.5)`).
    (spacing / spd * 1000.0 + 0.5).floor()
}

#[inline]
fn mob_exp_gap_factor(bot_level: u16, mob_level: f64) -> f64 {
    let diff = bot_level as f64 - mob_level;
    if diff > 5.0 {
        (5.0_f64 / 6.0_f64).powf(diff - 5.0)
    } else {
        1.0
    }
}

/// Evaluates an entire spot's solo combat metrics directly in-process over
/// `l2-matchup-core` (`NpcCatalog` + `CompiledProfileSet`) and `SpotEvalCache`,
/// eliminating per-species `speciesPulls` and per-mob `getOrEvalFight` FFI crossings.
#[allow(clippy::too_many_arguments)]
pub fn eval_spot_combat_in_process(
    cache: &mut SpotEvalCache,
    npc_cat: &NpcCatalog,
    profiles: &mut CompiledProfileSet,
    kit_id: u32,
    kit: &BotKitSpec,
    bot_level: u16,
    shot_mode: u8,
    mobs: &HashMap<u32, MobCatalogRecord>,
    density: f64,
    spawn_area: f64,
    entry_self_ids: &[u32],
    entry_counts: &[f64],
    entry_productions: &[f64],
    pull_starts: &[u32],
    pull_lens: &[u32],
    pull_sizes: &[u32],
    pull_parts: &[f64],
) -> Option<SpotCombatOut> {
    let n_entries = entry_self_ids.len();
    if n_entries == 0 {
        return None;
    }

    let npc_view = npc_cat.read_view();
    let mut entry_known = vec![false; n_entries];
    let mut entry_share = vec![0.0_f64; n_entries];
    let mut allowed_ranges: Vec<(usize, usize)> = Vec::with_capacity(n_entries);
    let mut allowed_pulls: Vec<(u16, f64)> = Vec::with_capacity(n_entries * 2);

    let mut known_any = false;
    let mut admitted_any = false;
    let mut total_entry_count = 0.0_f64;
    let mut admitted_entry_count = 0.0_f64;
    let empty_profiles = profiles.is_empty();

    for i in 0..n_entries {
        let self_id = entry_self_ids[i];
        let count = if entry_counts[i].is_finite() && entry_counts[i] > 1.0 {
            entry_counts[i]
        } else {
            1.0
        };
        total_entry_count += count;
        let p_start = pull_starts[i] as usize;
        let p_len = pull_lens[i] as usize;
        let a_start = allowed_pulls.len();
        let mut e_known = false;
        let mut e_share = 0.0_f64;

        if p_len > 0 && p_start.saturating_add(p_len) <= pull_sizes.len() {
            for p_off in 0..p_len {
                let idx = p_start + p_off;
                let raw_size = pull_sizes[idx].clamp(1, MAX_PULL_SIZE as u32) as u16;
                let part = pull_parts[idx];
                if !part.is_finite() || part <= 0.0 {
                    continue;
                }
                if empty_profiles {
                    e_known = true;
                    e_share += part;
                    allowed_pulls.push((raw_size, part));
                } else {
                    let v = profiles.npc_verdict_with_view(&npc_view, self_id, raw_size as u64, true, 0);
                    if v.known {
                        e_known = true;
                        if v.can_hunt {
                            e_share += part;
                            allowed_pulls.push((raw_size, part));
                        }
                    }
                }
            }
        }
        allowed_ranges.push((a_start, allowed_pulls.len()));
        entry_known[i] = e_known;
        entry_share[i] = e_share;
        if e_known {
            known_any = true;
            if e_share > 0.0 {
                admitted_any = true;
                admitted_entry_count += count * e_share;
            }
        }
    }

    if known_any && !admitted_any {
        return None;
    }

    let mut kill_mix_raw: Vec<(u32, f64)> = Vec::with_capacity(n_entries);
    let mut total_weight = 0.0_f64;
    let mut fatal_weight = 0.0_f64;
    let mut weighted_pull = 0.0_f64;
    let mut weighted_fight_s = 0.0_f64;
    let mut weighted_rest_s = 0.0_f64;
    let mut weighted_taken = 0.0_f64;
    let mut weighted_spell_taken = 0.0_f64;
    let mut weighted_exp_per_kill = 0.0_f64;
    let mut weighted_sp_per_kill = 0.0_f64;
    let mut weighted_hp_lost = 0.0_f64;
    let mut weighted_mp_lost = 0.0_f64;
    let mut weighted_deaths_per_kill = 0.0_f64;
    let mut weighted_shots_per_kill = 0.0_f64;
    let mut weighted_potions_per_kill = 0.0_f64;
    let mut production_sum = 0.0_f64;
    let mut has_production = false;

    for i in 0..n_entries {
        let share = if known_any {
            if entry_known[i] { entry_share[i] } else { 0.0 }
        } else {
            1.0
        };
        if !(share > 0.0) {
            continue;
        }
        let self_id = entry_self_ids[i];
        let mob_rec = if let Some(entry) = npc_view.get_entry(self_id) {
            if !entry.is_spot_huntable() {
                continue;
            }
            mob_record_from_world_entry(entry)
        } else if let Some(rec) = mobs.get(&self_id) {
            *rec
        } else {
            continue;
        };
        let count = if entry_counts[i].is_finite() && entry_counts[i] > 1.0 {
            entry_counts[i]
        } else {
            1.0
        };
        if entry_productions[i].is_finite() {
            has_production = true;
            production_sum += entry_productions[i] * share;
        }

        let (a_start, a_end) = allowed_ranges[i];
        let mut entry_weight = 0.0_f64;

        let mut eval_one = |raw_size: u16, w: f64| {
            if !(w > 0.0) {
                return;
            }
            let key = EvalCacheKey {
                class_line: kit_id,
                level: bot_level,
                shot_mode,
                npc_id: self_id,
                pull_size: raw_size,
            };
            let mut mob_spec = mob_rec.spec;
            mob_spec.pull_size = raw_size;
            let raw = cache.get_or_eval(key, &kit.bot, &mob_spec);
            if !raw.survived || !(raw.kph > 0.0) {
                if raw.deaths_per_hour > 0.0 {
                    fatal_weight += w;
                }
                return;
            }
            let mut fight_s = raw.fight_s;
            let mut rest_s = raw.rest_s;
            let mut hp_lost = raw.hp_lost_per_kill;
            let mut mp_lost = raw.mp_lost_per_kill;

            if let Some(sh) = kit.self_heal {
                if hp_lost > 0.0 && sh.amount > 0.0 {
                    let sit_hp = kit.bot.hp_regen_sit_per_s;
                    let sit_mp = kit.bot.mp_regen_sit_per_s;
                    let stand_mp = kit.bot.mp_regen_stand_per_s;
                    let first_cast_s = sh.cast_s.max(sh.hot_duration_s);
                    let repeat_s = sh.cast_s.max(sh.reuse_s).max(sh.hot_duration_s);
                    let heal_time_for = |casts: f64| -> f64 {
                        if casts <= 0.0 {
                            0.0
                        } else if casts <= 1.0 {
                            casts * first_cast_s
                        } else {
                            first_cast_s + (casts - 1.0) * repeat_s
                        }
                    };
                    // Actual unspent combat standing MP regen available to pay for between-fight heals
                    // (excludes MP already spent on offensive skills during the fight).
                    let unused_combat_mp = raw.combat_mp_surplus_per_kill;
                    let eval_split = |casts: f64| -> (f64, f64, f64, f64) {
                        let h_time = heal_time_for(casts);
                        let rem_hp = (hp_lost - casts * sh.amount).max(0.0);
                        let hp_rest = if rem_hp > 0.0 {
                            if sit_hp > 0.0 {
                                rem_hp / sit_hp
                            } else {
                                f64::INFINITY
                            }
                        } else {
                            0.0
                        };
                        let total_mp = mp_lost + casts * sh.mp;
                        let free_mp = unused_combat_mp + stand_mp * h_time;
                        let mp_deficit = (total_mp - free_mp).max(0.0);
                        let mp_rest = if mp_deficit > 0.0 {
                            if sit_mp > 0.0 {
                                mp_deficit / sit_mp
                            } else {
                                f64::INFINITY
                            }
                        } else {
                            0.0
                        };
                        (h_time, hp_rest.max(mp_rest), rem_hp, mp_deficit)
                    };

                    let mut best_total = rest_s;
                    let mut best_choice: Option<(f64, f64, f64, f64)> = None;

                    let full_casts = hp_lost / sh.amount;
                    let cand_full = eval_split(full_casts);
                    if cand_full.0 + cand_full.1 < best_total {
                        best_total = cand_full.0 + cand_full.1;
                        best_choice = Some(cand_full);
                    }

                    // Parallel seated HP + MP equilibrium: cast just enough heals so seated HP and MP finish together.
                    if sit_hp > 0.0 && sit_mp > 0.0 {
                        let net_mp_per_cast = (sh.mp - first_cast_s * stand_mp).max(0.0);
                        let ratio = net_mp_per_cast / sh.amount;
                        let denom = sit_mp + sit_hp * ratio;
                        if denom > 0.0 {
                            let max_t = hp_lost / sit_hp;
                            let t_eq = ((mp_lost + hp_lost * ratio - unused_combat_mp) / denom)
                                .clamp(0.0, max_t);
                            let eq_casts =
                                ((hp_lost - t_eq * sit_hp) / sh.amount).clamp(0.0, full_casts);
                            if eq_casts > 0.0 {
                                let cand_eq = eval_split(eq_casts);
                                if cand_eq.0 + cand_eq.1 < best_total {
                                    best_choice = Some(cand_eq);
                                }
                            }
                        }
                    }

                    if let Some((h_time, new_rest, rem_hp, new_mp)) = best_choice {
                        fight_s += h_time;
                        rest_s = new_rest;
                        hp_lost = rem_hp;
                        mp_lost = new_mp;
                    }
                }
            }

            let gap_fac = mob_exp_gap_factor(bot_level, mob_rec.spec.level);
            total_weight += w;
            entry_weight += w;
            weighted_pull += w * (raw_size as f64);
            weighted_fight_s += w * fight_s;
            weighted_rest_s += w * rest_s;
            weighted_taken += w * raw.taken_per_kill;
            weighted_spell_taken += w * raw.spell_taken_per_kill;
            weighted_exp_per_kill += w * mob_rec.exp * gap_fac;
            weighted_sp_per_kill += w * mob_rec.sp * gap_fac;
            weighted_hp_lost += w * hp_lost;
            weighted_mp_lost += w * mp_lost;
            weighted_deaths_per_kill += w * (raw.deaths_per_hour / raw.kph);
            weighted_shots_per_kill += w * raw.shots_per_kill;
            weighted_potions_per_kill += w * raw.potions_per_kill;
        };

        if a_end > a_start {
            for &(raw_size, pull_part) in &allowed_pulls[a_start..a_end] {
                eval_one(raw_size, count * pull_part);
            }
        } else {
            eval_one(1, count * share);
        }

        if entry_weight > 0.0 {
            kill_mix_raw.push((self_id, entry_weight));
        }
    }

    if !(total_weight > 0.0) {
        return None;
    }

    let avg_pull = (weighted_pull / total_weight).max(1.0);
    let base_density = if density.is_finite() && density > 0.0 {
        density
    } else {
        1.0
    };
    let admitted_density = if known_any && total_entry_count > 0.0 {
        base_density * admitted_entry_count / total_entry_count
    } else {
        base_density
    };
    let walk_ms = solo_walk_ms(admitted_density, kit.run_spd, spawn_area, kit.bot.reach);
    let walk_per_kill_s = (walk_ms / 1000.0) / avg_pull;
    let fight_cap_kph = (3_600_000.0 / walk_ms.max(1.0)) * avg_pull;
    let production = if has_production && production_sum > 0.0 {
        production_sum
    } else {
        f64::NAN
    };
    let cap = if production.is_finite() {
        fight_cap_kph.min(production)
    } else {
        fight_cap_kph
    };

    let fight_s = (weighted_fight_s / total_weight) + walk_per_kill_s;
    let hp_lost_per_kill = ((weighted_hp_lost / total_weight) - kit.hp_regen_move_per_s * walk_per_kill_s).max(0.0);
    let mp_lost_per_kill = ((weighted_mp_lost / total_weight) - kit.mp_regen_move_per_s * walk_per_kill_s).max(0.0);
    let raw_rest_s = weighted_rest_s / total_weight;
    let walk_hp_saved_s = if kit.bot.hp_regen_sit_per_s > 0.0 {
        (kit.hp_regen_move_per_s * walk_per_kill_s) / kit.bot.hp_regen_sit_per_s
    } else {
        0.0
    };
    let walk_mp_saved_s = if kit.bot.sits_for_mana && kit.bot.mp_regen_sit_per_s > 0.0 {
        (kit.mp_regen_move_per_s * walk_per_kill_s) / kit.bot.mp_regen_sit_per_s
    } else {
        walk_hp_saved_s
    };
    let rest_s = (raw_rest_s - walk_hp_saved_s.min(walk_mp_saved_s)).max(0.0);
    let cycle_s = (fight_s + rest_s).max(0.1);
    let raw_kph = (3600.0 / cycle_s) * kit.uptime_share;
    let kills = raw_kph.min(cap);
    if !(kills > 0.0) {
        return None;
    }

    let busy_share = (kills * (fight_s + rest_s) / 3600.0).min(1.0);
    let fatal_deaths_per_kill = if fatal_weight > 0.0 {
        fatal_weight / (total_weight + fatal_weight)
    } else {
        0.0
    };
    let deaths_per_kill = (weighted_deaths_per_kill / total_weight) + fatal_deaths_per_kill;
    // Account for consecutive-fight HP chaining across a solo rest cycle (RestPolicy: 0.95 -> 0.35):
    // single-fight simulation starts at full HP, so spots with significant net HP drain per kill
    // (> 8% maxHp past any gap between the 0.35 solo rest threshold and the role's potion trigger)
    // still trigger healing potions on the final kill before sitting.
    let pot_ratio = finite_clamp(kit.bot.potion_threshold_ratio, 0.0, 0.99, 0.0);
    let chain_margin = (0.35 - pot_ratio).max(0.0) + 0.08;
    let chain_potions_per_kill = if pot_ratio > 0.0
        && kit.bot.potion_heal > 0.0
        && kit.bot.max_hp > 0.0
        && hp_lost_per_kill >= 0.35 * kit.bot.potion_heal
    {
        let hp_lost_ratio = hp_lost_per_kill / kit.bot.max_hp;
        if hp_lost_ratio > chain_margin {
            ((hp_lost_ratio - chain_margin) * (0.25 / 0.60)).min(1.0)
        } else {
            0.0
        }
    } else {
        0.0
    };
    let potions_per_kill = (weighted_potions_per_kill / total_weight).max(chain_potions_per_kill);

    let kill_mix: Vec<(u32, f64)> = kill_mix_raw
        .into_iter()
        .map(|(sid, w)| (sid, w / total_weight))
        .collect();

    Some(SpotCombatOut {
        kills,
        exp_per_kill: weighted_exp_per_kill / total_weight,
        sp_per_kill: weighted_sp_per_kill / total_weight,
        deaths_per_kill,
        shots_per_kill: weighted_shots_per_kill / total_weight,
        potions_per_kill,
        fight_s,
        rest_s,
        taken_per_kill: weighted_taken / total_weight,
        spell_taken_per_kill: weighted_spell_taken / total_weight,
        hp_lost_per_kill,
        mp_lost_per_kill,
        cap,
        busy_share,
        production,
        kill_mix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basic_view(p_atk: f64, m_atk: f64, p_def: f64, m_def: f64) -> CombatView {
        CombatView {
            p_atk,
            p_atk_rnd: 10.0,
            m_atk,
            crit_rate: 44.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            m_crit_rate: 40.0,
            p_def,
            m_def,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            dex: 30.0,
        }
    }

    fn fighter_bot(shot_mode: u8) -> BotCombatSpec {
        BotCombatSpec {
            level: 40.0,
            max_hp: 1600.0,
            max_mp: 450.0,
            attacker: basic_view(240.0, 60.0, 260.0, 210.0),
            defender: basic_view(240.0, 60.0, 260.0, 210.0),
            accuracy: 95.0,
            evasion: 88.0,
            normal_swing_ms: 850.0,
            normal_mp_per_swing: 0.0,
            hp_regen_stand_per_s: 4.0,
            mp_regen_stand_per_s: 1.8,
            hp_regen_sit_per_s: 28.0,
            mp_regen_sit_per_s: 6.5,
            sits_for_mana: false,
            is_bow: false,
            is_mage: false,
            shot_mode,
            use_soulshot: shot_mode >= SHOT_PLAIN,
            use_spiritshot: false,
            use_blessed: false,
            shots_per_hit: 2.0,
            weapon_vuln_idx: 0,
            reflect_dam: 0.0,
            reach: 40.0,
            absorb_dam: 0.0,
            potion_heal: 250.0,
            potion_threshold_ratio: 0.55,
            potion_cooldown_s: 15.0,
            buff_mp_per_hour: 0.0,
            buff_time_s_per_hour: 0.0,
            undead_damage_mul: 1.0,
            skills: Vec::new(),
            pet: None,
        }
    }

    fn level40_mob(pull_size: u16) -> MobSpec {
        MobSpec {
            npc_id: 20100,
            level: 40.0,
            max_hp: 1500.0,
            attacker: basic_view(180.0, 80.0, 210.0, 170.0),
            defender: basic_view(180.0, 80.0, 210.0, 170.0),
            accuracy: 90.0,
            evasion: 84.0,
            melee_ms: 1400.0,
            is_bow: false,
            undead: false,
            melee_only: true,
            atk_radius: 40.0,
            run_spd: 120.0,
            vuln: [1.0; NUM_VULNS],
            spell_share: 0.0,
            spell_power: 0.0,
            spell_cast_ms: 2000.0,
            spell_magic_level: 40.0,
            spell_level_depend: 0.0,
            exp: 2400.0,
            sp: 180.0,
            adena_avg: 380.0,
            loot_avg: 120.0,
            spawn_cap_kph: 600.0,
            pull_size,
        }
    }

    #[test]
    fn melee_soulshots_increase_kph_and_reduce_damage_taken() {
        let mob = level40_mob(1);
        let bare = simulate_expected_fight(&fighter_bot(SHOT_NONE), &mob);
        let ss = simulate_expected_fight(&fighter_bot(SHOT_PLAIN), &mob);
        assert!(bare.survived && ss.survived);
        assert!(ss.kph > bare.kph * 1.4, "soulshots must strongly increase KPH");
        assert!(ss.taken_per_kill < bare.taken_per_kill, "faster kills take less mob damage");
        assert_eq!(bare.shots_per_kill, 0.0);
        assert!(ss.shots_per_kill > 0.0);
        assert!(ss.exp_per_hour > bare.exp_per_hour);
    }

    #[test]
    fn mage_nuker_and_blessed_spiritshots_beat_plain_and_sit_for_mana() {
        let mut mage = fighter_bot(SHOT_PLAIN);
        mage.is_mage = true;
        mage.use_soulshot = false;
        mage.use_spiritshot = true;
        mage.use_blessed = false;
        mage.sits_for_mana = true;
        mage.max_hp = 950.0;
        mage.max_mp = 1100.0;
        mage.attacker = basic_view(80.0, 320.0, 160.0, 240.0);
        mage.defender = mage.attacker;
        mage.skills.push(SimSkill {
            magic: true,
            blow: false,
            area: false,
            undead_only: false,
            rolls_magic_level: true,
            vuln_idx: 0,
            power: 62.0,
            mp_cost: 38.0,
            cast_ms: 1400.0,
            reuse_ms: 600.0,
            skill_crit_rate: 0.0,
            blow_land_chance: 1.0,
            magic_level: 40.0,
            level_depend: 0.0,
            drain_ratio: 0.0,
            shots_per_cast: 2.0,
        });
        let mut mob = level40_mob(1);
        mob.max_hp = 2200.0;
        let plain = simulate_expected_fight(&mage, &mob);
        let mut blessed_mage = mage.clone();
        blessed_mage.shot_mode = SHOT_BLESSED;
        blessed_mage.use_spiritshot = false;
        blessed_mage.use_blessed = true;
        let blessed = simulate_expected_fight(&blessed_mage, &mob);

        assert!(plain.survived && blessed.survived);
        assert!(blessed.fight_s < plain.fight_s, "blessed spiritshots reduce casts per kill");
        assert!(blessed.rest_s > 0.0, "mana-resting mage accounts for MP recovery");
        assert!(blessed.kph > plain.kph, "blessed spiritshots improve mage KPH");
    }

    #[test]
    fn pet_tanking_shields_owner_hp_and_lethal_mob_reports_death() {
        let mut summoner = fighter_bot(SHOT_NONE);
        summoner.max_hp = 700.0;
        summoner.pet = Some(PetSpec {
            max_hp: 2500.0,
            attacker: basic_view(260.0, 50.0, 320.0, 260.0),
            defender: basic_view(260.0, 50.0, 320.0, 260.0),
            accuracy: 96.0,
            evasion: 90.0,
            swing_ms: 850.0,
            heal_amount: 400.0,
            heal_mp: 40.0,
            heal_cast_ms: 1500.0,
            heal_reuse_ms: 3000.0,
            tanks_pull: true,
        });
        let mob = level40_mob(2);
        let with_pet = simulate_expected_fight(&summoner, &mob);
        assert!(with_pet.survived);
        assert_eq!(with_pet.taken_per_kill, 0.0, "pet absorbs entire pull while alive");

        // Boss with extreme attack must report death cleanly instead of surviving.
        let mut raid = level40_mob(1);
        raid.max_hp = 500_000.0;
        raid.attacker.p_atk = 15_000.0;
        let dead = simulate_expected_fight(&fighter_bot(SHOT_PLAIN), &raid);
        assert!(!dead.survived);
        assert_eq!(dead.kph, 0.0);
        assert!(dead.deaths_per_hour > 0.0);
    }

    #[test]
    fn analytical_stacks_per_hour_scales_across_rates_and_non_stackables() {
        let streams = [
            DropStream { chance_per_kill: 0.05, stackable: true, is_spoil: false },
            DropStream { chance_per_kill: 0.02, stackable: true, is_spoil: true },
            DropStream { chance_per_kill: 0.005, stackable: false, is_spoil: false },
        ];
        let x1 = expected_stacks_per_hour(100.0, &streams, 1.0, 1.0, 1.0, 1.0);
        let x10 = expected_stacks_per_hour(100.0, &streams, 10.0, 10.0, 1.0, 1.0);
        // Exact analytical check at x1:
        // stack 1: 1 - exp(-5) = 0.993262...
        // stack 2: 1 - exp(-2) = 0.864664...
        // non-stack 3: 0.5
        let expected_x1 = (1.0 - (-5.0f64).exp()) + (1.0 - (-2.0f64).exp()) + 0.5;
        assert!((x1 - expected_x1).abs() < 1e-12);
        assert!(x10 > x1 && x10 < 2.0 + 5.0 + 0.01);
        assert_eq!(expected_stacks_per_hour(0.0, &streams, 1.0, 1.0, 1.0, 1.0), 0.0);
        assert_eq!(expected_stacks_per_hour(f64::NAN, &streams, 1.0, 1.0, 1.0, 1.0), 0.0);
    }

    #[test]
    fn spot_eval_cache_evicts_fifo_and_aggregates_species() {
        let mut cache = SpotEvalCache::new(2);
        let bot = fighter_bot(SHOT_PLAIN);
        let mob_a = level40_mob(1);
        let mut mob_b = level40_mob(1);
        mob_b.npc_id = 20101;
        mob_b.max_hp = 2200.0;
        let mut mob_c = level40_mob(1);
        mob_c.npc_id = 20102;

        let ka = EvalCacheKey { class_line: 2, level: 40, shot_mode: 1, npc_id: 20100, pull_size: 1 };
        let kb = EvalCacheKey { class_line: 2, level: 40, shot_mode: 1, npc_id: 20101, pull_size: 1 };
        let kc = EvalCacheKey { class_line: 2, level: 40, shot_mode: 1, npc_id: 20102, pull_size: 1 };

        let ra = cache.get_or_eval(ka, &bot, &mob_a);
        let rb = cache.get_or_eval(kb, &bot, &mob_b);
        let _ra_hit = cache.get_or_eval(ka, &bot, &mob_a);
        assert_eq!(cache.stats(), (1, 2, 0));

        let _rc = cache.get_or_eval(kc, &bot, &mob_c);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.stats().2, 1, "FIFO eviction at capacity");

        let spot = evaluate_spot(
            &[
                (SpotSpeciesEntry { weight: 0.6, admitted: true }, ra),
                (SpotSpeciesEntry { weight: 0.4, admitted: true }, rb),
            ],
            500.0,
            &[],
            1.0,
            1.0,
            1.0,
        );
        assert!(spot.kph > rb.kph && spot.kph < ra.kph);
    }

    #[test]
    fn mage_staff_finish_checks_mp_and_avoids_spurious_death() {
        let mut mage = fighter_bot(SHOT_NONE);
        mage.is_mage = true;
        mage.use_soulshot = false;
        mage.sits_for_mana = true;
        mage.max_hp = 1200.0;
        mage.max_mp = 40.0;
        mage.mp_regen_stand_per_s = 0.0;
        mage.normal_swing_ms = 700.0;
        mage.attacker = basic_view(200.0, 220.0, 260.0, 220.0);
        mage.defender = mage.attacker;
        mage.skills.push(SimSkill {
            magic: true,
            blow: false,
            area: false,
            undead_only: false,
            rolls_magic_level: false,
            vuln_idx: 0,
            power: 60.0,
            mp_cost: 20.0,
            cast_ms: 1000.0,
            reuse_ms: 5000.0,
            skill_crit_rate: 0.0,
            blow_land_chance: 1.0,
            magic_level: 40.0,
            level_depend: 0.0,
            drain_ratio: 0.0,
            shots_per_cast: 0.0,
        });
        let mut mob = level40_mob(1);
        mob.max_hp = 350.0;
        mob.attacker.p_atk = 40.0;
        mob.defender.m_def = 300.0;
        mob.defender.p_def = 150.0;

        // With free staff swing (`normal_mp_per_swing = 0`), low-HP target finishes via staff faster than waiting 5s.
        let staff_finish = simulate_expected_fight(&mage, &mob);
        assert!(staff_finish.survived);
        assert!(staff_finish.fight_s < 4.0, "mage should finish low-HP mob with staff instead of waiting 5s reuse, got {}", staff_finish.fight_s);

        // When normal swing requires more MP than remaining bot_mp, must wait for affordable spell instead of failing.
        let mut high_swing_mp = mage.clone();
        high_swing_mp.normal_mp_per_swing = 100.0;
        let waited = simulate_expected_fight(&high_swing_mp, &mob);
        assert!(waited.survived, "mage without normal-swing MP must wait for spell reuse, not abort");
        assert!(waited.fight_s >= 5.0, "expected waited fight >= 5s, got {}", waited.fight_s);
    }

    #[test]
    fn explicit_shot_kinds_opening_distance_vamp_and_death_risk() {
        // 1. Soulshot fighter with magic skill must not get spiritshot magic boost.
        let mut de_fighter = fighter_bot(SHOT_PLAIN);
        de_fighter.use_soulshot = true;
        de_fighter.use_spiritshot = false;
        de_fighter.use_blessed = false;
        de_fighter.skills.push(SimSkill {
            magic: true,
            blow: false,
            area: false,
            undead_only: false,
            rolls_magic_level: false,
            vuln_idx: 0,
            power: 50.0,
            mp_cost: 20.0,
            cast_ms: 1200.0,
            reuse_ms: 1000.0,
            skill_crit_rate: 0.0,
            blow_land_chance: 1.0,
            magic_level: 40.0,
            level_depend: 0.0,
            drain_ratio: 0.0,
            shots_per_cast: 0.0,
        });
        let mut de_with_sps = de_fighter.clone();
        de_with_sps.use_spiritshot = true;
        de_with_sps.skills[0].shots_per_cast = 2.0;
        let mob = level40_mob(1);
        let r_ss = simulate_expected_fight(&de_fighter, &mob);
        let r_sps = simulate_expected_fight(&de_with_sps, &mob);
        assert!(r_ss.survived && r_sps.survived);
        assert!(r_sps.fight_s <= r_ss.fight_s, "explicit spiritshot flag strictly controls magic boost");

        // 2. In-loop ranged opening lets a fragile archer survive a melee-only mob with less damage & potions.
        let mut archer = fighter_bot(SHOT_PLAIN);
        archer.is_bow = true;
        archer.reach = 900.0;
        archer.max_hp = 600.0;
        archer.potion_heal = 0.0;
        let mut tough_melee = level40_mob(1);
        tough_melee.melee_only = true;
        tough_melee.atk_radius = 40.0;
        tough_melee.run_spd = 140.0;
        tough_melee.attacker.p_atk = 360.0;
        let kited = simulate_expected_fight(&archer, &tough_melee);
        let mut point_blank = archer.clone();
        point_blank.reach = 40.0;
        let un_kited = simulate_expected_fight(&point_blank, &tough_melee);
        assert!(kited.survived, "ranged opening must allow fragile archer to survive melee mob");
        assert!(kited.taken_per_kill < un_kited.taken_per_kill);

        // 3. Vampiric Rage heals melee fighters in-loop and is excluded for bows.
        let mut melee_bare = fighter_bot(SHOT_NONE);
        melee_bare.potion_heal = 0.0;
        melee_bare.absorb_dam = 0.0;
        let mut melee_vamp = melee_bare.clone();
        melee_vamp.absorb_dam = 9.0;
        let r_bare = simulate_expected_fight(&melee_bare, &mob);
        let r_vamp = simulate_expected_fight(&melee_vamp, &mob);
        assert!(r_vamp.hp_lost_per_kill < r_bare.hp_lost_per_kill, "vampiric rage reduces melee hp_lost");

        let mut bow_bare = melee_bare.clone();
        bow_bare.is_bow = true;
        let mut bow_vamp = bow_bare.clone();
        bow_vamp.absorb_dam = 9.0;
        assert_eq!(
            simulate_expected_fight(&bow_bare, &mob).hp_lost_per_kill,
            simulate_expected_fight(&bow_vamp, &mob).hp_lost_per_kill,
            "vampiric rage must not apply to bow attacks"
        );

        // 4. High-pressure near-lethal fight produces non-zero analytical deaths_per_hour while safe fight is 0.
        let safe = simulate_expected_fight(&fighter_bot(SHOT_PLAIN), &mob);
        assert_eq!(safe.deaths_per_hour, 0.0);
        let mut risky_bot = fighter_bot(SHOT_NONE);
        risky_bot.max_hp = 900.0;
        risky_bot.potion_heal = 0.0;
        let mut risky_mob = level40_mob(1);
        risky_mob.attacker.p_atk = 220.0;
        let risky = simulate_expected_fight(&risky_bot, &risky_mob);
        assert!(
            risky.survived && risky.deaths_per_hour > 0.0,
            "dangerous fight must report non-zero death risk: survived={}, hp_lost={}, deaths={}",
            risky.survived,
            risky.hp_lost_per_kill,
            risky.deaths_per_hour
        );
    }

    #[test]
    fn killing_blow_counts_swing_duration_and_tracks_actual_combat_mp_surplus() {
        // 1. One-shot kill must count its full swing/cast duration instead of collapsing to 0.1s.
        let mut strong = fighter_bot(SHOT_PLAIN);
        strong.normal_swing_ms = 900.0;
        strong.attacker.p_atk = 5000.0;
        let mut fragile = level40_mob(1);
        fragile.max_hp = 50.0;
        let oneshot = simulate_expected_fight(&strong, &fragile);
        assert!(oneshot.survived);
        assert!(
            (oneshot.fight_s - 0.9).abs() < 1e-6,
            "1-shot kill must record full swing duration 0.9s, got {}",
            oneshot.fight_s
        );

        // 2. Non-mana-sitting melee fighter that spends standing MP regen on an offensive skill
        // must only report the unspent residual MP as `combat_mp_surplus_per_kill`, never the gross regen.
        let mut fighter = fighter_bot(SHOT_NONE);
        fighter.normal_swing_ms = 1000.0;
        fighter.mp_regen_stand_per_s = 2.0;
        fighter.max_mp = 500.0;
        fighter.sits_for_mana = false;
        fighter.is_mage = false;
        fighter.is_bow = false;
        fighter.potion_heal = 0.0;
        fighter.skills.push(SimSkill {
            magic: false,
            blow: false,
            area: false,
            undead_only: false,
            rolls_magic_level: false,
            vuln_idx: 0,
            power: 200.0,
            mp_cost: 20.0,
            cast_ms: 1000.0,
            reuse_ms: 1000.0,
            skill_crit_rate: 0.0,
            blow_land_chance: 1.0,
            magic_level: 0.0,
            level_depend: 0.0,
            drain_ratio: 0.0,
            shots_per_cast: 0.0,
        });
        let mut tough_mob = level40_mob(1);
        tough_mob.max_hp = 4500.0;
        tough_mob.attacker.p_atk = 10.0;
        let with_skill = simulate_expected_fight(&fighter, &tough_mob);
        assert!(with_skill.survived);
        let gross_regen = fighter.mp_regen_stand_per_s * with_skill.fight_s;
        assert!(
            with_skill.combat_mp_surplus_per_kill < gross_regen * 0.5,
            "spent offensive MP must reduce surplus: surplus={}, gross_regen={}",
            with_skill.combat_mp_surplus_per_kill,
            gross_regen
        );
        // Without offensive skills, surplus equals full combat standing regen (capped by max_mp).
        fighter.skills.clear();
        let no_skill = simulate_expected_fight(&fighter, &tough_mob);
        assert!(no_skill.survived);
        let expected_surplus = (fighter.mp_regen_stand_per_s * no_skill.fight_s).min(fighter.max_mp);
        assert!(
            (no_skill.combat_mp_surplus_per_kill - expected_surplus).abs() < 1e-6,
            "no-skill melee surplus must match combat standing regen: got {}, expected {}",
            no_skill.combat_mp_surplus_per_kill,
            expected_surplus
        );
    }

    #[test]
    fn chain_kill_potion_demand_triggers_above_margin_and_stays_zero_below() {
        let mut cache = SpotEvalCache::new(64);
        let npc_cat = NpcCatalog::new();
        let mut profiles = CompiledProfileSet::new(Vec::new(), None).expect("empty");
        let mut bot = fighter_bot(SHOT_NONE);
        bot.potion_threshold_ratio = 0.35;
        bot.potion_heal = 336.0;
        let kit = BotKitSpec {
            bot,
            uptime_share: 1.0,
            run_spd: 120.0,
            hp_regen_move_per_s: 2.0,
            mp_regen_move_per_s: 1.0,
            self_heal: None,
        };
        let mut easy_mob = level40_mob(1);
        easy_mob.npc_id = 1;
        easy_mob.max_hp = 300.0;
        easy_mob.attacker.p_atk = 40.0;
        let mut hard_mob = level40_mob(1);
        hard_mob.npc_id = 2;
        hard_mob.max_hp = 2400.0;
        hard_mob.attacker.p_atk = 220.0;

        let mut mobs = HashMap::new();
        mobs.insert(1, MobCatalogRecord { spec: easy_mob, exp: 500.0, sp: 50.0 });
        mobs.insert(2, MobCatalogRecord { spec: hard_mob, exp: 3000.0, sp: 250.0 });

        let easy_out = eval_spot_combat_in_process(
            &mut cache, &npc_cat, &mut profiles, 1, &kit, 40, SHOT_NONE, &mobs,
            10.0, 36_000_000.0, &[1], &[10.0], &[f64::NAN], &[0], &[0], &[], &[],
        ).expect("easy spot");
        let hard_out = eval_spot_combat_in_process(
            &mut cache, &npc_cat, &mut profiles, 1, &kit, 40, SHOT_NONE, &mobs,
            10.0, 36_000_000.0, &[2], &[10.0], &[f64::NAN], &[0], &[0], &[], &[],
        ).expect("hard spot");
        assert_eq!(easy_out.potions_per_kill, 0.0, "easy spot must predict 0 potions/kill");
        assert!(
            hard_out.potions_per_kill > 0.01 && hard_out.potions_per_kill < 0.5,
            "hard spot with >8% net HP drain must predict realistic chain-kill potion demand, got {}",
            hard_out.potions_per_kill
        );

        // Disabled potion threshold (0.0) on the same hard mob must stay strictly 0.0.
        let mut disabled_kit = kit.clone();
        disabled_kit.bot.potion_threshold_ratio = 0.0;
        let disabled_out = eval_spot_combat_in_process(
            &mut cache, &npc_cat, &mut profiles, 3, &disabled_kit, 40, SHOT_NONE, &mobs,
            10.0, 36_000_000.0, &[2], &[10.0], &[f64::NAN], &[0], &[0], &[], &[],
        ).expect("disabled potion spot");
        assert_eq!(disabled_out.potions_per_kill, 0.0, "potion_threshold_ratio=0 must disable chain potions");

        // Starter Lv 1 bot losing ~10 HP when a Lesser Healing Potion heals 112 HP must not trigger chain potions.
        let mut starter_bot = fighter_bot(SHOT_NONE);
        starter_bot.level = 1.0;
        starter_bot.max_hp = 80.0;
        starter_bot.potion_heal = 112.0;
        starter_bot.potion_threshold_ratio = 0.35;
        starter_bot.attacker = basic_view(25.0, 10.0, 60.0, 40.0);
        starter_bot.defender = starter_bot.attacker;
        let starter_kit = BotKitSpec {
            bot: starter_bot,
            uptime_share: 1.0,
            run_spd: 115.0,
            hp_regen_move_per_s: 0.5,
            mp_regen_move_per_s: 0.5,
            self_heal: None,
        };
        let mut gremlin = level40_mob(1);
        gremlin.npc_id = 3;
        gremlin.level = 1.0;
        gremlin.max_hp = 45.0;
        gremlin.attacker = basic_view(12.0, 5.0, 40.0, 30.0);
        gremlin.defender = gremlin.attacker;
        mobs.insert(3, MobCatalogRecord { spec: gremlin, exp: 35.0, sp: 2.0 });
        let starter_out = eval_spot_combat_in_process(
            &mut cache, &npc_cat, &mut profiles, 2, &starter_kit, 1, SHOT_NONE, &mobs,
            10.0, 36_000_000.0, &[3], &[10.0], &[f64::NAN], &[0], &[0], &[], &[],
        ).expect("starter spot");
        assert_eq!(starter_out.potions_per_kill, 0.0, "starter spot losing <35% of a potion heal must predict 0 potions/kill");
    }

    #[test]
    fn world_data_mob_sanitization_and_catalog_override_precedence() {
        use l2_world_data::{
            ExperienceTable, NpcEntry, NpcMatchupRecord, NpcSpotMeta, StaticWorldData,
            AI_TYPE_FIGHTER,
        };
        use std::sync::Arc;

        // Degenerate NaN / 0 fields must sanitize identically to SpotEvalNative.packMobSpec.
        let mut raw_matchup = NpcMatchupRecord::unhuntable();
        raw_matchup.huntable = true;
        raw_matchup.level = 0.0;
        raw_matchup.max_hp = 500.0;
        raw_matchup.p_atk = f64::NAN;
        raw_matchup.m_atk = f64::NAN;
        raw_matchup.p_def = 0.0;
        raw_matchup.m_def = f64::NAN;
        raw_matchup.vuln[0] = f64::NAN;
        let spot_meta = NpcSpotMeta::from_skills(
            false, false, 10.0, AI_TYPE_FIGHTER, 0.0, 500.0, 50.0, &[], &[],
        );
        let entry = NpcEntry {
            self_id: 88891,
            matchup: raw_matchup.clone(),
            spot: spot_meta,
        };
        let rec = mob_record_from_world_entry(&entry);
        assert_eq!(rec.spec.level, 1.0);
        assert_eq!(rec.spec.attacker.p_atk, 0.0);
        assert_eq!(rec.spec.defender.p_def, 1.0);
        assert_eq!(rec.spec.defender.m_def, 1.0);
        assert_eq!(rec.spec.vuln[0], 1.0);
        assert_eq!(rec.spec.spell_magic_level, 1.0);

        // eval_spot_combat_in_process reads directly from StaticWorldData with empty mobs map,
        // and respects explicit NpcCatalog + mobs override precedence.
        let world = Arc::new(StaticWorldData::new(
            777,
            HashMap::new(),
            vec![],
            ExperienceTable::default(),
        ));
        world.register_npc(entry).unwrap();

        let mut npc_cat = NpcCatalog::from_world(Arc::clone(&world));
        let mut profiles = CompiledProfileSet::new(Vec::new(), None).unwrap();
        let mut cache = SpotEvalCache::new(64);
        let kit = BotKitSpec {
            bot: fighter_bot(SHOT_NONE),
            uptime_share: 1.0,
            run_spd: 120.0,
            hp_regen_move_per_s: 1.0,
            mp_regen_move_per_s: 1.0,
            self_heal: None,
        };
        let empty_mobs: HashMap<u32, MobCatalogRecord> = HashMap::new();
        let from_world = eval_spot_combat_in_process(
            &mut cache, &npc_cat, &mut profiles, 1, &kit, 40, SHOT_NONE, &empty_mobs,
            10.0, 36_000_000.0, &[88891], &[10.0], &[f64::NAN], &[0], &[0], &[], &[],
        )
        .expect("eval directly from StaticWorldData");
        assert!(from_world.kills > 0.0);
        let expected_world_exp = 500.0 * mob_exp_gap_factor(40, 1.0);
        assert!((from_world.exp_per_kill - expected_world_exp).abs() < 1e-9);

        // Explicit NpcCatalog override + mobs map entry must override StaticWorldData.
        let mut override_matchup = raw_matchup;
        override_matchup.level = 40.0;
        override_matchup.max_hp = 2000.0;
        npc_cat.register(88891, override_matchup);
        let mut override_mob = level40_mob(1);
        override_mob.npc_id = 88891;
        let mut override_mobs = HashMap::new();
        override_mobs.insert(
            88891,
            MobCatalogRecord {
                spec: override_mob,
                exp: 9999.0,
                sp: 999.0,
            },
        );
        let mut cache2 = SpotEvalCache::new(64);
        let from_override = eval_spot_combat_in_process(
            &mut cache2, &npc_cat, &mut profiles, 1, &kit, 40, SHOT_NONE, &override_mobs,
            10.0, 36_000_000.0, &[88891], &[10.0], &[f64::NAN], &[0], &[0], &[], &[],
        )
        .expect("eval with explicit override");
        assert!((from_override.exp_per_kill - 9999.0).abs() < 1e-9);
    }
}
