//! A pre-fight refusal is not a defeat. Look at the rest of the field
//! before paying to travel. Reuse the actual pull gate, including remaining
//! resources and the live summon, on the whole party's next destination.
use super::*;
use hunt::pulls::Roster;

struct SearchParty<'a> {
    slots: [usize; 9],
    count: usize,
    low: i32,
    high: i32,
    team: Option<&'a SimParty>,
}

impl<'a> SearchParty<'a> {
    fn gather(l: &'a LivingWorld, slot: usize) -> Option<Self> {
        let b = &l.bots[slot];
        let mut group = Self {
            slots: [slot; 9],
            count: 1,
            low: b.level,
            high: b.level,
            team: None,
        };
        if let Some(id) = &b.party_id {
            let party = l.parties.get(*l.party_slots.get(&b.id)?)?;
            if &party.id != id
                || party.members.is_empty()
                || party.members.len() > group.slots.len()
            {
                return None;
            }
            group.team = Some(party);
            group.count = party.members.len();
            for (i, id) in party.members.iter().enumerate() {
                group.slots[i] = *l.by_id.get(id)?;
            }
        }
        for &i in &group.slots[..group.count] {
            let actor = &l.bots[i];
            if actor.party_id != b.party_id
                || !movable(actor)
                || l.bot_visibility.is_tracked(actor.id)
            {
                return None;
            }
            group.low = group.low.min(actor.level);
            group.high = group.high.max(actor.level);
        }
        Some(group)
    }

    fn destination<'b>(
        &self,
        l: &'b LivingWorld,
        world: &LoadedWorldData,
        now: i64,
    ) -> Option<(&'b BotSpot, bool)> {
        let slots = &self.slots[..self.count];
        let actors = || slots.iter().map(|&i| &l.bots[i]);
        let gate = Roster::new(world, actors(), now)?;
        let leader = &l.bots[slots[0]];
        let own = l.held_from(leader);
        let level = if self.count > 1 {
            self.low + (self.high - self.low) / 2
        } else {
            leader.risk.target(self.low)
        };
        let source = l
            .hunt_index
            .saved(&l.spots, &leader.spot_id)
            .map_or(0, |s| s.habitat.field);
        let accepts = |s: &BotSpot| {
            s.habitat.production > 0.
                && s.npc_level <= f64::from(self.low + 4)
                && s.npc_level >= f64::from((self.high - 15).max(1))
                && actors().all(|b| s.habitat.ground.allows(b))
                && !l.contests.holds.repels(leader, s, own)
                && match self.team {
                    Some(p) => !leader.risk.party_avoids_room(p, &l.hunt_index, &l.spots, s),
                    None => leader
                        .risk
                        .permits(&l.hunt_index, &l.spots, leader.level, s),
                }
                && l.earning_index
                    .opponent(s.npc_id)
                    .is_some_and(|npc| gate.allows(npc, s.habitat.pulls.as_deref()))
        };
        // Sampling never depends on iteration order of a hash map. One
        // leader chooses for the group, even if a follower first refused.
        if source != 0
            && actors().all(|b| b.spot_id == leader.spot_id)
            && let Some(s) = l
                .hunt_index
                .arrivals(&l.spots, &leader.spot_id)
                .filter(|s| s.npc_id != leader.mob_id)
                .find(|s| accepts(s))
        {
            return Some((s, true));
        }
        let seed = hash64(leader.id as u64 ^ leader.risk.step.rotate_left(32) ^ leader.kills);
        l.hunt_index
            .pick_available(&l.spots, level.saturating_sub(2).max(1), seed, |s| {
                s.habitat.field != source && accepts(s)
            })
            .map(|s| (s, false))
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn find_prey(
        &mut self,
        world: &LoadedWorldData,
        slot: usize,
        now: i64,
    ) {
        if self.bots[slot].material_team()
            && let Some(group) = SearchParty::gather(self, slot)
        {
            let (slots, count) = (group.slots, group.count);
            if self.reroute_materials(world, &slots[..count], now) { return; }
        }
        let Some(group) = SearchParty::gather(self, slot) else {
            // The other hunter may still be fighting, shopping or visible.
            // Do not split the party or take over a live actor's order.
            self.wait_for_prey(slot, now);
            return;
        };
        let slots = group.slots;
        let count = group.count;
        let Some((dest, local)) = group.destination(self, world, now) else {
            for &i in &slots[..count] {
                self.wait_for_prey(i, now);
            }
            return;
        };
        // Borrow the immutable map separately from the mutable actors.
        let key = &dest.key;
        let Some(dest) = self.hunt_index.saved(&self.spots, key) else {
            return;
        };
        for &i in &slots[..count] {
            let actor = &mut self.bots[i];
            if local {
                // No free teleport: retain the actual body coordinates. The
                // next cold encounter pays its normal approach time.
                sync_bot_spot_location(actor, dest, false);
                stop_bot_movement(actor, now);
                self.work.local_prey_changes += 1;
            } else {
                economy::travel_to_field(actor, dest, now);
                self.work.safer_prey_trips += 1;
            }
        }
    }

    fn wait_for_prey(&mut self, slot: usize, now: i64) {
        let b = &mut self.bots[slot];
        if b.phase != "cold"
            || b.activity != "hunting"
            || b.dead
            || self.bot_visibility.is_tracked(b.id)
        {
            return;
        }
        // Desynchronise a field with no affordable pull. A normal party job
        // can still include the member sooner when another member is ready.
        let jitter = hash64(b.id as u64 ^ b.risk.step) % 5_000;
        b.next_resolve_ms = b
            .next_resolve_ms
            .max(now.saturating_add(15_000 + jitter as i64));
        self.work.prey_waits += 1;
    }
}
