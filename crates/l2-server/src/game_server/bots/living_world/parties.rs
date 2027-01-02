//! Hunting rosters, ownership and shared destinations. Combat jobs and
//! visible support both read this index. Only the world thread changes it.
use super::*;
use l2_bot_party_core::party_rules::DEFAULT_LEVEL_RANGE;

const BACKGROUND_PARTY_LIMIT: usize = 9;
const ORDER: &str = "nativePartySlot";

use l2_items_core::paperdoll::pickup_capacity_refusal;

type Recipient<'a> = (&'a BotState, &'a [RolledItemSnapshot]);

pub(super) fn fits(
    w: &LoadedWorldData,
    (b, pending): Recipient<'_>,
    item: u32,
    n: i64,
    stack: bool,
) -> bool {
    if pending.is_empty() {
        return b.can_receive(w, item, n, stack);
    }
    let Some((mut slots, mut load, limit, max_load)) = b.inventory_limits(w) else {
        return false;
    };
    let mut held = b.spare(item);
    let mut seen = HashSet::new();
    for row in pending {
        let meta = w.item_wire.get(&row.self_id);
        let stackable = meta.map_or(row.stackable, |i| i.stackable);
        if !stackable {
            slots += row.amount as i64;
        } else if seen.insert(row.self_id) && b.spare(row.self_id) == 0 {
            slots += 1;
        }
        load += meta.map_or(0., |m| m.mass.max(0.)) * row.amount as f64;
        if row.self_id == item {
            held += row.amount as i64;
        }
    }
    let mass = w.item_wire.get(&item).map_or(0., |m| m.mass.max(0.));
    n > 0
        && n <= i64::from(i32::MAX) - held
        && pickup_capacity_refusal(
            slots.max(0) as usize,
            load,
            limit,
            max_load,
            held > 0,
            stack,
            mass,
            n,
        )
        .is_none()
}

mod admission;
pub(super) mod agreement;
pub(in crate::game_server::bots) use agreement::Agreement;
pub(super) mod objectives;
pub(super) use admission::Admission;
mod composition;
mod profitability;
mod recruitment;
pub(super) mod materials;
pub(super) mod gear_loot;
mod merge;
mod stay;
mod help;
pub(in crate::game_server::bots) use help::Requests;
mod history;
pub(in crate::game_server::bots) use history::History;

impl LivingWorld {
    // bot_life_state persists member pointers, not a separate party table.
    // Reserve even discarded numbers so an old pointer cannot alias a new group.
    pub(super) fn restore_hunting_parties(&mut self) {
        let mut groups = std::collections::BTreeMap::<u32, Vec<usize>>::new();
        for (i, bot) in self.bots.iter_mut().enumerate() {
            if bot.has_escrow() { self.gear_sponsors.insert(bot.id); }
            if bot.material_request() && bot.party_id.is_none() {
                self.material_index.announce(bot.id);
            } else if bot.extra_stats.contains_key("nativeMaterialContract") {
                self.material_index.track(bot.id);
            } else {
                self.material_index.freed(bot);
            }
            let Some(suffix) = bot
                .party_id
                .as_deref()
                .and_then(|s| s.strip_prefix("native_party_"))
            else {
                continue;
            };
            let Ok(seq) = suffix.parse::<u32>() else {
                bot.party_id = None;
                continue;
            };
            self.party_seq = self.party_seq.max(seq);
            groups.entry(seq).or_default().push(i);
        }
        for (seq, mut slots) in groups {
            if !(2..=BACKGROUND_PARTY_LIMIT).contains(&slots.len()) {
                // A previous restart could reuse an ID. Let affected hunters regroup.
                for i in slots {
                    self.bots[i].party_id = None;
                }
                continue;
            }
            // A save loads in character order. Keep the actual leader and
            // loot remainder order even if a lower ID joined later.
            slots.sort_unstable_by_key(|&i| {
                let b = &self.bots[i];
                let rank = b.extra_stats.get(ORDER).and_then(Value::as_u64)
                    .filter(|r| *r < BACKGROUND_PARTY_LIMIT as u64).unwrap_or(u64::MAX);
                (rank, b.id)
            });
            let id = format!("native_party_{seq}");
            let members = slots
                .into_iter()
                .map(|i| {
                    self.bots[i].party_id = Some(id.clone());
                    self.bots[i].id
                })
                .collect();
            self.parties.push(SimParty { id, members });
        }
        self.check_rosters();
        self.index_parties();
        self.restore_clan_hunts();
    }

    pub(in crate::game_server) fn index_parties(&mut self) {
        self.party_slots.clear();
        for (i, party) in self.parties.iter().enumerate() {
            for &id in &party.members {
                self.party_slots.insert(id, i);
            }
        }
    }

    /// Borrow only the immutable roster data for parallel projection.
    /// A released member or leader can stay in a roster until the next purge.
    pub(in crate::game_server::bots) fn hunt_leader_slots(&self) -> impl Fn(&BotState) -> Option<usize> + Sync + '_ {
        let (slots, parties, by_id, bots) = (&self.party_slots, &self.parties, &self.by_id, &self.bots);
        move |b| {
            let id = b.party_id.as_deref()?;
            let group = parties.get(*slots.get(&b.id)?)?;
            if group.id != id { return None; }
            let lead = *by_id.get(group.members.first()?)?;
            (bots.get(lead)?.party_id.as_deref() == Some(id)).then_some(lead)
        }
    }

    pub(in crate::game_server) fn hunting_party(&self, id: i64) -> Option<&[i64]> {
        let slot = *self.party_slots.get(&id)?;
        let group = self.parties.get(slot)?;
        let owner = &self.bots[*self.by_id.get(&id)?];
        (owner.party_id.as_deref() == Some(group.id.as_str())).then_some(&group.members)
    }

    pub(in crate::game_server::bots) fn same_hunt(&self, a: i64, b: i64) -> bool {
        self.party_slots.get(&a) == self.party_slots.get(&b)
            && self.hunting_party(a).is_some()
            && self.hunting_party(b).is_some()
    }

    #[cfg(test)]
    pub(in crate::game_server::bots) fn form_parties(&mut self, size: u8) {
        self.form_hunts(size, None);
    }

    #[cfg(test)]
    pub(super) fn form_hunts(&mut self, size: u8, world: Option<&LoadedWorldData>) {
        if let Some(w) = world {
            self.start_admission(w, size, self.last_tick_ms);
            assert!(self.admit_hunters(w, size, usize::MAX));
        } else {
            self.check_rosters();
            self.commit_rosters(composition::hunting_rosters(self, size).into_iter().map(|ids| (ids, None)).collect());
        }
    }

    fn commit_rosters(&mut self, rosters: Vec<(Vec<i64>, Option<String>)>) {
        for (members, destination) in rosters {
            let Some(seq) = self.party_seq.checked_add(1) else { break };
            self.party_seq = seq;
            let id = format!("native_party_{seq}");
            let mode = agreement::propose(self, &members, &id);
            let leader = &self.bots[self.by_id[&members[0]]];
            let gather = self.hunt_index.saved(&self.spots, destination.as_deref().unwrap_or(&leader.spot_id));
            for (rank, member) in members.iter().enumerate() {
                let b = &mut self.bots[self.by_id[member]];
                agreement::bind(b, &id, mode, None);
                b.party_id = Some(id.clone());
                b.recruit_review = None;
                b.extra_stats.insert(ORDER.into(), Value::from(rank));
                if let Some(spot) = gather
                    && b.spot_id != spot.key
                {
                    economy::travel_to_field(b, spot, self.last_tick_ms);
                }
            }
            self.trace.formed(&id, &members, "hunt");
            self.parties.push(SimParty { id, members });
        }
        self.index_parties();
    }

    fn check_rosters(&mut self) {
        // A shopping trip or a short death does not disband a hunt. Anyone
        // assigned a different spot or occupation relinquishes their place.
        let index = &self.by_id;
        let bots = &mut self.bots;
        let mut changed = false;
        self.parties.retain_mut(|party| {
            if party.members.first().and_then(|id|index.get(id)).is_some_and(|&i|bots[i].clan_duty())
                || self.raid_fights.iter().any(|f| f.party_id == party.id) {
                return true;
            }
            let leader = party.members.first().copied().unwrap_or(0);
            let mut slots = [0; BACKGROUND_PARTY_LIMIT];
            let mut n = 0;
            for &id in &party.members {
                let Some(&i) = index.get(&id) else {
                    continue;
                };
                if bots[i].party_id.as_ref() != Some(&party.id) {
                    continue;
                }
                if n < slots.len()
                    && (matches!(bots[i].activity.as_str(),"hunting" | "pvp")
                        || bots[i].dead && bots[i].activity == "dead"
                        || bots[i].activity == "traveling" && bots[i].errand.is_some())
                    && !is_seated_bot(&bots[i])
                    && bots[i].merchant_title.is_none()
                {
                    slots[n] = i;
                    n += 1;
                } else {
                    bots[i].party_id = None;
                    bots[i].leave_group(&mut self.trace, self.last_tick_ms);
                    bots[i].observing_raid = None;
                }
            }
            let slots = &slots[..n];
            // Keep the largest coherent cluster when reconciling a legacy
            // save. Tie-break by roster order. A roster has at most nine slots.
            let together = |i: usize, j: usize| {
                bots[i].spot_id == bots[j].spot_id
                    && bots[i].mob_id == bots[j].mob_id
                    && (bots[i].level.abs_diff(bots[j].level) <= DEFAULT_LEVEL_RANGE as u32
                    || (bots[i].on_equipment_call()
                        && bots[i].assignment() == bots[j].assignment()
                        && bots[j].on_equipment_call()))
            };
            // A full first cluster wins every tie. Keep a healthy party
            // intact without an all-pairs election and a second rewrite.
            if n >= 2
                && n == party.members.len()
                && slots[1..].iter().all(|&i| together(slots[0], i))
            {
                return true;
            }
            let Some(&anchor) = slots
                .iter()
                .rev()
                .max_by_key(|&&i| slots.iter().filter(|&&j| together(i, j)).count())
            else {
                self.trace.dissolved(&party.id, leader, "empty");
                changed = true;
                return false;
            };
            let previous = party.members.len();
            party.members.clear();
            for &i in slots {
                if together(i, anchor) {
                    party.members.push(bots[i].id);
                }
            }
            if party.members.len() < 2 {
                self.trace.dissolved(&party.id, leader, "split");
                party.members.clear();
            }
            for &i in slots {
                if !party.members.contains(&bots[i].id) {
                    bots[i].party_id = None;
                    bots[i].leave_group(&mut self.trace, self.last_tick_ms);
                    bots[i].observing_raid = None;
                    self.material_index.freed(&bots[i]);
                }
            }
            changed |= party.members.len() != previous;
            !party.members.is_empty()
        });
        // An admission pass may span several frames. A retained group
        // must remain reachable after an earlier group disappeared.
        if changed {
            self.index_parties();
        }
    }

    pub(in crate::game_server::bots) fn detach_bot_from_party(&mut self, bot_idx: usize) {
        let bot = &mut self.bots[bot_idx];
        let Some(party_id) = bot.party_id.take() else {
            return;
        };
        bot.observing_raid = None;
        bot.leave_group(&mut self.trace, self.last_tick_ms);
        self.material_index.freed(bot);
        let id = bot.id;
        let Some(slot) = self
            .party_slots
            .remove(&id)
            .filter(|&i| self.parties.get(i).is_some_and(|p| p.id == party_id))
            .or_else(|| self.parties.iter().position(|p| p.id == party_id))
        else {
            return;
        };
        let group = &mut self.parties[slot];
        let leader = group.members.first().copied().unwrap_or(id);
        group.members.retain(|&member| member != id);
        if group.members.len() >= 2 {
            return;
        }
        self.trace.dissolved(&party_id, leader, "left");
        for member in self.parties.swap_remove(slot).members {
            self.party_slots.remove(&member);
            if let Some(&i) = self.by_id.get(&member) {
                let b = &mut self.bots[i];
                if b.party_id.as_ref() == Some(&party_id) {
                    b.party_id = None;
                    b.leave_group(&mut self.trace, self.last_tick_ms);
                    b.observing_raid = None;
                    self.material_index.freed(b);
                }
            }
        }
        if let Some(moved) = self.parties.get(slot) {
            for &member in &moved.members {
                self.party_slots.insert(member, slot);
            }
        }
    }

    pub(super) fn relocate_hunters(&mut self, requests: &[(usize, bool)], now: i64) {
        if requests.is_empty() {
            return;
        }
        let mut parties = std::collections::BTreeMap::new();
        for &(i, retreat) in requests {
            let bot = &self.bots[i];
            if bot.clan_duty() || bot.material_team(){continue}
            if let Some(&group) = self.party_slots.get(&bot.id)
                && self.hunting_party(bot.id).is_some()
            {
                *parties.entry(group).or_insert(false) |= retreat;
            } else {
                if !retreat && grounds::earning::commanded(bot) { continue; }
                let unsafe_ground = !bot.ground.allows(bot);
                let blocked = unsafe_ground || bot.risk.avoids(&bot.spot_id) || bot.risk.target(bot.level) < bot.level;
                // At high rates even one kill can level a new solo hunter.
                // Keep a suitable home field just as a party does, unless
                // safety or a contested room requires an immediate move.
                if !retreat && !blocked && bot.level < 20
                    && bot.mob_id != 0
                    && bot.current_region == region_town_for_race(bot.race)
                    && (bot.mob_level - f64::from(bot.level)).abs() <= DEFAULT_LEVEL_RANGE
                {
                    continue;
                }
                let own_field = self.held_from(bot);
                let Some(dest) = self.hunt_index
                    .pick_for_level(&self.spots, bot.risk.target(bot.level), bot.id as u64 ^ 0x9e37,
                       starter_home(bot),
                       |s| s.habitat.ground.allows(bot) && (!retreat || s.key != bot.spot_id) && bot.risk.permits(&self.hunt_index,&self.spots,bot.level, s)
                           && !self.contests.holds.repels(bot, s, own_field)) else {continue};
                if blocked && bot.spot_id != dest.key && bot.phase=="cold" {
                    economy::travel_to_field(&mut self.bots[i], dest, now);
                    self.bots[i].risk.evacuating = unsafe_ground;
                    self.work.ground_evacuations += u64::from(unsafe_ground);
                    self.work.risk_redirects+=1;
                } else {
                    relocate(&mut self.bots[i], dest, now);
                }
            }
        }
        for (group, retreat) in parties {
            let roster = &self.parties[group];
            let mut low = i32::MAX;
            let mut high = 0;
            let mut ready = true;
            for id in &roster.members {
                let b = &self.bots[self.by_id[id]];
                if b.phase != "cold"
                    || b.activity != "hunting"
                    || b.dead
                    || b.observing_raid.is_some()
                    || b.party_id.as_ref() != Some(&roster.id)
                {
                    ready = false;
                    break;
                }
                low = low.min(b.level);
                high = high.max(b.level);
            }
            if !ready || high.abs_diff(low) > DEFAULT_LEVEL_RANGE as u32 * 2 {
                continue;
            }
            let leader = &self.bots[self.by_id[&roster.members[0]]];
            let level = low + (high - low) / 2;
            if !retreat
                && (leader.mob_level - level as f64).abs() <= DEFAULT_LEVEL_RANGE
                && (low < 20 || !is_starter_village(&leader.current_region))
            {
                continue;
            }
            let desired = if retreat { (low - 3).max(1) } else { level };
            let salt = hash64(leader.id as u64 ^ (level as u64).rotate_left(32) ^ leader.kills);
            let blocked = leader.risk.party_avoids(roster,&leader.spot_id);
            if blocked && roster.members.iter().any(|id| {
                let b = &self.bots[self.by_id[id]];
                b.kill_progress > 0. || b.hunt.as_ref().is_some_and(|h| h.engaged())
                    || b.clan_duty() || b.errand.is_some() || is_seated_bot(b)
            }) { continue; }
            let Some(spot) = self.hunt_index.pick_for_level(&self.spots, desired, salt,
                starter_home(leader),
                |s| s.habitat.ground.allows(leader) && (!retreat || s.key != leader.spot_id) && !leader.risk.party_avoids_room(roster,&self.hunt_index,&self.spots,s)) else {
                continue;
            };
            for id in &roster.members {
                let b=&mut self.bots[self.by_id[id]];
                if blocked {
                    economy::travel_to_field(b, spot, now);
                    self.work.risk_redirects+=1;
                } else {
                    relocate(b, spot, now);
                }
            }
        }
    }
}

// A lost contest excludes the room, not the whole starter region.
fn starter_home(bot: &BotState) -> Option<&'static str> {
    let home = region_town_for_race(bot.race);
    (bot.level < 20 && bot.current_region == home).then_some(home)
}

fn relocate(b: &mut BotState, destination: &BotSpot, now: i64) {
    if b.spot_id != destination.key && b.phase == "cold" {
        sync_bot_spot_location(b, destination, true);
        stop_bot_movement(b, now);
    }
}
