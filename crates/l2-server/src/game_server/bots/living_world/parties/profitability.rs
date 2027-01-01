//! Only ordinary autonomous hunts compete with solo work. Explicit jobs,
//! human parties, raids and paid arrangements retain their own lifecycle.
use super::super::grounds::earning::party::{Hunter, score};
use super::*;

type Plan = (Vec<i64>, Option<String>);

fn friends(team: &[Hunter<'_>], now: i64) -> bool {
    let [a, b] = team else {
        return false;
    };
    a.bot.friendship(b.bot.id, now).2 && b.bot.friendship(a.bot.id, now).2
}

fn ordinary(b: &BotState) -> bool {
    !b.direct_hunt()
        && !b.material_request()
        && !b.on_equipment_call()
        && !b.has_escrow()
        && !b.party_id.as_ref().is_some_and(|id| {
            b.extra_stats
                .get("nativeClanHelpParty")
                .and_then(Value::as_str)
                == Some(id.as_str())
        })
        && !b.clan_duty()
        && !b.on_ambition()
        && !b.material_team()
        && b.observing_raid.is_none()
        && !super::super::grounds::earning::commanded(b)
        && !b
            .extra_stats
            .get("partyRequest")
            .is_some_and(|p| p["status"] == "open" && p["priority"] == "required")
}

impl LivingWorld {
    fn hunters<'a>(
        &'a self,
        w: &LoadedWorldData,
        ids: &[i64],
        now: i64,
    ) -> Option<Vec<Hunter<'a>>> {
        ids.iter()
            .map(|id| Hunter::new(self, w, &self.bots[*self.by_id.get(id)?], now))
            .collect()
    }

    // Only compare spawns in the same field. No cross-map shortcuts or
    // unbounded world scans. Keep the current prey on a marginal gain.
    fn worthwhile<'a>(
        &'a self,
        w: &LoadedWorldData,
        team: &[Hunter<'_>],
        now: i64,
        existing: Option<&SimParty>,
    ) -> Option<&'a BotSpot> {
        let leader = team.first()?.bot;
        let current = self.hunt_index.saved(&self.spots, &leader.spot_id)?;
        let social = friends(team, now);
        let assess = |s: &BotSpot| {
            if team.iter().any(|h| {
                self.contests.holds.repels(h.bot, s, self.held_from(h.bot))
                    || existing.is_some_and(|p| {
                        h.bot
                            .risk
                            .party_avoids_room(p, &self.hunt_index, &self.spots, s)
                    })
            }) {
                return None;
            }
            score(self, w, team, s, social, existing.is_some(), now)
        };
        let mut best = assess(current).map(|v| (v * 1.12, current));
        for s in self
            .hunt_index
            .arrivals(&self.spots, &leader.spot_id)
            .filter(|s| {
                s.npc_id != current.npc_id
                    && s.npc_exp > current.npc_exp
                    && s.z.abs_diff(current.z) <= 160
                    && s.habitat.production > 0.
                    && team.iter().all(|h| {
                        s.npc_level <= f64::from(h.bot.level + 3) && !h.bot.risk.avoids(&s.key)
                    })
            })
            .take(5)
        {
            if let Some(v) = assess(s)
                && best.is_none_or(|(old, _)| v > old)
            {
                best = Some((v, s));
            }
        }
        best.map(|(_, s)| s)
    }

    // Composition supplies a preference order, not a mandate to fill every
    // slot. Reuse the unused tail, rechecking level/clan for the new leader.
    pub(super) fn profitable_hunts(
        &self,
        w: &LoadedWorldData,
        proposals: Vec<Vec<i64>>,
        now: i64,
    ) -> Vec<Plan> {
        let mut accepted = Vec::new();
        for ids in proposals {
            let Some(team) = self.hunters(w, &ids, now) else {
                // Catalog-free worlds have no basis for a new economic verdict.
                if self.spots.is_empty() {
                    accepted.push((ids, None));
                }
                continue;
            };
            let mut at = 0;
            while at + 1 < team.len() {
                let leader = team[at].bot;
                let mut used = 1;
                for end in at + 2..=team.len() {
                    let peer = team[end - 1].bot;
                    if leader.level.abs_diff(peer.level) > DEFAULT_LEVEL_RANGE as u32
                        || (leader.clan_id != 0 && leader.clan_id != peer.clan_id)
                    {
                        break;
                    }
                    if let Some(dest) = self.worthwhile(w, &team[at..end], now, None) {
                        accepted.push((ids[at..end].to_vec(), Some(dest.key.clone())));
                        used = end - at;
                        break;
                    }
                }
                at += used;
            }
        }
        accepted
    }

    // Hot offers are for the actual contested mob; don't divert the group
    // mid-fight. A team that is already sufficient needn't grow further.
    pub(in crate::game_server::bots) fn profitable_join(
        &self,
        w: &LoadedWorldData,
        a: &[i64],
        b: &[i64],
        npc: u32,
        now: i64,
    ) -> bool {
        let (first, second) = if b.len() > 1 { (b, a) } else { (a, b) };
        if second.len() != 1 || !(1..=8).contains(&first.len()) {
            return false;
        }
        let ids: Vec<_> = first.iter().chain(second).copied().collect();
        let Some(leader) = self.by_id.get(&ids[0]).map(|&i| &self.bots[i]) else {
            return false;
        };
        let Some(current) = self.hunt_index.saved(&self.spots, &leader.spot_id) else {
            return false;
        };
        let spot = if current.npc_id == npc {
            // Some catalog-free worlds only have an ad hoc combat anchor.
            if current.habitat.field == 0 && self.earning_index.opponent(npc).is_none() {
                return true;
            }
            current
        } else {
            let Some(s) = self
                .hunt_index
                .arrivals(&self.spots, &leader.spot_id)
                .find(|s| s.npc_id == npc)
            else {
                return false;
            };
            s
        };
        let Some(team) = self.hunters(w, &ids, now) else {
            return false;
        };
        if first.len() > 1 && score(self, w, &team[..first.len()], spot, false, true, now).is_some()
        {
            return false;
        }
        score(self, w, &team, spot, friends(&team, now), false, now).is_some()
    }

    // Review between pulls only. Do not leave a hunter alone on a field
    // they cannot survive. Re-form smaller parties via normal admission.
    pub(super) fn review_hunt_returns(&mut self, w: &LoadedWorldData, now: i64) {
        let mut reviewed = 0;
        let mut release = Vec::new();
        let mut moves = Vec::new();
        for party in &self.parties {
            if party.members.iter().any(|id| {
                let b = &self.bots[self.by_id[id]];
                !b.ordinary_party()
                    || !ordinary(b)
                    || !b.free_after_pull()
                    || b.risk.evacuating
                    || b.order_wait_until_ms > now
                    || self.services.booked(*id)
                    || self.bot_visibility.is_tracked(*id)
            }) {
                continue;
            }
            let Some(team) = self.hunters(w, &party.members, now) else {
                continue;
            };
            reviewed += 1;
            // Only release a tail that has a safe solo route. Keep the
            // original party ID, leader and loot order for the survivors.
            let required = team
                .iter()
                .rposition(|h| !h.can_leave(self, w, now))
                .map_or(0, |i| i + 1);
            let mut keep = team.len();
            let mut dest = None;
            for n in required.max(2)..=team.len() {
                if let Some(s) = self.worthwhile(w, &team[..n], now, Some(party)) {
                    keep = n;
                    dest = Some(s);
                    break;
                }
            }
            if dest.is_none() && required == 0 {
                keep = 0;
            }
            if keep < team.len() {
                release.push((party.members.clone(), keep));
            }
            if let Some(s) = dest
                && s.key != team[0].bot.spot_id
            {
                moves.push((party.members[..keep].to_vec(), s.key.clone()));
            }
        }
        self.work.party_forecast_reviews += reviewed;
        for (members, keep) in release {
            for &id in &members[keep..] {
                let slot = self.by_id[&id];
                self.detach_bot_from_party(slot);
                self.bots[slot].extra_stats.remove(ORDER);
                self.work.party_forecast_released += 1;
            }
            for id in members {
                self.link_snapshot(id);
            }
        }
        for (members, key) in moves {
            if let Some(dest) = self.hunt_index.saved(&self.spots, &key) {
                for &id in &members {
                    economy::travel_to_field(&mut self.bots[self.by_id[&id]], dest, now);
                }
                self.work.party_forecast_redirects += 1;
                for id in members {
                    self.link_snapshot(id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::grounds::earning::Index;
    use super::*;
    use crate::game_server::{bots::hunting_spots::Ground, tests::TempDirGuard};
    use l2_cold_world_core::rates::RateProfile;

    #[test]
    fn ordinary_hunts_reject_trivial_stacks_preserve_jobs_and_stop_at_a_pair() {
        let w = Arc::new(
            LoadedWorldData::load_from_dir(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            )
            .unwrap(),
        );
        let tmp = TempDirGuard::new("hunt-returns");
        let mut store = WorldStore::open(&tmp.path.join("r.sqlite")).unwrap().0;
        store.set_world_data(std::sync::Arc::clone(&w));
        let store = Arc::new(Mutex::new(store));
        let now = 50_000;
        let mut l = LivingWorld::default();
        l.last_tick_ms = now;
        l.suppliers = economy::Suppliers::build(&w);
        let spots = build_spots(&w);
        let mut easy = spots.iter().find(|s| s.npc_id == 545).unwrap().clone();
        easy.key = "native_spot_545_0".into();
        easy.habitat.pulls = None;
        l.spots = vec![easy.clone()];
        l.hunt_index = HuntingSpots::build(&l.spots, 78);
        l.earning_index = Index::build(&w, &l.spots, RateProfile::default());
        let mut b = make_bot_with_class(
            &w,
            &[],
            &store,
            250,
            "human",
            9,
            Some(5),
            now,
            78,
            Some(0),
            None,
            None,
        )
        .unwrap();
        b.phase = "cold".into();
        b.activity = "hunting".into();
        b.merchant_title = None;
        b.party_id = None;
        b.clan_id = 0;
        sync_bot_spot_location(&mut b, &easy, true);
        let ids = vec![1, 2, 3, 4, 5];
        for &id in &ids {
            b.id = id;
            l.add_bot(b.clone());
        }
        let propose = |l: &LivingWorld| l.profitable_hunts(&w, vec![ids.clone()], now);
        assert!(propose(&l).is_empty());
        assert!(!l.profitable_join(&w, &[1], &[2], 545, now));
        l.commit_rosters(vec![(ids.clone(), None)]);
        l.bots[0].phase = "hot".into();
        l.review_hunt_returns(&w, now);
        assert_eq!(l.parties.len(), 1);
        l.bots[0].phase = "cold".into();
        l.bots[1].kill_progress = 0.5;
        l.review_hunt_returns(&w, now);
        assert_eq!(l.parties.len(), 1);
        l.bots[1].kill_progress = 0.;
        l.bots[2].extra_stats.insert(
            "partyRequest".into(),
            json!({"priority":"required","status":"open"}),
        );
        l.review_hunt_returns(&w, now);
        assert_eq!(l.parties.len(), 1);
        l.bots[2].extra_stats.remove("partyRequest");
        l.review_hunt_returns(&w, now);
        assert!(l.parties.is_empty());
        assert!(l.bots.iter().all(|b| b.party_id.is_none()));
        for (i, peer) in [(0, 2), (1, 1)] {
            l.bots[i].remember(peer, Interaction::Healed, false, now);
            l.bots[i].remember(peer, Interaction::Resurrected, false, now);
        }
        assert!(l.profitable_join(&w, &[1], &[2], 545, now));
        assert!(!l.profitable_join(&w, &[1, 2], &[3], 545, now));
        for b in &mut l.bots {
            b.relations = None;
        }

        // A nearby richer species on the same field beats splitting Keltirs.
        let mut better = spots.iter().find(|s| s.npc_id == 120).unwrap().clone();
        better.key = "native_spot_120_1".into();
        better.habitat = easy.habitat.clone();
        better.habitat.ground = Ground::for_area("catacomb_trial", 5, 15);
        better.z = easy.z;
        better.npc_exp = easy.npc_exp * 50.;
        l.spots.push(better.clone());
        l.hunt_index = HuntingSpots::build(&l.spots, 78);
        l.earning_index = Index::build(&w, &l.spots, RateProfile::default());
        let plans = propose(&l);
        assert_eq!(plans.len(), 2, "{plans:?}");
        assert!(
            plans
                .iter()
                .all(|(ids, key)| ids.len() == 2 && key.as_ref() == Some(&better.key))
        );
        l.commit_rosters(vec![(ids.clone(), None)]);
        let original = l.bots[0].party_id.clone();
        l.review_hunt_returns(&w, now);
        assert_eq!(l.hunting_party(1), Some(&ids[..2]));
        assert_eq!(l.bots[0].party_id, original);
        assert_eq!(l.bots[1].spot_id, better.key);
        assert!(l.bots[2..].iter().all(|b| b.party_id.is_none()));
        l.detach_bot_from_party(0);
        for b in &mut l.bots {
            b.errand = None;
            b.activity = "hunting".into();
            sync_bot_spot_location(b, &easy, true);
        }
        l.spots.truncate(1);
        l.hunt_index = HuntingSpots::build(&l.spots, 78);
        l.spots[0].habitat.ground = Ground::for_area("catacomb_trial", 5, 15);
        let plans = propose(&l);
        assert_eq!(plans.len(), 2);
        assert!(plans.iter().all(|(ids, _)| ids.len() == 2));
        l.commit_rosters(vec![(ids.clone(), None)]);
        l.review_hunt_returns(&w, now);
        assert_eq!(l.hunting_party(1), Some(&ids[..]));
    }
}
