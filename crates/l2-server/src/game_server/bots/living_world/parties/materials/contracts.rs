//! A contract is checkpointed with the party pointers on the members.
//! One owner per need, one receipt per physical stack. Never move a live
//! actor or clear a paid spell to satisfy a background route change.
use super::*;

impl BotState {
    pub(in crate::game_server::bots::living_world) fn material_balance(
        &self,
        w: &LoadedWorldData,
    ) -> i64 {
        let Some(r) = self.extra_stats.get(SHARE) else {
            return 0;
        };
        let Some(p) = Project::read(w, self) else {
            return 0;
        };
        if !matches_goal(r, p) {
            return 0;
        }
        let stored = self
            .warehouse
            .as_ref()
            .filter(|v| !v.split.contains(&p.item))
            .and_then(|v| v.stacks.get(&p.item))
            .copied()
            .unwrap_or(0);
        p.remaining(
            self,
            stored,
            Some((
                r["quota"].as_i64().unwrap_or(0),
                r["collected"].as_i64().unwrap_or(0),
            )),
        )
    }
}

fn outstanding(l: &LivingWorld, w: &LoadedWorldData, team: &[usize]) -> Vec<usize> {
    team.iter()
        .copied()
        .filter(|&i| l.bots[i].material_balance(w) > 0)
        .collect()
}

impl LivingWorld {
    fn close_contract(&mut self, w: &LoadedWorldData, team: &[usize], id: &str, now: i64) {
        let mut missing = false;
        for &i in team {
            let b = &mut self.bots[i];
            if b.extra_stats.get(SHARE).is_none_or(|v| v["partyId"] != id) {
                continue;
            }
            let left = b.material_balance(w);
            let old = b.extra_stats.remove(SHARE).expect("party share was initialized");
            if left > 0 {
                missing = true;
                if let Some(r) = b.extra_stats.get_mut(REQUEST) {
                    r["amount"] = json!(left);
                }
                retry(b, now);
            } else if old["quota"].as_i64().is_some_and(|q| q > 0) {
                clear(b);
                b.next_review_ms = now;
            }
            let who = b.id;
            if b.party_id.as_deref() == Some(id) {
                self.detach_bot_from_party(i);
            }
            self.link_snapshot(who);
        }
        self.work.material_releases += 1;
        self.work.material_completed += u64::from(!missing);
    }

    fn contract_roster(&self, slot: usize) -> Option<(String, Vec<usize>)> {
        let share = self.bots[slot].extra_stats.get(SHARE)?;
        let id = share["partyId"].as_str()?;
        if !id.starts_with("native_party_") {
            return None;
        }
        let ids = share["members"].as_array()?;
        if !(2..=5).contains(&ids.len()) {
            return None;
        }
        let mut team = vec![];
        for entry in ids {
            if let Some(&i) = entry.as_i64().and_then(|id| self.by_id.get(&id))
                && !team.contains(&i)
            {
                team.push(i);
            }
        }
        team.contains(&slot).then(|| (id.to_owned(), team))
    }

    pub(in crate::game_server::bots::living_world) fn review_contract(
        &mut self,
        w: &LoadedWorldData,
        slot: usize,
        now: i64,
        seen: &mut HashSet<String>,
    ) {
        let Some((id, team)) = self.contract_roster(slot) else {
            let b = &mut self.bots[slot];
            b.extra_stats.remove(SHARE);
            retry(b, now);
            return;
        };
        if !seen.insert(id.clone()) {
            return;
        }
        let together = team.len() >= 2
            && self.hunting_party(self.bots[slot].id).is_some_and(|ids| {
                ids.iter()
                    .copied()
                    .eq(team.iter().map(|&i| self.bots[i].id))
            })
            && team.iter().all(|&i| {
                self.bots[i].material_team()
                    && self.bots[i].party_id.as_deref() == Some(id.as_str())
            });
        if !together {
            self.close_contract(w, &team, &id, now);
            return;
        }
        // Surviving members do not break an agreement on a temporary death,
        // on a resupply trip or while someone's target is still in combat.
        if team.iter().any(|&i| !usable(self, &self.bots[i])) {
            return;
        }
        if self.bots[slot].extra_stats[SHARE]["evacuating"] == true
            || outstanding(self, w, &team).is_empty()
        {
            self.close_contract(w, &team, &id, now);
            return;
        }
        self.material_target(w, &team, now);
    }

    // One turn per completed encounter, even if a leader and its minions
    // produced several corpses. Keep the previous target through a cast.
    pub(in crate::game_server::bots) fn won_material_fight(&mut self, slot: usize) {
        if !self.bots[slot].material_team() {
            return;
        }
        let Some(&index) = self.party_slots.get(&self.bots[slot].id) else {
            return;
        };
        let Some(team) = self.parties.get(index) else {
            return;
        };
        for id in &team.members {
            let Some(&i) = self.by_id.get(id) else {
                continue;
            };
            if let Some(r) = self.bots[i].extra_stats.get_mut(SHARE)
                && r["partyId"] == team.id
            {
                r["fightsWon"] = json!(
                    r["fightsWon"]
                        .as_u64()
                        .unwrap_or_default()
                        .saturating_add(1)
                );
            }
        }
    }

    fn next_material_npc(
        &self,
        w: &LoadedWorldData,
        team: impl Iterator<Item = usize>,
    ) -> Option<u32> {
        let mut ids = [0.; 5];
        let mut n = 0;
        let mut wins = None;
        for i in team.take(5) {
            let b = &self.bots[i];
            if !b.material_team() {
                return None;
            }
            let r = &b.extra_stats[SHARE];
            wins = wins.or_else(|| r["fightsWon"].as_f64());
            if b.material_balance(w) > 0 {
                ids[n] = f64::from(number(&r["npcId"])?);
                n += 1;
            }
        }
        (n > 0).then(|| {
            policy::craft_party_target_npc(false, 0., ids[0], &ids[..n], wins.unwrap_or_default())
                as u32
        })
    }

    pub(in crate::game_server::bots) fn preferred_prey(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
    ) -> u32 {
        if !b.material_team() {
            return b.mob_id;
        }
        self.hunting_party(b.id)
            .and_then(|ids| {
                self.next_material_npc(w, ids.iter().filter_map(|id| self.by_id.get(id).copied()))
            })
            .unwrap_or(b.mob_id)
    }

    pub(in crate::game_server::bots::living_world) fn material_target(
        &mut self,
        w: &LoadedWorldData,
        team: &[usize],
        now: i64,
    ) {
        let Some(&leader) = team.first() else {
            return;
        };
        let first = &self.bots[leader];
        if !first.material_team()
            || !team
                .iter()
                .all(|&i| usable(self, &self.bots[i]) && self.bots[i].party_id == first.party_id)
        {
            return;
        }
        let Some(npc) = self.next_material_npc(w, team.iter().copied()) else {
            return;
        };
        let Some(field) = first.extra_stats[SHARE]["spotId"].as_str() else {
            return;
        };
        let Some(dest) = spot(self, field, npc) else {
            return;
        };
        if !team
            .iter()
            .all(|&i| allowed(self, &self.bots[i], dest, true))
        {
            self.find_prey(w, leader, now);
            return;
        }
        if first.spot_id == dest.key {
            return;
        }
        let Some(dest) = self.hunt_index.saved(&self.spots, &dest.key) else {
            return;
        };
        for &i in team {
            let b = &mut self.bots[i];
            sync_bot_spot_location(b, dest, false);
            stop_bot_movement(b, now);
        }
        self.work.material_rotations += 1;
    }

    /// Only retarget when one permitted field supplies every outstanding
    /// ingredient and the actual party can defeat each requested species.
    pub(in crate::game_server::bots::living_world) fn reroute_materials(
        &mut self,
        w: &LoadedWorldData,
        team: &[usize],
        now: i64,
    ) -> bool {
        let Some(&leader) = team.first() else {
            return false;
        };
        if !self.bots[leader].material_team() || !team.iter().all(|&i| self.bots[i].material_team())
        {
            return false;
        }
        let owners = outstanding(self, w, team);
        if owners.is_empty() {
            return false;
        }
        let spoiler = team.iter().any(|&i| self.bots[i].spoiler(w).is_some());
        let mut choices = Vec::new();
        for &i in &owners {
            let b = &self.bots[i];
            let Some(p) = Project::read(w, b) else {
                return false;
            };
            choices.push(
                self.sources
                    .camps(w, &self.spots, p.item, b.level, spoiler)
                    .0,
            );
        }
        let Some(gate) = Roster::new(w, team.iter().map(|&i| &self.bots[i]), now) else {
            return false;
        };
        let old = &self.bots[leader].extra_stats[SHARE]["spotId"];
        for alt in choices[0].iter() {
            if *old == alt.spot_id {
                continue;
            }
            let Some(all) = choices
                .iter()
                .map(|options| options.iter().find(|r| r.spot_id == alt.spot_id))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            if !all.iter().all(|row| {
                spot(self, &row.spot_id, row.npc_id as u32).is_some_and(|s| {
                    admitted(self, &gate, s)
                        && team.iter().all(|&i| allowed(self, &self.bots[i], s, true))
                })
            }) {
                continue;
            }
            let Some(anchor) = spot(self, &alt.spot_id, alt.npc_id as u32) else {
                continue;
            };
            let Some(dest) = self.hunt_index.saved(&self.spots, &anchor.key) else {
                continue;
            };
            for &i in team {
                let b = &mut self.bots[i];
                let share = b.extra_stats.get_mut(SHARE).expect("party share was initialized");
                share["spotId"] = json!(alt.spot_id);
                if let Some(n) = owners.iter().position(|&s| s == i) {
                    let row = all[n];
                    share["npcId"] = json!(row.npc_id as u32);
                    share["sourceKind"] = json!(row.source_kind);
                    if let Some(r) = b.extra_stats.get_mut(REQUEST) {
                        r["spotId"] = json!(row.spot_id);
                        r["npcId"] = json!(row.npc_id as u32);
                        r["sourceKind"] = json!(row.source_kind);
                        r["objectiveKey"] = json!(format!("craft-material:{}", row.spot_id));
                    }
                }
                economy::travel_to_field(b, dest, now);
            }
            for &i in team {
                self.link_snapshot(self.bots[i].id);
            }
            self.work.material_retargets += 1;
            return true;
        }
        for &i in team {
            self.bots[i]
                .extra_stats
                .get_mut(SHARE)
                .expect("party share was initialized")["evacuating"] = json!(true);
            self.link_snapshot(self.bots[i].id);
        }
        self.work.material_evacuations += 1;
        false
    }
}
