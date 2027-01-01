//! Player-led Proof of Clan Alliance. Only the leader has a quest log.
//! Couriers (people and bots) share one journal and the same actions.
use super::*;
use crate::persistence::clan_alliance::{Receipt, Request};
use l2_clan_core::alliance::{Action, QUEST_ID, Quest, Stage};
use l2_clan_core::clan_rules_ext::*;
use l2_cold_world_core::rewards::quest_rates;
use l2_hot_world_core::FLAG_ALIVE;

pub(in crate::game_server) mod chests;
mod dialog;
mod poison;
#[cfg(test)]
pub(in crate::game_server) mod tests;
pub(super) use dialog::{permits, talk};
pub(super) use poison::{KEY as POISON_KEY, drink};
type Store = Arc<Mutex<WorldStore>>;
type Out = Vec<OutboundCmd>;

#[derive(Default)]
pub(super) struct Board {
    loaded: bool,
    pub(in crate::game_server) trials: HashMap<i64, Quest>,
    actors: HashMap<i64, i64>,
    pub(in crate::game_server) chests: HashMap<u32, chests::Ticket>,
    next_check: i64,
    poison: HashMap<i64, (u64, i64)>,
}

impl Board {
    #[cfg(feature = "bots")]
    pub(in crate::game_server) fn supporting(&self, leader: i64, helper: i64, now: i64) -> bool {
        if !self.poison.contains_key(&leader) {
            return false;
        }
        self.actors
            .get(&leader)
            .and_then(|clan| self.trials.get(clan))
            .is_some_and(|q| {
                q.leader_id == leader
                    && q.poisoned(now)
                    && q.member(helper).is_none_or(|m| m.done())
            })
    }

    fn remove(&mut self, clan: i64) -> Option<Quest> {
        let q = self.trials.remove(&clan)?;
        self.actors.remove(&q.leader_id);
        for m in &q.members {
            self.actors.remove(&m.id);
        }
        Some(q)
    }
    fn insert(&mut self, clan: i64, q: Quest) {
        if !q.stage.active() {
            return;
        }
        self.actors.insert(q.leader_id, clan);
        for m in &q.members {
            self.actors.insert(m.id, clan);
        }
        self.trials.insert(clan, q);
    }
}

fn load(w: &LoadedWorldData, db: &Store, s: &mut WorldState, out: &mut Out) -> bool {
    if s.sim.alliance.loaded {
        return true;
    }
    let Ok(st) = db.lock() else { return false };
    let Ok(journals) = st.player_trials() else {
        return false;
    };
    drop(st);
    for (clan, q) in journals {
        chests::refresh(w, s, clan, None, &q, out);
        s.sim.alliance.insert(clan, q);
    }
    s.sim.alliance.loaded = true;
    true
}

fn alive(s: &WorldState, id: i64) -> bool {
    s.hot_world
        .get_entity(id as u32)
        .is_some_and(|e| e.flags & FLAG_ALIVE != 0 && e.hp > 0.)
}
fn near(s: &WorldState, id: i64, other: u32, radius: u32) -> bool {
    let (Some(a), Some(b)) = (
        s.hot_world.get_entity(id as u32),
        s.hot_world.get_entity(other),
    ) else {
        return false;
    };
    let d2 = |u: f64, v: f64| (u - v) * (u - v);
    d2(a.x.into(), b.x.into()) + d2(a.y.into(), b.y.into()) + d2(a.z.into(), b.z.into())
        <= f64::from(radius).powi(2)
}

fn sync_log(s: &mut WorldState, q: &Quest, out: &mut Out) {
    let Some(&conn) = s.char_to_conn.get(&q.leader_id) else {
        return;
    };
    let Some(session) = s.sessions.get_mut(&conn) else {
        return;
    };
    let flags = if q.stage.active() {
        "started"
    } else {
        "created"
    };
    quests::upsert_session_quest(
        &mut session.quest_states,
        QUEST_ID,
        flags.into(),
        [("cond".into(), q.stage.condition().to_string())]
            .into_iter()
            .collect(),
    );
    let sound = match q.stage {
        Stage::Started => Some("ItemSound.quest_accept"),
        Stage::Loyalty | Stage::Gathering | Stage::Cured => Some("ItemSound.quest_middle"),
        Stage::Completed => Some("ItemSound.quest_finish"),
        Stage::Failed => None,
    };
    if let Some(name) = sound {
        queue_send(
            &mut s.sessions,
            conn,
            &l2_c4_protocol::game_responses::encode_play_sound(name),
            out,
        );
    }
}

fn rate(s: &WorldState) -> f64 {
    let g = &s.sim.config.general;
    quest_rates(
        &g.progression_preset,
        g.quest_reward_rate,
        g.quest_exp_rate,
        g.quest_sp_rate,
    )
    .1
}

pub(in crate::game_server) fn publish(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    clan: i64,
    receipt: Receipt,
    out: &mut Out,
) {
    let q = receipt.state;
    let old = s.sim.alliance.remove(clan);
    let stage_changed = old.as_ref().is_none_or(|v| v.stage != q.stage);
    if stage_changed {
        sync_log(s, &q, out);
    }
    for id in &receipt.changed {
        if let Some(&conn) = s.char_to_conn.get(id) {
            items::refresh_actor_equipment_and_stats(
                w,
                db,
                s,
                conn,
                receipt.sp.is_some(),
                false,
                true,
                out,
            );
        }
    }
    if receipt.sp.is_some()
        && let Some(&conn) = s.char_to_conn.get(&q.leader_id)
    {
        progression::send_exp_change_actor_refresh(
            w,
            db,
            s,
            conn,
            q.leader_id,
            s.wall_clock.now_ms(),
            out,
        );
    }
    #[cfg(feature = "bots")]
    bots::living_world::couriers::update(db, s, clan, &q, &receipt.changed);
    chests::refresh(w, s, clan, old.as_ref(), &q, out);
    poison::refresh(w, db, s, &q, out);
    s.sim.alliance.insert(clan, q);
}

#[allow(clippy::too_many_arguments)]
fn act(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    clan: i64,
    actor: i64,
    op: Option<Action<'_>>,
    out: &mut Out,
) -> Result<(), &'static str> {
    if !load(w, db, s, out) {
        return Err("store_unavailable");
    }
    let board = &s.sim.alliance;
    let q = board.trials.get(&clan);
    if let Some(Action::Deliver) = op
        && q.is_none_or(|q| {
            !online(s, q.leader_id)
                || !near(s, actor, q.leader_id as u32, ALLIANCE_INTERACTION_RADIUS)
        })
    {
        return Err("return_to_your_leader");
    }
    let request = Request {
        clan,
        actor,
        now: s.epoch_now_ms(),
        rate: rate(s),
        action: op,
        started_at: q.map(|v| v.started_at),
    };
    let receipt = db
        .lock()
        .map_err(|_| "store_unavailable")?
        .alliance_step(request, None)
        .map_err(|e| {
            eprintln!("[alliance] clan {clan} step: {e}");
            "store_unavailable"
        })??;
    let sacrifice = receipt.sacrifice;
    publish(w, db, s, clan, receipt, out);
    if sacrifice {
        combat::alliance_sacrifice_or_poison(w, db, s, actor as u32, None, out);
    }
    Ok(())
}

pub(in crate::game_server) fn online(s: &WorldState, id: i64) -> bool {
    alive(s, id)
        && s.char_to_conn
            .get(&id)
            .and_then(|k| s.sessions.get(k))
            .is_some_and(|p| {
                p.phase == ConnPhase::InWorld && p.actor.as_ref().is_some_and(|a| a.char_id == id)
            })
}

pub(super) fn abort(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    conn: u64,
    id: i64,
    out: &mut Out,
) -> bool {
    let Some(clan) = s
        .sessions
        .get(&conn)
        .and_then(|p| p.actor.as_ref())
        .filter(|a| a.char_id == id)
        .map(|a| a.clan_id)
    else {
        return false;
    };
    act(w, db, s, clan, id, Some(Action::Fail), out).is_ok()
}

pub(super) fn kill(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    conn: u64,
    npc: u32,
    object: u32,
    out: &mut Out,
) {
    if !ALLIANCE_HERBS.iter().any(|h| h.npc_id == npc) && !alliance_is_chest(f64::from(npc)) {
        return;
    }
    let Some(a) = s.sessions.get(&conn).and_then(|p| p.actor.as_ref()) else {
        return;
    };
    let (id, clan) = (a.char_id, a.clan_id);
    let Some(q) = s.sim.alliance.trials.get(&clan) else {
        return;
    };
    if q.stage != Stage::Gathering
        || q.member(id).is_none()
        || !online(s, q.leader_id)
        || !online(s, id)
        || !near(s, id, object, 2500)
        || s.npc_world
            .npcs
            .get(&object)
            .is_none_or(|n| n.template.self_id != npc)
    {
        return;
    }
    let roll = s.npc_world.rng.next_f64();
    if alliance_is_chest(f64::from(npc)) {
        let Some((token, object)) = chests::ticket(s, id, object) else {
            return;
        };
        let _ = act(
            w,
            db,
            s,
            clan,
            id,
            Some(Action::Chest {
                token: &token,
                object,
                npc,
                roll,
            }),
            out,
        );
    } else {
        let _ = act(w, db, s, clan, id, Some(Action::Kill { npc, roll }), out);
    }
}

pub(super) fn died(w: &LoadedWorldData, db: &Store, s: &mut WorldState, id: i64, out: &mut Out) {
    let Some(&clan) = s.sim.alliance.actors.get(&id) else {
        return;
    };
    if s.sim
        .alliance
        .trials
        .get(&clan)
        .is_some_and(|q| q.leader_id == id)
    {
        let _ = act(w, db, s, clan, id, Some(Action::Fail), out);
    }
}

/// Reconnect uses the original quest deadline. A serialized actor effect
/// cannot keep somebody immobilized after another member cancels the trial.
pub(super) fn connected(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    id: i64,
    out: &mut Out,
) {
    if !load(w, db, s, out) {
        return;
    }
    let Some(&clan) = s.sim.alliance.actors.get(&id) else {
        return;
    };
    let Some(q) = s
        .sim
        .alliance
        .trials
        .get(&clan)
        .filter(|q| q.leader_id == id)
        .cloned()
    else {
        return;
    };
    let now = s.epoch_now_ms();
    let failed = db
        .lock()
        .ok()
        .and_then(|mut st| st.check_player_trial(clan, now).ok().flatten());
    if let Some(receipt) = failed {
        publish(w, db, s, clan, receipt, out);
        return;
    }
    poison::refresh(w, db, s, &q, out);
}

pub(super) fn tick(w: &LoadedWorldData, db: &Store, s: &mut WorldState, now: i64, out: &mut Out) {
    if !load(w, db, s, out) || s.sim.alliance.trials.is_empty() {
        return;
    }
    let board = &mut s.sim.alliance;
    let validate = now >= board.next_check;
    if validate {
        board.next_check = now.saturating_add(5000);
    }
    let clans: Vec<_> = board.trials.keys().copied().collect();
    for clan in clans {
        let Some(q) = s.sim.alliance.trials.get(&clan) else {
            continue;
        };
        if validate || q.expired(now) {
            let checked = db
                .lock()
                .ok()
                .and_then(|mut st| st.check_player_trial(clan, now).ok().flatten());
            if let Some(failed) = checked {
                publish(w, db, s, clan, failed, out);
                continue;
            }
        }
        poison::tick(w, db, s, clan, now, out);
        #[cfg(feature = "bots")]
        bots::living_world::couriers::tick(w, db, s, clan, now, out);
    }
}
