//! Validate the physical hunting ground before opening a cold encounter.
//! A traveler keeps their party slot but cannot fight or receive remote rewards.
use super::*;
use l2_bot_population_core::cold_rewards_utils::{MAX_HORIZONTAL_SPREAD, MAX_VERTICAL_SPREAD};

type Point = (i32, i32, i32);

fn here(b: &BotState) -> Point {
    (b.loc_x, b.loc_y, b.loc_z)
}

fn close(a: Point, b: Point) -> bool {
    let x = f64::from(a.0) - f64::from(b.0);
    let y = f64::from(a.1) - f64::from(b.1);
    x * x + y * y <= MAX_HORIZONTAL_SPREAD * MAX_HORIZONTAL_SPREAD
        && f64::from(a.2.abs_diff(b.2)) <= MAX_VERTICAL_SPREAD
}

impl Job {
    /// The scheduler has already excluded hot, dead and traveling members.
    /// Do this once per job, never per attack. Keep paid work with its owner.
    pub(in crate::game_server::bots::living_world) fn assemble(
        &mut self,
        l: &mut LivingWorld,
        world: &LoadedWorldData,
        now: i64,
    ) -> bool {
        let lead = &l.bots[self.members[0]];
        if lead.clan_duty() || lead.observing_raid.is_some() {
            return true;
        }
        if lead.party_id.is_some()
            && let Some(roster) = l.hunting_party(lead.id)
        {
            let leader = roster
                .first()
                .and_then(|id| l.by_id.get(id))
                .map(|&i| &l.bots[i]);
            let incomplete = self.count != roster.len();
            self.assembling = leader.is_none_or(|b| l.avoids_with_party(b, &lead.spot_id))
                || (incomplete && !self.can_cover_travelers(l, world, roster, now));
            if self.assembling {
                l.work.cold_assembly_waits += 1;
            }
        }
        // Like the JS resolver, leave custom profiles without a map to
        // the caller. Production sectors have a real arrival coordinate.
        if l.spots.is_empty() {
            return true;
        }
        let field = (lead.spot_x, lead.spot_y, lead.spot_z);
        let on_ground = |p: Point| {
            // Catalog anchors were checked when the grid was built. Most
            // background actors are exactly there, so avoid polygon scans.
            p == field
                || ((HuntingSpots::same_cell(p, field) || close(p, field))
                    && !world
                        .zones
                        .is_in_peace_zone(p.0.into(), p.1.into(), Some(p.2)))
        };
        let anchor = if on_ground(here(lead)) {
            here(lead)
        } else {
            field
        };
        let missing = |p| !on_ground(p) || !close(p, anchor);
        if self.slots().iter().all(|&i| !missing(here(&l.bots[i]))) {
            return true;
        }
        if !self.assembling {
            self.assembling = true;
            l.work.cold_assembly_waits += 1;
        }
        if self.slots().iter().any(|&i| {
            let b = &l.bots[i];
            b.errand.is_some() || b.clan_duty() || l.bot_visibility.is_tracked(b.id)
        }) {
            // Movement belongs to the active actor. Do not settle a stale
            // encounter here while it is waiting for the handoff.
            return false;
        }
        // Never snap the absent member into the party. Use the normal
        // travel clock, including handoff, checkpoint and route recovery.
        for &i in self.slots() {
            let b = &mut l.bots[i];
            if missing(here(b)) {
                // Departure also clears any saved encounter from another map.
                economy::march(b, anchor, now);
                l.work.cold_assembly_trips += 1;
            } else {
                reset_bot_resolve_window(b, now);
            }
        }
        // Do not run the old job against characters that just departed.
        false
    }

    fn can_cover_travelers(
        &self,
        l: &LivingWorld,
        world: &LoadedWorldData,
        roster: &[i64],
        now: i64,
    ) -> bool {
        let lead = &l.bots[self.members[0]];
        // Never count an absent healer, summon or tank. Keep the usual
        // resurrection and special mission rules when anyone is down.
        if !roster.iter().all(|id| {
            l.by_id.get(id).is_some_and(|&i| {
                let b = &l.bots[i];
                !b.dead
                    && b.party_id == lead.party_id
                    && !b.clan_duty()
                    && !b.material_team()
                    && !b.on_equipment_call()
                    && !b.has_escrow()
                    && b.observing_raid.is_none()
                    && (self.slots().contains(&i)
                        || matches!(b.activity.as_str(), "traveling" | "shopping"))
            })
        }) {
            return false;
        }
        let Some(npc) = world
            .npc_templates
            .get(&lead.mob_id)
            .filter(|n| n.is_attackable() && !n.raid_boss)
        else {
            return false;
        };
        pulls::Roster::new(world, self.slots().iter().map(|&i| &l.bots[i]), now).is_some_and(
            |team| {
                team.allows(
                    &crate::game_server::bots::matchup::npc(world, npc),
                    lead.pulls.as_deref(),
                )
            },
        )
    }
}
