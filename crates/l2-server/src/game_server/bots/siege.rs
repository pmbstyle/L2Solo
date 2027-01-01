//! Castle decisions live next to the authoritative C4 world. No socket or
//! online player is needed for a bot clan to apply or fight.
use super::living_world::{BotState, LivingWorld, SimClan};
use crate::{
    data_loader::LoadedWorldData,
    game_server::{
        WorldState,
        siege::{self as castle, CastleState},
    },
    persistence::{WorldStore, bot_clans::Owner},
};
use l2_siege_core::{
    campaign::{Campaign, campaign, strength_requirements},
    readiness, rules,
};
use roster::Roster;
use std::sync::{Arc, Mutex};
mod assembly;
use std::collections::HashMap;
mod defense;
mod engine;
mod enlist;
pub(in crate::game_server) use engine::pay_upkeep;
mod fight;
mod goals;
pub(super) mod navigation;
mod opposition;
pub(in crate::game_server) mod player;
mod relief;
mod restart;
mod retreat;
mod rivals;
mod skirmish;
pub(in crate::game_server) use restart::mass_arrival;
mod roster;
mod screen;
mod skills;
mod supplies;
mod travel;
pub(super) use skills::act;
pub(in crate::game_server::bots) use supplies::Request;
type Point = (i32, i32, i32);

impl Director {
    fn army(&self, i: usize) -> Option<&assembly::Army> {
        if i < self.armies.len() {
            self.armies.get(i)
        } else {
            Some(&self.forces.get(i - self.armies.len())?.army)
        }
    }
    fn army_mut(&mut self, i: usize) -> Option<&mut assembly::Army> {
        if i < self.armies.len() {
            self.armies.get_mut(i)
        } else {
            Some(&mut self.forces.get_mut(i - self.armies.len())?.army)
        }
    }
    fn member(&self, id: i64) -> Option<&assembly::Member> {
        let &(a, m) = self.assigned.get(&id)?;
        self.army(a)?.members.get(m)
    }
    fn member_mut(&mut self, id: i64) -> Option<&mut assembly::Member> {
        let &(a, m) = self.assigned.get(&id)?;
        self.army_mut(a)?.members.get_mut(m)
    }
    pub fn target(&self, id: i64) -> Option<u32> {
        self.member(id)?.action.npc()
    }
}

/// Only the siege planner can authorize attacks on a particular guard,
/// tower or headquarters. Recheck faction at the moment a spell lands.
pub(super) fn target_allowed(s: &WorldState, b: &BotState, target: u32) -> bool {
    if b.activity != "siege" || b.dead || s.sim.living.siege.target(b.id) != Some(target) {
        return false;
    }
    let rt = &s.npc_world.siege_runtime;
    (rt.towers.contains_key(&target)
        || rt.guard_by_object_id.contains_key(&target)
        || rt.hq_by_object_id.contains_key(&target))
        && castle::targets::can_harm(s, b.id as u32, target)
}

const SEAL_MS: i64 = 180_000;

#[derive(Default)]
pub(super) struct Director {
    commands: player::Commands,
    forces: Vec<player::Force>,
    selection: enlist::Selection,
    field: opposition::Field,
    armies: Vec<assembly::Army>,
    assigned: HashMap<i64, (usize, usize)>,
    retry: HashMap<(u32, i64), i64>,
    thresholds: Option<[f64; 8]>,
}

fn thresholds<'a>(world: &LoadedWorldData, cache: &'a mut Option<[f64; 8]>) -> &'a [f64; 8] {
    cache.get_or_insert_with(|| {
        strength_requirements(|id| world.npc_templates.get(&id).map(|n| n.level))
    })
}

#[cfg(test)]
fn tick(world: &LoadedWorldData, store: &Arc<Mutex<WorldStore>>, state: &mut WorldState, now: i64) {
    tick_with_output(world, store, state, now, &mut Vec::new())
}

pub(in crate::game_server) fn tick_with_output(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now: i64,
    out: &mut Vec<crate::game_server::OutboundCmd>,
) {
    let enabled = state.sim.config.sieges.enabled
        && state.sim.config.sieges.bot_sieges
        && state.sim.living.initialized;
    if !enabled
        && state.sim.living.siege.armies.is_empty()
        && state.sim.living.siege.forces.is_empty()
    {
        return;
    }
    let mut director = std::mem::take(&mut state.sim.living.siege);
    if enabled {
        director
            .selection
            .tick(world, store, state, &mut director.thresholds, now);
    }
    director.reconcile(world, store, state, now, enabled);
    director.deploy_players(state, store, now, enabled, out);
    director.reindex();
    director.observe(world, state);
    for army in &mut director.armies {
        army.advance(world, state, now, &mut director.field);
    }
    for force in &mut director.forces {
        force.advance(world, state, now, &mut director.field);
    }
    player::advise(&mut director.forces, state, now, out);
    state.sim.living.siege = director;
}

#[cfg(test)]
mod tests;
