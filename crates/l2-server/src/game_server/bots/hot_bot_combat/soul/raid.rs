//! SoulCrystalProgression.participants: one draw at death for the whole
//! party. Range and life are checked before a random recipient is picked.
//! An ineligible recipient never redirects its share to the next bot.
use super::*;
use l2_items_core::soul_crystals::Recipient;

pub(in crate::game_server) fn raid_crystals(
    w: &LoadedWorldData,
    state: &mut WorldState,
    killer: i64,
    target: u32,
    npc: u32,
) {
    let Some(source) = w.souls.sources.get(&npc).filter(|s| s.boss()) else {
        return;
    };
    let Some(at) = state.hot_world.get_entity(target) else {
        return;
    };
    let l = &state.sim.living;
    let roster = state
        .sim
        .parties
        .group_for_char(killer)
        .map(|(_, g)| g.roster.members())
        .or_else(|| l.hunting_party(killer))
        .unwrap_or(std::slice::from_ref(&killer));
    if !roster.iter().any(|id| l.by_id.contains_key(id)) {
        return;
    }
    let mut members = [0_i64; 9];
    let mut count = 0;
    for &id in std::iter::once(&killer).chain(roster.iter()) {
        if members[..count].contains(&id) || count == members.len() {
            continue;
        }
        let Ok(entity) = u32::try_from(id) else {
            continue;
        };
        let Some(actor) = state.hot_world.get_entity(entity) else {
            continue;
        };
        if actor.hp <= 0. || actor.flags & FLAG_ALIVE == 0 {
            continue;
        }
        if source.recipients == Recipient::LastHit {
            if id != killer {
                return;
            }
        } else if distance_2d(at.x.into(), at.y.into(), actor.x.into(), actor.y.into()) > 2500. {
            continue;
        }
        members[count] = id;
        count += 1;
        if source.recipients == Recipient::LastHit {
            break;
        }
    }
    if count == 0 {
        return;
    }
    let roll = state.npc_world.rng.next_f64();
    if source.recipients == Recipient::OneRandom {
        let n = (state.npc_world.rng.next_f64() * count as f64) as usize;
        members[0] = members[n.min(count - 1)];
        count = 1;
    }
    let l = &mut state.sim.living;
    for &id in &members[..count] {
        let Some(&i) = l.by_id.get(&id) else {
            continue;
        };
        let b = &mut l.bots[i];
        let Some(action) = absorption::raid(w, b, npc, roll) else {
            continue;
        };
        l.work.soul_rolls += 1;
        if let Some(change) = action {
            b.apply_soul(change);
            l.work.soul_growth += 1;
            l.link_snapshot(id);
        }
    }
}
