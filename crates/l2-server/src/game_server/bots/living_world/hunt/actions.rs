//! Timed actor actions. The same rules drive solo hunters and party members.
use super::*;
use crate::game_server::{
    bots::tactics::{Restore, blow, reflected},
    damage_modifiers::{TargetHitTerms, target_hit_modifier},
};
use l2_cold_world_core::{
    mob_action::{self, ColdMobActionInput, cold_mob_action},
    npc_choice::TargetImpairments,
    rewards::{OverhitInput, capture_overhit},
};
use l2_hot_combat_core::{DamageTrait, race_stat, shots::action_shot_kind};

pub(in crate::game_server::bots::living_world) fn view(p: &Profile) -> CombatView {
    let s = p.stats;
    CombatView {
        p_atk: s.p_atk,
        p_atk_rnd: s.p_atk_rnd,
        m_atk: s.m_atk,
        p_def: s.p_def,
        m_def: s.m_def,
        crit_rate: s.crit_rate,
        crit_damage_mul: s.crit_damage_mul,
        crit_damage_add: s.crit_damage_add,
        m_crit_rate: s.m_crit_rate,
        dex: s.dex,
        shield_p_def: s.shield_p_def,
        shield_rate: s.shield_rate,
    }
}

pub(super) struct Opponent<'a> {
    pub(super) npc: &'a NpcTemplate,
    skills: &'a [l2_world_data::NpcCombatSkill],
    pub stats: CombatView,
    pub(super) terms: TargetHitTerms,
    ai: u8,
    weapon: u8,
    absorb: f64,
    atk: f64,
    cast: f64,
    accur: f64,
    pub(super) evasion: f64,
    pub(super) reflect: f64,
}

impl<'a> Opponent<'a> {
    pub fn new(npc: &'a NpcTemplate, world: &'a LoadedWorldData, target: &Target) -> Self {
        let mut base = crate::game_server::bots::matchup::monster(world, npc);
        base.stats.p_atk *= target.pressure();
        let mut result = Self {
            npc,
            skills: base.skills,
            stats: base.stats,
            terms: TargetHitTerms {
                playable: false,
                undead: npc.undead,
                race_bonus_stat: race_stat(&npc.race),
                modifiers: npc.passive_damage_modifiers,
            },
            ai: mob_action::mob_ai_type(base.explicit_ai, base.skills, npc.atk_radius as f64),
            weapon: base.weapon,
            absorb: base.absorb,
            atk: npc.atk_spd.max(1) as f64,
            cast: npc.cast_spd.max(1) as f64,
            accur: npc.combat_accuracy(),
            evasion: npc.combat_evasion(),
            reflect: base.reflect,
        };
        for &idx in &target.buffs {
            result.apply_buff(idx as usize);
        }
        result
    }

    fn apply_buff(&mut self, idx: usize) {
        if let Some(s) = self.skills.get(idx) {
            let factors = s.buff_muls.map(|m| if m > 0. { m } else { 1. });
            self.stats.p_atk *= factors[0];
            self.stats.p_def *= factors[1];
            self.stats.m_atk *= factors[2];
            self.stats.m_def *= factors[3];
            self.atk *= factors[4];
            self.cast *= factors[5];
            self.stats.m_crit_rate *= factors[6];
            self.evasion += s.buff_adds[0];
            self.accur += s.buff_adds[1];
            self.reflect += s.buff_adds[2];
        }
    }

    pub fn act(
        &mut self,
        world: &LoadedWorldData,
        target: &mut Target,
        victim: &mut Fighter<'_>,
        shield: Option<u32>,
        at: i64,
        rng: &mut impl ColdRng,
    ) {
        let npc = self.npc;
        let p = victim.p;
        let m = p.modifiers;
        let shield = shield.and_then(|id| world.npc_templates.get(&id));
        let control = victim.control(at);
        if shield.is_none() && !l2_hot_combat_core::can_take_damage(&control) {
            target.ready = at.saturating_add(250);
            return;
        }
        let out = cold_mob_action(
            &ColdMobActionInput {
                mob: self.stats,
                defender: shield.map_or_else(
                    || view(p),
                    |n| {
                        victim
                            .delta
                            .fight
                            .pets
                            .pet
                            .as_ref()
                            .expect("victim has an active pet")
                            .adjusted(n, victim.epoch + at)
                            .0
                    },
                ),
                mob_accur: self.accur,
                defender_evasion: shield.map_or(p.evasion, |n| n.combat_evasion()),
                defender_max_hp: shield.map_or(victim.delta.max_hp, |n| n.max_hp),
                defender_level: shield.map_or(victim.delta.level as f64, |n| n.level as f64),
                // Return additive C4 damage below, outside the JS split model.
                reflect_dam: 0.,
                mob_level: npc.level as f64,
                mob_hp: target.hp,
                mob_max_hp: target.capacity(npc.effective_max_hp()),
                mob_pack: target.pressure(),
                mob_atk_spd: self.atk,
                mob_cast_spd: self.cast,
                mob_is_bow: self.weapon == 1,
                mob_wpn_vuln_idx: self.weapon,
                mob_mp: target.mp,
                mob_mp_at: target.mp_at as f64,
                mob_max_mp: npc.max_mp,
                mob_rev_mp: npc.rev_mp,
                mob_last_debuff_at: target.debuff_at as f64,
                mob_ai_type: self.ai,
                time: at as f64,
                impairments: TargetImpairments {
                    disabled: if shield.is_some() {
                        victim.delta.fight.pets.pet.as_ref().is_some_and(|s| s.disabled > victim.epoch + at)
                    } else {
                        victim.clock.disabled > at || control.disabled
                    },
                    rooted: shield.is_none() && (victim.clock.rooted > at || control.rooted),
                    silenced: shield.is_none() && (victim.clock.silenced > at || control.silenced),
                },
                target_has_vitals: shield.is_none(),
                defender_vulns: if shield.is_some() {
                    [1.; 9]
                } else {
                    [
                        m.bow_wpn_vuln_mul,
                        m.blunt_wpn_vuln_mul,
                        m.dagger_wpn_vuln_mul,
                        m.fire_vuln_mul,
                        m.water_vuln_mul,
                        m.wind_vuln_mul,
                        m.earth_vuln_mul,
                        m.holy_vuln_mul,
                        m.dark_vuln_mul,
                    ]
                },
            },
            self.skills,
            |id| cooldown(&target.reuse, id) as f64,
            |key| {
                target.buffs.iter().any(|&idx| {
                    self.skills
                        .get(idx as usize)
                        .is_some_and(|s| s.effect_name == key)
                })
            },
            |skill| {
                let Some(pet) = shield else { return Some(p.resist.npc(skill)) };
                let key = crate::game_server::bots::profile::resist::family(skill);
                let (add, mul) = world.npc_effect_traits.terms(pet.self_id, key);
                Some((add, mul, None))
            },
            rng,
        );
        target.ready = at + out.delay_ms.ceil().max(250.) as i64;
        target.mp = out.new_mp;
        target.mp_at = out.new_mp_at as i64;
        target.debuff_at = out.new_last_debuff_at as i64;
        if let Some(idx) = out.used_skill_idx {
            set_cooldown(
                &mut target.reuse,
                out.used_skill_id,
                out.used_skill_reuse_until.ceil() as i64,
            );
            if out.buff_applied && !target.buffs.contains(&(idx as u32)) {
                self.apply_buff(idx);
                target.buffs.push(idx as u32);
            }
        }
        if self.absorb > 0. && self.weapon != 1 && out.skill_kind.is_none() && out.damage > 0. {
            let hp = victim.delta.fight.pets.pet.as_ref()
                .filter(|_| shield.is_some()).map_or(victim.delta.hp, |pet| pet.hp);
            let unit = npc.effective_max_hp();
            target.hp += hit::absorbed_hp(self.absorb, out.damage.min(hp), target.one_hp(unit), unit);
        }
        let until = out.impairment_until.ceil() as i64;
        if shield.is_some() {
            victim.delta.fight.pets.tanked += 1;
            victim.delta.fight.incoming += 1;
            victim.wound_pet(
                out.damage,
                if out.impairment_kind == mob_action::IMPAIRMENT_DISABLED {
                    until
                } else {
                    0
                },
            );
            return;
        }
        match out.impairment_kind {
            mob_action::IMPAIRMENT_DISABLED => {
                victim.clock.disabled = victim.clock.disabled.max(until);
                victim.clock.ready = victim.clock.ready.max(until);
            }
            mob_action::IMPAIRMENT_ROOTED => victim.clock.rooted = until,
            mob_action::IMPAIRMENT_SILENCED => victim.clock.silenced = until,
            _ => (),
        }
        victim.delta.fight.mob_debuffs += u32::from(out.effect_landed);
        if out.dot_applied {
            let interval = out.dot_interval_ms.ceil().max(1.) as i64;
            victim.clock.dot.set(&out.dot_effect_name, 0, Periodic {
                at: (out.dot_landed_at.ceil() as i64).saturating_add(interval),
                interval,
                remaining: out.dot_count,
                amount: out.dot_damage,
            });
        }
        victim.delta.fight.incoming += 1;
        victim.delta.hp = (victim.delta.hp - out.damage).max(0.);
        if out.damage > 0. && victim.delta.hp > 0. && victim.book().sleeping() {
            let fight = &mut victim.delta.fight;
            let book = fight.effects.get_or_insert_with(|| Box::new(victim.bot.buffs.clone()));
            fight.stats_changed |= book.wake();
        }
        if out.skill_kind.is_none() {
            target.hp -= reflected(out.damage, p.reflect, self.weapon == 1);
        }
    }
}

impl Fighter<'_> {
    fn potion(&mut self, at: i64) {
        if self.delta.hp > 0.35 * self.delta.max_hp
            || cooldown(&self.clock.reuse, recovery::POTION_REUSE) > at
        {
            return;
        }
        let d = &mut self.delta;
        let Some(dose) = recovery::drink(
            self.bot,
            &mut d.fight.expenses,
            d.hp,
            d.max_hp,
            at,
            self.clock.potion.is_some(),
            false,
        ) else {
            return;
        };
        d.hp = (d.hp + dose.heal).min(d.max_hp);
        if let Some(p) = dose.hot {
            self.clock.potion = Some(p);
        }
        set_cooldown(
            &mut self.clock.reuse,
            recovery::POTION_REUSE,
            at + recovery::DRINK_MS,
        );
    }
}

fn heal_choice(members: &[Fighter<'_>], index: usize, at: i64) -> Option<(usize, Restore)> {
    let healer = &members[index];
    if healer.p.tactics.restores.is_empty() || healer.clock.silenced > at
        || !l2_hot_combat_core::can_cast(&healer.control(at), true)
    {
        return None;
    }
    let injured = members
        .iter()
        .filter(|f| f.delta.hp > 0. && f.delta.hp < f.delta.max_hp * 0.7)
        .count();
    for mana in [false, true] {
        if !mana && injured == 0 {
            continue;
        }
        let mut best = None;
        let mut best_score = 0.;
        for (i, f) in members.iter().enumerate() {
            let d = &f.delta;
            if d.hp <= 0. || (mana && (i == index || !f.p.tactics.rest_mana)) {
                continue;
            }
            let (current, max) = if mana {
                (d.mp, d.max_mp)
            } else {
                (d.hp, d.max_hp)
            };
            let ratio = current / max.max(1.);
            if ratio >= if mana { 0.35 } else { 0.7 } {
                continue;
            }
            for h in &healer.p.tactics.restores {
                if h.mana != mana
                    || h.self_only
                    || (i == index && h.hp_cost > 0.)
                    || !h.permitted(healer.delta.hp, healer.delta.max_hp)
                    || (h.clan_only
                        && i != index
                        && (healer.bot.clan_id == 0 || f.bot.clan_id != healer.bot.clan_id))
                    || h.covered(
                        &f.delta
                            .fight
                            .effects
                            .as_deref()
                            .unwrap_or(&f.bot.buffs)
                            .active,
                        f.epoch.saturating_add(at).max(0) as u64,
                    )
                    || h.cost > healer.delta.mp
                    || h.hp_cost >= healer.delta.hp
                    || cooldown(&healer.clock.reuse, h.id) > at
                {
                    continue;
                }
                let score = if ratio <= 0.35 { 1e6 } else { 0. }
                    + (1. - ratio) * 1000.
                    + h.score(max - current, max, injured);
                if score > best_score {
                    best_score = score;
                    best = Some((i, *h));
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

pub(super) fn act(
    members: &mut [Fighter<'_>],
    index: usize,
    at: i64,
    mob: &Opponent<'_>,
    target: &mut Target,
    world: &LoadedWorldData,
    rng: &mut impl ColdRng,
) -> OverhitInput {
    let party = members.len() > 1;
    let control = members[index].control(at);
    if !l2_hot_combat_core::can_attack(&control) {
        return OverhitInput::none();
    }
    let paid = members[index].clock.cast.take();
    if let Some(cast) = paid.filter(|p| p.recipient != 0) {
        let before = members[index].delta.hp;
        casts::heal(members, index, at, cast, world, true);
        if !party && let Some(pace) = &mut target.pace {
            pace.healed += (members[index].delta.hp - before).max(0.);
        }
        return OverhitInput::none();
    }
    if paid.is_none() {
        members[index].potion(at);
        let solo = members.len() == 1;
        if members[index].p.tactics.servitors.is_some()
            && members[index].defer_to_pet(world, at, mob, target.hp, solo)
        {
            return OverhitInput::none();
        }
    }
    if paid.is_none() {
        let choice = if party {
            heal_choice(members, index, at)
        } else {
            members[index].self_heal(target, at).map(|h| (index, h))
        };
        if let Some((recipient, h)) = choice {
            let target_id = members[recipient].bot.id;
            let f = &mut members[index];
            f.start_heal(h, target_id, at);
            f.delta.fight.solo_heals += u32::from(!party);
            return OverhitInput::none();
        }
    }
    let f = &mut members[index];
    if paid.is_none() && super::soul::try_cast(world, f, target, at) {
        return OverhitInput::none();
    }
    let p = f.p;
    let d = &mut f.delta;
    let attacker = view(p);
    let bow = p.weapon.is_bow();
    let attack = if let Some(cast) = paid {
        if let Some(focus) = p
            .tactics
            .focus
            .as_deref()
            .filter(|a| a.skill.skill_id == cast.id && a.skill.level == cast.rank)
        {
            if !l2_hot_combat_core::can_cast(&control, focus.skill.magic) {
                return OverhitInput::none();
            }
            focus
                .conditions
                .flow
                .resolve(&mut f.clock.charges, at.max(0) as u64);
            d.fight.focus_casts += 1;
            return OverhitInput::none();
        }
        let Some(a) = p
            .tactics
            .attacks
            .iter()
            .find(|a| a.skill.skill_id == cast.id && a.skill.level == cast.rank)
        else {
            return OverhitInput::none();
        };
        if (a.skill.magic && f.clock.silenced > at) || !l2_hot_combat_core::can_cast(&control, a.skill.magic) {
            return OverhitInput::none();
        }
        if !a
            .conditions
            .pay(f.bot, &mut d.fight.expenses, mob.npc.undead)
        {
            return OverhitInput::none();
        }
        let flow = a.conditions.flow;
        let Some(factor) = flow.resolve(&mut f.clock.charges, at.max(0) as u64) else {
            return OverhitInput::none();
        };
        d.fight.charge_spenders += u32::from(flow.need > 0);
        Some((a, cast.shots(), factor))
    } else if let Some(a) = p.tactics.choose_attack(
        f.bot,
        d.hp,
        d.mp,
        p.stats.p_atk,
        f.clock.silenced > at,
        |id| cooldown(&f.clock.reuse, id) <= at,
        crate::game_server::bots::tactics::Aim {
            undead: mob.npc.undead,
            party: Some(party),
            charges: f.clock.charges.current(at.max(0) as u64),
            control,
            raid: mob.npc.raid_boss,
            opponent: Some((target.hp, mob.stats.p_def, mob.stats.m_def)),
            terms: Some(&mob.terms),
            expenses: Some(&d.fight.expenses),
            ..Default::default()
        },
    ) {
        let s = &a.skill;
        let shot = if action_shot_kind(s.magic, a.ss_boost).is_some() {
            d.fight.expenses.charge_hunt(f.bot, s.magic)
        } else {
            Default::default()
        };
        d.fight.skills += 1;
        d.hp -= a.hp;
        d.mp -= s.mp_cost;
        f.clock.ready = at + a.delay(shot);
        f.clock.cast = Some(casts::Paid::new(s.skill_id, s.level, 0, shot));
        set_cooldown(&mut f.clock.reuse, s.skill_id, at + a.reuse);
        return OverhitInput::none();
    } else {
        None
    };
    let mut perfect = false;
    let mut lethal = None;
    let mut struck = 1;
    let one_hp = target.one_hp(mob.npc.effective_max_hp());
    let (damage, overhit) = if let Some((a, shot, factor)) = attack {
        let s = &a.skill;
        if a.conditions.area.is_some() {
            d.fight.area_casts += 1;
            struck = target.count();
            d.fight.area_targets += u32::from(struck);
        }
        let modifier = target_hit_modifier(
            s.magic,
            true,
            s.trait_kind,
            p.weapon,
            &p.modifiers,
            &mob.terms,
        );
        let damage = if s.magic {
            if s.rolls_magic
                && !hit::magic_level_lands(
                    d.level as f64,
                    mob.npc.level as f64,
                    s.magic_level,
                    s.level_depend,
                    rng,
                )
            {
                0.
            } else {
                hit::magic_skill(
                    &attacker,
                    &mob.stats,
                    a.power(d.hp, d.max_hp),
                    shot.spiritshot,
                    shot.blessed_spiritshot,
                    modifier,
                    rng,
                )
                .damage
            }
        } else {
            let is_blow = a.conditions.blow.is_some();
            d.fight.blow_attacks += u32::from(is_blow);
            let Some(impact) = blow::cold_physical(
                a,
                f.bot,
                &attacker,
                &mob.stats,
                a.power(d.hp, d.max_hp),
                shot.soulshot,
                bow,
                modifier,
                at,
                rng,
            ) else {
                d.fight.hits += 1;
                return OverhitInput::none();
            };
            d.fight.blows_landed += u32::from(is_blow);
            perfect = impact.shield == hit::SHIELD_DEFENSE_PERFECT_BLOCK;
            if !perfect {
                lethal = a.conditions.lethal.map(|rule| (rule, s.magic_level));
            }
            impact.damage
        };
        let damage = crate::game_server::bots::tactics::charges::scale(damage, factor);
        d.hp = (d.hp
            + f64::from(struck) * hit::calc_drain_heal(damage, one_hp, a.drain.0, a.drain.1))
        .min(d.max_hp);
        if a.debuff && damage > 0. && damage * f64::from(struck) < target.hp && !perfect {
            effects::on_hit(world, mob, target, f.bot.id, d, attacker.m_atk, s, shot, struck, at, rng);
        }
        (damage, a.overhit)
    } else {
        f.clock.ready = at + p.swing_ms;
        if bow && (d.mp < p.ammo.bow_mp || !d.fight.expenses.spend(f.bot, p.ammo.arrow, 1)) {
            return OverhitInput::none();
        }
        if bow {
            d.mp -= p.ammo.bow_mp;
        }
        let shot = d.fight.expenses.charge_hunt(f.bot, false);
        let damage = if hit::hit_succeeds(p.accuracy, mob.evasion, rng) {
            let modifier = target_hit_modifier(
                false,
                false,
                DamageTrait::None,
                p.weapon,
                &p.modifiers,
                &mob.terms,
            );
            hit::melee(
                &attacker,
                &mob.stats,
                shot.soulshot,
                true,
                bow,
                modifier,
                0.,
                rng,
            )
            .damage
        } else {
            0.
        };
        let returned = reflected(damage, mob.reflect, bow);
        let gain = if bow {
            0.
        } else {
            hit::absorbed_hp(p.absorb, damage.min(one_hp), d.hp, d.max_hp)
        };
        d.hp = (d.hp - returned).max(0.);
        if d.hp > 0. {
            d.hp = (d.hp + gain).min(d.max_hp);
        }
        (damage, false)
    };
    d.fight.hits += 1;
    let context = capture_overhit(overhit, damage, target.hp, mob.npc.effective_max_hp());
    f.clock.hate = l2_cold_world_core::fight_loop::add_hate(f.clock.hate, damage);
    target.hp -= damage * f64::from(struck);
    if let Some((rule, magic_level)) = lethal
        && damage > 0.
        && one_hp - damage > 1.
        && !mob.npc.raid_boss
        && mob.npc.is_killable()
        && let Some(roll) = crate::game_server::skills::roll_lethal(
            rule,
            magic_level,
            d.level as f64,
            mob.npc.level as f64,
            one_hp - damage,
            mob.npc.effective_max_hp(),
            0.,
            rng,
        )
    {
        target.hp -= (one_hp - damage - roll.hp_after).max(0.);
        d.fight.lethal_strikes += 1;
    }
    context
}
