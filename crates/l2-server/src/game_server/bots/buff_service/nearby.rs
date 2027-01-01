//! A visible solo hunter renews once per situation. Use the existing AoI
//! index and the same quote, spell and release code as a player order.
use super::*;
use crate::data_loader::LoadedWorldData;
use crate::game_server::{WorldState, bots::buffs};
use l2_hot_world_core::{EntitySnapshot, FLAG_ALIVE, FLAG_COMBAT, FLAG_MOVING};

const MAX_BUYERS: usize = 12;
const MAX_QUOTES: usize = 32;
const GAP: u64 = 1000;

#[derive(Default)]
pub(super) struct Sweep {
    cursor: usize,
    at: u64,
    choices: Vec<(u32, i64)>,
    trading: std::collections::HashSet<i64>,
}

fn busy(state: &WorldState, b: &BotState) -> bool {
    let v = &state.sim.living.bot_visibility;
    b.dead
        || b.hp <= 0.
        || b.phase != "hot"
        || b.party_id.is_some()
        || b.errand.is_some()
        || is_seated_bot(b)
        || b.observing_raid.is_some()
        || !matches!(b.activity.as_str(), "hunting" | "resting" | "idle")
        || state.sim.parties.group_for_char(b.id).is_some()
        || v.is_pve_active(b.id)
        || v.is_retaliating(b.id)
        || !v.is_tracked(b.id)
        || state.char_to_conn.contains_key(&b.id)
}

fn buyer(state: &WorldState, id: i64) -> Option<(usize, EntitySnapshot)> {
    let l = &state.sim.living;
    let i = *l.by_id.get(&id)?;
    let b = &l.bots[i];
    if busy(state, b) {
        return None;
    }
    let snap = state.hot_world.get_entity(id as u32)?;
    (snap.flags & (FLAG_ALIVE | FLAG_COMBAT | FLAG_MOVING) == FLAG_ALIVE && snap.hp > 0.)
        .then_some((i, snap))
}

pub(super) fn recipient(l: &LivingWorld, id: i64, now: u64) -> Option<Recipient<'_>> {
    let b = &l.bots[*l.by_id.get(&id)?];
    Some(Recipient {
        role: &b.role,
        shield: b.profile.as_ref()?.stats.shield_p_def > 0.,
        effects: &b.buffs.active,
        clock: now,
    })
}

pub(super) fn pair(state: &WorldState, id: i64, seller: i64) -> Option<chat::Pair> {
    buyer(state, id)?;
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&seller)?];
    if busy(state, b) {
        return None;
    }
    chat::bodies(state, id, seller).ok()
}

pub(in crate::game_server::bots) fn find(
    world: &LoadedWorldData,
    state: &mut WorldState,
    ids: &[i64],
    now: u64,
) {
    let sweep = &mut state.sim.living.services.sweep;
    if ids.len() < 2 || now < sweep.at {
        return;
    }
    sweep.at = now.saturating_add(GAP);
    let mut choices = std::mem::take(&mut sweep.choices);
    // Already open gift windows take precedence. Once booked both actors
    // are excluded from new trades and invitations until the order ends.
    let mut trading = std::mem::take(&mut sweep.trading);
    trading.clear();
    trading.extend(
        state
            .sessions
            .values()
            .filter_map(|s| s.active_trade.as_ref().map(|t| t.partner_char_id)),
    );
    let first = sweep.cursor % ids.len();
    let mut attempts = 0;
    for step in 0..ids.len() {
        let i = (first + step) % ids.len();
        let id = ids[i];
        let l = &state.sim.living;
        if trading.contains(&id) || l.services.booked(id) {
            continue;
        }
        let Some((slot, snap)) = buyer(state, id) else {
            continue;
        };
        let b = &l.bots[slot];
        if !b.can_renew(now)
            || b.guide_available(now as i64)
            || l.services.halls.destination(b, now as i64).is_some()
        {
            continue;
        }
        let customer = Buyer {
            id,
            clan: b.clan_id,
        };
        let Some(who) = recipient(l, id, now) else {
            continue;
        };
        choices.clear();
        state.aoi_scratch_ids.clear();
        state.aoi_grid.query_radius_into(
            snap.x.into(),
            snap.y.into(),
            900.,
            &mut state.aoi_scratch_ids,
        );
        for &oid in &state.aoi_scratch_ids {
            let other = i64::from(oid);
            if other == id || !l.bot_visibility.is_tracked(other) || l.services.booked(other) {
                continue;
            }
            let Some(&idx) = l.by_id.get(&other) else {
                continue;
            };
            let seller = &l.bots[idx];
            if !provider(seller) || trading.contains(&other) || busy(state, seller) {
                continue;
            }
            let dist = (snap.x - seller.loc_x as f32).hypot(snap.y - seller.loc_y as f32);
            choices.push((dist as u32, other));
        }
        // Price, then stable ID. Limit full quotes to the closest candidates
        // in dense towns, independently of grid iteration order.
        if choices.len() > MAX_QUOTES {
            choices.select_nth_unstable(MAX_QUOTES);
            choices.truncate(MAX_QUOTES);
        }
        let choice = choices
            .iter()
            .filter_map(|&(_, seller)| {
                let pair = chat::bodies(state, id, seller).ok()?;
                let offer = chat::build(world, state, pair, customer, who, now).ok()?;
                l.services
                    .prices
                    .affordable(offer.price, b, now as i64)
                    .then_some(offer)
            })
            .min_by_key(|offer| (offer.price, offer.seller));
        let l = &mut state.sim.living;
        let b = &mut l.bots[l.by_id[&id]];
        b.buffs.declined = true;
        use crate::game_server::bots::living_world::Rebuff;
        b.chose_rebuff(
            &mut l.trace,
            choice
                .as_ref()
                .map_or(Rebuff::Miss, |o| Rebuff::Provider(o.seller)),
            now as i64,
        );
        if let Some(offer) = choice {
            l.services.bookings.insert(offer.seller, id);
            l.services.bookings.insert(id, offer.seller);
            l.services.enqueue(offer, None, None);
        } else {
            l.work.buffer_misses += 1;
        }
        l.services.sweep.cursor = (i + 1) % ids.len();
        attempts += 1;
        if attempts >= MAX_BUYERS {
            break;
        }
    }
    state.sim.living.services.sweep.trading = trading;
    state.sim.living.services.sweep.choices = choices;
}

pub(super) fn receive(
    world: &LoadedWorldData,
    l: &mut LivingWorld,
    q: &Quote,
    spell: &Buff,
    fee: i64,
    now: u64,
    first: bool,
) -> bool {
    let Some(&slot) = l.by_id.get(&q.player) else {
        return false;
    };
    let b = &mut l.bots[slot];
    if b.adena < fee || !b.buffs.land(spell, q.seller, now) {
        return false;
    }
    b.adena -= fee;
    b.paid_for_buffs(fee, q.seller, now as i64);
    if first {
        b.remember(q.seller, Interaction::BuffService, false, now as i64);
    }
    buffs::recompute_visible(b, world, &mut l.bot_visibility);
    l.link_snapshot(q.player);
    l.link_snapshot(q.seller);
    true
}
