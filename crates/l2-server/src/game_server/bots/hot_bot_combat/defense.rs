//! Open-world combat shares the existing PVE casting slot, ordered
//! companion anchor and geodata routes. Siege movement has its own owner.
use super::*;

pub(in crate::game_server::bots) struct Budget(BotPveBudget);

impl Default for Budget {
    fn default() -> Self {
        // A moving player can force frequent replans. Leave the normal
        // four hunting routes available even during a big skirmish.
        Self(BotPveBudget {
            paths_remaining: 1,
            scans_remaining: 3,
            deferred: false,
        })
    }
}

pub(in crate::game_server::bots) fn stop(
    state: &mut WorldState,
    id: i64,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&id) {
        if let Some(j) = p.journey.as_mut() {
            j.stop();
        }
        if let Some(s) = state.hot_world.get_entity(id as u32) {
            let (x, y, z) = support::point(&s);
            emit_stop_move_if_moving(state, id, x, y, z, 0, now, out);
        }
    }
}

/// Don't interrupt a paid action. The normal release path still owns it
/// while the decision to start a new hostile action belongs to PvP.
pub(in crate::game_server::bots) fn busy(state: &mut WorldState, slot: usize, now: u64) -> bool {
    let l = &mut state.sim.living;
    let b = &l.bots[slot];
    let p = l.bot_visibility.pve.entry(b.id).or_default();
    if p.casting() {
        return true;
    }
    if p.target_npc_id.is_some() {
        p.clear_target();
    }
    p.resting = false;
    now < p.next_action_ms || !b.buffs.available(super::super::recovery::ACTION_LOCK, now)
}

pub(in crate::game_server::bots) fn support_party(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    slot: usize,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    support::defend(world, store, state, slot, now, out)
        || support::stances::pvp(world, store, state, slot, now, out)
}

pub(in crate::game_server::bots) fn pursue(
    state: &mut WorldState,
    slot: usize,
    target: u32,
    now: u64,
    budget: &mut Budget,
    out: &mut Vec<OutboundCmd>,
) -> u64 {
    const WAIT: u64 = 350;
    let b = &state.sim.living.bots[slot];
    let id = b.id;
    let v = &state.sim.living.bot_visibility;
    let Some(to) = state.hot_world.get_entity(target) else {
        return WAIT;
    };
    let companion = b.activity == "party_companion";
    let permitted = !companion
        || party_human_anchor_pos(state, id).is_some_and(|(_, x, y, z, _)| {
            (f64::from(to.x) - x)
                .hypot(f64::from(to.y) - y)
                .hypot(f64::from(to.z) - z)
                <= COMPANION_TETHER_DIST
        });
    if !permitted || !may_move(state, slot, now) {
        stop(state, id, now, out);
        return WAIT;
    }
    let Some(actor) = v.view_pve_snapshot(id) else {
        return WAIT;
    };
    field::walk(
        state,
        id,
        &actor,
        support::point(&to),
        field::Intent::Defense,
        now,
        &mut budget.0,
        out,
    );
    PVE_MOVE_STEP_INTERVAL_MS
}

type Point = (i32, i32, i32);

impl Budget {
    /// A peaceful withdrawal uses the same batch of path jobs as hunting.
    pub(super) fn borrowing_paths<T>(
        hunt: &mut BotPveBudget,
        f: impl FnOnce(&mut Budget) -> T,
    ) -> T {
        let mut b = Budget::default();
        b.0.paths_remaining = hunt.paths_remaining;
        let r = f(&mut b);
        hunt.paths_remaining = b.0.paths_remaining;
        r
    }

    pub(in crate::game_server::bots) fn take_review(&mut self) -> bool {
        if self.0.scans_remaining == 0 {
            return false;
        }
        self.0.scans_remaining -= 1;
        true
    }
    pub(in crate::game_server::bots) fn path(
        &mut self,
        s: &mut WorldState,
        from: Point,
        to: Point,
    ) -> Option<Vec<Point>> {
        if self.0.paths_remaining == 0 {
            return None;
        }
        self.0.paths_remaining -= 1;
        s.geodata
            .find_path_with_options(from, to, PVE_FIND_PATH_MAX_NODES, 16., 96.)
    }
}

pub(in crate::game_server::bots) fn may_move(s: &WorldState, slot: usize, now: u64) -> bool {
    let b = &s.sim.living.bots[slot];
    let v = &s.sim.living.bot_visibility;
    b.buffs.can_move(now)
        && !v.party_raids.owns_motion(b.id)
        && (b.activity != "party_companion"
            || matches!(
                v.orders.motion(b.id, now as i64),
                super::super::companions::orders::Motion::Follow
            ))
}
pub(in crate::game_server::bots) fn anchor(s: &WorldState, id: i64) -> Option<Point> {
    party_human_anchor_pos(s, id)
        .map(|(_, x, y, z, _)| (x.round() as i32, y.round() as i32, z.round() as i32))
}

pub(in crate::game_server::bots) fn retreat_step(
    s: &mut WorldState,
    id: i64,
    waypoint: Point,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let v = &s.sim.living.bot_visibility;
    let Some(p) = v.pve.get(&id) else {
        return false;
    };
    if p.last_move_step_ms > 0
        && now.saturating_sub(p.last_move_step_ms) < PVE_MOVE_STEP_INTERVAL_MS
    {
        return true;
    }
    let Some(actor) = v.view_pve_snapshot(id) else {
        return false;
    };
    let Some(here) = s.hot_world.get_entity(id as u32) else {
        return false;
    };
    if !s.geodata.can_walk_straight(support::point(&here), waypoint) {
        return false;
    }
    motion::stride(s, id, waypoint, actor.run_speed, now, out);
    true
}
