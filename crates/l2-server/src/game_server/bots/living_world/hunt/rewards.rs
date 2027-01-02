use super::*;
use crate::game_server::bots::loot;
use l2_cold_world_core::{
    death::{DeathPenaltyContext, c4_death_penalty},
    rewards::OverhitInput,
};

impl Fighter<'_> {
    fn award(&mut self, world: &LoadedWorldData, cap: u32, exp: i64, sp: i64) {
        let d = &mut self.delta;
        let xp = exp.max(0) as u64;
        (d.level, d.exp) = resolve_bot_exp_award(world, d.level, d.exp, xp, cap);
        d.sp = d.sp.saturating_add(sp.max(0));
        d.kills += 1;
    }

    pub(super) fn die(&mut self, world: &LoadedWorldData, cap: u32) {
        let d = &mut self.delta;
        let levels = &world.static_world.experience().levels;
        let outcome = c4_death_penalty(
            d.exp,
            d.level,
            cap,
            levels,
            DeathPenaltyContext {
                lucky_skill: self.p.tactics.lucky,
                ..Default::default()
            },
        );
        d.fight.exp_lost = outcome.exp_lost;
        d.exp = outcome.exp_after;
        if outcome.exp_lost > 0 {
            d.level = l2_progression_verified::level_for_experience(
                d.exp as u64,
                d.level as u32,
                cap,
                levels,
            ) as i32;
        }
        d.fight.died = true;
        d.hp = 0.;
        d.progress = 0.;
    }
}

/// Roll drops once at the highest participating level. Experience follows
/// the server's C4 party rules. Split currency without a party bonus.
pub(super) fn kill(
    members: &mut [Fighter<'_>],
    world: &LoadedWorldData,
    rates: &RateProfile,
    cap: u32,
    overhit: OverhitInput,
    rng: &mut impl ColdRng,
    (at, active): (i64, i64),
) {
    let mut living = [0usize; MAX_GROUP];
    let mut levels = [0.; MAX_GROUP];
    let mut n = 0;
    let mut highest = 1;
    let mut spoiler = None;
    for (i, f) in members.iter().enumerate() {
        if f.delta.hp <= 0. {
            continue;
        }
        living[n] = i;
        levels[n] = f.delta.level as f64;
        highest = highest.max(f.delta.level);
        if spoiler.is_none() {
            spoiler = f.bot.spoiler(world).map(|skill| (i, skill));
        }
        n += 1;
    }
    if n == 0 {
        return;
    }
    let source = members[0].bot;
    let rolled = loot::roll(
        world,
        source.mob_id,
        source.mob_level,
        highest,
        rates,
        spoiler.map(|(_, s)| s),
        if n > 1 { n } else { 0 },
        rng,
    );
    let mut paid = crate::game_server::bots::shared_hunt::Paid::default();
    loot::distribute_xp(
        &levels[..n],
        source.mob_level,
        (source.mob_exp, source.mob_sp),
        rates,
        overhit,
        rng,
        |order, xp, sp| {
            let f = &mut members[living[order]];
            f.award(world, cap, xp, sp);
            if n > 1 {
                paid.award(f.bot.id, xp, sp);
            }
        },
    );
    if n > 1
        && world
            .npc_templates
            .get(&source.mob_id)
            .is_some_and(|t| t.kind == "Monster" && !t.raid_boss)
    {
        paid.batch(&mut members[living[0]].delta.fight.shared, at, active);
    }
    members[living[0]].delta.fight.kills += 1;
    let share = rolled.adena / n as i64;
    let remainder = (rolled.adena % n as i64) as usize;
    for (order, &i) in living[..n].iter().enumerate() {
        let d = &mut members[i].delta;
        d.adena = d.adena.saturating_add(share + i64::from(order < remainder));
    }
    if members[living[0]].bot.material_team() {
        let group = &living[..n];
        for item in rolled.items {
            split(world, members, group, item, rolled.owner, false);
        }
        if let Some((i, _)) = spoiler
            && let Some(pos) = group.iter().position(|&s| s == i)
        {
            for item in rolled.spoil {
                split(world, members, group, item, pos, true);
            }
        }
        return;
    }
    let group = &living[..n];
    ordinary(
        world,
        members,
        group,
        living[rolled.owner],
        rolled.items,
        false,
        || rng.next_f64(),
    );
    if let Some((i, _)) = spoiler {
        ordinary(world, members, group, i, rolled.spoil, true, || {
            rng.next_f64()
        });
    }
}

pub(super) fn ordinary(
    w: &LoadedWorldData,
    members: &mut [Fighter<'_>],
    living: &[usize],
    source: usize,
    items: Vec<RolledItemSnapshot>,
    spoil: bool,
    mut roll: impl FnMut() -> f64,
) {
    if living.len() < 2 {
        members[source].delta.drops.extend(items);
        return;
    }
    for item in items {
        let stack = w
            .item_wire
            .get(&item.self_id)
            .map_or(item.stackable, |m| m.stackable);
        let Some(amount) = i64::try_from(item.amount).ok() else {
            continue;
        };
        if let Some(choice) = parties::agreement::loot::choose(
            w,
            living
                .iter()
                .map(|&i| (members[i].bot, members[i].delta.drops.as_slice())),
            parties::agreement::loot::Drop {
                id: item.self_id,
                amount,
                stack,
                preferred: members[source].bot.id,
                spoil,
            },
            members[0].delta.fight.party_cursor,
            &mut roll,
        ) {
            if let Some(next) = choice.cursor {
                members[0].delta.fight.party_cursor = Some(next);
            }
            let stats = &mut members[0].delta.fight;
            stats.party_loot_checks += 1;
            if let Some(idx) = choice.recipient {
                stats.party_loot_redirects += u32::from(living[idx] != source);
                members[living[idx]].delta.drops.push(item);
            } else {
                stats.party_loot_refusals += 1;
            }
            continue;
        }
        let to = parties::gear_loot::recipient(
            w,
            item.self_id,
            item.amount as i64,
            living
                .iter()
                .map(|&i| (i, members[i].bot, members[i].delta.drops.as_slice())),
        )
        .unwrap_or(source);
        let d = &mut members[to].delta;
        if to != source {
            d.fight.gear_transfers.push(d.drops.len());
        }
        d.drops.push(item);
    }
}

fn split(
    world: &LoadedWorldData,
    members: &mut [Fighter<'_>],
    living: &[usize],
    item: RolledItemSnapshot,
    initial: usize,
    spoil: bool,
) {
    let actors: Vec<_> = living
        .iter()
        .map(|&i| (members[i].bot, members[i].delta.drops.as_slice()))
        .collect();
    let first = &members[living[0]];
    let cursor = first
        .delta
        .fight
        .material_cursor
        .unwrap_or_else(|| first.bot.material_cursor());
    let stack = world
        .item_wire
        .get(&item.self_id)
        .map_or(item.stackable, |m| m.stackable);
    let Ok(amount) = i64::try_from(item.amount) else {
        return;
    };
    let Some(split) = parties::materials::distribute(
        world,
        &actors,
        item.self_id,
        amount,
        stack,
        spoil.then_some(initial),
        cursor,
    ) else {
        members[living[initial]].delta.drops.push(item);
        return;
    };
    for (j, &i) in living.iter().enumerate() {
        members[i].delta.fight.material_cursor = Some(split.cursor);
        if split.amounts[j] > 0 {
            members[i].delta.drops.push(RolledItemSnapshot {
                amount: split.amounts[j] as u64,
                ..item.clone()
            });
        }
    }
}
