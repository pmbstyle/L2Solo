//! The same live view serves every member of an assault. Do not select a
//! guard under the altar, out of sight on a rampart, or in mass teleport.
use super::*;

#[derive(Default)]
pub(super) struct Targets {
    artifact: Option<u32>,
    ranked: Vec<(u32, u32, u32, usize)>,
}
impl Targets {
    pub(super) fn reset(&mut self) {
        self.artifact = None;
        self.ranked.clear()
    }
}

impl Screen {
    pub(in crate::game_server::bots::siege) fn in_hall(
        &mut self,
        s: &mut WorldState,
        h: goals::Hall,
        teleport: Option<[f64; 6]>,
        member: i64,
        now: i64,
    ) -> (usize, Option<(u32, Point)>) {
        if self.room.artifact != Some(h.npc) {
            self.room.reset();
            self.room.artifact = Some(h.npc);
            for (i, g) in self.guards.iter().enumerate() {
                if teleport.is_some_and(|box_| fight::in_post(g.at, box_)) {
                    continue;
                }
                let range = distance(g.at, h.point);
                let inside = h
                    .zone
                    .is_some_and(|(_, bounds)| fight::in_post(g.at, bounds));
                let posted = h.zone.is_some_and(|(center, bounds)| {
                    fight::in_post(g.origin, bounds) && (inside || distance(g.at, center) <= SCAN)
                });
                if !posted
                    && (range > SCAN || (!inside && !s.geodata.has_line_of_sight(h.point, g.at)))
                {
                    continue;
                }
                let Some(t) = s.hot_world.get_entity(g.id) else {
                    continue;
                };
                self.room.ranked.push((t.hp as u32, range as u32, g.id, i));
            }
            self.room.ranked.sort_unstable()
        }
        let l = &s.sim.living;
        let b = &l.bots[l.by_id[&member]];
        let here = location(b);
        let pve = l.bot_visibility.pve.get(&member);
        let mut shot = None;
        let target = self.room.ranked.iter().find_map(|&(_, _, id, i)| {
            if pve.is_some_and(|p| p.is_blacklisted(id, now as u64)) {
                return None;
            }
            let at = self.guards[i].at;
            // Match the hot combat check for elevated posts. A wounded
            // archer must not monopolize every swordsman's target slot.
            if here.2.abs_diff(at.2) > 140
                && (distance(here, at) > *shot.get_or_insert_with(|| reach(b, now as u64))
                    || !s.geodata.has_line_of_sight(here, at))
            {
                return None;
            }
            Some((id, at))
        });
        (self.room.ranked.len(), target)
    }
}
