use super::*;
use crate::game_server::bots::hot_bot_combat::{is_huntable_mob, mob_has_human_player_engagement};
use l2_bot_ai_planning_core::clan_quest_buffs::{AmbitionActionPlan, ambition_eval_recovery};
use l2_hot_world_core::FLAG_ALIVE;

mod pull;

pub(super) type Point = (i32, i32, i32);
const REACH: f64 = 150.;
const PULL: f64 = 1200.;

pub(super) fn position(state: &WorldState, id: u32) -> Option<Point> {
    let snap = state.hot_world.get_entity(id)?;
    Some((
        snap.x.round() as i32,
        snap.y.round() as i32,
        snap.z.round() as i32,
    ))
}

fn distance(b: &BotState, (x, y, z): Point) -> f64 {
    f64::from(b.loc_x.abs_diff(x))
        .hypot(f64::from(b.loc_y.abs_diff(y)))
        .hypot(f64::from(b.loc_z.abs_diff(z)))
}

#[derive(Clone, Copy)]
struct Goal {
    id: u32,
    point: Point,
    distance: f64,
    fight: bool,
    coffer: bool,
}

fn goal(state: &WorldState, b: &BotState, id: u32, fight: bool, now: i64) -> Option<Goal> {
    let npc = state.npc_world.npcs.get(&id)?;
    if npc.dead
        || (fight
            && state
                .sim
                .living
                .bot_visibility
                .pve
                .get(&b.id)
                .is_some_and(|p| p.is_blacklisted(id, now as u64)))
    {
        return None;
    }
    let snap = state.hot_world.get_entity(id)?;
    if snap.flags & FLAG_ALIVE == 0 || snap.hp <= 0. {
        return None;
    }
    let point = (
        snap.x.round() as i32,
        snap.y.round() as i32,
        snap.z.round() as i32,
    );
    let distance = distance(b, point);
    if fight
        && (state
            .sim
            .living
            .bot_visibility
            .npc_claims
            .get(&id)
            .is_some_and(|&owner| owner != b.id)
            || mob_has_human_player_engagement(state, id, b.id as u32))
    {
        return None;
    }
    Some(Goal {
        id,
        point,
        distance,
        fight,
        coffer: false,
    })
}

fn choose(
    state: &WorldState,
    b: &BotState,
    q: &Journal,
    plan: &AmbitionActionPlan,
    now: i64,
) -> Option<Goal> {
    let owned = match plan.encounter_kind.as_deref() {
        Some("fritz") => Some(Spawn::Fritz),
        Some("lutz") => Some(Spawn::Lutz),
        Some("coffer") => Some(Spawn::Coffer),
        Some("keymaster") => Some(Spawn::Keymaster),
        _ => None,
    };
    for &(id, kind) in &q.owned {
        if (kind == Spawn::Guard || Some(kind) == owned)
            && state.npc_world.is_quest_spawn_owned_by(id, b.id, QID)
            && let Some(mut g) = goal(state, b, id, kind != Spawn::Coffer, now)
        {
            g.coffer = kind == Spawn::Coffer;
            return Some(g);
        }
    }
    if let Some(t) = plan.npc_id {
        return state
            .npc_world
            .clan_quest_sources
            .get(&t)?
            .iter()
            .filter_map(|&id| goal(state, b, id, false, now))
            .min_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)));
    }
    pull::choose(state, b, q, &plan.mob_ids, now)
}

fn manager(
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    i: usize,
    ci: usize,
    now: i64,
) -> bool {
    let l = &mut state.sim.living;
    let Ok(mut db) = store.try_lock() else {
        return true;
    };
    if !l.inventory_ready() || !l.owns_balances(&l.bots[i]) {
        return true;
    }
    let id = l.clans[ci].id;
    l.bots[i].ambition.as_mut().expect("ambition quest is active").at_manager = true;
    let result = l.promote_clan(&mut db, ci, now);
    l.bots[i].ambition.as_mut().expect("ambition quest is active").at_manager = false;
    match result {
        Ok(true) => false,
        Ok(false) => true,
        Err(err) => {
            l.finance_failure(id, &err);
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step(
    world: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    i: usize,
    ci: usize,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let l = &state.sim.living;
    let b = &l.bots[i];
    let id = b.id;
    let q = b.ambition.as_ref().expect("ambition quest is active");
    let Some(plan) = q.plan(b) else { return false };
    let pve = l.bot_visibility.pve.get(&id);
    // Never leave the fight while a prepaid cast is in flight.
    if pve.is_some_and(|p| p.casting()) {
        return true;
    }
    let threat = pve
        .and_then(|p| p.last_attacker)
        .filter(|&target| {
            state
                .npc_world
                .npcs
                .get(&target)
                .is_some_and(|n| n.combat.is_some_and(|c| c.target_id == id as u32))
                && is_huntable_mob(world, state, id as u32, target, now as u64)
        })
        .and_then(|target| goal(state, b, target, true, now))
        .filter(|g| g.distance <= PULL);
    let Some(g) = threat.or_else(|| choose(state, b, q, &plan, now)) else {
        let q = state.sim.living.bots[i].ambition.as_mut().expect("ambition quest is active");
        q.target = None;
        q.next = now.saturating_add(3_000);
        return true;
    };
    let npc = state.npc_world.npcs[&g.id].template.self_id;
    let b = &mut state.sim.living.bots[i];
    let q = b.ambition.as_mut().expect("ambition quest is active");
    let mana = g.fight && b.profile.as_ref().is_some_and(|p| p.tactics.rest_mana);
    q.recovering = ambition_eval_recovery(
        threat.is_some(),
        b.hp / b.max_hp.max(1.),
        b.mp / b.max_mp.max(1.),
        mana,
        q.recovering,
    );
    q.target = None;
    if q.recovering {
        return true;
    }
    if g.distance > if g.fight { PULL } else { REACH } {
        let to = if g.fight {
            pull::approach(&mut state.geodata, b, g.point)
        } else {
            g.point
        };
        economy::march(b, to, now);
        return true;
    }
    if g.fight {
        q.target = Some(g.id);
        return true;
    }
    let Some(event) = plan.event.as_deref() else {
        return true;
    };
    if event == "raise" {
        if npc != AMBITION_MANAGER_NPC {
            return false;
        }
        return manager(store, state, i, ci, now);
    }
    let general = &state.sim.config.general;
    let (_, sp_rate) = quest_rates(
        &general.progression_preset,
        general.quest_reward_rate,
        general.quest_exp_rate,
        general.quest_sp_rate,
    );
    let mut q = b.ambition.take().expect("ambition quest is active");
    let accepted = q.talk(b, npc, event, g.coffer, sp_rate, now);
    let ambush = match event {
        "fritz" => q.fritz.map(|n| (Spawn::Fritz, n)),
        "lutz" => q.lutz.map(|n| (Spawn::Lutz, n)),
        _ => None,
    };
    q.next = now.saturating_add(1000);
    b.ambition = Some(q);
    if accepted {
        let l = &mut state.sim.living;
        l.work.ambition_steps += 1;
        l.work.ambition_seals += u64::from(matches!(event, "finish" | "restore_seal"));
        if g.coffer {
            npc_world::despawn_quest_npc(state, g.id, out)
        }
    }
    if let Some((kind, kills)) = ambush {
        // Revisit after a timeout or reboot respawns only missing ambushers.
        battle::spawn(
            world,
            state,
            i,
            kind,
            g.point,
            2u32.saturating_sub(kills),
            out,
        );
    }
    accepted || ambush.is_some()
}
