//! Paid casts and damage share the hunter's learned ranks, timers, gear and inventory.
//! The combatants are the server actors. Visibility only determines packet emission.
use super::*;
use crate::game_server::{
    bots::tactics::{Attack, Restore, reflected},
    damage_modifiers::{TargetHitTerms, combined_damage_modifier},
    packets::build_vitals_status_update,
};
use l2_c4_protocol::game_responses::{
    encode_attack, encode_die, encode_magic_skill_launched, encode_skill_started,
};
use l2_cold_world_core::hit_rules as hit;
use l2_hot_combat_core::{
    DamageTrait, HITFLAG_CRIT, HITFLAG_MISS, HITFLAG_SHLD, PvpDamageKind,
    shots::{action_shot_kind, soulshot_attack_flags},
};

fn pos(b: &BotState) -> (i32, i32, i32) {
    (b.loc_x, b.loc_y, b.loc_z)
}
fn distance(a: &BotState, b: &BotState) -> f64 {
    (a.loc_x as f64 - b.loc_x as f64)
        .hypot(a.loc_y as f64 - b.loc_y as f64)
        .hypot(a.loc_z as f64 - b.loc_z as f64)
}
fn clear(l: &LivingWorld, a: &BotState, b: &BotState) -> bool {
    let Some(geo) = &l.tick_geo_world else {
        return true;
    };
    let (garden_closed, masks, clan_hall_closed_mask) = l.geodata_barriers.as_deref().map_or(
        (
            false,
            [0; crate::game_server::geodata::SIEGE_CASTLE_COUNT],
            0,
        ),
        |g| g.snapshot(),
    );
    let barriers = l2_geodata_core::DynamicBarriers {
        garden_closed,
        siege_masks: &masks,
        clan_hall_closed_mask,
    };
    match geo.has_line_of_sight(
        a.loc_x.into(),
        a.loc_y.into(),
        a.loc_z.into(),
        b.loc_x.into(),
        b.loc_y.into(),
        b.loc_z.into(),
        barriers,
    ) {
        l2_geodata_core::LosOutcome::Result(ok) => ok,
        l2_geodata_core::LosOutcome::NeedRegion(x, y) => !l.available_geo_regions.contains(&(x, y)),
    }
}
enum Spell {
    Harm(Attack),
    Heal(Restore),
}
impl Encounter {
    fn responsibility(&self, side: u32) -> &'static str {
        match (self.revenge, side) {
            (true, 0) => "aggression",
            (false, 1) => "provoked",
            _ => "defense",
        }
    }

    fn patient(&self, l: &LivingWorld, from: usize, at: i64) -> Option<(Restore, i64)> {
        let f = &self.roster[from];
        let a = &l.bots[l.by_id[&f.id]];
        let kit = &a.profile.as_ref()?.tactics;
        if kit.restores.is_empty() {
            return None;
        }
        let mut best = None;
        let mut need = 0.35;
        for t in self.roster.iter().filter(|t| t.side == f.side) {
            let b = &l.bots[l.by_id[&t.id]];
            let missing = 1. - b.hp / b.max_hp;
            if missing <= need || b.hp <= 0. {
                continue;
            }
            let Some(h) = kit.restores.iter().find(|h| {
                !h.mana
                    && !h.periodic_only
                    && h.cost <= a.mp
                    && h.hp_cost < a.hp
                    && a.buffs.available(h.id, at as u64)
                    && (a.id == b.id
                        || (!h.self_only
                            && (!h.clan_only || (a.clan_id != 0 && a.clan_id == b.clan_id))
                            && distance(a, b) <= h.range
                            && clear(l, a, b)))
            }) else {
                continue;
            };
            need = missing;
            best = Some((*h, b.id));
        }
        best
    }

    fn begin(&mut self, l: &mut LivingWorld, from: usize, id: i64, spell: Spell, at: i64) {
        let f = &mut self.roster[from];
        let a = &mut l.bots[l.by_id[&f.id]];
        let id = if matches!(&spell,Spell::Harm(k) if k.conditions.flow.focus) {
            a.id
        } else {
            id
        };
        let (skill, rank, ms, reuse, shots) = match spell {
            Spell::Harm(k) => {
                let s = k.skill;
                let shots = if action_shot_kind(s.magic, k.ss_boost).is_some() {
                    a.charge_attack(s.magic)
                } else {
                    Default::default()
                };
                a.hp -= k.hp;
                a.mp -= s.mp_cost;
                (s.skill_id, s.level, k.delay(shots), k.reuse, shots)
            }
            Spell::Heal(h) => {
                let shots = if h.boost {
                    a.charge_attack(true)
                } else {
                    Default::default()
                };
                a.hp -= h.hp_cost;
                a.mp -= h.cost;
                (h.id, h.level, h.delay(shots), h.reuse, shots)
            }
        };
        a.buffs.reserve(skill, at as u64, ms.max(reuse) as u64);
        f.ready = at + ms.max(1);
        f.cast = Some(hunt::Paid::new(skill, rank, id, shots));
        if l.bot_visibility.is_tracked(a.id) {
            l.contests.packets.push((
                a.id,
                encode_skill_started(
                    a.id as i32,
                    id as i32,
                    skill as i32,
                    rank,
                    ms as i32,
                    reuse as i32,
                    a.loc_x,
                    a.loc_y,
                    a.loc_z,
                ),
            ));
            self.vitals(l, from);
        }
    }

    fn heal(&self, l: &mut LivingWorld, from: usize, paid: hunt::Paid, at: i64) {
        let f = &self.roster[from];
        let i = l.by_id[&f.id];
        let Some(h) = l.bots[i]
            .profile
            .as_ref()
            .expect("bot profile was loaded")
            .tactics
            .restores
            .iter()
            .find(|h| h.id == paid.id && h.level == paid.rank && !h.mana && !h.periodic_only)
            .copied()
        else {
            return;
        };
        let mut recipients = Vec::new();
        let shots = paid.shots();
        for (n, t) in self.roster.iter().enumerate() {
            if t.side != f.side
                || (!h.group && t.id != paid.recipient)
                || (h.self_only && t.id != f.id)
            {
                continue;
            }
            let j = l.by_id[&t.id];
            let (a, b) = (&l.bots[i], &l.bots[j]);
            if b.hp <= 0.
                || (i != j
                    && ((h.clan_only && (a.clan_id == 0 || a.clan_id != b.clan_id))
                        || distance(a, b) > h.range
                        || !clear(l, a, b)))
            {
                continue;
            }
            let gain = if h.fixed || h.percent {
                h.amount(b.max_hp)
            } else {
                hit::calc_heal_amount(h.power, shots.spiritshot, shots.blessed_spiritshot)
            };
            let helped = i != j && b.hp < b.max_hp * 0.4 && gain >= b.max_hp * 0.05;
            l.bots[j].hp = (b.hp + gain).min(b.max_hp);
            if helped {
                if l.bots[j].remember(f.id, Interaction::Healed, false, at) {
                    l.field_report(t.id, f.id, "healed", "cooperation", at, self.id);
                }
                if t.last > 0
                    && t.last != f.id
                    && (0..15000).contains(&(at - t.last_at))
                    && let Some(&victim) = l.by_id.get(&t.last)
                {
                    if l.bots[victim].remember(f.id, Interaction::AidedOpponent, false, at) {
                        l.field_report(
                            t.last,
                            f.id,
                            "aided_opponent",
                            self.responsibility(f.side),
                            at,
                            self.id,
                        );
                    }
                }
            }
            recipients.push(t.id as i32);
            self.vitals(l, n);
        }
        if !recipients.is_empty() {
            l.work.feud_heals += 1;
            if l.bot_visibility.is_tracked(f.id) {
                l.contests.packets.push((
                    f.id,
                    encode_magic_skill_launched(
                        f.id as i32,
                        paid.id as i32,
                        paid.rank,
                        &recipients,
                    ),
                ));
            }
        }
    }

    fn vitals(&self, l: &mut LivingWorld, n: usize) {
        let f = &self.roster[n];
        if !l.bot_visibility.is_tracked(f.id) {
            return;
        }
        let a = &l.bots[l.by_id[&f.id]];
        let limit = a.profile.as_ref().map_or(0., |p| p.max_cp);
        l.bot_visibility.set_tracked_cp(f.id, f.cp, limit);
        l.contests.packets.push((
            f.id,
            build_vitals_status_update(f.id as i32, a.hp, a.max_hp, a.mp, a.max_mp, f.cp, limit),
        ));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn act(
        &mut self,
        l: &mut LivingWorld,
        w: &LoadedWorldData,
        cfg: &SimulationConfig,
        from: usize,
        to: usize,
        at: i64,
        rng: &mut FastRng,
    ) -> bool {
        let src = self.roster[from].id;
        let i = l.by_id[&src];
        self.roster[from].ready = at + 100;
        let cast = self.roster[from].cast.take();
        if l.bot_visibility.is_tracked(src) {
            l.work.feud_hot_actions += 1
        }
        if let Some(paid) = cast.filter(|p| p.recipient == src)
            && let Some(prep) = l.bots[i]
                .profile
                .as_ref()
                .and_then(|p| p.tactics.focus.as_deref())
                .filter(|a| a.skill.skill_id == paid.id && a.skill.level == paid.rank)
        {
            let flow = prep.conditions.flow;
            flow.resolve(&mut l.bots[i].buffs.charges, at as u64);
            l.work.focus_casts += 1;
            if l.bot_visibility.is_tracked(src) {
                l.contests.packets.push((
                    src,
                    encode_magic_skill_launched(
                        src as i32,
                        paid.id as i32,
                        paid.rank,
                        &[src as i32],
                    ),
                ));
            }
            return false;
        }
        let to = if let Some(paid) = cast {
            let Some(n) = self.roster.iter().position(|t| t.id == paid.recipient) else {
                return false;
            };
            if self.roster[from].side == self.roster[n].side {
                self.heal(l, from, paid, at);
                return false;
            }
            n
        } else {
            if let Some((h, id)) = self.patient(l, from, at) {
                self.begin(l, from, id, Spell::Heal(h), at);
                return false;
            }
            to
        };
        let dest = self.roster[to].id;
        let j = l.by_id[&dest];
        let (a, b) = (&l.bots[i], &l.bots[j]);
        let (p, q) = (a.loaded_profile(), b.loaded_profile());
        let dist = distance(a, b);
        let bow = p.weapon.is_bow();
        let attacker = hunt::hit_view(p);
        let defender = hunt::hit_view(q);
        let terms = TargetHitTerms {
            playable: true,
            undead: false,
            race_bonus_stat: None,
            modifiers: q.modifiers,
        };
        let mut lethal = None;
        let damage = if let Some(paid) = cast {
            let Some(k) = p
                .tactics
                .attacks
                .iter()
                .find(|k| k.skill.skill_id == paid.id && k.skill.level == paid.rank)
            else {
                return false;
            };
            if dist > k.effect_range || !clear(l, a, b) {
                return false;
            }
            let mut debit = crate::game_server::bots::loot::Bag::default();
            if !k.conditions.pay(a, &mut debit, false) {
                return false;
            }
            let mut stack = a.buffs.charges;
            let Some(factor) = k.conditions.flow.resolve(&mut stack, at as u64) else {
                return false;
            };
            if k.conditions.flow.need > 0 {
                l.work.charge_spenders += 1;
            }
            l.work.arrows_used += u64::from(k.conditions.arrow);
            let s = k.skill;
            let shot = paid.shots();
            let kind = if s.magic {
                PvpDamageKind::Magic
            } else {
                PvpDamageKind::PhysicalSkill
            };
            let modifier = combined_damage_modifier(
                s.magic,
                true,
                s.trait_kind,
                p.weapon,
                true,
                kind,
                &p.modifiers,
                &terms,
            );
            let damage = if s.magic {
                if s.rolls_magic
                    && !hit::magic_level_lands(
                        a.level as f64,
                        b.level as f64,
                        s.magic_level,
                        s.level_depend,
                        rng,
                    )
                {
                    0.
                } else {
                    hit::magic_skill(
                        &attacker,
                        &defender,
                        k.power(a.hp, a.max_hp),
                        shot.spiritshot,
                        shot.blessed_spiritshot,
                        modifier,
                        rng,
                    )
                    .damage
                }
            } else {
                let is_blow = k.conditions.blow.is_some();
                l.work.blow_attacks += u64::from(is_blow);
                if let Some(impact) = crate::game_server::bots::tactics::blow::cold_physical(
                    k,
                    a,
                    &attacker,
                    &defender,
                    k.power(a.hp, a.max_hp),
                    shot.soulshot,
                    bow,
                    modifier,
                    at,
                    rng,
                ) {
                    l.work.blows_landed += u64::from(is_blow);
                    if impact.shield != hit::SHIELD_DEFENSE_PERFECT_BLOCK {
                        lethal = k.conditions.lethal.map(|rule| (rule, s.magic_level));
                    }
                    impact.damage
                } else {
                    0.
                }
            };
            let damage = crate::game_server::bots::tactics::charges::scale(damage, factor);
            l.work.feud_spells += 1;
            if (k.conditions.blow.is_none() || damage > 0.) && l.bot_visibility.is_tracked(src) {
                l.contests.packets.push((
                    src,
                    encode_magic_skill_launched(
                        src as i32,
                        paid.id as i32,
                        paid.rank,
                        &[dest as i32],
                    ),
                ));
            }
            let hp_dmg = (damage - self.roster[to].cp).max(0.);
            l.bots[i].hp =
                (a.hp + hit::calc_drain_heal(hp_dmg, b.hp, k.drain.0, k.drain.1)).min(a.max_hp);
            l.bots[i].buffs.charges = stack;
            if !debit.is_empty() {
                l.bots[i].spend_bag(debit);
            }
            damage
        } else {
            let skill = p
                .tactics
                .choose_attack(
                    a,
                    a.hp,
                    a.mp,
                    p.stats.p_atk,
                    false,
                    |id| a.buffs.available(id, at as u64),
                    crate::game_server::bots::tactics::Aim {
                        pvp: true,
                        distance: dist,
                        terms: Some(&terms),
                        charges: a.buffs.charges.current(at as u64),
                        ..Default::default()
                    },
                )
                .copied();
            let sight = clear(l, a, b);
            if let Some(k) = skill.filter(|k| sight && dist <= k.skill.range.max(40.)) {
                self.begin(l, from, dest, Spell::Harm(k), at);
                return false;
            }
            if !sight || dist > p.attack_range.max(40.) {
                self.roster[from].ready = at + 500;
                l.pursue(w, i, j, self.id, at);
                return false;
            }
            let modifier = combined_damage_modifier(
                false,
                false,
                DamageTrait::None,
                p.weapon,
                true,
                PvpDamageKind::Melee,
                &p.modifiers,
                &terms,
            );
            self.roster[from].ready = at + p.swing_ms.max(1);
            let (accuracy, evasion, rank, absorb) = (p.accuracy, q.evasion, p.ammo.rank, p.absorb);
            let a = &mut l.bots[i];
            if bow {
                if !a.draw_arrow() {
                    l.work.pvp_out_of_arrows += 1;
                    return false;
                }
                l.work.arrows_used += 1;
            }
            let shot = a.charge_attack(false);
            let mut flags = soulshot_attack_flags(shot.soulshot, rank);
            let damage = if hit::hit_succeeds(accuracy, evasion, rng) {
                let hit = hit::melee(
                    &attacker,
                    &defender,
                    shot.soulshot,
                    true,
                    bow,
                    modifier,
                    0.,
                    rng,
                );
                if hit.critical {
                    flags |= HITFLAG_CRIT
                }
                if hit.shield != 0 {
                    flags |= HITFLAG_SHLD
                }
                hit.damage
            } else {
                flags |= HITFLAG_MISS;
                0.
            };
            if !bow {
                let hp_dmg = (damage - self.roster[to].cp).max(0.).min(l.bots[j].hp);
                let a = &mut l.bots[i];
                a.hp += hit::absorbed_hp(absorb, hp_dmg, a.hp, a.max_hp);
            }
            l.work.feud_swings += 1;
            if l.bot_visibility.is_tracked(src) {
                let (x, y, z) = pos(&l.bots[i]);
                l.contests.packets.push((
                    src,
                    encode_attack(
                        src as i32,
                        dest as i32,
                        damage.round() as i32,
                        flags,
                        x,
                        y,
                        z,
                        &[],
                    ),
                ));
            }
            damage
        };
        self.damage(l, w, cfg, from, to, at, damage, cast.is_some());
        if let Some((rule, magic_level)) = lethal
            && damage > 0.
            && l.bots[j].hp > 1.
            && !l.bots[j].dead
            && let Some(roll) = crate::game_server::skills::roll_lethal(
                rule,
                magic_level,
                l.bots[i].level as f64,
                l.bots[j].level as f64,
                l.bots[j].hp,
                l.bots[j].max_hp,
                self.roster[to].cp,
                rng,
            )
        {
            l.bots[j].hp = roll.hp_after;
            self.roster[to].cp = roll.cp_after;
            l.work.lethal_strikes += 1;
            self.vitals(l, to);
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn damage(
        &mut self,
        l: &mut LivingWorld,
        w: &LoadedWorldData,
        cfg: &SimulationConfig,
        from: usize,
        to: usize,
        at: i64,
        raw_damage: f64,
        has_skill: bool,
    ) {
        let (f, t) = (&self.roster[from], &self.roster[to]);
        let (src, dest) = (f.id, t.id);
        let (i, j) = (l.by_id[&src], l.by_id[&dest]);
        let (a, b) = (&l.bots[i], &l.bots[j]);
        let war = l.mutual(a.clan_id, b.clan_id);
        let result = rules::cold_pvp_apply_hit_with(&rules::PvpApplyHitInput {
            timestamp: at as f64,
            time: 0.,
            delay: (f.ready - at) as f64,
            raw_damage,
            has_skill,
            target_reflect_dam: b.loaded_profile().reflect,
            attacker_bow: a.loaded_profile().weapon.is_bow(),
            war: self.war,
            has_step: true,
            attacker_idx: from as u32,
            attacker_side: f.side,
            attacker_hp: a.hp,
            attacker_cp: f.cp,
            attacker_karma: a.karma as f64,
            attacker_flagged: a.flag_until() > at,
            attacker_flag_until: a.flag_until() as f64,
            attacker_last_victim_id: f.last as f64,
            attacker_last_victim_at: f.last_at as f64,
            target_idx: to as u32,
            target_id: dest as f64,
            target_side: t.side,
            target_hp: b.hp,
            target_max_hp: b.max_hp,
            target_cp: t.cp,
            target_karma: b.karma as f64,
            target_flagged: b.flag_until() > at,
            target_last_victim_id: t.last as f64,
            target_last_victim_at: t.last_at as f64,
            mutual_war: war,
            target_side_other_alive: self.roster.iter().any(|o| o.side == t.side && o.id != dest),
            attacker_side_other_alive: self.roster.iter().any(|o| o.side == f.side && o.id != src),
            target_rescued_id: None,
            target_rescued_hp: 0.,
            target_rescued_max_hp: 0.,
            attacker_rescued_id: None,
            attacker_rescued_hp: 0.,
            attacker_rescued_max_hp: 0.,
        }, |damage, pct, _, bow| (damage, reflected(damage, pct, bow)));
        if result.attacker_flagged {
            l.bots[i].flag_until_ms = result.attacker_flag_until as i64;
        }
        self.roster[to].cp = result.target_cp;
        let f = &mut self.roster[from];
        f.cp = result.attacker_cp;
        f.last = result.attacker_last_victim_id as i64;
        f.last_at = result.attacker_last_victim_at as i64;
        if !f.struck.contains(&dest) {
            f.struck.push(dest);
            l.bots[j].remember(src, Interaction::Attacked, false, at);
            let side = f.side;
            l.field_report(
                dest,
                src,
                "attacked",
                self.responsibility(side),
                at,
                self.id,
            );
        }
        l.bots[i].hp = result.attacker_hp;
        l.bots[j].hp = result.target_hp;
        self.vitals(l, from);
        self.vitals(l, to);
        // A reflected blow can kill both actors. Compute both records before clearing flags.
        for kill in &result.kills {
            let k = self.roster[kill.killer_idx as usize].id;
            let v = self.roster[kill.victim_idx as usize].id;
            let victim = &l.bots[l.by_id[&v]];
            let (level, karma, flag) = (victim.level, victim.karma, victim.flag_until() > at);
            if l.bots[l.by_id[&k]].credit_pvp(level, karma, flag, war) {
                l.work.feud_pk += 1
            }
        }
        for kill in result.kills {
            let k = self.roster[kill.killer_idx as usize].id;
            let v = self.roster[kill.victim_idx as usize].id;
            let blame = self.responsibility(self.roster[kill.killer_idx as usize].side);
            l.field_report(v, k, "killed", blame, at, self.id);
            let clan_war = l.declared(l.bots[l.by_id[&k]].clan_id, l.bots[l.by_id[&v]].clan_id);
            let slot = l.by_id[&v];
            l.record_economy_round(w, slot, at, 0, true);
            let victim = &mut l.bots[slot];
            victim.remember(k, Interaction::Killed, false, at);
            // ColdPvpResolver uses the killer's outgoing declaration for
            // the EXP discount. A white kill still requires mutual war.
            let ctx = l2_cold_world_core::death::DeathPenaltyContext {
                killer_playable: true,
                clan_war,
                lucky_skill: victim.profile.as_ref().is_some_and(|p| p.tactics.lucky),
                ..Default::default()
            };
            victim.death_event(&mut l.trace, at, victim.level, || format!("bot:{k}"));
            revival::apply_penalty(victim, w, cfg, ctx, at);
            "dead".clone_into(&mut victim.activity);
            victim.respawn_at_ms = at + rules::COLD_PVP_RECOVERY_MS as i64;
            victim.flag_until_ms = 0;
            for key in ["nativeCp", "nativeCpAt"] {
                victim.extra_stats.remove(key);
            }
            l.work.feud_deaths += 1;
            l.bot_visibility.invalidate_stats(v);
            if l.bot_visibility.is_tracked(v) {
                l.contests
                    .packets
                    .push((v, encode_die(v as i32, false, false, false, false)));
            }
        }
    }
}
