//! Personal approach points for a single autonomous party pull. These are
//! optional direct walks. Only the ordinary pursuit may spend an A* request.
use super::super::living_world::hash64;
use super::{WorldState, field::Orders, motion::Point};

fn axis(from: Point, to: Point) -> (f64, f64) {
    let dx = f64::from(to.0 - from.0);
    let dy = f64::from(to.1 - from.1);
    let len = dx.hypot(dy);
    if len < 1. {
        (1., 0.)
    } else {
        (dx / len, dy / len)
    }
}

fn offset(p: Point, (x, y): (f64, f64), forward: f64, side: f64) -> Point {
    (
        p.0 + (forward * x - side * y).round() as i32,
        p.1 + (forward * y + side * x).round() as i32,
        p.2,
    )
}

fn distance(a: Point, b: Point) -> f64 {
    f64::from(a.0 - b.0).hypot(f64::from(a.1 - b.1))
}

fn direct(s: &mut WorldState, from: Point, mut end: Point) -> Option<Point> {
    end.2 = s.geodata.floor_z(end.0, end.1, end.2).unwrap_or(end.2);
    s.geodata.can_walk_straight(from, end).then_some(end)
}

pub(super) fn trail(
    s: &mut WorldState,
    id: i64,
    here: Point,
    order: Orders,
    heading: Option<Point>,
) -> Option<Point> {
    let row = f64::from((order.slot - 1) / 2);
    let side = if order.slot % 2 == 1 { -1. } else { 1. };
    let dir = heading.map_or_else(|| axis(here, order.at), |p| axis(order.at, p));
    let seed = hash64(id as u64);
    let depth = 84. + 27. * row + (seed % 38) as f64;
    let width = 70. + 36. * row + ((seed >> 8) % 27) as f64;
    let goal = offset(order.at, dir, -depth, side * width);
    // A follower rounding a corner should close the gap, not run back.
    if distance(here, goal) + 32. >= distance(here, order.at) {
        return None;
    }
    direct(s, here, goal)
}

#[derive(Clone, Copy)]
pub(super) struct Opening {
    pub(super) ready: u64,
    origin: Point,
    slot: u8,
    seed: u64,
    via: Option<Point>,
    relative: Option<Point>,
    checked: Option<(Point, u64)>,
    settle_by: Option<u64>,
}

impl Opening {
    pub(super) fn new(team: Orders, id: i64, target: u32, now: u64) -> Self {
        let seed = hash64((id as u64).rotate_left(32) ^ u64::from(target));
        let delay = 65 + u64::from(team.slot) * 29 + seed % 178;
        Self {
            ready: now.saturating_add(delay),
            origin: team.at,
            slot: team.slot,
            seed,
            via: None,
            relative: None,
            checked: None,
            settle_by: None,
        }
    }

    // Freeze the bearing at acquisition. Recomputing it from each moving
    // fighter makes the flank rotate around its victim every frame.
    fn plan(&mut self, here: Point, mob: Point, reach: f64) {
        let dir = axis(self.origin, mob);
        let row = usize::from((self.slot - 1) / 2);
        let side = if self.slot % 2 == 1 { -1. } else { 1. };
        let ranged = reach >= 200.;
        let angle: f64 = if ranged {
            [12., 23., 34., 45.][row]
        } else {
            [48., 89., 128., 162.][row]
        };
        let theta = (angle + (self.seed % 7) as f64 - 3.).to_radians();
        let radius = reach * (0.79 + ((self.seed >> 12) % 11) as f64 / 100.);
        let end = offset(mob, dir, -radius * theta.cos(), side * radius * theta.sin());
        let gap = distance(here, mob) - reach;
        if gap > 220. {
            // Approach on a separate line, then turn in towards the victim.
            // Do not send a follower across a lane it already occupies.
            let lead = (gap * 0.39).min(320.) + reach * 0.75;
            let width = (77. + 45. * row as f64 + ((self.seed >> 20) % 24) as f64).min(gap * 0.45);
            let bend = offset(mob, dir, -lead, side * width);
            if distance(here, bend) + distance(bend, end) < distance(here, end) * 1.22 {
                self.via = Some(bend);
            }
        }
        // Move the final position with the target without rotating the approach.
        self.relative = Some((end.0 - mob.0, end.1 - mob.1, 0));
    }
}

pub(super) fn approach(
    s: &mut WorldState,
    id: i64,
    here: Point,
    mob: Point,
    reach: f64,
    in_range: bool,
    now: u64,
) -> Option<Point> {
    let mut opening = s
        .sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)?
        .opening
        .take()?;
    // A moving victim must never lead a fighter around indefinitely when
    // the fighter could already strike. This is a one-off opening move.
    if reach < 24. || opening.settle_by.is_some_and(|deadline| now >= deadline) {
        return None;
    }
    let starting = opening.relative.is_none();
    if in_range && opening.settle_by.is_none() {
        opening.settle_by = Some(now.saturating_add(1100));
        if reach >= 200. {
            // A cold party can materialize on a single cell already within
            // casting range. Only those sharing the leader's spot sidestep.
            // Archers who just ran into range can fire immediately.
            if !starting || distance(here, opening.origin) > 32. {
                return None;
            }
            let row = (opening.slot - 1) / 2;
            let side = if opening.slot % 2 == 1 { -1. } else { 1. };
            let advance = if row % 2 == 0 { 14. } else { 55. };
            let width = if row < 2 { 42. } else { 83. };
            let dest = offset(here, axis(here, mob), advance, side * width);
            opening.relative = Some((dest.0 - mob.0, dest.1 - mob.1, 0));
        }
    }
    if starting && opening.relative.is_none() {
        opening.plan(here, mob, reach);
    }
    let delta = opening.relative?;
    let end = (mob.0 + delta.0, mob.1 + delta.1, mob.2);
    let remaining = distance(here, end);
    if distance(end, mob) > reach
        || remaining < 9.
        || (starting && in_range && remaining > 1.55 * reach)
    {
        return None;
    }
    if opening.via.is_some_and(|p| {
        distance(here, p) < 9.
            || in_range
            || distance(here, p) + distance(p, end) > remaining * 1.25
    }) {
        opening.via = None;
        opening.checked = None;
    }
    let point = opening.via.unwrap_or(end);
    let goal = match opening.checked {
        Some((old, until))
            if now < until
                && distance(old, point) < 16.
                && old.2.abs_diff(point.2) <= 32
                && distance(here, old) >= 9. =>
        {
            old
        }
        _ => {
            let safe = direct(s, here, point)?;
            if opening.via.is_none() && !s.geodata.has_line_of_sight(safe, mob) {
                return None;
            }
            opening.checked = Some((safe, now.saturating_add(super::PVE_STRAIGHT_RECHECK_MS)));
            safe
        }
    };
    s.sim.living.bot_visibility.pve.get_mut(&id)?.opening = Some(opening);
    Some(goal)
}
