//! CombatHelpMemory records the result of an action. Starting a cast,
//! passive regeneration or a second offer on the same corpse earns nothing.
use super::*;
use crate::game_server::bots::living_world::Interaction;
use std::collections::HashMap;
const THREAT_MS: i64 = 15000;

#[derive(Default)]
pub(in crate::game_server::bots) struct Combat {
    victims: HashMap<u32, (i64, i64)>,
    hit_at: HashMap<i64, i64>,
    prune_at: i64,
}

impl Combat {
    fn damaged(&mut self, threat: u32, victim: i64, now: i64) {
        if now >= self.prune_at {
            self.victims
                .retain(|_, (_, at)| now.saturating_sub(*at) < THREAT_MS);
            self.hit_at
                .retain(|_, at| now.saturating_sub(*at) < THREAT_MS);
            self.prune_at = now.saturating_add(5000);
        }
        self.victims.insert(threat, (victim, now));
        self.hit_at.insert(victim, now);
    }
    fn recent(&self, threat: u32, now: i64) -> Option<i64> {
        let &(victim, at) = self.victims.get(&threat)?;
        (0..THREAT_MS)
            .contains(&now.saturating_sub(at))
            .then_some(victim)
    }
    pub(in crate::game_server::bots) fn injured(&self, id: i64, now: i64) -> bool {
        self.hit_at
            .get(&id)
            .is_some_and(|&at| (0..THREAT_MS).contains(&now.saturating_sub(at)))
    }
    pub(in crate::game_server::bots) fn forget(&mut self, id: i64) {
        self.hit_at.remove(&id);
        self.victims.remove(&(id as u32));
    }
}

pub(in crate::game_server) fn damaged(
    state: &mut WorldState,
    attacker: u32,
    victim: i64,
    now: i64,
) {
    if attacker == 0 || i64::from(attacker) == victim {
        return;
    }
    let book = &mut state.sim.living.bot_visibility.help;
    book.damaged(attacker, victim, now);
    if let Some(owner) = state
        .npc_world
        .summons
        .get(&attacker)
        .map(|s| s.owner_char_id)
        && owner != victim
        && owner > 0
    {
        book.damaged(owner as u32, victim, now);
    }
}

pub(in crate::game_server::bots) fn in_combat(state: &WorldState, id: i64, now: i64) -> bool {
    let vis = &state.sim.living.bot_visibility;
    vis.help.injured(id, now)
        || vis.is_retaliating(id)
        || vis
            .pve
            .get(&id)
            .and_then(|p| p.target_npc_id)
            .is_some_and(|npc| {
                state
                    .npc_world
                    .npcs
                    .get(&npc)
                    .is_some_and(|n| !n.dead && n.combat.is_some())
            })
}

pub(in crate::game_server::bots) fn meaningful(before: f64, after: f64, max: f64) -> bool {
    max > 0. && before > 0. && before < max * 0.4 && after - before >= max * 0.05
}

pub(in crate::game_server) fn healed(
    state: &mut WorldState,
    helper: u32,
    target: u32,
    before: f64,
) {
    let Some(s) = state.hot_world.get_entity(target) else {
        return;
    };
    let now = state.epoch_now_ms();
    if meaningful(before, s.hp.into(), s.max_hp.into()) && in_combat(state, target.into(), now) {
        record(state, helper, target, Interaction::Healed, now);
    }
}

fn close_victim(
    state: &WorldState,
    threat: u32,
    anchor: u32,
    helper: u32,
    now: i64,
) -> Option<usize> {
    let l = &state.sim.living;
    let victim = l.bot_visibility.help.recent(threat, now)?;
    if victim == i64::from(helper)
        || !l.bot_visibility.is_tracked(victim)
        || !l.bot_visibility.help.injured(victim, now)
        || state.char_to_conn.contains_key(&victim)
    {
        return None;
    }
    let &i = l.by_id.get(&victim)?;
    if l.bots[i].dead || l.bots[i].hp <= 0. {
        return None;
    }
    let a = state.hot_world.get_entity(anchor)?;
    let b = state.hot_world.get_entity(victim as u32)?;
    ((a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z) <= 1800.).then_some(i)
}

pub(in crate::game_server) fn defeated(state: &mut WorldState, helper: u32, threat: u32) {
    let now = state.epoch_now_ms();
    let Some(i) = close_victim(state, threat, helper, helper, now) else {
        return;
    };
    let player = state.char_to_conn.contains_key(&i64::from(helper));
    let l = &mut state.sim.living;
    if !player && !l.by_id.contains_key(&helper.into()) {
        return;
    }
    let b = &mut l.bots[i];
    if b.hp < b.max_hp * 0.4 && b.remember(helper.into(), Interaction::HelpedInCombat, player, now)
    {
        l.work.combat_saves += 1;
    }
}

pub(in crate::game_server::bots) fn record(
    state: &mut WorldState,
    helper: u32,
    target: u32,
    kind: Interaction,
    now: i64,
) {
    if helper == target || helper == 0 {
        return;
    }
    let giver = i64::from(helper);
    let player = state.char_to_conn.contains_key(&giver);
    if !player && !state.sim.living.by_id.contains_key(&giver) {
        return;
    }
    let opponent = close_victim(state, target, target, helper, now);
    let l = &mut state.sim.living;
    if let Some(&slot) = l.by_id.get(&target.into())
        && !state.char_to_conn.contains_key(&target.into())
        && !l.bots[slot].dead
        && l.bots[slot].hp > 0.
        && l.bots[slot].remember(giver, kind, player, now)
    {
        l.work.aid_memories += 1;
    }
    if let Some(slot) = opponent
        && l.bots[slot].remember(giver, Interaction::AidedOpponent, player, now)
    {
        l.work.opponent_aid += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn threshold_and_last_actual_victim_expire_on_the_js_boundary() {
        assert!(meaningful(39., 44., 100.));
        assert!(!meaningful(40., 55., 100.));
        assert!(!meaningful(0., 15., 100.));
        assert!(!meaningful(21., 25.9, 100.));
        let mut book = Combat::default();
        book.damaged(3, 4, 100);
        book.damaged(3, 5, 200);
        assert_eq!(book.recent(3, 199), None);
        assert_eq!(book.recent(3, 15199), Some(5));
        assert_eq!(book.recent(3, 15200), None);
        book.damaged(9, 5, 16000);
        assert_eq!(book.victims.len(), 1);
        book.forget(5);
        assert!(!book.injured(5, 16001));
    }
}
