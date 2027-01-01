//! Match only requests whose owner passed the physical admission check.
//! The objective key is not proof of a common route. Revalidate actual
//! species, grade, pull size, level spread, relationship and access.
use super::super::recruitment;
use super::*;
use economy::hunt_goals;

mod clan;

const PAGE: usize = 64;
const TEAMS: usize = 8;

fn validated(l: &LivingWorld, w: &LoadedWorldData, i: usize) -> Option<(String, u32)> {
    let b = &l.bots[i];
    let r = b.extra_stats.get(REQUEST)?;
    let p = active(b)?;
    if !personal(r)
        || r["status"] != "open"
        || r["itemId"] != p["target"]["selfId"]
        || r["targetId"] != r["itemId"]
        || r["spotId"] != p["next"]["spotId"]
        || r["npcId"] != p["next"]["npcId"]
        || r["priority"] != p["partyNeed"]
    {
        return None;
    }
    let item = number(&r["itemId"])?;
    let npc = number(&r["npcId"])?;
    let spot_id = r["spotId"].as_str()?;
    if !hunt_goals::still_improves(w, b, item) || !b.can_receive(w, item, 1, false) {
        return None;
    }
    let s = spot(l, spot_id, npc)?;
    if p["next"]["itemId"] != item
        || !l
            .sources
            .direct_source(w, s, b, item, p["next"]["sourceKind"].as_str()?)
    {
        return None;
    }
    allowed(l, b, s, true).then(|| (s.key.clone(), npc))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Busy,
    NoRoster,
    Unsafe,
    Terms,
}

impl Refusal {
    fn count(self, work: &mut BotWork) -> &'static str {
        let (counter, reason) = match self {
            Self::Busy => (&mut work.gear_hunt_busy, "busy"),
            Self::NoRoster => (&mut work.gear_hunt_no_roster, "no_roster"),
            Self::Unsafe => (&mut work.gear_hunt_unsafe, "unsafe_pull"),
            Self::Terms => (&mut work.gear_hunt_terms_refused, "invalid_terms"),
        };
        *counter += 1;
        reason
    }
}

fn miss(l: &mut LivingWorld, i: usize, now: i64, reason: &str) {
    let b = &mut l.bots[i];
    let Some(r) = b.extra_stats.get_mut(REQUEST) else {
        return;
    };
    let n = r["attempts"].as_u64().unwrap_or_default().saturating_add(1);
    r["attempts"] = json!(n);
    r["lastRefusal"] = json!(reason);
    if n < gear::PARTY_ROUTE_FAILURE_ATTEMPT_LIMIT as u64 {
        return;
    }
    if r["priority"] == "required" {
        b.finish_direct(&mut l.work, now, "party_route_unavailable");
    } else {
        // A preferred group is optional. Continue on the safe solo route.
        b.extra_stats.remove(REQUEST);
    }
}

impl LivingWorld {
    fn sign_hunt(
        &mut self,
        w: &LoadedWorldData,
        team: &[usize],
        key: &str,
        npc: u32,
        now: i64,
        call: Option<&agreement::Assignment>,
    ) -> Result<(), Refusal> {
        if team.iter().any(|&i| {
            let id = self.bots[i].id;
            self.is_trading(id) || self.changing_kit(id) || !recruitment::free(self, i, now)
        }) {
            return Err(Refusal::Busy);
        }
        let d = self
            .hunt_index
            .saved(&self.spots, key)
            .ok_or(Refusal::Unsafe)?;
        if d.npc_id != npc
            || !team.iter().all(|&i| allowed(self, &self.bots[i], d, true))
            || !Roster::new(w, team.iter().map(|&i| &self.bots[i]), now)
                .is_some_and(|g| admitted(self, &g, d))
        {
            return Err(Refusal::Unsafe);
        }
        let seq = self.party_seq.checked_add(1).ok_or(Refusal::Busy)?;
        let id = format!("native_party_{seq}");
        let members = team.iter().map(|&i| self.bots[i].id).collect::<Vec<_>>();
        let mut help = if call.is_some() {
            None
        } else {
            agreement::offer(self, &members).ok_or(Refusal::Terms)?
        };
        let mode = agreement::propose(self, &members, &id);
        if let Some(terms) = help.as_ref() {
            self.gear_sponsors.insert(members[0]);
            self.work.gear_hunt_funded += terms.fee as u64;
        }
        self.party_seq = seq;
        for (rank, &i) in team.iter().enumerate() {
            let b = &mut self.bots[i];
            agreement::bind(b, &id, mode, help.take());
            if let Some(task) = call {
                b.assign(task);
            }
            b.party_id = Some(id.clone());
            b.extra_stats.insert(ORDER.into(), json!(rank));
            if let Some(r) = b.extra_stats.get_mut(REQUEST).filter(|r| personal(r)) {
                r["lastMatchedAt"] = json!(now);
                if let Some(r) = r.as_object_mut() {
                    r.remove("lastRefusal");
                }
            }
            if b.spot_id != key {
                economy::travel_to_field(b, d, now);
            }
            self.party_slots.insert(b.id, self.parties.len());
        }
        for &m in &members {
            self.link_snapshot(m);
        }
        if let Some(task) = call {
            self.clan_hunts
                .push(agreement::Mission::new(&id, &members, task));
        }
        self.trace.formed(&id, &members, "equipment");
        self.parties.push(SimParty { id, members });
        self.work.gear_hunt_teams += 1;
        Ok(())
    }

    pub(in crate::game_server::bots::living_world) fn assemble_direct(
        &mut self,
        w: &LoadedWorldData,
        size: u8,
        now: i64,
        candidates: &[usize],
    ) {
        let limit = usize::from(size).min(BACKGROUND_PARTY_LIMIT);
        if limit < 2 || candidates.is_empty() {
            return;
        }
        // Only TEAMS proposals can run per review. Stepping by PAGE
        // repeatedly skips the same owners in a stable 64-entry queue.
        let skip = ((now.max(0) / 15_000) as usize).wrapping_mul(TEAMS) % candidates.len();
        let mut groups = Vec::<((String, u32), Vec<usize>)>::new();
        for &i in candidates
            .iter()
            .cycle()
            .skip(skip)
            .take(PAGE.min(candidates.len()))
        {
            let b = &self.bots[i];
            if !b.direct_hunt()
                || !recruitment::free(self, i, now)
                || !b.extra_stats.get(REQUEST).is_some_and(personal)
            {
                continue;
            }
            self.bots[i].gear_progress(&mut self.work, now, 0, 0, false);
            let Some(key) = validated(self, w, i) else {
                self.bots[i].finish_direct(&mut self.work, now, "source_lost");
                continue;
            };
            if let Some((_, v)) = groups.iter_mut().find(|(k, _)| k == &key) {
                v.push(i);
            } else {
                groups.push((key, vec![i]));
            }
        }
        if groups.is_empty() {
            return;
        }
        let mut helpers = None;
        let mut attempts = 0;
        for ((key, npc), mut members) in groups {
            members.sort_unstable_by_key(|&i| {
                let b = &self.bots[i];
                let r = &b.extra_stats[REQUEST];
                (
                    r["priority"] != "required",
                    r["requestedAt"].as_i64().unwrap_or(now),
                    b.id,
                )
            });
            while let Some(&lead) = members.first() {
                if attempts >= TEAMS {
                    return;
                }
                attempts += 1;
                let mut core = vec![lead];
                for &i in &members[1..] {
                    if core.len() == limit {
                        break;
                    }
                    if core.iter().all(|&k| {
                        self.bots[k].level.abs_diff(self.bots[i].level)
                            <= DEFAULT_LEVEL_RANGE as u32
                            && recruitment::compatible(self, &[i, k], now)
                    }) {
                        core.push(i);
                    }
                }
                members.retain(|i| !core.contains(i));
                let empty = recruitment::Shortlist::default();
                let list = if core.len() == limit {
                    &empty
                } else {
                    helpers.get_or_insert_with(|| recruitment::supports(self, now))
                };
                let attempt = recruitment::assemble(w, self, &core, list, limit, now)
                    .ok_or(Refusal::NoRoster)
                    .and_then(|team| self.sign_hunt(w, &team, &key, npc, now, None));
                let Err(why) = attempt else { continue };
                let reason = why.count(&mut self.work);
                // A pending inventory commit is not a rejection of a route.
                // A bad fee belongs to its proposer, never to their peers.
                match why {
                    Refusal::Busy => {}
                    Refusal::Terms => miss(self, lead, now, reason),
                    _ => {
                        for i in core {
                            miss(self, i, now, reason);
                        }
                    }
                }
            }
        }
    }
}
