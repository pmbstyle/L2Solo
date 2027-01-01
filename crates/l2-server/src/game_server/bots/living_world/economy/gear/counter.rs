//! Generate a small set of real gear offers before invoking WishProviders.
//! For each conflicting slot family retain the best immediate purchase and
//! one goal it can earn toward. Evaluate new combat stats only for finalists.
use super::*;
use crate::game_server::bots::living_world::economy::wishes::{self, Terms};
use l2_bot_economy_core::improvements::Valuation;

#[derive(Clone, Copy)]
struct Entry {
    q: Offer,
    route: routes::Route,
    grade: i32,
    slot: i32,
    gain: f64,
    priority: f64,
}

fn family(slot: i32) -> i32 {
    match slot {
        SLOT_WEAPON | SLOT_DUAL => SLOT_WEAPON,
        SLOT_EAR_R => SLOT_EAR_L,
        SLOT_FINGER_R => SLOT_FINGER_L,
        SLOT_FULL_ARMOR => SLOT_CHEST,
        other => other,
    }
}

impl Fitting<'_> {
    fn equipped_grade(&self, slot: i32) -> Option<i32> {
        match slot {
            SLOT_WEAPON | SLOT_DUAL => self.rank(SLOT_WEAPON).or_else(|| self.rank(SLOT_DUAL)),
            SLOT_FULL_ARMOR => self
                .rank(slot)
                .or_else(|| Some(self.rank(SLOT_CHEST)?.min(self.rank(SLOT_PANTS)?))),
            SLOT_CHEST | SLOT_PANTS => self.rank(slot).or_else(|| self.rank(SLOT_FULL_ARMOR)),
            _ => self.rank(slot),
        }
    }
    fn priority(&self, slot: i32, grade: i32, cap: i32) -> f64 {
        let current = self.equipped_grade(slot);
        let weapon = family(slot) == SLOT_WEAPON;
        let first = self.policy.bot.level >= 20 && weapon && current.is_none_or(|r| r < 1);
        let required = if first { 1 } else { cap.min(3) };
        if grade < required || current.is_some_and(|r| r >= required) {
            return 0.;
        }
        if first {
            return 3.;
        }
        if self.policy.bot.level >= 40 {
            if slot == SLOT_HEAD {
                return 0.;
            }
            if weapon {
                3.
            } else if matches!(slot, 1..=5) {
                1.
            } else {
                2.
            }
        } else if current.is_none() {
            if weapon { 3. } else { 2. }
        } else {
            1.
        }
    }
    pub(in crate::game_server::bots::living_world::economy) fn comparison(
        &self,
        id: u32,
    ) -> Option<(f64, f64)> {
        let cap = self.acquisition_cap();
        let (gain, slot, grade) = self.score_offer(id, cap)?;
        Some((self.priority(slot, grade, cap), gain))
    }

    fn score_offer(&self, id: u32, cap: i32) -> Option<(f64, i32, i32)> {
        let policy = &self.policy;
        let grade = roles::rank_index(shots::normalize_rank(
            &policy.world.static_world.get_item_meta(id)?.rank,
        ));
        if grade > cap || policy.bot.spare(id) > 0 {
            return None;
        }
        let piece = policy.piece(id, -1, None, 0)?;
        let trial = Policy::replace(&self.worn, piece)?;
        let slot = trial.last()?.slot;
        let gain = policy.score(&trial) - self.score;
        (gain > 0.).then_some((gain, slot, grade))
    }
}

/// Construct exactly the paperdoll the purchase would yield, without
/// changing a committed object or temporarily equipping it in the world.
fn hours(
    world: &LoadedWorldData,
    b: &BotState,
    v: Valuation,
    (id, slot, priority): (u32, i32, f64),
    base: &crate::persistence::CharacterRecord,
    caster: bool,
    before: l2_bot_economy_core::weapon_abilities::Profile,
) -> Option<f64> {
    let equipment: Vec<_> = base
        .items
        .iter()
        .map(|i| EquippedSlotItem {
            item_id: i.id,
            self_id: i.self_id,
            slot: i.slot,
            is_wearable: true,
        })
        .collect();
    let plan = plan_equip(&equipment, -1, slot)?;
    let w = world.item_wire.get(&id)?;
    let mut ch = base.clone();
    ch.items.retain(|i| !plan.unequip_ids.contains(&i.id));
    ch.items.push(ItemRecord {
        id: -1,
        self_id: id,
        slot: plan.target_slot,
        amount: 1,
        enchant: 0,
        equipped: true,
        name: String::new(),
        class1: w.class1,
        class2: w.class2,
    });
    let after = improvement::measure(world, &ch, b, caster);
    let benefit = improvement::benefit(v, before, after);
    Some(if priority > 0. {
        benefit.max(1.)
    } else {
        benefit
    })
}

/// Use the same projection as a purchase. A contract has no NPC price
/// and cannot reserve more than its benefit in the owner's economy.
pub(in crate::game_server::bots::living_world::economy) fn worth(
    w: &LoadedWorldData,
    b: &BotState,
    id: u32,
    v: Valuation,
) -> Option<f64> {
    let fit = Fitting::new(w, b)?;
    let (_, slot, grade) = fit.score_offer(id, fit.acquisition_cap())?;
    let priority = fit.priority(slot, grade, fit.acquisition_cap());
    let (ch, caster) = improvement::candidate(b)?;
    let before = improvement::measure(w, &ch, b, caster);
    Some(v.hourly * hours(w, b, v, (id, slot, priority), &ch, caster, before)?)
}

pub(in crate::game_server::bots::living_world::economy) fn proposals(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    terms: Terms,
    v: Valuation,
) -> Vec<wishes::Piece> {
    let mut out = Vec::new();
    let free = terms.wallet.saturating_sub(terms.reserve).max(0);
    let reachable = free.saturating_add((v.hourly * v.horizon) as i64);
    if reachable <= 0 {
        return out;
    }
    let Some(fit) = Fitting::new(w, b) else {
        return out;
    };
    let cap = fit.acquisition_cap();
    let mut best = [[None::<Entry>; 2]; 16];
    let mut quotes = vendors::Quotes::default();
    let mut consider = |id: u32, source: Option<&[Offer]>| {
        let Some((gain, slot, grade)) = fit.score_offer(id, cap) else {
            return;
        };
        let Some(bucket) = best.get_mut(family(slot) as usize) else {
            return;
        };
        let priority = fit.priority(slot, grade, cap);
        let workshop;
        let row = match source {
            Some(row) => row,
            None => {
                let Some(q) = shops.workshops.quote(b, id) else {
                    return;
                };
                workshop = [q];
                &workshop
            }
        };
        let Some((q, route)) = quotes.best(b, row, free, reachable) else {
            return;
        };
        let total = q.price.saturating_add(route.fee());
        // Never park an affordable alternative behind an unfunded fare.
        // Keep a separate contender for the next, larger upgrade.
        let record = &mut bucket[usize::from(total > free)];
        if let Some(r) = record {
            let cost = r.q.price.saturating_add(r.route.fee());
            let first = family(slot) == SLOT_WEAPON
                && b.level >= 20
                && fit.equipped_grade(slot).is_none_or(|v| v < 1)
                && total <= free;
            let keep = if first {
                (r.priority, -r.route.duration, -cost, r.gain)
                    >= (priority, -route.duration, -total, gain)
            } else {
                (r.priority, r.gain, -cost, -r.route.duration)
                    >= (priority, gain, -total, -route.duration)
            };
            if keep {
                return;
            }
        }
        *record = Some(Entry {
            q,
            route,
            grade,
            slot,
            gain,
            priority,
        });
    };
    if b.level >= 20 {
        for row in shops.equipment.offers(reachable) {
            consider(row[0].id, Some(row));
        }
    } else if let Some(t) = shops.towns.get(b.current_region.as_str()) {
        for &q in t.gear.iter().take_while(|q| q.price <= reachable) {
            consider(q.id, Some(std::slice::from_ref(&q)));
        }
    }
    for &(price, id) in &shops.workshops.gear {
        if price > reachable {
            break;
        }
        consider(id, None);
    }
    let Some((ch, caster)) = improvement::candidate(b) else {
        return out;
    };
    let mut before = None;
    for entry in best.into_iter().flatten().flatten() {
        let mut q = entry.q;
        if !b.can_receive(w, q.id, 1, false) {
            continue;
        }
        let route = entry.route;
        let before = *before.get_or_insert_with(|| improvement::measure(w, &ch, b, caster));
        let Some(value) = hours(
            w,
            b,
            v,
            (q.id, entry.slot, entry.priority),
            &ch,
            caster,
            before,
        )
        .filter(|v| *v > 0. && v.is_finite()) else {
            continue;
        };
        let slot = entry.slot;
        let id = q.id;
        q.available = 1;
        out.push(wishes::Piece {
            key: format!("power:{id}:{slot}"),
            offer: q,
            ms: route.duration,
            fee: route.fee(),
            hours: value,
            family: family(slot),
            slot,
            first: family(slot) == SLOT_WEAPON
                && entry.grade >= 1
                && fit.equipped_grade(slot).is_none_or(|r| r < 1),
            priority: entry.priority,
            exit: npc_buy_price(w.item_wire[&id].price),
        });
    }
    out
}
