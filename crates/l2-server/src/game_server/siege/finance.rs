//! No per-member polling. Revisit peacetime revenue on its stored deadline
//! and resolve a single contract for a whole contested defense.
use super::*;
use crate::persistence::bot_clans::castle::SiegeWindow;

#[derive(Debug, Default)]
pub(super) struct Finance {
    defense: HashMap<u32, (SiegeWindow, bool)>,
    next_review: HashMap<u32, (i64, i64)>,
}

fn enabled(sim: &WorldSim) -> bool {
    sim.config.sieges.enabled && sim.config.sieges.bot_sieges
}

pub(super) fn hydrate(sim: &mut WorldSim, store: &WorldStore, now: i64) {
    if !enabled(sim) {
        return;
    }
    match store.active_siege_windows(now) {
        Ok(windows) => {
            for (w, field) in windows {
                if let Some(c) = sim
                    .sieges
                    .iter_mut()
                    .find(|c| c.id == w.castle && c.owner_clan_id.unwrap_or(0) == w.owner)
                {
                    c.starts_at = w.starts_at;
                    c.ends_at = w.ends_at;
                    sim.siege_fields.start(w, field);
                }
            }
        }
        Err(err) => eprintln!("l2-server: failed to load active castle windows: {err}"),
    }
}

pub(super) fn review(store: &Mutex<WorldStore>, state: &mut WorldState) {
    if !enabled(&state.sim) {
        return;
    }
    let now = state.epoch_now_ms();
    let review = &mut state.npc_world.siege_runtime.finance.next_review;
    for c in &mut state.sim.sieges {
        let Some(owner) = c.owner_clan_id.filter(|&id| id > 0) else {
            review.remove(&c.id);
            continue;
        };
        if c.active
            || review
                .get(&c.id)
                .is_some_and(|&(id, until)| id == owner && now < until)
        {
            continue;
        }
        let Ok(mut db) = store.try_lock() else { return };
        let result = db.settle_castle(c.id, owner, now);
        drop(db);
        let mut next = now.saturating_add(60_000);
        match result {
            Ok(Some(payout)) => {
                c.tax_percent = payout.tax;
                c.treasury = payout.treasury;
                next = payout.review_at;
            }
            Ok(None) => {}
            Err(err) => eprintln!("l2-server: cannot settle castle {}: {err}", c.id),
        }
        review.insert(c.id, (owner, next));
    }
}

pub(super) fn guards(
    world: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    cid: u32,
) -> bool {
    if !enabled(&state.sim) {
        return true;
    }
    let now = state.epoch_now_ms();
    let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == cid) else {
        return false;
    };
    let owner = c.owner_clan_id.unwrap_or(0);
    let w = SiegeWindow {
        castle: cid,
        owner,
        starts_at: c.starts_at,
        ends_at: c.ends_at,
    };
    let finance = &mut state.npc_world.siege_runtime.finance;
    if let Some(&(window, hired)) = finance.defense.get(&cid)
        && window == w
    {
        return hired;
    }
    if !(c.starts_at..c.ends_at).contains(&now) {
        return owner == 0;
    }
    // An empty registration window never incurs a mobilization fee.
    if !c
        .registrations
        .iter()
        .any(|(clan, side)| *clan > 0 && *clan != owner && side == "attacker")
    {
        return owner == 0;
    }
    let Ok(mut db) = store.try_lock() else {
        return false;
    };
    let fee = world
        .castle_services
        .castle(cid)
        .and_then(|def| def.garrison_fee);
    let result = db.begin_castle_defense(w, fee, now);
    drop(db);
    match result {
        Ok((hired, treasury)) => {
            finance.defense.insert(cid, (w, hired));
            state.sim.siege_fields.start(w, None);
            c.treasury = treasury;
            hired
        }
        Err(err) => {
            eprintln!("l2-server: cannot resolve the garrison for castle {cid}: {err}");
            false
        }
    }
}
