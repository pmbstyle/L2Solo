//! Share movement publication between monster approach, pickup and regrouping.
use super::*;
pub(super) type Point = (i32, i32, i32);

pub(super) fn stride(
    state: &mut WorldState,
    id: i64,
    waypoint: Point,
    speed: i32,
    now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(&idx) = state.sim.living.by_id.get(&id) else {
        return;
    };
    let entity = id as u32;
    let Some(s) = state.hot_world.get_entity(entity) else {
        return;
    };
    let (bx, by, bz) = (s.x as f64, s.y as f64, s.z as f64);
    let bot = &state.sim.living.bots[idx];
    let current = (bot.loc_x, bot.loc_y, bot.loc_z);
    // A vertical-only waypoint cannot advance a walking actor. Re-arming
    // this leg makes visibility send StopMove on every subsequent pass.
    if (current.0, current.1) == (waypoint.0, waypoint.1) {
        emit_stop_move_if_moving(state, id, current.0, current.1, current.2, 0, now, outbound);
        return;
    }
    let wp_dist = distance_2d(bx, by, waypoint.0 as f64, waypoint.1 as f64);
    let Some(pve) = state.sim.living.bot_visibility.pve.get(&id) else {
        return;
    };
    let pve_last_move_step_ms = pve.last_move_step_ms;
    let pve_last_move_target = pve.last_move_target;
    let epoch_now = now;
    let bot_id = id;
    let dt_sec = if pve_last_move_step_ms > 0 {
        ((epoch_now.saturating_sub(pve_last_move_step_ms)) as f64 / 1_000.0)
            .clamp(0.01, PVE_MAX_STEP_DT_SEC)
    } else {
        PVE_DEFAULT_STEP_DT_SEC
    };
    let speed = f64::from(speed.max(90));
    let step = (speed * dt_sec).min(wp_dist);
    let nx = if wp_dist > 0.0 {
        (bx + (f64::from(waypoint.0) - bx) / wp_dist * step).round() as i32
    } else {
        current.0
    };
    let ny = if wp_dist > 0.0 {
        (by + (f64::from(waypoint.1) - by) / wp_dist * step).round() as i32
    } else {
        current.1
    };
    let nz = state
        .geodata
        .floor_z(nx, ny, current.2)
        .unwrap_or(waypoint.2);
    let prev_move = pve_last_move_target;
    let head = compute_l2_heading(f64::from(waypoint.0) - bx, f64::from(waypoint.1) - by, 0);

    if let Some(bot) = state.sim.living.bots.get_mut(idx) {
        bot.loc_x = nx;
        bot.loc_y = ny;
        bot.loc_z = nz;
        bot.target_x = waypoint.0;
        bot.target_y = waypoint.1;
        bot.target_z = waypoint.2;
        bot.move_from = (nx, ny, nz);
        bot.move_started_ms = epoch_now as i64;
        bot.move_ends_ms = epoch_now as i64;
    }
    // Returns false only if entity despawned concurrently; bot state remains authoritative.
    let _ = state
        .hot_world
        .set_position(entity, nx as f32, ny as f32, nz as f32);
    state.aoi_grid.upsert(entity, f64::from(nx), f64::from(ny));
    if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
        pve.last_move_step_ms = epoch_now;
        pve.last_move_target = Some(waypoint);
    }
    if prev_move != Some(waypoint) {
        let move_pkt = encode_move_to_location(
            bot_id as i32,
            waypoint.0,
            waypoint.1,
            waypoint.2,
            f64_to_i32(bx),
            f64_to_i32(by),
            f64_to_i32(bz),
        );
        broadcast_bot_packet_in_state(state, bot_id, &move_pkt, outbound);
    }
    state.sim.living.bot_visibility.set_tracked_pos_and_target(
        bot_id,
        (nx, ny, nz),
        Some(waypoint),
        head,
    );
}

#[derive(Default, Clone)]
pub(super) struct Walk {
    path: std::collections::VecDeque<Point>,
    target: Option<Point>,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Obstacle {
    Despawn,
    NoPath,
    EmptyPath,
    Corner(Point),
}

impl Obstacle {
    /// Optional, bounded diagnostics. No formatting or geometry queries on
    /// a normal server, and no logging for ongoing or deferred walks.
    pub(super) fn trace(
        self,
        state: &mut WorldState,
        id: i64,
        now: u64,
        goal: Point,
        kind: &str,
        count: u64,
    ) {
        if count >= 24
            || std::env::var_os("L2NODE_BOT_ROUTE_TRACE").as_deref() != Some("1".as_ref())
        {
            return;
        }
        let from = state
            .hot_world
            .get_entity(id as u32)
            .map(|e| support::point(&e));
        let to = match self {
            Self::Corner(next) => next,
            _ => goal,
        };
        let edge = from.map(|p| state.geodata.walk_straight_end(p, to).1);
        eprintln!(
            "[bot-route] tick={now} id={id} kind={kind} from={from:?} goal={goal:?} obstacle={self:?} edge={edge:?}"
        );
    }
}

/// A member needs to rejoin the group, not occupy the leader's exact
/// cell. Ground items and interaction points still require a precise route
/// with line of sight before the caller can apply their effect.
pub(super) enum Goal {
    Formation,
    Interaction(f64),
}

pub(super) enum Outcome {
    Arrived,
    Moving,
    Blocked(Obstacle),
}
impl Walk {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn approach(
        &mut self,
        state: &mut WorldState,
        id: i64,
        actor: &BotPveActorSnap,
        goal: Point,
        arrival: Goal,
        now: u64,
        budget: &mut BotPveBudget,
        out: &mut Vec<OutboundCmd>,
    ) -> Outcome {
        use Outcome::*;
        let Some(entity) = state.hot_world.get_entity(id as u32) else {
            return Blocked(Obstacle::Despawn);
        };
        let here = support::point(&entity);
        let (reach, path_radius) = match arrival {
            Goal::Formation => (420., 420.),
            Goal::Interaction(r) => (r, r.min(32.)),
        };
        if (here.0 as f64 - goal.0 as f64).hypot(here.1 as f64 - goal.1 as f64) <= reach
            && here.2.abs_diff(goal.2) <= 96
            && state.geodata.has_line_of_sight(here, goal)
        {
            emit_stop_move_if_moving(state, id, here.0, here.1, here.2, 0, now, out);
            self.path.clear();
            self.target = None;
            return Arrived;
        }
        let Some(pve) = state.sim.living.bot_visibility.pve.get(&id) else {
            return Blocked(Obstacle::Despawn);
        };
        if pve.last_move_step_ms > 0
            && now.saturating_sub(pve.last_move_step_ms) < PVE_MOVE_STEP_INTERVAL_MS
        {
            return Moving;
        }
        if self.target != Some(goal) {
            self.path.clear();
            self.target = Some(goal);
        }
        while self
            .path
            .front()
            .is_some_and(|p| p.0.abs_diff(here.0) <= 3 && p.1.abs_diff(here.1) <= 3)
        {
            self.path.pop_front();
        }
        let waypoint = if state.geodata.can_walk_straight(here, goal) {
            self.path.clear();
            goal
        } else {
            if self.path.is_empty() {
                if budget.paths_remaining == 0 {
                    budget.deferred = true;
                    return Moving;
                }
                budget.paths_remaining -= 1;
                let path = state.geodata.find_path_with_options(
                    here,
                    goal,
                    PVE_FIND_PATH_MAX_NODES,
                    path_radius,
                    96.,
                );
                let Some(points) = path else {
                    return Blocked(Obstacle::NoPath);
                };
                self.path = points.into();
                while self
                    .path
                    .front()
                    .is_some_and(|p| p.0.abs_diff(here.0) <= 3 && p.1.abs_diff(here.1) <= 3)
                {
                    self.path.pop_front();
                }
            }
            let Some(&next) = self.path.front() else {
                return Blocked(Obstacle::EmptyPath);
            };
            if !state.geodata.can_walk_straight(here, next) {
                return Blocked(Obstacle::Corner(next));
            }
            next
        };
        // Arrival already checked height and line of sight. At identical
        // XY there is no remaining horizontal step to resolve either one.
        if (here.0, here.1) == (waypoint.0, waypoint.1) {
            emit_stop_move_if_moving(state, id, here.0, here.1, here.2, 0, now, out);
            return Blocked(Obstacle::NoPath);
        }
        stride(state, id, waypoint, actor.run_speed, now, out);
        Moving
    }
}
