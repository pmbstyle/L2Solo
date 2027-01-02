//! Capacity is per field, shared between species. Reserve a new destination
//! for an entire group before anyone leaves. The review visits each bot once
//! and a bounded sample of level-compatible alternatives per displaced group.
use super::*;
pub(super) mod earning;
pub(super) mod orders;
pub(super) mod sources;
mod unhuntable;

const WALK_LIMIT: f64 = 12_000.;
const SAMPLE: usize = 24;

/// Relocating a legacy population at boot resets elapsed fight time,
/// but does not make every hunter due on the same server tick. Keep
/// the first second clear for activation and use the leader's deadline
/// for the entire party. The resolver still bills only actual elapsed time.
fn first_window(leader: i64, now: i64) -> i64 {
    let spread = (RESOLVE_MS - 1_000) as u64;
    now.saturating_add(1_001 + (hash64(leader as u64) % spread) as i64)
}

#[derive(Default, Clone, Copy)]
struct Load {
    count: usize,
    room: usize,
}

// Load balancing must leave a shared assignment on its chosen field.
// A refused pull still needs the normal safety and reroute machinery.
fn balanceable(b: &BotState) -> bool {
    movable(b) && !b.material_team() && !b.material_request() && !b.direct_hunt() && !b.on_equipment_call()
}

fn movable(b: &BotState) -> bool {
    b.phase == "cold"
        && b.activity == "hunting"
        && !b.dead
        && b.observing_raid.is_none()
        && b.kill_progress == 0.
        && b.hunt.as_ref().is_none_or(|m| !m.engaged())
        && b.errand.is_none()
        && b.merchant_title.is_none()
        && b.afk_shop.is_none()
        && b.karma == 0
        && !is_seated_bot(b)
        && !b.clan_duty()
        && !earning::commanded(b)
}

struct Search<'a> {
    fields: &'a [Load],
    initial: bool,
    source: usize,
    count: usize,
    level: i32,
}

impl Search<'_> {
    fn destination(&self, living: &LivingWorld, b: &BotState, now: i64) -> Option<usize> {
        let list = living.hunt_index.choices(self.level);
        if list.is_empty() {
            return None;
        }
        let seed = hash64(b.id as u64 ^ if self.initial { 0 } else { now as u64 });
        let mut preferences = None;
        let party = if self.count > 1 {
            living.party_slots.get(&b.id).and_then(|&i| living.parties.get(i))
        } else {
            None
        };
        let mut best = None;
        let mut score = f64::NEG_INFINITY;
        for offset in 0..list.len().min(SAMPLE) {
            let idx = if list.len() <= SAMPLE {
                offset
            } else {
                hash64(seed.wrapping_add(offset as u64)) as usize % list.len()
            };
            let dest = &living.spots[list[idx]];
            let h = &dest.habitat;
            if h.field == self.source || h.field == 0 || h.density < 3 || h.production <= 0. {
                continue;
            }
            let booked = self.fields[h.field].count;
            if booked + self.count > h.room {
                continue;
            }
            let gap = dest.npc_level - self.level as f64;
            if gap > if self.count == 1 { 2. } else { 3. } {
                continue;
            }
            // Reject faraway slots before consulting the party's risk
            // history or computing the full distance and personal scores.
            let dx = dest.x as f64 - b.loc_x as f64;
            let dy = dest.y as f64 - b.loc_y as f64;
            if !self.initial && (dx.abs() > WALK_LIMIT || dy.abs() > WALK_LIMIT) {
                continue;
            }
            let dist = dx.hypot(dy);
            if (!self.initial && dist > WALK_LIMIT)
                || (self.count == 1 && !b.risk.permits(&living.hunt_index, &living.spots, b.level, dest))
                || party.is_some_and(|p| b.risk.party_avoids_room(p, &living.hunt_index, &living.spots, dest))
                || !h.ground.allows(b)
                || living.contests.holds.repels(b, dest, self.source)
            {
                continue;
            }
            // Prefer short walks, enough production for the incoming party
            // and steady fights around the median level.
            let supply = (h.production / ((booked + self.count) as f64 * 100.)).min(1.);
            let travel = if self.initial {
                (dist / 60_000.).min(3.)
            } else {
                dist / 4_000.
            };
            // The personal XP preference is bounded to -0.4..0.15. It
            // cannot bypass level, travel, production or capacity gates.
            let learned = preferences.get_or_insert_with(|| b.preferences(now))
                .iter().find(|(id, _)| *id == dest.key)
                .map_or(0., |(_, score)| score * 0.01);
            let value =
                supply * 2. - gap.abs() * 0.45 - travel - (booked as f64 / h.room as f64) * 4. + learned;
            if value > score {
                best = Some(list[idx]);
                score = value;
            }
        }
        best
    }
}

impl LivingWorld {
    pub(super) fn balance_fields(&mut self, now: i64, initial: bool) {
        if self.hunt_index.field_count == 0 || self.bots.len() < 10 {
            return;
        }
        let mut fields = vec![Load::default(); self.hunt_index.field_count + 1];
        let mut homes = vec![0; self.bots.len()];
        for (i, b) in self.bots.iter().enumerate() {
            if !(b.activity == "hunting" || b.dead || b.errand.is_some()) {
                continue;
            }
            let Some(s) = self.hunt_index.saved(&self.spots, &b.spot_id) else {
                continue;
            };
            let h = &s.habitat;
            if h.field != 0 {
                homes[i] = h.field;
                fields[h.field].room = h.room;
                fields[h.field].count += 1;
            }
        }
        self.work.crowded_fields = fields.iter().filter(|f| f.count > f.room).count() as u64;
        if self.work.crowded_fields == 0 {
            return;
        }
        let mut budget = if initial {
            self.bots.len()
        } else {
            self.bots.len().div_ceil(40).clamp(9, 128)
        };
        for i in (0..self.bots.len()).rev() {
            if budget == 0 {
                break;
            }
            let source = homes[i];
            if fields[source].count <= fields[source].room {
                continue;
            }
            let b = &self.bots[i];
            let mut slots = [i; 9];
            let team = if b.party_id.is_some() {
                let Some(ids) = self.hunting_party(b.id) else {
                    continue;
                };
                if ids.first() != Some(&b.id) || ids.len() > slots.len() {
                    continue;
                }
                Some(ids)
            } else {
                None
            };
            if !balanceable(b) || self.bot_visibility.is_tracked(b.id) {
                continue;
            }
            let mut n = 1;
            let mut low = b.level;
            let mut high = b.level;
            if let Some(ids) = team {
                let mut complete = true;
                for id in &ids[1..] {
                    let Some(&k) = self.by_id.get(id) else {
                        complete = false;
                        break;
                    };
                    let member = &self.bots[k];
                    if homes[k] != source
                        || !balanceable(member)
                        || member.party_id != b.party_id
                        || self.bot_visibility.is_tracked(*id)
                    {
                        complete = false;
                        break;
                    }
                    slots[n] = k;
                    low = low.min(member.level);
                    high = high.max(member.level);
                    n += 1;
                }
                if !complete {
                    continue;
                }
            }
            let search = Search {
                fields: &fields,
                initial,
                source,
                count: n,
                level: if n==1 { b.risk.target(low) } else { low + (high-low)/2 },
            };
            let Some(dest) = search.destination(self, b, now) else {
                self.work.room_deferrals += 1;
                continue;
            };
            let dest = &self.spots[dest];
            fields[source].count -= n;
            fields[dest.habitat.field].count += n;
            self.work.field_moves += n as u64;
            budget = budget.saturating_sub(n);
            let deadline = initial.then(|| first_window(b.id, now));
            for &slot in &slots[..n] {
                let b = &mut self.bots[slot];
                if let Some(next) = deadline {
                    sync_bot_spot_location(b, dest, true);
                    reset_bot_resolve_window(b, now);
                    b.next_resolve_ms = next;
                    stop_bot_movement(b, now);
                } else {
                    b.signal(&mut self.trace, situations::Event::Moved, now);
                    economy::travel_to_field(b, dest, now);
                }
            }
        }
    }
}

impl BotState {
    pub(in crate::game_server::bots) fn must_leave_ground(&self) -> bool {
        let safe = self.risk.target(self.level);
        !self.ground.allows(self) || self.risk.avoids(&self.spot_id)
            || (safe < self.level && self.mob_level > f64::from(safe))
    }
}

impl LivingWorld {
    /// Called only between fights. The next hunter visible to a player must
    /// walk through the same itinerary as a walker returning from the shop.
    pub(in crate::game_server::bots) fn leave_ground(
        &mut self, world: &LoadedWorldData, slot: usize, now: i64,
    ) {
        let b = &self.bots[slot];
        let level = b.risk.target(b.level);
        let evacuation = !b.ground.allows(b);
        let choice = self.hunt_index.safer(&self.spots, world, b)
            .or_else(|| self.hunt_index.pick_available(
                &self.spots, level, b.id as u64 ^ b.deaths,
                |s| s.key != b.spot_id && s.habitat.ground.allows(b) && b.risk.permits(&self.hunt_index,&self.spots,b.level,s)));
        if let Some(s) = choice {
            economy::travel_to_field(&mut self.bots[slot], s, now);
            self.bots[slot].risk.evacuating = evacuation;
            self.work.ground_evacuations += u64::from(evacuation);
            self.work.risk_redirects += 1;
        } else {
            // No combat time is banked while a safe destination is missing.
            self.work.ground_waits += 1;
            reset_bot_resolve_window(&mut self.bots[slot], now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_relocated_fights_share_the_window_without_a_single_due_spike() {
        let mut counts = [0; 16];
        let at = 1_000_000;
        for id in 2_000_000..2_010_000 {
            let due = first_window(id, at);
            assert!((at + 1001..=at + RESOLVE_MS).contains(&due));
            assert_eq!(due - at, first_window(id, 0));
            counts[((due - at - 1001) / 250) as usize] += 1;
        }
        assert!(counts.iter().all(|&n| (450..800).contains(&n)), "{counts:?}");
        assert_eq!(first_window(7, i64::MAX - 1), i64::MAX);
    }
}
