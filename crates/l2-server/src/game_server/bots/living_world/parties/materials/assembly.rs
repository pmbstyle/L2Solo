//! The ordinary assembly pass checks bounded pages of owners. Only a
//! page with live requests needs a shortlist of support members.
use super::super::recruitment::{assemble, free, supports};
use super::*;

const OWNERS: usize = 64;
const TEAMS: usize = 8;
const ALL: usize = 5;

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Register {
    queue: VecDeque<i64>,
    ids: HashSet<i64>,
    searches: HashSet<i64>,
    latest: Option<i64>,
    disabled: bool,
}

impl Register {
    // A solo hunter with an unfinished recipe gets the first chance
    // to pursue that goal before a generic XP roster claims the slot.
    // Only restoration or a freed place needs this extra review. During
    // normal shopping the recipe owner is already reviewed in place.
    pub(in crate::game_server::bots::living_world) fn freed(&mut self, b: &BotState) {
        if self.disabled
            || b.level < 52
            || b.party_id.is_some()
            || b.activity != "hunting"
            || b.errand.is_some()
            || b.dead
            || b.extra_stats.contains_key(SHARE)
            || b.extra_stats.get(REQUEST).is_some_and(|r| !r.is_null())
            || !b.extra_stats.get(PLAN).is_some_and(|p| {
                p["recipeId"].is_number()
                    && matches!(
                        p["status"].as_str(),
                        Some("blocked" | "deferred" | "active")
                    )
                    && matches!(p["clanGoal"], Value::Null | Value::Bool(false))
            })
        {
            return;
        }
        self.searches.insert(b.id);
        self.announce(b.id);
    }

    pub(in crate::game_server::bots::living_world) fn searching(&self, id: i64) -> bool {
        !self.searches.is_empty() && self.searches.contains(&id)
    }

    pub(in crate::game_server::bots::living_world) fn announce(&mut self, id: i64) {
        self.track(id);
        self.latest = Some(id);
    }

    pub(in crate::game_server::bots::living_world) fn tracking(&self) -> bool {
        !self.queue.is_empty()
    }

    pub(in crate::game_server::bots::living_world) fn pending(&self) -> bool {
        self.latest.is_some()
    }

    pub(in crate::game_server::bots::living_world) fn accepting(&self) -> bool {
        !self.disabled
    }

    pub(in crate::game_server::bots::living_world) fn track(&mut self, id: i64) {
        if self.ids.insert(id) {
            self.queue.push_back(id);
        }
    }
    fn page(&mut self) -> Vec<i64> {
        let mut ids = Vec::with_capacity(self.queue.len().min(OWNERS));
        for _ in 0..self.queue.len().min(OWNERS) {
            let Some(id) = self.queue.pop_front() else {
                break;
            };
            self.ids.remove(&id);
            if self.latest == Some(id) {
                self.latest = None;
            }
            ids.push(id);
        }
        ids
    }
}

impl LivingWorld {
    /// Disabling automated parties must not leave a solo hunter waiting
    /// indefinitely, or count a cancellation as a fulfilled order.
    pub(in crate::game_server::bots::living_world) fn material_mode(&mut self, enabled: bool) {
        self.material_index.disabled = !enabled;
        if enabled {
            return;
        }
        for id in self.material_index.page() {
            self.material_index.searches.remove(&id);
            let Some(&slot) = self.by_id.get(&id) else {
                continue;
            };
            if self.bots[slot].material_team() {
                self.detach_bot_from_party(slot);
            }
            let b = &mut self.bots[slot];
            b.extra_stats.remove(SHARE);
            clear(b);
            self.link_snapshot(id);
        }
    }

    fn validate_owner(&mut self, w: &LoadedWorldData, i: usize) -> Option<String> {
        let b = &self.bots[i];
        let need = held(b)?;
        let key = need["spotId"].as_str()?;
        let project = Project::read(w, b)?;
        if !matches_goal(need, project) || need["amount"].as_i64()? <= 0 {
            return None;
        }
        let (stored, price) = self.suppliers.material_progress(w, b, project)?;
        let left = project.remaining(b, stored, None);
        if left <= 0 || price.is_some_and(|(n, _)| n >= left) {
            return None;
        }
        let (rows, _) = self.sources.camps(
            w,
            &self.spots,
            project.item,
            b.level,
            b.spoiler(w).is_some(),
        );
        rows.iter()
            .any(|s| {
                s.spot_id == key
                    && need["npcId"] == s.npc_id as u32
                    && need["sourceKind"] == s.source_kind
            })
            .then(|| key.to_owned())
    }

    fn sign(
        &mut self,
        w: &LoadedWorldData,
        team: &[usize],
        owners: usize,
        key: &str,
        now: i64,
    ) -> bool {
        let Some(gate) = Roster::new(w, team.iter().map(|&i| &self.bots[i]), now) else {
            return false;
        };
        let mut quotas = [0; ALL];
        let mut first = None;
        for (j, &slot) in team[..owners].iter().enumerate() {
            let b = &self.bots[slot];
            let Some(r) = held(b) else {
                return false;
            };
            let Some(npc) = number(&r["npcId"]) else {
                return false;
            };
            let Some(s) = spot(self, key, npc) else {
                return false;
            };
            if !admitted(self, &gate, s) {
                self.work.material_pull_refusals += 1;
                return false;
            }
            if !team.iter().all(|&i| allowed(self, &self.bots[i], s, true)) {
                self.work.material_location_refusals += 1;
                return false;
            }
            if first.is_none() {
                first = Some(s.key.clone());
            }
            let Some(p) = Project::read(w, b) else {
                return false;
            };
            let Some((stored, _)) = self.suppliers.material_progress(w, b, p) else {
                return false;
            };
            quotas[j] = p
                .remaining(b, stored, None)
                .min(r["amount"].as_i64().unwrap_or(0));
            if quotas[j] <= 0 {
                return false;
            }
        }
        let Some(target) = first
            .as_ref()
            .and_then(|k| self.hunt_index.saved(&self.spots, k))
        else {
            return false;
        };
        let Some(seq) = self.party_seq.checked_add(1) else {
            return false;
        };
        self.party_seq = seq;
        let id = format!("native_party_{seq}");
        let members: Vec<_> = team.iter().map(|&i| self.bots[i].id).collect();
        for (rank, &i) in team.iter().enumerate() {
            let b = &mut self.bots[i];
            b.party_id = Some(id.clone());
            b.extra_stats.insert(ORDER.into(), json!(rank));
            let mut share = json!({"partyId":id,"members":members,"spotId":key,"cursor":0,"collected":0,"quota":quotas[rank],"fightsWon":0});
            if rank < owners {
                let r = held(b).expect("member has a reserved order");
                for k in ["targetId", "itemId", "requiredTotal", "npcId", "sourceKind"] {
                    share[k] = r[k].clone();
                }
            }
            b.extra_stats.insert(SHARE.into(), share);
            if b.spot_id != target.key {
                economy::travel_to_field(b, target, now);
            }
            self.party_slots.insert(b.id, self.parties.len());
            self.material_index.track(b.id);
        }
        for &m in &members {
            self.link_snapshot(m);
        }
        self.trace.formed(&id, &members, "materials");
        self.parties.push(SimParty { id, members });
        self.work.material_parties += 1;
        true
    }

    pub(in crate::game_server::bots::living_world) fn assemble_materials(
        &mut self,
        w: &LoadedWorldData,
        size: u8,
        now: i64,
    ) {
        let limit = usize::from(size).min(ALL);
        if self.material_index.queue.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        let mut groups = Vec::<(String, Vec<usize>)>::new();
        let mut room = TEAMS;
        for id in self.material_index.page() {
            let search = self.material_index.searches.remove(&id);
            let Some(&i) = self.by_id.get(&id) else {
                continue;
            };
            if search
                && limit >= 2
                && !self.material_index.disabled
                && free(self, i, now)
                && !self.bots[i].material_request()
                && self.suppliers.ready_for_project(w, &self.bots[i])
            {
                if room == 0 {
                    self.material_index.freed(&self.bots[i]);
                    continue;
                }
                self.review_material(w, i, now, false, &mut room);
            }
            if self.bots[i].extra_stats.contains_key(SHARE) {
                self.review_contract(w, i, now, &mut seen);
            }
            let b = &self.bots[i];
            let open = held(b).is_some_and(|v| v["status"] == "open");
            if b.extra_stats.contains_key(SHARE) || open {
                self.material_index.track(id);
            }
            if limit < 2 || !open || !free(self, i, now) {
                continue;
            }
            if let Some(key) = self.validate_owner(w, i) {
                // Keep the page's arrival order, including under the group
                // cap. An alphabetically early field is never privileged.
                if let Some((_, pool)) = groups.iter_mut().find(|(k, _)| *k == key) {
                    pool.push(i);
                } else {
                    groups.push((key, vec![i]));
                }
            } else {
                self.work.material_stale_requests += 1;
                clear(&mut self.bots[i]);
            }
        }
        if groups.is_empty() {
            return;
        }
        let list = supports(self, now);
        let mut remaining = TEAMS;
        for (key, slots) in groups {
            let mut pool = slots;
            while !pool.is_empty() && remaining > 0 {
                remaining -= 1;
                let rows: Vec<_> = pool
                    .iter()
                    .map(|&i| {
                        let b = &self.bots[i];
                        policy::SelectCoreCandidate {
                            character_id: b.id as f64,
                            eligible: b.party_id.is_none(),
                            is_open_material: true,
                            spot_id: Some(key.clone()),
                            level: b.level.into(),
                        }
                    })
                    .collect();
                let chosen = policy::craft_party_select_core_indices(
                    &rows,
                    DEFAULT_LEVEL_RANGE,
                    limit as f64,
                );
                let core: Vec<_> = chosen
                    .core_indices
                    .iter()
                    .map(|&i| pool[i as usize])
                    .collect();
                if core.is_empty() {
                    break;
                }
                pool.retain(|i| !core.contains(i));
                let ready = if let Some(team) = assemble(w, self, &core, &list, limit, now) {
                    self.sign(w, &team, core.len(), &key, now)
                } else {
                    self.work.material_roster_misses += 1;
                    false
                };
                if !ready {
                    self.work.material_misses += 1;
                    for slot in core {
                        retry(&mut self.bots[slot], now);
                    }
                }
            }
            // Finish this finite batch on subsequent frames. Previously
            // signed contracts still get their turn at the head of the FIFO.
            if remaining == 0 {
                for i in pool {
                    self.material_index.announce(self.bots[i].id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_late_request_survives_a_full_page_of_established_parties() {
        let mut r = Register::default();
        for i in 1..=OWNERS as i64 {
            r.track(i);
        }
        r.announce(900);
        r.announce(900);
        for id in r.page() {
            r.track(id);
        }
        assert!(r.pending());
        let page = r.page();
        assert_eq!(page[0], 900);
        assert_eq!(page.iter().filter(|&&i| i == 900).count(), 1);
        assert!(!r.pending());
    }
}
