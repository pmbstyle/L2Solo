use super::*;

#[derive(Default)]
pub(super) struct Path {
    walk: motion::Walk,
    escape: Option<Point>,
    angle: usize,
    retry: u64,
}

fn to_js(p: Point) -> js::Point3D {
    js::Point3D {
        loc_x: p.0.into(),
        loc_y: p.1.into(),
        loc_z: p.2.into(),
    }
}

impl Path {
    fn away(&mut self, s: &mut WorldState, from: Point, threat: Point) -> Point {
        if let Some(goal) = self.escape
            && distance(goal, threat) >= js::RAID_RETREAT_SAFE_DISTANCE
        {
            return goal;
        }
        let plan = js::prepare_retreat(&js::RetreatPrepareIn {
            from: to_js(from),
            threat: to_js(threat),
            preferred_point: None,
            party_anchor: None,
            raw_distance: 2200.,
            raw_party_radius: 0.,
            raw_aggro_radius: 0.,
            max_aggro_radius: 0.,
        });
        let mut saved = None;
        for offset in 0..plan.candidates.len() {
            let i = (self.angle + offset) % plan.candidates.len();
            let c = plan.candidates[i];
            let (x, y) = (c.loc_x.round() as i32, c.loc_y.round() as i32);
            let z = s.geodata.floor_z(x, y, from.2).unwrap_or(from.2);
            let p = (x, y, z);
            if from.2.abs_diff(z) > 512 || distance(p, threat) <= distance(from, threat) {
                continue;
            }
            saved.get_or_insert((i, p));
            if s.geodata.can_walk_straight(from, p) {
                saved = Some((i, p));
                break;
            }
        }
        let (i, p) = saved.unwrap_or((0, from));
        self.angle = i;
        self.escape = Some(p);
        p
    }
}

/// Attack orders proceed through the normal weapon and spell code. All other
/// orders own movement for this tick, sharing the regular pathfinding budget.
pub(in crate::game_server::bots::hot_bot_combat) fn guide(
    s: &mut WorldState,
    id: i64,
    actor: &BotPveActorSnap,
    order: Order,
    now: u64,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(at) = point(s, id as u32) else {
        return;
    };
    if let Some(p) = s.sim.living.bot_visibility.pve.get_mut(&id)
        && p.target_npc_id.is_some()
    {
        p.clear_target();
    }
    if !order.goal.walking() {
        emit_stop_move_if_moving(s, id, at.0, at.1, at.2, 0, now, out);
        return;
    }
    let mut path = s
        .sim
        .living
        .bot_visibility
        .party_raids
        .walks
        .remove(&id)
        .unwrap_or_default();
    if now >= path.retry {
        let (dst, radius) = match order.goal {
            Goal::Escape(threat) => (path.away(s, at, threat), 80.),
            Goal::Approach(dst, reach) => {
                path.escape = None;
                (dst, reach)
            }
            _ => unreachable!(),
        };
        match path.walk.approach(
            s,
            id,
            actor,
            dst,
            motion::Goal::Interaction(radius),
            now,
            budget,
            out,
        ) {
            motion::Outcome::Blocked(_) => {
                path.walk = motion::Walk::default();
                path.escape = None;
                path.angle += 1;
                path.retry = now.saturating_add(600);
                emit_stop_move_if_moving(s, id, at.0, at.1, at.2, 0, now, out);
            }
            motion::Outcome::Arrived => {
                path.escape = None;
                path.retry = now.saturating_add(250);
            }
            motion::Outcome::Moving => {}
        }
    }
    s.sim
        .living
        .bot_visibility
        .party_raids
        .walks
        .insert(id, path);
}
