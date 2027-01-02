//! Assignment and release are attached to journal transitions, including
//! cancellation and death. Reconstruct the same assignment after reload.
use super::*;
use crate::game_server::bots;

fn in_party(s: &WorldState, id: i64) -> bool {
    s.sim.parties.group_for_char(id).is_some()
}
fn release(s: &mut WorldState, slot: usize, clan: i64, now: i64) {
    let b = &s.sim.living.bots[slot];
    if b.courier.as_ref().is_none_or(|m| m.clan != clan) {
        return;
    }
    let id = b.id;
    let companion = in_party(s, id);
    let l = &mut s.sim.living;
    let b = &mut l.bots[slot];
    b.courier = None;
    if b.activity == "party_companion" && companion {
        return;
    }
    b.errand = None;
    l.bot_visibility.pve.remove(&id);
    if companion {
        bots::activate_party_companion(l, id, now);
    } else if b.dead {
        "hunting".clone_into(&mut b.activity);
        stop_bot_movement(b, now);
    } else {
        economy::march(b, (b.spot_x, b.spot_y, b.spot_z), now);
    }
}

pub(in crate::game_server) fn update(
    db: &Store,
    s: &mut WorldState,
    clan: i64,
    q: &Quest,
    changed: &[i64],
) {
    let now = s.epoch_now_ms();
    for &id in changed {
        let Some(&slot) = s.sim.living.by_id.get(&id) else {
            continue;
        };
        // A mob can drop ordinary items on the same hit. Only replace the
        // objects minted by this quest. Leave the ordinary pickup queue intact.
        if let Some(p) = &mut s.sim.living.bots[slot].profile
            && let Some(rows) = db.lock().ok().and_then(|st| st.load_items(id).ok())
        {
            p.kit.items.retain(|r| !q.item_object_ids.contains(&r.id));
            p.kit.items.extend(
                rows.into_iter()
                    .filter(|r| q.item_object_ids.contains(&r.id)),
            );
        }
    }
    for m in &q.members {
        let Some(&slot) = s.sim.living.by_id.get(&m.id) else {
            continue;
        };
        if let Some(duty) = q.duty(m.id, now) {
            let waiting = q.stage == Stage::Loyalty && m.pledged && !m.loyalty_delivered;
            assign(s, slot, clan, q.started_at, duty, waiting, now);
        } else {
            release(s, slot, clan, now);
        }
    }
}

pub(super) fn assign(
    s: &mut WorldState,
    slot: usize,
    clan: i64,
    started: i64,
    duty: Duty,
    waiting: bool,
    now: i64,
) -> bool {
    let b = &s.sim.living.bots[slot];
    let id = b.id;
    if b.clan_id != clan || s.char_to_conn.contains_key(&id) {
        release(s, slot, clan, now);
        return false;
    }
    let companion = in_party(s, id);
    let guard = duty == Duty::GuardLeader && companion;
    let l = &mut s.sim.living;
    if let Some(m) = &l.bots[slot].courier
        && m.clan == clan
        && m.started == started
        // A chest killed on the last subsecond can still win while
        // the next clan tick already sees an expired attempt.
        && (m.duty == duty || m.pending.is_some())
        && (l.bots[slot].activity == "party_companion") == guard
    {
        return true;
    }
    if l.bots[slot].courier.is_none() {
        if l.bots[slot].fetching() || l.bots[slot].clan_duty()
            || l.services.booked(id)
            || l.bots[slot].observing_raid.is_some()
            || is_seated_bot(&l.bots[slot])
        {
            return false;
        }
        if let Some(ids) = l.hunting_party(id).map(|m| m.to_vec()) {
            for member in ids {
                l.link_snapshot(member)
            }
        }
        l.detach_bot_from_party(slot);
    }
    let b = &mut l.bots[slot];
    let resume = b.courier.is_none() && b.activity == "traveling" && b.errand.is_some();
    b.courier = Some(Box::new(Mission {
        clan,
        started,
        duty,
        wait_revive: waiting,
        retry: 0,
        recovering: false,
        target: None,
        pending: None,
        report: None,
    }));
    l.bot_visibility.pve.remove(&id);
    if !resume || guard {
        b.errand = None;
        if guard {
            bots::activate_party_companion(l, id, now);
        } else {
            b.enter_courier(now);
        }
    }
    true
}

pub(super) fn pause(s: &mut WorldState, slot: usize, now: i64) {
    let l = &mut s.sim.living;
    let b = &mut l.bots[slot];
    if b.activity == "party_companion" {
        return;
    }
    let m = b.courier.as_mut().expect("bot has an active delivery");
    m.target = None;
    m.report = None;
    let moving = b.errand.take().is_some();
    if l.bot_visibility.pve.remove(&b.id).is_some() || moving {
        b.enter_courier(now);
    }
}

pub(super) fn town(s: &mut WorldState, slot: usize, now: i64) {
    let l = &mut s.sim.living;
    let b = &mut l.bots[slot];
    let dest = l2_world_data::restart::respawn_coords(b.loc_x, b.loc_y, Some(b.loc_z));
    b.errand = None;
    revival::restart(b, now);
    (b.loc_x, b.loc_y, b.loc_z) = (dest.loc_x, dest.loc_y, dest.loc_z);
    let town = regional_town(dest.loc_x.into(), dest.loc_y.into(), dest.loc_z.into()).town;
    town.name.clone_into(&mut b.town);
    town.name.clone_into(&mut b.current_region);
    b.enter_courier(now);
    let m = b.courier.as_mut().expect("bot has an active delivery");
    m.recovering = false;
    m.retry = now.saturating_add(1200);
    m.target = None;
    l.bot_visibility.invalidate_stats(b.id);
    l.chatter.revived(b.id);
}
