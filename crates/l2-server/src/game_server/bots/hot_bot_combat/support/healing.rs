//! One sample per visible opponent. The same decision rule drives the
//! cold encounter. The actor loop owns payment, interruption and release.
use super::*;
use crate::game_server::bots::tactics::healing::{Pace, Patient};

pub(super) fn alone(state: &WorldState, slot: usize) -> bool {
    let b = &state.sim.living.bots[slot];
    b.activity == "hunting"
        && b.party_id.is_none()
        && b.observing_raid.is_none()
        && !b.clan_duty()
        && roster(state, b.id).is_empty()
}

fn opponent(state: &WorldState, id: i64) -> Option<(u32, f64)> {
    let pve = state.sim.living.bot_visibility.pve.get(&id)?;
    for target in [pve.target_npc_id, pve.last_attacker].into_iter().flatten() {
        if let Some(n) = state.npc_world.npcs.get(&target)
            && !n.dead
            && n.template.is_attackable()
            && (pve.target_npc_id == Some(target)
                || n.combat.is_some_and(|c| i64::from(c.target_id) == id))
            && let Some(v) = state.hot_world.get_entity(target).filter(|v| v.hp > 0.)
        {
            return Some((target, f64::from(v.hp)));
        }
    }
    None
}

fn patient(state: &WorldState, slot: usize) -> Option<Patient<'_>> {
    let b = &state.sim.living.bots[slot];
    let p = b.profile.as_deref()?;
    if !p.tactics.heals_solo {
        return None;
    }
    let from = member(state, b.id, b.id)?;
    Some(Patient {
        profile: p,
        hp: f64::from(from.hp),
        max_hp: b.max_hp,
        mp: f64::from(from.mp),
        max_mp: b.max_mp,
    })
}

fn reuse(state: &WorldState, slot: usize, now: u64, h: &Restore) -> Option<i64> {
    let b = &state.sim.living.bots[slot];
    if h.covered(&b.buffs.active, now) {
        return None;
    }
    Some(
        b.buffs
            .cooldown
            .iter()
            .find(|(id, _)| *id == h.id)
            .map_or(0, |&(_, t)| t.saturating_sub(now) as i64),
    )
}

pub(super) fn choose(state: &mut WorldState, slot: usize, now: u64) -> Option<(i64, Restore)> {
    let id = state.sim.living.bots[slot].id;
    let hp = patient(state, slot)?.hp;
    let opponent = opponent(state, id);
    let pace = &mut state.sim.living.bot_visibility.pve.get_mut(&id)?.care.pace;
    let spell = if let Some((mob, remaining)) = opponent {
        let Some(sample) = pace.as_deref().filter(|s| s.0 == mob) else {
            *pace = Some(Box::new((mob, Pace::new(now as i64, hp, remaining))));
            return None;
        };
        let start = sample.1;
        patient(state, slot)?.fight(start, now as i64, remaining, |h| reuse(state, slot, now, h))?
    } else {
        *pace = None;
        patient(state, slot)?
            .between(false, |h| reuse(state, slot, now, h))?
            .0
    };
    Some((id, spell))
}

/// A profitable short reuse keeps the bot on its feet. Recheck before
/// sitting, including ticks between support reviews. Incoming attacks still
/// supersede the wait. No MP is reserved until the actual cast.
pub(in crate::game_server::bots::hot_bot_combat) fn instead_of_rest(
    state: &WorldState,
    slot: usize,
    now: u64,
) -> bool {
    let b = &state.sim.living.bots[slot];
    b.profile.as_ref().is_some_and(|p| p.tactics.heals_solo)
        && alone(state, slot)
        && b.buffs.can_cast(now, true)
        && opponent(state, b.id).is_none()
        && !state.sim.living.interest.finishing(slot)
        && patient(state, slot)
            .is_some_and(|p| p.between(true, |h| reuse(state, slot, now, h)).is_some())
}

#[cfg(test)]
mod tests;
