use super::*;
use crate::persistence::clan_alliance::Request;

pub(super) fn credit(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    slot: usize,
    now: i64,
    out: &mut Out,
) {
    let m = s.sim.living.bots[slot].courier.as_ref().expect("bot has an active delivery");
    let Some(k) = m.pending.clone() else { return };
    let op = if let Some(token) = k.token.as_deref() {
        Action::Chest {
            token,
            object: k.object,
            npc: k.npc,
            roll: k.roll,
        }
    } else {
        Action::Kill {
            npc: k.npc,
            roll: k.roll,
        }
    };
    if submit(w, db, s, slot, op, k.at, now, out)
        && let Some(m) = &mut s.sim.living.bots[slot].courier
    {
        m.pending = None;
    }
}

/// The optional life row belongs in this transaction only when the quest
/// itself changes EXP/HP or charges the native wallet. Ordinary quest drops
/// have dedicated SQL object IDs independent of combat loot and training.
#[allow(clippy::too_many_arguments)]
pub(super) fn submit(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    slot: usize,
    op: Action<'_>,
    at: i64,
    now: i64,
    out: &mut Out,
) -> bool {
    let Ok(mut st) = db.try_lock() else {
        return false;
    };
    let b = &s.sim.living.bots[slot];
    let Some(m) = b.courier.as_ref() else {
        return true;
    };
    let clan = m.clan;
    let actor = b.id;
    let Some(q) = s.sim.alliance.trials.get(&clan) else {
        return true;
    };
    let leader = q.leader_id;
    if b.clan_id != clan
        || m.started != q.started_at
        || !alliance::online(s, leader)
        || s.char_to_conn.contains_key(&actor)
    {
        return true;
    }
    let r = Request {
        clan,
        actor,
        started_at: Some(m.started),
        action: Some(op),
        now: at,
        rate: 0.,
    };
    let sacrifice = op == Action::Pledge;
    let pay = matches!(op, Action::Chests { .. }) && q.chest_attempts > 0;
    let mut dead = None;
    let row = if sacrifice || pay {
        let l = &mut s.sim.living;
        if !l.inventory_ready() {
            return false;
        }
        let b = &l.bots[slot];
        if !l.owns_balances(b) || !b.bag.is_empty() {
            if !l.atomic_rows.contains_key(&actor) {
                l.link_snapshot(actor);
            }
            return false;
        }
        if b.dead || b.hp <= 0. {
            return true;
        }
        if sacrifice {
            let mut next = b.clone();
            let ctx = revival::penalty_context(w, s, slot, actor as u32);
            revival::apply_penalty(&mut next, w, &s.sim.config, ctx, now);
            next.flag_until_ms = 0;
            let row = bot_life_row(&next, now);
            dead = Some(next);
            Some(row)
        } else {
            Some(bot_life_row(b, now))
        }
    } else {
        None
    };
    let result = st.alliance_step(r, row);
    drop(st);
    let receipt = match result {
        Ok(Ok(receipt)) => receipt,
        Ok(Err("no_drop" | "wrong_chest")) => return true,
        Ok(Err(code)) => {
            let msg = if code == "chest_retry_costs_10000_adena" {
                notice::Message::Fee
            } else {
                notice::Message::Blocked
            };
            notice::report(s, slot, leader, msg, out);
            s.sim.living.bots[slot]
                .courier
                .as_mut()
                .expect("bot has an active delivery")
                .retry = now.saturating_add(10_000);
            return true;
        }
        Err(error) => {
            eprintln!("[alliance] courier {actor} clan {clan}: {error}");
            return false;
        }
    };
    if receipt.sacrifice
        && let Some(next) = dead
    {
        s.sim.living.bots[slot] = next;
        s.sim.living.bot_visibility.invalidate_stats(actor);
        bot_visibility::publish_death(s, slot, out);
    }
    if let Some(wallet) = receipt.wallet {
        s.sim.living.bots[slot].adena = wallet;
    }
    alliance::publish(w, db, s, clan, receipt, out);
    true
}
