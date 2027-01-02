//! Siege guards live in the normal NPC combat loop. Only their initial
//! scan and hostility rules differ from ordinary monsters.
use super::*;
use l2_hot_combat_core::effective_range;
use l2_hot_world_core::{EntitySnapshot as Snap, FLAG_SILENT_MOVING};

const LEASH: f64 = 1800.0;

/// CastleSiege.guardTower uses the three-dimensional distance from the
/// spawn post. Bind once, including towers already destroyed on a reload.
pub(super) fn nearest_life_tower(s: &WorldState, cid: u32, x: f64, y: f64, z: f64) -> Option<u32> {
    let mut best = None;
    let mut range = f64::INFINITY;
    for t in castle_towers_def(cid)
        .iter()
        .filter(|t| t.npc_id == LIFE_CONTROL_TOWER_NPC_ID)
    {
        let p = &t.position;
        let d = (p.loc_x - x).powi(2) + (p.loc_y - y).powi(2) + (p.loc_z - z).powi(2);
        if d < range {
            range = d;
            best = Some(t.id);
        }
    }
    let key = best?;
    s.npc_world
        .siege_runtime
        .towers
        .values()
        .find(|t| t.castle_id == cid && t.tower_id == key && t.is_life_tower)
        .map(|t| t.object_id)
}

fn outside(g: &SiegeGuardEntry, p: Snap) -> bool {
    (g.x - f64::from(p.x)).powi(2) + (g.y - f64::from(p.y)).powi(2) + (g.z - f64::from(p.z)).powi(2)
        > LEASH * LEASH
}

fn attacker(s: &WorldState, target: Snap) -> Option<u32> {
    if target.flags & FLAG_ALIVE == 0 {
        return None;
    }
    let id = target.entity_id;
    let rt = &s.npc_world.siege_runtime;
    if let Some(&(cid, clan)) = rt.hq_by_object_id.get(&id) {
        let c = s.sim.sieges.iter().find(|c| c.id == cid && c.active)?;
        return (siege_side(c, rt, clan) == Some(SiegeFaction::Attacker)
            && has_alive_hq_for_clan(s, cid, clan))
        .then_some(cid);
    }
    let id = i64::from(id);
    let clan = if let Some(conn) = s.char_to_conn.get(&id) {
        let session = s.sessions.get(conn)?;
        if session.phase != ConnPhase::InWorld || super::super::toggle_skills::is_fake_dead(session)
        {
            return None;
        }
        session.actor.as_ref()?.clan_id
    } else {
        super::super::bots::bot_clan_id(&s.sim.living, id)?
    };
    let (cid, SiegeFaction::Attacker) =
        active_siege_participant(s, clan, target.x.into(), target.y.into(), target.z.into())?
    else {
        return None;
    };
    Some(cid)
}

/// Validate fresh for retaliation, hate selection and impact. Flags die,
/// castles change hands, servitors follow their owner's faction.
pub(in crate::game_server) fn may_hit(s: &WorldState, guard: u32, target: u32) -> bool {
    let rt = &s.npc_world.siege_runtime;
    let Some(g) = rt
        .guard_by_object_id
        .get(&guard)
        .and_then(|&i| rt.guards.get(i))
    else {
        return false;
    };
    if g.dead || g.object_id != Some(guard) {
        return false;
    }
    let Some(t) = s.hot_world.get_entity(target) else {
        return false;
    };
    if t.flags & FLAG_ALIVE == 0 {
        return false;
    }
    let actor = if let Some(pet) = s.npc_world.summons.get(&target) {
        let Some(owner) = s.hot_world.get_entity(pet.owner_char_id as u32) else {
            return false;
        };
        owner
    } else {
        t
    };
    !outside(g, actor) && attacker(s, actor) == Some(g.castle_id)
}

pub(in crate::game_server) fn can_see(s: &mut WorldState, a: Snap, b: Snap) -> bool {
    let p = |e: Snap| (e.x.round() as i32, e.y.round() as i32, e.z.round() as i32);
    s.geodata.has_line_of_sight(p(a), p(b))
}

/// Once per aggro sweep. Filter the visible population by battlefield
/// and faction once, then test only local attackers against each guard.
/// No traversal of the cold population or geodata reads on an empty front.
pub(in crate::game_server) fn acquire(s: &mut WorldState, now: u64, out: &mut Vec<OutboundCmd>) {
    let rt = &s.npc_world.siege_runtime;
    if rt.guard_by_object_id.is_empty() {
        return;
    }
    let candidates = s.char_to_conn.keys().copied();
    #[cfg(feature = "bots")]
    let candidates = candidates.chain(s.sim.living.bot_visibility.active_ids());
    let mut actors: HashMap<u32, Vec<(Snap, f64)>> = HashMap::new();
    for id in candidates
        .map(|id| id as u32)
        .chain(rt.hq_by_object_id.keys().copied())
    {
        let Some(t) = s.hot_world.get_entity(id) else {
            continue;
        };
        let Some(cid) = attacker(s, t) else { continue };
        let radius = s
            .char_to_conn
            .get(&i64::from(id))
            .and_then(|c| s.sessions.get(c))
            .and_then(|a| a.actor.as_ref())
            .map(|a| a.radius)
            .or_else(|| s.npc_world.npcs.get(&id).map(|n| n.template.radius))
            .unwrap_or(9.);
        actors.entry(cid).or_default().push((t, radius));
    }
    if actors.is_empty() {
        return;
    }
    let mut nearest = Vec::new();
    for index in 0..rt.guards.len() {
        let g = &s.npc_world.siege_runtime.guards[index];
        let Some(group) = actors.get(&g.castle_id) else {
            continue;
        };
        let Some(id) = g.object_id else { continue };
        if g.dead
            || s.hot_world
                .aggro_eligible_at_ms(id)
                .is_none_or(|due| due > now)
        {
            continue;
        }
        let Some(n) = s
            .npc_world
            .npcs
            .get(&id)
            .filter(|n| !n.dead && n.combat.is_none())
        else {
            continue;
        };
        let Some(guard) = s.hot_world.get_entity(id) else {
            continue;
        };
        nearest.clear();
        for &(t, radius) in group {
            let horizontal = (f64::from(t.x) - f64::from(guard.x)).powi(2)
                + (f64::from(t.y) - f64::from(guard.y)).powi(2);
            let d = horizontal + (f64::from(t.z) - f64::from(guard.z)).powi(2);
            let reach =
                effective_range(n.template.radius, radius, f64::from(n.template.atk_radius));
            if d > reach * reach
                || (t.flags & FLAG_SILENT_MOVING != 0 && horizontal > 250. * 250.)
                || outside(g, t)
            {
                continue;
            }
            nearest.push((d, t));
        }
        nearest.sort_unstable_by(|(da, a), (db, b)| {
            da.total_cmp(db).then(a.entity_id.cmp(&b.entity_id))
        });
        for &(_, t) in &nearest {
            if can_see(s, guard, t) {
                super::super::combat::enter_guard_combat(s, id, t.entity_id, now, out);
                break;
            }
        }
    }
}
