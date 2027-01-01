use super::*;
use crate::game_server::{bots::bot_visibility::broadcast_bot_packet_in_state, combat};
use l2_c4_protocol::encode_teleport_to_location;
use l2_clan_core::{
    ambition::{self as rules, Encounter, Outcome},
    clan_rules_ext::AMBITION_KEEPER_BANISHMENT,
};
use l2_sim_clock::SimClock;

pub(super) fn spawn(
    world: &LoadedWorldData,
    state: &mut WorldState,
    i: usize,
    kind: Spawn,
    at: action::Point,
    count: u32,
    out: &mut Vec<OutboundCmd>,
) {
    let b = &mut state.sim.living.bots[i];
    let Some(q) = b.ambition.as_mut().filter(|q| q.active) else {
        return;
    };
    let owner = b.id;
    q.owned.retain(|(id, _)| {
        state.npc_world.is_quest_spawn_owned_by(*id, owner, QID)
            && state.npc_world.npcs.get(id).is_some_and(|n| !n.dead)
    });
    let existing = q.owned.iter().filter(|(_, s)| *s == kind).count() as u32;
    let offsets = [(48, 0), (-48, 0), (0, 48), (0, -48)];
    for n in existing..count.min(4) {
        let (dx, dy) = offsets[n as usize];
        let Some(id) = npc_world::spawn_quest_npc(
            world,
            state,
            owner,
            QID,
            kind.template(),
            at.0 + dx,
            at.1 + dy,
            at.2,
            if kind == Spawn::Coffer {
                300_000
            } else {
                120_000
            },
            out,
        ) else {
            break;
        };
        let l = &mut state.sim.living;
        l.work.ambition_encounters += 1;
        l.bots[i].ambition.as_mut().expect("ambition quest is active").owned.push((id, kind));
        if matches!(kind, Spawn::Fritz | Spawn::Lutz | Spawn::Guard) {
            combat::enter_npc_combat(state, id, owner as u32, state.wall_clock.now_ms(), out);
        }
    }
}

pub(in crate::game_server::bots) fn objective(b: &BotState) -> Option<u32> {
    b.ambition
        .as_ref()
        .filter(|q| q.active && q.clan == b.clan_id)?
        .target
}

pub(in crate::game_server::bots) fn quest_target(
    state: &WorldState,
    b: &BotState,
    id: u32,
) -> bool {
    let Some(n) = state.npc_world.npcs.get(&id) else {
        return false;
    };
    if let Some(meta) = state.npc_world.quest_spawns.get(&id) {
        return meta.quest_id == QID
            && meta.owner_char_id == b.id
            && b.on_ambition()
            && b.ambition
                .as_ref()
                .expect("ambition quest is active")
                .owned
                .iter()
                .any(|&(oid, kind)| {
                    oid == id && kind != Spawn::Coffer && kind.template() == n.template.self_id
                });
    }
    // The Gravekeeper's title excludes it from ordinary hunting.
    n.template.self_id == 5181 && objective(b) == Some(id) && b.spare(3847) >= 6
}

fn keeper(
    world: &LoadedWorldData,
    state: &mut WorldState,
    i: usize,
    object: u32,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(s) = state
        .hot_world
        .get_entity(object)
        .filter(|s| s.hp > 0. && s.hp <= s.max_hp * 0.5)
    else {
        return;
    };
    let b = &mut state.sim.living.bots[i];
    let q = b.ambition.as_mut().expect("ambition quest is active");
    if q.cond != 10 {
        return;
    }
    let until = q
        .guardian
        .filter(|&(id, _)| id == object)
        .map(|(_, until)| until);
    let Some(until) = until else {
        q.guardian = Some((object, 0));
        spawn(
            world,
            state,
            i,
            Spawn::Guard,
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32),
            4,
            out,
        );
        return;
    };
    if now < until || state.npc_world.rng.next_f64() >= 0.04 {
        return;
    }
    q.guardian = Some((object, now.saturating_add(30_000)));
    q.target = None;
    q.next = now.saturating_add(1000);
    let (x, y, z) = AMBITION_KEEPER_BANISHMENT;
    let id = b.id;
    (b.loc_x, b.loc_y, b.loc_z) = (x, y, z);
    stop_bot_movement(b, now);
    state.sim.living.bot_visibility.pve.remove(&id);
    let _ = state
        .hot_world
        .set_position(id as u32, x as f32, y as f32, z as f32);
    state.aoi_grid.upsert(id as u32, f64::from(x), f64::from(y));
    let packet = encode_teleport_to_location(id as i32, x, y, z, false);
    broadcast_bot_packet_in_state(state, id, &packet, out);
}

/// Called only from the hot damage path, after applying positive damage
/// to a living NPC. Consume a quest object once, even for a failed roll.
pub(in crate::game_server::bots) fn hit(
    world: &LoadedWorldData,
    state: &mut WorldState,
    bot: i64,
    object: u32,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    if state.sim.living.ambition.idle() {
        return;
    }
    let l = &state.sim.living;
    let Some(&i) = l.by_id.get(&bot) else { return };
    let b = &l.bots[i];
    if b.dead || b.activity != "ambition" || objective(b) != Some(object) {
        return;
    }
    let Some(npc) = state.npc_world.npcs.get(&object) else {
        return;
    };
    let t = npc.template.self_id;
    if !AMBITION_KILL_NPCS.contains(&t) {
        return;
    }
    let Some(at) = action::position(state, object) else {
        return;
    };
    if f64::from(b.loc_x.abs_diff(at.0))
        .hypot(f64::from(b.loc_y.abs_diff(at.1)))
        .hypot(f64::from(b.loc_z.abs_diff(at.2)))
        > 2500.
    {
        return;
    }
    if !npc.dead {
        if t == 5181 {
            keeper(world, state, i, object, now, out)
        }
        return;
    }
    let q = b.ambition.as_ref().expect("ambition quest is active");
    let encounter = if state.npc_world.quest_spawns.contains_key(&object) {
        if !quest_target(state, b, object) {
            return;
        }
        match q.owned.iter().find(|(id, _)| *id == object).map(|(_, s)| s) {
            Some(Spawn::Fritz) if q.fritz.is_some_and(|n| n < 2) => Encounter::Fritz,
            Some(Spawn::Lutz) if q.lutz.is_some_and(|n| n < 2) => Encounter::Lutz,
            Some(Spawn::Keymaster) => Encounter::Keymaster,
            _ => return,
        }
    } else {
        Encounter::Field
    };
    let result = rules::kill(
        q.cond,
        t,
        encounter,
        state.npc_world.rng.next_f64(),
        state.npc_world.rng.next_f64(),
        b.spare(3838) > 0,
        |id| b.spare(id),
    );
    let l = &mut state.sim.living;
    l.work.ambition_kills += 1;
    let b = &mut l.bots[i];
    let mut q = b.ambition.take().expect("ambition quest is active");
    q.target = None;
    q.owned.retain(|&(id, _)| id != object);
    if t == 5181 {
        q.guardian = None
    }
    q.next = now;
    if let Some(Outcome::Item(id)) = result {
        let mut delta = Bag::default();
        if journal::award(&mut delta, b, id, 1) {
            b.spend_bag(delta);
            match encounter {
                Encounter::Fritz => *q.fritz.as_mut().expect("Fritz objective is active") += 1,
                Encounter::Lutz => *q.lutz.as_mut().expect("Lutz objective is active") += 1,
                _ => (),
            }
            q.progress = now;
            l.work.ambition_drops += 1;
        }
    }
    b.ambition = Some(q);
    match result {
        Some(Outcome::Keymaster) => spawn(world, state, i, Spawn::Keymaster, at, 1, out),
        Some(Outcome::Coffer) => spawn(world, state, i, Spawn::Coffer, at, 1, out),
        _ => (),
    }
}
