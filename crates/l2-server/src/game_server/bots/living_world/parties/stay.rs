//! Ordinary hunting parties own their membership transitions. Leave at
//! a combat boundary, never from a worker or in the middle of a cast.
use super::*;
// Only the bot's willingness to stay uses the JS squared-level curve.
// C4 reward distribution still credits every participating character.
use l2_bot_party_core::raid_policy::valid_reward_member_indexes;
use l2_bot_party_core::stay::{self, Bag, Bridge, Decision, Facts, Leave};

const EXIT: &str = "nativePartyExit";

fn needs_party(b: &BotState) -> bool {
    b.extra_stats
        .get("equipmentPlan")
        .is_some_and(|v| v["partyNeed"] == "required" || v["requiresParty"] == true)
}

fn required(b: &BotState) -> bool {
    b.extra_stats.get("partyRequest").is_some_and(|p| {
        p["priority"] == "required"
            && p["status"] == "open"
            && p["materialParty"] != true
            && p["clanGoalKey"].is_null()
    })
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn ordinary_party(&self) -> bool {
        self.party_id
            .as_ref()
            .is_some_and(|p| p.starts_with("native_party_"))
            && !self.material_team()
            && !self.clan_duty()
            && !self.on_ambition()
            && self.observing_raid.is_none()
            && !self.war_patrol()
            && !grounds::earning::commanded(self)
    }

    pub(in crate::game_server::bots::living_world) fn prefers_solo(&self, now: i64) -> bool {
        self.extra_stats.get(EXIT).is_some_and(|v| {
            v["reason"] == "solo_sooner"
                && v["level"] == self.level
                && v["classId"] == self.class_id
                && v["spotId"] == self.spot_id
                && v["at"].as_i64().is_some_and(|t| {
                    (0..l2_bot_party_core::hunt_combat::MAX_AGE_MS as i64)
                        .contains(&now.saturating_sub(t))
                })
        })
    }

    pub(super) fn free_after_pull(&self) -> bool {
        self.phase == "cold"
            && self.activity == "hunting"
            && self.hp > 0.
            && !self.dead
            && self.errand.is_none()
            && self.kill_progress == 0.
            && self.hunt.as_ref().is_none_or(|m| !m.engaged())
    }
}

impl LivingWorld {
    fn release_hunter(&mut self, slot: usize, d: Decision, destination: Option<&str>, now: i64) {
        let b = &self.bots[slot];
        let Some(id) = b.party_id.clone() else {
            return;
        };
        let members = self.hunting_party(b.id).unwrap_or_default().to_vec();
        self.detach_bot_from_party(slot);
        let b = &mut self.bots[slot];
        b.extra_stats.remove(ORDER);
        b.extra_stats.remove("partyNeedEnded");
        b.extra_stats.insert(
            EXIT.into(),
            json!({"partyId":id,"at":now,"reason":d.reason(),
            "level":b.level,"classId":b.class_id,"spotId":destination}),
        );
        match d {
            Decision::Trip => self.work.party_bag_trips += 1,
            Decision::Leave(Leave::SoloSooner) => self.work.party_solo_exits += 1,
            Decision::Leave(Leave::Bridge(_)) => self.work.party_gear_exits += 1,
            Decision::Leave(Leave::ObjectiveComplete) => self.work.party_objective_exits += 1,
            Decision::Leave(Leave::Outleveled) => self.work.party_xp_exits += 1,
            Decision::Stay => unreachable!(),
        }
        // Persist the released place and the surviving roster together.
        for id in members {
            self.link_snapshot(id);
        }
    }

    /// The caller has actually booked the paid walk. Failed routes, a
    /// counter that closed or a depleted wallet must leave the roster intact.
    pub(in crate::game_server::bots::living_world) fn departure_stay(
        &mut self,
        slot: usize,
        bag: Bag,
        bridge: Option<Bridge>,
        now: i64,
    ) {
        let b = &self.bots[slot];
        if !b.ordinary_party() || b.phase != "cold" || self.hunting_party(b.id).is_none() {
            return;
        }
        let d = Facts {
            dead: b.dead || b.hp <= 0.,
            bridge,
            bag,
            ..Default::default()
        }
        .decide(|| false);
        if d != Decision::Stay {
            let b = &mut self.bots[slot];
            if bag != Bag::Free {
                b.signal(&mut self.trace, situations::Event::BagFull, now);
            }
            if b.decisions.mind.woken & situations::STAY != 0 {
                b.decided(
                    &mut self.trace,
                    situations::STAY,
                    "party_trip",
                    |b| json!({"answer":d.reason(),"party":b.party_id}),
                );
            }
            self.release_hunter(slot, d, None, now);
        }
    }

    /// A stronger member can exclude a peer who did not level this round.
    /// Raise for the affected peer, even if it is still fighting or visible.
    pub(in crate::game_server::bots::living_world) fn party_levels_changed(
        &mut self,
        slot: usize,
        now: i64,
        due: &mut Vec<usize>,
    ) {
        let Some(ids) = self.hunting_party(self.bots[slot].id) else {
            return;
        };
        let mut levels = [0.; BACKGROUND_PARTY_LIMIT];
        let mut slots = [0; BACKGROUND_PARTY_LIMIT];
        let n = ids.len();
        if !(2..=levels.len()).contains(&n) {
            return;
        }
        for (pos, &id) in ids.iter().enumerate() {
            let Some(&i) = self.by_id.get(&id) else {
                return;
            };
            if self.bots[i].party_id != self.bots[slot].party_id {
                return;
            }
            slots[pos] = i;
            levels[pos] = self.bots[i].level as f64;
        }
        let valid = valid_reward_member_indexes(&levels[..n]);
        for (pos, &i) in slots[..n].iter().enumerate() {
            let b = &mut self.bots[i];
            if valid.contains(&pos) {
                b.extra_stats.remove("partyOutleveled");
            } else if b.extra_stats.get("partyOutleveled").and_then(Value::as_u64) != Some(1) {
                b.extra_stats.insert("partyOutleveled".into(), 1.into());
                b.signal(&mut self.trace, situations::Event::PartyOutleveled, now);
                due.push(i);
            }
        }
    }

    pub(in crate::game_server::bots::living_world) fn review_stay(
        &mut self,
        w: &LoadedWorldData,
        slot: usize,
        now: i64,
        cap: u32,
    ) {
        let b = &self.bots[slot];
        if b.on_equipment_call()
            || !b.free_after_pull()
            || !b.ordinary_party()
            || self.bot_visibility.is_tracked(b.id)
            || self.services.booked(b.id)
            || b.order_wait_until_ms > now
            || b.risk.evacuating
        {
            return;
        }
        let Some(ids) = self.hunting_party(b.id) else {
            return;
        };
        let mut levels = [0.; BACKGROUND_PARTY_LIMIT];
        if !(2..=levels.len()).contains(&ids.len()) {
            return;
        }
        let mut required_count = 0;
        let mut objective = false;
        let mut my_index = None;
        for (pos, &id) in ids.iter().enumerate() {
            let Some(&i) = self.by_id.get(&id) else {
                return;
            };
            let p = &self.bots[i];
            if !p.free_after_pull() || !p.ordinary_party() || self.bot_visibility.is_tracked(id) {
                return;
            }
            if i == slot {
                my_index = Some(pos);
            }
            levels[pos] = f64::from(p.level);
            required_count += usize::from(needs_party(p));
            objective |= required(p);
        }
        let Some(index) = my_index else {
            return;
        };
        let eligible = valid_reward_member_indexes(&levels[..ids.len()]);
        let complete = objective
            && required_count >= 2
            && stay::need_ended(
                b.extra_stats.get("partyNeedEnded").and_then(Value::as_str),
                b.party_id.as_deref(),
                needs_party(b),
            );
        if eligible.contains(&index) && !complete && b.decisions.mind.woken & situations::STAY == 0
        {
            return;
        }
        let mut goal = None;
        let decision = Facts {
            outleveled: !eligible.contains(&index),
            objective_complete: complete,
            ..Default::default()
        }
        .decide(|| {
            let next = w
                .static_world
                .experience()
                .exp_for_level((b.level + 1).max(1) as u32)
                .map(|n| n as f64);
            let Some(key) = b.party_evidence(now, ids, cap as i32, next) else {
                return false;
            };
            let Some(dest) = self.hunt_index.saved(&self.spots, &key) else {
                return false;
            };
            if !dest.habitat.ground.allows_roster(b, false)
                || !b.risk.permits(&self.hunt_index, &self.spots, b.level, dest)
                || self.contests.holds.repels(b, dest, self.held_from(b))
            {
                return false;
            }
            goal = Some(key);
            true
        });
        if !eligible.contains(&index) {
            self.bots[slot].signal(&mut self.trace, situations::Event::PartyOutleveled, now);
        }
        if complete {
            self.bots[slot].signal(&mut self.trace, situations::Event::NeedEnded, now);
        }
        self.work.party_stay_reviews += 1;
        self.bots[slot].decided(
            &mut self.trace,
            situations::STAY,
            "party_review",
            |b| json!({"party":b.party_id,"answer":decision.reason()}),
        );
        if decision == Decision::Stay {
            return;
        }
        self.release_hunter(slot, decision, goal.as_deref(), now);
        let b = &mut self.bots[slot];
        if let Some(key) = goal.and_then(|key| self.hunt_index.saved(&self.spots, &key)) {
            if key.key != b.spot_id {
                economy::travel_to_field(b, key, now);
            }
        } else {
            b.next_review_ms = now;
        }
    }
}

#[cfg(test)]
mod tests;
