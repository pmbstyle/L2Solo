//! Player-facing party decisions and durable memories. All writes originate
//! from authoritative transitions, never from replayed UI packets or ticks.
use super::WorldState;
mod bargain;
pub(in crate::game_server) mod gifts;
pub(in crate::game_server) mod invite;
pub(in crate::game_server) mod orders;
pub(in crate::game_server) mod panel;
pub(in crate::game_server) mod alliance;
pub(in crate::game_server) mod dialogue;
pub(in crate::game_server) mod speech;
pub(in crate::game_server) mod support_plan;

use super::living_world::{BotState, Interaction};
use crate::persistence::WorldStore;
use l2_bot_party_core::hot_tactics_pvp::{AvailDecideInput, avail_decide_reason};
use std::sync::{Arc, Mutex};

pub(super) fn willing(
    state: &WorldState,
    store: &Arc<Mutex<WorldStore>>,
    conn: u64,
    bot: &BotState,
) -> Result<(), &'static str> {
    if bot.clan_duty() { return Err("I am on a clan mission."); }
    let player = state
        .sessions
        .get(&conn)
        .and_then(|s| s.actor.as_ref())
        .ok_or("I can't join a party right now.")?;
    // Privileges may be delegated. Only the actual leader gets priority.
    let clan_leader = bot.clan_id > 0
        && player.clan_id == bot.clan_id
        && store
            .lock()
            .ok()
            .is_some_and(|s| s.leads_clan(player.char_id,bot.clan_id).unwrap_or(false));
    availability(state,conn,bot,clan_leader)
}

pub(in crate::game_server) fn social(
    state: &WorldState, conn: u64, bot: &BotState,
) -> (bool, f64, f64) {
    let Some(player) = state.sessions.get(&conn).and_then(|s|s.actor.as_ref()) else {
        return (true, 0., 0.);
    };
    let now = state.epoch_now_ms();
    let (outgoing, incoming) = super::bot_visibility::bot_clan_war_directions(
        &state.sim.living.clans,
        &state.sim.player_clan_wars,
        player.clan_id,
        bot.clan_id,
    );
    let feelings = bot.feelings_for(player.char_id, now).unwrap_or_default();
    let hostile = (outgoing && incoming) || bot.recent_attack(player.char_id, now);
    (hostile, feelings.trust, feelings.hostility)
}

fn availability_reason(state: &WorldState, conn: u64, bot: &BotState, clan_leader: bool) -> Option<String> {
    let player = state.sessions.get(&conn)?.actor.as_ref()?;
    let (hostile, trust, hostility) = social(state, conn, bot);
    let answer = avail_decide_reason(&AvailDecideInput {
        static_service: false,
        const_party: false,
        const_party_current: false,
        clan_leader,
        already_grouped: false,
        relationship_reason: hostile.then(|| "relationship_hostile".to_owned()),
        memory_trust: trust,
        memory_hostility: hostility,
        bot_level: f64::from(bot.level),
        player_level: f64::from(player.level),
    });
    Some(answer.reason)
}

pub(in crate::game_server) fn availability(state:&WorldState,conn:u64,bot:&BotState,clan_leader:bool)->Result<(),&'static str>{
    let reason = availability_reason(state, conn, bot, clan_leader).ok_or("You are unavailable.")?;
    match reason.as_str() {
        "available" => Ok(()),
        "level_gap_too_large" => Err("I can't join right now: level gap too large."),
        _ => Err("I can't join right now: we still have a conflict to settle."),
    }
}

pub(in crate::game_server) fn record(
    state: &mut WorldState,
    id: i64,
    player: i64,
    kind: Interaction,
) {
    let now = state.epoch_now_ms();
    let living = &mut state.sim.living;
    let Some(&index) = living.by_id.get(&id) else {
        return;
    };
    if living.bots[index].remember(player, kind, true, now) {
        living.link_snapshot(id)
    }
}

// The second death in the pair is the only transition that counts. Player
// parties are ephemeral. A disconnect is not a kick, and unrelated deaths
// in a mixed party do not charge the leader for another wipe.
pub(in crate::game_server) fn died(state: &mut WorldState, victim: i64) {
    state.sim.living.bot_visibility.orders.clear_policy(victim);
    let Some((_, group)) = state.sim.parties.group_for_char(victim) else {
        return;
    };
    let leader = group.roster.leader();
    if victim == leader {
        let dead: Vec<_> = group
            .roster
            .members()
            .iter()
            .copied()
            .filter(|id| {
                state
                    .sim
                    .living
                    .by_id
                    .get(id)
                    .is_some_and(|&i| state.sim.living.bots[i].dead)
            })
            .collect();
        for id in dead {
            record(state, id, leader, Interaction::PartyWiped);
        }
    } else if state.sim.living.by_id.contains_key(&victim)
        && u32::try_from(leader)
            .ok()
            .and_then(|id| state.hot_world.get_entity(id))
            .is_some_and(|s| s.hp <= 0. || s.flags & l2_hot_world_core::FLAG_ALIVE == 0)
    {
        record(state, victim, leader, Interaction::PartyWiped);
    }
}

pub(in crate::game_server) fn received(
    state: &mut WorldState,
    store: &WorldStore,
    id: i64,
    player: i64,
    goods: bool,
) {
    let living = &mut state.sim.living;
    let Some(&i) = living.by_id.get(&id) else {
        return;
    };
    let bot = &mut living.bots[i];
    if goods && let Some(profile) = bot.profile.as_mut() {
        match store.load_items(id) {
            Ok(mut items) => {
                bot.bag.hide_reservations(&mut items);
                profile.kit.items = items;
                profile.gear_reviewed = false;
            }
            Err(err) => eprintln!("[bots] Failed to refresh trade inventory for {id}: {err}"),
        }
    }
    record(state, id, player, Interaction::TradeCompleted);
}

pub(in crate::game_server) fn direct(state: &mut WorldState, id: i64, leader: i64, motion: orders::Motion) {
    let now = state.epoch_now_ms();
    let living = &mut state.sim.living;
    let Some(&idx) = living.by_id.get(&id) else {
        return;
    };
    let b = &mut living.bots[idx];
    if b.activity != "party_companion" {
        return;
    }
    if motion == orders::Motion::Hold {
        living.bot_visibility.orders.clear_puller(id);
    }
    if let Some(p) = living.bot_visibility.pve.get_mut(&id) && p.rest_leader.is_some() {
        // Reconcile the visible posture on the next combat tick, even
        // for a command that arrived through a preset or the party panel.
        p.resting = false;
    }
    living.bot_visibility.orders.order(id, leader, motion);
    living.bot_visibility.companion_next_path_ms.remove(&id);
    b.route.clear();
    if motion == orders::Motion::Hold {
        living.bot_visibility.orders.hold(id,leader,(b.loc_x,b.loc_y,b.loc_z));
        b.move_started_ms = now;
        b.move_ends_ms = now;
        b.target_x = b.loc_x;
        b.target_y = b.loc_y;
        b.target_z = b.loc_z;
        b.move_from = (b.loc_x, b.loc_y, b.loc_z);
    }
}
