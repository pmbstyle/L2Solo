//! One cut per owner, never one iteration per item. Ground collection
//! must fit the entire stack before committing any part of a split.
use super::*;
use crate::persistence::AddItemSpec;

const LIMIT: usize = 5;
pub(in crate::game_server::bots::living_world) struct Split {
    pub amounts: [i64; LIMIT],
    pub cursor: u32,
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn material_collected(&self) -> u64 {
        self.extra_stats
            .get(SHARE)
            .and_then(|v| v["collected"].as_u64())
            .unwrap_or_default()
    }
    pub(in crate::game_server::bots::living_world) fn material_cursor(&self) -> u32 {
        self.extra_stats
            .get(SHARE)
            .and_then(|s| number(&s["cursor"]))
            .unwrap_or(0)
    }
    pub(in crate::game_server::bots::living_world) fn material_set_cursor(&mut self, n: u32) {
        if let Some(v) = self.extra_stats.get_mut(SHARE) {
            v["cursor"] = json!(n);
        }
    }
    // Called only for an accepted physical addition. A full bag, projected
    // reward or unpaid pickup never counts against the agreement.
    pub(in crate::game_server::bots) fn credit_material(
        &mut self,
        w: &LoadedWorldData,
        item: u32,
        n: i64,
    ) -> i64 {
        if !self.material_team() || self.extra_stats[SHARE]["itemId"] != item {
            return 0;
        }
        let qty = n.min(self.material_balance(w)).max(0);
        if qty > 0 {
            let r = self.extra_stats.get_mut(SHARE).expect("party share was initialized");
            r["collected"] = json!(r["collected"].as_i64().unwrap_or(0).saturating_add(qty));
        }
        qty
    }
}

use super::super::{Recipient, fits};

/// Quotas run in roster order. An unreserved spoil stays with the spoiler.
/// Ordinary surplus advances a shared turn cursor, skipping full bags.
pub(in crate::game_server::bots::living_world) fn distribute(
    w: &LoadedWorldData,
    actors: &[Recipient<'_>],
    item: u32,
    amount: i64,
    stack: bool,
    spoiler: Option<usize>,
    cursor: u32,
) -> Option<Split> {
    let leader = actors.first()?.0;
    if actors.len() > LIMIT
        || !(1..=i64::from(i32::MAX)).contains(&amount)
        || matches!(item, 0 | 57)
        || !actors
            .iter()
            .all(|(b, _)| b.material_team() && b.party_id == leader.party_id)
    {
        return None;
    }
    let mut plan = Split {
        amounts: [0; LIMIT],
        cursor,
    };
    let mut rest = amount;
    for (idx, &(b, incoming)) in actors.iter().enumerate() {
        if b.extra_stats[SHARE]["itemId"] != item {
            continue;
        }
        let pending = incoming
            .iter()
            .filter(|r| r.self_id == item)
            .map(|r| r.amount as i64)
            .sum::<i64>();
        let n = rest.min(b.material_balance(w).saturating_sub(pending));
        if n <= 0 || !fits(w, actors[idx], item, n, stack) {
            continue;
        }
        rest -= n;
        plan.amounts[idx] = n;
        if rest == 0 {
            return Some(plan);
        }
    }
    if let Some(i) = spoiler {
        if !fits(w, *actors.get(i)?, item, plan.amounts[i] + rest, stack) {
            return None;
        }
        plan.amounts[i] += rest;
        return Some(plan);
    }
    for _ in 0..actors.len() {
        let i = plan.cursor as usize % actors.len();
        plan.cursor = plan.cursor.wrapping_add(1);
        if fits(w, actors[i], item, plan.amounts[i] + rest, stack) {
            plan.amounts[i] += rest;
            return Some(plan);
        }
    }
    None
}

impl LivingWorld {
    /// The hot pickup owner list has already passed the live range, party,
    /// ownership and corpse checks. It may exclude absent party members.
    pub(in crate::game_server::bots) fn material_pickup(
        &mut self,
        w: &LoadedWorldData,
        slots: &[usize],
        item: u32,
        name: &str,
        amount: i64,
        stack: bool,
        spoiler: Option<usize>,
    ) -> bool {
        let Some(&lead) = slots.first() else {
            return false;
        };
        if !self.bots[lead].material_team() {
            return false;
        }
        let mut actors = Vec::with_capacity(slots.len());
        for (pos, &i) in slots.iter().enumerate() {
            if slots[..pos].contains(&i) {
                return false;
            }
            actors.push((&self.bots[i], &[][..]));
        }
        let cursor = self.bots[lead].material_cursor();
        let Some(split) = distribute(w, &actors, item, amount, stack, spoiler, cursor) else {
            return false;
        };
        for (j, &i) in slots.iter().enumerate() {
            let b = &mut self.bots[i];
            b.material_set_cursor(split.cursor);
            let n = split.amounts[j];
            if n > 0 {
                self.work.material_units += b.credit_material(w, item, n) as u64;
                b.bag.push(AddItemSpec {
                    self_id: item,
                    amount: n,
                    name: name.into(),
                    enchant: 0,
                    slot: w.item_wire.get(&item).map_or(0, |m| m.slot as i32),
                    stackable: stack,
                });
                self.work.loot_stacks += 1;
            }
            let id = b.id;
            self.link_snapshot(id);
        }
        true
    }
}
