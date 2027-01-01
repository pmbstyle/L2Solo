//! Resolve at most one opening cast per pull. The source pays once and
//! every member waits for release before beginning the encounter.
use super::*;
use crate::game_server::bots::buffs::{Buff, recompute};
use l2_bot_party_core::support_revival::support_plan_can_start_cast;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Opening {
    skill: u32,
    rank: i32,
    target: i64,
    roster: u64,
    release: u64,
}

fn pick(
    bots: &[BotState],
    slots: &[usize],
    world: &LoadedWorldData,
    start: u64,
    window: u64,
) -> Option<(usize, usize, Buff, f64, u64)> {
    let mut best = None;
    let mut best_score = 0;
    let undead = world
        .npc_templates
        .get(&bots[slots[0]].mob_id)
        .is_some_and(|n| n.undead);
    for &i in slots {
        let b = &bots[i];
        let Some(profile) = b.profile.as_ref() else {
            continue;
        };
        if profile.tactics.buffs.is_empty()
            || b.buffs.review > start
            || !support_plan_can_start_cast(
                true,
                true,
                b.mp,
                b.max_mp,
                b.hunt.as_ref().is_some_and(|m| m.silenced > 0 || m.resting),
                false,
                false,
                false,
                false,
            )
        {
            continue;
        }
        let delay = b.hunt.as_ref().map_or(0, |m| m.ready.max(0) as u64);
        for spell in &profile.tactics.buffs {
            if delay >= window || !b.buffs.can_cast(start + delay, spell.magic)
                || b.hunt.as_ref().is_some_and(|m| cooldown(&m.reuse, spell.template.id) > delay as i64)
                || (slots.len() == 1 && profile.tactics.restores.iter().any(|h| h.id == spell.template.id))
                || !b.buffs.available(spell.template.id, start + delay)
            {
                continue;
            }
            let mut count = 0;
            let mut target = i;
            for &slot in slots {
                if spell.self_only && i != slot {
                    continue;
                }
                let t = &bots[slot];
                let shield = t
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.stats.shield_p_def > 0.);
                if spell.useful(&t.role, shield, undead, &t.buffs.active, start + delay) {
                    count += 1;
                    target = slot;
                    if !spell.group {
                        break;
                    }
                }
            }
            let score = spell.priority * count;
            if score <= best_score {
                continue;
            }
            let cost = spell.cost_for(b);
            if cost > b.mp {
                continue;
            }
            best = Some((i, target, spell.clone(), cost, delay));
            best_score = score;
        }
    }
    best
}

impl Job {
    pub(in crate::game_server::bots::living_world) fn waiting_on_support(
        &self,
        bots: &[BotState],
    ) -> bool {
        self.slots().iter().any(|&i| {
            bots[i]
                .hunt
                .as_ref()
                .is_some_and(|m| m.opening.is_some() || m.rescue.is_some())
        })
    }

    pub(in crate::game_server::bots::living_world) fn plan_opening(
        &self,
        living: &mut LivingWorld,
        world: &LoadedWorldData,
        now: i64,
        changed:&mut Vec<usize>,
    ) -> usize {
        let slots = self.slots();
        let start = slots
            .iter()
            .map(|&slot| living.bots[slot].last_resolved_ms)
            .max()
            .unwrap_or(now)
            .max(now.saturating_sub(MAX_DT_MS))
            .max(0) as u64;
        let window = (now.max(0) as u64).saturating_sub(start);
        let roster = || {
            slots
                .iter()
                .fold(0, |h, &i| hash64(h ^ living.bots[i].id as u64))
        };
        let pending = slots
            .iter()
            .find(|&&i| {
                living.bots[i]
                    .hunt
                    .as_ref()
                    .is_some_and(|m| m.opening.is_some())
            })
            .copied();
        let (id, target, spell, release) = if let Some(i) = pending {
            let party = roster();
            let b = &mut living.bots[i];
            let cast = b
                .hunt
                .as_mut()
                .expect("hunt is active")
                .opening
                .take()
                .expect("opening attack is pending");
            let Some(t) = slots
                .iter()
                .copied()
                .find(|&j| living.bots[j].id == cast.target)
            else {
                return 0;
            };
            let b = &mut living.bots[i];
            if party != cast.roster || b.dead || b.hp <= 0. {
                return 0;
            }
            if cast.release > now.max(0) as u64 {
                b.hunt.as_mut().expect("hunt is active").opening = Some(cast);
                return 0;
            }
            let Some(spell) = b.profile.as_ref().and_then(|p| {
                p.tactics
                    .buffs
                    .iter()
                    .find(|s| s.template.id == cast.skill && s.template.level == cast.rank)
            }) else {
                return 0;
            };
            if !b.buffs.can_cast(cast.release, spell.magic)
                || cast.release.saturating_add(spell.duration) <= now.max(0) as u64
            {
                return 0;
            }
            (b.id, t, spell.clone(), cast.release)
        } else {
            if !slots.iter().any(|&i| {
                living.bots[i]
                    .profile
                    .as_ref()
                    .is_some_and(|p| !p.tactics.buffs.is_empty())
            }) || slots.iter().any(|&i| {
                let b = &living.bots[i];
                b.dead
                    || b.hp < b.max_hp * 0.6
                    || b.hunt
                        .as_ref()
                        .is_some_and(|m| m.target.is_some() || m.cast.is_some())
            }) {
                return 0;
            }
            let Some((i, target, spell, cost, delay)) =
                pick(&living.bots, slots, world, start, window)
            else {
                return 0;
            };
            let begin = start + delay;
            let release = begin + spell.ms;
            if release.saturating_add(spell.duration) <= now.max(0) as u64 {
                return 0;
            }
            let target_id = living.bots[target].id;
            let party = roster();
            let b = &mut living.bots[i];
            b.mp -= cost;
            b.buffs.start(&spell, begin);
            if release > now.max(0) as u64 {
                b.hunt.get_or_insert_with(Default::default).opening = Some(Box::new(Opening {
                    skill: spell.template.id,
                    rank: spell.template.level,
                    target: target_id,
                    roster: party,
                    release,
                }));
                for &slot in slots {
                    living.bots[slot].next_resolve_ms = release as i64;
                }
                return 0;
            }
            (b.id, target, spell, release)
        };
        let mut hits = 0;
        for &slot in slots {
            let t = &mut living.bots[slot];
            // Consume the cast interval exactly once. Advance personal timers
            // even though the shared combat timeline starts at release.
            t.advance_cast(start, release);
            if (spell.group || slot == target) && t.buffs.land(&spell, id, release) {
                changed.push(slot);
                living.bot_visibility.invalidate_stats(t.id);
                hits += 1;
            }
        }
        living.work.cold_buffs += hits as u64;
        hits
    }
}

impl BotState {
    pub(super) fn advance_cast(&mut self, start: u64, release: u64) {
        if let Some(m) = self.hunt.as_mut() {
            let dt = release.saturating_sub(start) as i64;
            m.ready = (m.ready - dt).max(0);
            m.silenced = (m.silenced - dt).max(0);
            m.rooted = (m.rooted - dt).max(0);
            rebase(&mut m.reuse, dt);
            m.disabled = (m.disabled - dt).max(0);
            m.dot.advance(&mut self.hp, dt);
            m.dot.shift(-dt);
            if let Some(periodic) = &mut m.potion {
                periodic.at = (periodic.at - dt).max(0);
            }
        }
        self.last_resolved_ms = release.max(start) as i64;
    }
}

/// A bounded planning-only dry run. Start from the HP/MP that a rested
/// group could bring, then spend MP and time on learned casts, preserving
/// active effects, conflicts and reuses. This never updates the live roster.
pub(in crate::game_server::bots::living_world) fn preview_raid(
    world: &LoadedWorldData,
    party: [&BotState; 9],
    boss: u32,
    start: u64,
    window: u64,
) -> Option<Vec<BotState>> {
    let mut actors = party
        .iter()
        .map(|b| {
            let mut copy = (*b).clone();
            copy.hp = copy.max_hp;
            copy.mp = copy.max_mp;
            copy.hunt = None;
            copy.mob_id = boss;
            copy
        })
        .collect::<Vec<_>>();
    let mut changed = [false; 9];
    let slots: [usize; 9] = std::array::from_fn(|i| i);
    let mut at = start;
    let end = start.saturating_add(window);
    for _ in 0..32 {
        let Some((i, target, spell, cost, _)) =
            pick(&actors, &slots, world, at, end.saturating_sub(at))
        else {
            break;
        };
        let release = at.saturating_add(spell.ms.max(1));
        if release > end {
            break;
        }
        let caster = &mut actors[i];
        caster.mp -= cost;
        caster.buffs.start(&spell, at);
        let owner = caster.id;
        for (j, b) in actors.iter_mut().enumerate() {
            if (spell.group || j == target) && b.buffs.land(&spell, owner, release) {
                changed[j] = true
            }
        }
        at = release;
    }
    if !changed.iter().any(|&v| v) {
        return None;
    }
    for (j, b) in actors.iter_mut().enumerate() {
        if b.buffs.expire(at) || changed[j] {
            recompute(b, world)
        }
        if let Some(p) = &b.profile {
            let regen =
                (at - start) as f64 / 1000. * l2_stat_core::regen_state_multiplier(false, false);
            b.mp = (b.mp + p.mp_regen * regen).min(b.max_mp);
            b.hp = (b.hp + p.hp_regen * regen).min(b.max_hp);
        }
    }
    Some(actors)
}
