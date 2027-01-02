//! Visible Drain Soul. Pay at cast start; commit the mark only after
//! another range and line-of-sight check against this particular spawn.
use super::*;
use crate::game_server::bots::{
    living_world::economy::soul::absorption::{self, Attempt, Mark},
    loot::Bag,
};
use crate::persistence::bot_storage::soul::{Action, broken};
use l2_hot_world_core::EntitySnapshot;
use l2_items_core::soul_crystals::ABSORB;

#[derive(Clone)]
pub(super) struct Drain {
    target: u32,
    mark: Mark,
    released: bool,
}
impl Drain {
    pub(super) fn casting(&self) -> bool {
        !self.released
    }
}

pub(super) fn select(
    w: &LoadedWorldData,
    state: &WorldState,
    i: usize,
    target: u32,
    mob: &EntitySnapshot,
    mp: f64,
    now: u64,
) -> Option<Attempt> {
    if mob.hp <= 0. || mob.hp > mob.max_hp * 0.5 {
        return None;
    }
    let b = &state.sim.living.bots[i];
    let npc = state.npc_world.npcs.get(&target)?.template.self_id;
    if !w.souls.sources.contains_key(&npc)
        || !b.buffs.can_cast(now, true)
        || !b.buffs.available(ABSORB, now)
        || state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&b.id)?
            .drain
            .is_some()
    {
        return None;
    }
    absorption::plan(
        w,
        b,
        &Bag::default(),
        npc,
        mob.hp.into(),
        mob.max_hp.into(),
        mp,
        now as i64,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn begin(
    w: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    i: usize,
    target: u32,
    cast: Attempt,
    from: &EntitySnapshot,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let id = state.sim.living.bots[i].id;
    if !support::set_vitals(
        w,
        store,
        state,
        id,
        from.hp.into(),
        f64::from(from.mp) - cast.mp,
        out,
    ) {
        return;
    }
    let l = &mut state.sim.living;
    l.bots[i].buffs.reserve(ABSORB, now, cast.reuse as u64);
    let pve = l.bot_visibility.pve.entry(id).or_default();
    pve.next_action_ms = cast.mark.complete as u64;
    pve.drain = Some(Box::new(Drain {
        target,
        mark: cast.mark,
        released: false,
    }));
    l.work.soul_casts += 1;
    super::competition::accepted(Some(w),state,id as u32,target);
    let (x, y, z) = support::point(from);
    let packet = encode_skill_started(
        id as i32,
        target as i32,
        ABSORB as i32,
        1,
        cast.delay as i32,
        cast.reuse as i32,
        x,
        y,
        z,
    );
    broadcast_bot_packet_in_state(state, id, &packet, out);
}

pub(super) fn pending(
    w: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    from: &EntitySnapshot,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(p) = state.sim.living.bot_visibility.pve.get(&id) else {
        return false;
    };
    let Some(c) = p.drain.as_ref().filter(|c| !c.released) else {
        return false;
    };
    if now < c.mark.complete as u64 {
        return true;
    }
    let target = c.target;
    let valid = p.target_npc_id == Some(target)
        && is_huntable_mob(w, state, id as u32, target, now)
        && state
            .npc_world
            .npcs
            .get(&target)
            .is_some_and(|v| v.template.self_id == c.mark.npc)
        && state.hot_world.get_entity(target).is_some_and(|m| {
            m.hp > 0.
                && m.hp <= m.max_hp * 0.5
                && w.skill_def(ABSORB).is_some_and(|d| {
                    distance_2d(from.x.into(), from.y.into(), m.x.into(), m.y.into())
                        <= f64::from(d.distance) + 1.
                })
                && state
                    .geodata
                    .has_line_of_sight(support::point(from), support::point(&m))
        });
    let p = state.sim.living.bot_visibility.pve.get_mut(&id).expect("visible bot has PvE state");
    if !valid {
        p.drain = None;
        return true;
    }
    p.drain.as_mut().expect("drain is ready to release").released = true;
    crate::game_server::combat::grand::skill_seen(w, state, id as u32, ABSORB, 1);
    let packet = encode_magic_skill_launched(id as i32, ABSORB as i32, 1, &[target as i32]);
    broadcast_bot_packet_in_state(state, id, &packet, out);
    state.sim.living.work.hot_spells += 1;
    true
}

pub(super) fn killed(
    w: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    target: u32,
    npc: u32,
    now: u64,
) {
    let l = &mut state.sim.living;
    let Some(pve) = l.bot_visibility.pve.get_mut(&id) else {
        return;
    };
    if !pve.drain.as_ref().is_some_and(|d| d.target == target) {
        return;
    }
    let Some(cast) = pve.drain.take().filter(|d| d.released) else {
        return;
    };
    let Some(&i) = l.by_id.get(&id) else {
        return;
    };
    let b = &mut l.bots[i];
    if b.hp <= 0. || b.dead {
        return;
    }
    let Some(result) = cast
        .mark
        .outcome(w, b, &Bag::default(), npc, now as i64, || {
            state.npc_world.rng.next_f64()
        })
    else {
        return;
    };
    l.work.soul_rolls += 1;
    if let Some(change @ Action::Change { to, .. }) = result {
        if broken(to) {
            l.work.soul_breaks += 1;
        } else {
            l.work.soul_growth += 1;
        }
        b.apply_soul(change);
        l.link_snapshot(id);
    }
}

pub(in crate::game_server) mod raid;
#[cfg(test)]
mod tests;
