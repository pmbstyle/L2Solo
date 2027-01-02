//! Straight-line steps use the same doors and walkability rules as travelling
//! bots. Cold regions and detours go to the bounded geodata worker. An answer
//! from a previous encounter or position cannot move an actor.
use super::*;
use l2_c4_protocol::game_responses::encode_move_to_location;

type Point = (i32, i32, i32);

#[derive(Default)]
pub(super) struct Chase {
    path: VecDeque<Point>,
    pending: Option<(u64, Point, u32)>,
    retry: i64,
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn accept_pursuit(
        &mut self,
        bot: i64,
        bout: u64,
        from: Point,
        epoch: u32,
        path: Option<Vec<Point>>,
    ) {
        let Some(route) = self.contests.routes.get_mut(&bot) else {
            return;
        };
        if route.pending != Some((bout, from, epoch)) {
            return;
        }
        route.pending = None;
        let Some(&slot) = self.by_id.get(&bot) else {
            return;
        };
        let actor = &self.bots[slot];
        if actor.activity != "pvp"
            || actor.geo_snap_epoch != epoch
            || from != (actor.loc_x, actor.loc_y, actor.loc_z)
            || actor
                .extra_stats
                .get("nativeEncounterId")
                .and_then(Value::as_u64)
                != Some(bout)
        {
            return;
        }
        match path {
            Some(way) => {
                route.path = way.into();
                self.work.feud_routes += 1
            }
            None => self.work.feud_unreachable += 1,
        }
    }

    fn detour(&mut self, source: usize, target: usize, bout: u64, at: i64) {
        let Some(tx) = self.geodata_tx.as_ref() else {
            return;
        };
        let a = &self.bots[source];
        let b = &self.bots[target];
        let route = self.contests.routes.entry(a.id).or_default();
        if route.pending.is_some() || route.retry > at {
            return;
        }
        let from = (a.loc_x, a.loc_y, a.loc_z);
        let request = GeodataRequest {
            target: GeodataTarget::Pursuit {
                bot: a.id,
                bout,
                from,
            },
            from,
            to: (b.loc_x, b.loc_y, b.loc_z),
            segmented: false,
            snap_epoch: a.geo_snap_epoch,
        };
        if tx.try_send(request).is_ok() {
            route.pending = Some((bout, from, a.geo_snap_epoch));
            route.retry = at + 3000;
            self.work.feud_paths += 1;
        }
    }

    pub(super) fn pursue(
        &mut self,
        w: &LoadedWorldData,
        source: usize,
        target: usize,
        bout: u64,
        at: i64,
    ) {
        let (a, b) = (&self.bots[source], &self.bots[target]);
        let from = (a.loc_x, a.loc_y, a.loc_z);
        let route = self.contests.routes.entry(a.id).or_default();
        while route.path.front().is_some_and(|&p| p == from) {
            route.path.pop_front();
        }
        let goal = route
            .path
            .front()
            .copied()
            .unwrap_or((b.loc_x, b.loc_y, b.loc_z));
        let dist = (goal.0 as f64 - a.loc_x as f64)
            .hypot(goal.1 as f64 - a.loc_y as f64)
            .hypot(goal.2 as f64 - a.loc_z as f64);
        let stop = if route.path.is_empty() { 20. } else { 0. };
        if dist <= stop {
            self.detour(source, target, bout, at);
            return;
        }
        let ratio =
            ((dist - stop).min(a.loaded_profile().run_speed * 0.5) / dist).clamp(0., 1.);
        let step = |x: i32, y: i32| (x as f64 + ratio * (y as f64 - x as f64)).round() as i32;
        let x = step(a.loc_x, goal.0);
        let y = step(a.loc_y, goal.1);
        let mut z = step(a.loc_z, goal.2);
        if let Some(geo) = &self.tick_geo_world {
            z = geo.floor_z(x, y, z).unwrap_or(z);
            if a.loc_z.abs_diff(z) > 128
                || check_bot_segment_with_world(
                    geo,
                    &self.available_geo_regions,
                    &self.tick_geo_loaded,
                    self.geodata_barriers.as_deref(),
                    from,
                    (x, y, z),
                ) != SegmentCheck::Clear
            {
                route.path.clear();
                self.work.feud_obstacles += 1;
                self.detour(source, target, bout, at);
                return;
            }
        }
        if w.zones.is_in_peace_zone(x.into(), y.into(), Some(z)) {
            route.path.clear();
            return;
        }
        if x == goal.0 && y == goal.1 {
            route.path.pop_front();
        }
        let a = &mut self.bots[source];
        self.work.feud_moves += 1;
        if self.bot_visibility.is_tracked(a.id) {
            self.contests.packets.push((
                a.id,
                encode_move_to_location(a.id as i32, x, y, z, from.0, from.1, from.2),
            ));
        }
        a.move_from = from;
        a.move_started_ms = at;
        a.move_ends_ms = at + 500;
        (a.loc_x, a.loc_y, a.loc_z) = (x, y, z);
        (a.target_x, a.target_y, a.target_z) = (x, y, z);
    }
}
