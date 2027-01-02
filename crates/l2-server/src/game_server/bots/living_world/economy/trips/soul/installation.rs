//! Installations need the latest territory ownership, tax limit and treasury.
//! The population loop sends only arrivals here. No global search and no
//! blocking wait behind a checkpoint.
use super::*;
use crate::game_server::{WorldState, shop};
use crate::persistence::bot_storage::abilities::Installation;

fn install(
    w: &LoadedWorldData,
    db: &mut WorldStore,
    state: &mut WorldState,
    i: usize,
    now: i64,
) -> Option<()> {
    let l = &state.sim.living;
    let b = &l.bots[i];
    let trip = b.errand.as_ref()?;
    let Some(Seller::Soul { crystal: v }) = trip.seller else {
        return None;
    };
    let Stage::Install { crystal, enchant } = v.stage else {
        return None;
    };
    let at = trip.goal;
    let g = Goal::named(w, b, v.object, v.product)?;
    let r = g.recipe;
    if !eligible(b)
        || !near(b, at)
        || ready(w, b, g)? != crystal
        || !l.suppliers.soul_services.smiths.contains(&(v.npc, at))
        || materials::pledged(&b.extra_stats, r.gem)
        || b.spare(r.gem) < r.units
    {
        return None;
    }
    // C4 SA costs are gems plus the territory tax on the catalog value.
    // Unlike buying the weapon, the base value itself is not a debit.
    let (tax, updates, income) = if let Some(q) = shop::territory_shop_tax_quote(state, at.0, at.1)
    {
        let (charge, updates, income) = shop::plan_castle_tax_settlement(state, q, r.tax_base)?;
        (charge.checked_sub(r.tax_base)?, updates, income)
    } else {
        (0, Vec::new(), Vec::new())
    };
    if tax > wishes::spare(&l.suppliers, b)? {
        return None;
    }
    let mut next = b.clone();
    let mut kit = next.profile.as_ref()?.kit.clone();
    let product = w.item_wire.get(&r.product)?;
    let weapon = kit.items.iter_mut().find(|i| {
        i.id == g.object && i.self_id == r.source && i.enchant == enchant && i.equipped
    })?;
    weapon.self_id = r.product;
    weapon.name.clone_from(&product.name);
    weapon.slot = product.slot as i32;
    let mut need = r.units;
    for row in kit
        .items
        .iter_mut()
        .filter(|x| x.self_id == r.gem && !x.equipped)
    {
        let n = row.amount.min(need);
        row.amount -= n;
        need -= n;
        if need == 0 {
            break;
        }
    }
    if need != 0 {
        return None;
    }
    kit.items.retain(|x| x.amount > 0 && x.id != crystal);
    next.adena -= tax;
    next.extra_stats.remove("soulCrystalGoal");
    next.errand = None;
    profile::refresh(&mut next, w, kit, &[], false);
    leave_shop(&mut next, now);
    let id = next.id;
    let operation = Installation {
        weapon: g.object,
        enchant,
        crystal,
        recipe: g.key,
        smith: v.npc,
        tax,
        updates: &updates,
        income: &income,
    };
    if let Err(error) =
        db.install_bot_ability(bot_life_row(&next, now), b.bag.changes(id), operation)
    {
        eprintln!("[living-world] bot {id} ability order declined: {error}");
        return None;
    }
    let l = &mut state.sim.living;
    l.bots[i] = next;
    l.bot_visibility.invalidate_stats(id);
    l.work.soul_installs += 1;
    l.work.soul_tax += tax as u64;
    if !updates.is_empty() {
        let changes: Vec<_> = updates
            .iter()
            .map(|v| (v.castle_id as u32, v.treasury))
            .collect();
        shop::apply_castle_finance_updates(state, &changes);
    }
    Some(())
}

pub(in crate::game_server) fn finish_abilities(
    w: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    now: i64,
) {
    let pending = &mut state.sim.living.suppliers.soul_services.pending;
    if pending.is_empty() {
        return;
    }
    let batch = std::mem::take(pending);
    // An unfinished trip is requeued at its next arrival check. Bound
    // transactions per tick even when many parties reach town together.
    let Ok(mut db) = store.try_lock() else {
        return;
    };
    if !state.sim.living.inventory_ready() {
        return;
    }
    let mut issued = 0;
    for id in batch {
        let l = &mut state.sim.living;
        let Some(&i) = l.by_id.get(&id) else {
            continue;
        };
        let b = &l.bots[i];
        if !b.errand.as_ref().is_some_and(|e| {
            matches!(
                e.seller,
                Some(Seller::Soul {
                    crystal: Visit {
                        stage: Stage::Install { .. },
                        ..
                    }
                })
            )
        }) {
            continue;
        }
        if !b.bag.is_empty() || !l.owns_balances(b) {
            if !b.bag.is_empty() && !l.atomic_rows.contains_key(&id) {
                l.link_snapshot(id);
            }
            continue;
        }
        if install(w, &mut db, state, i, now).is_none() {
            let l = &mut state.sim.living;
            l.work.soul_misses += 1;
            l.bots[i].errand = None;
            leave_shop(&mut l.bots[i], now);
        }
        issued += 1;
        if issued == 2 {
            break;
        }
    }
}
