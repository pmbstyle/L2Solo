//! B/A personal key-part contracts. Use the same ingredients and stock
//! as the workshop and the same pull admission as the fight. A wish can
//! be parked during a supply trip. It cannot grant an item or a victory.
use super::*;
use economy::Project;
use hunt::pulls::Roster;
use l2_bot_party_core::pop_planning_ext as policy;

const REQUEST: &str = "partyRequest";
const PLAN: &str = "equipmentPlan";

fn held(b: &BotState) -> Option<&Value> {
    b.extra_stats
        .get(REQUEST)
        .filter(|p| p["materialParty"] == true && p["clanGoalKey"].is_null())
}

fn clear(b: &mut BotState) {
    if held(b).is_some() {
        b.extra_stats.remove(REQUEST);
    }
}

fn matches_goal(v: &Value, goal: Project) -> bool {
    v["itemId"] == goal.item && v["targetId"] == goal.target && v["requiredTotal"] == goal.total
}

pub(super) fn usable(l: &LivingWorld, b: &BotState) -> bool {
    b.phase == "cold"
        && b.activity == "hunting"
        && b.errand.is_none()
        && b.karma == 0
        && b.hp > 0.
        && !b.dead
        && !b.clan_duty()
        && !b.on_ambition()
        && b.observing_raid.is_none()
        && !b.risk.evacuating
        && b.kill_progress == 0.
        && b.hunt.as_ref().is_none_or(|m| !m.engaged())
        && !grounds::earning::commanded(b)
        && !l.services.booked(b.id)
        && !l.bot_visibility.is_tracked(b.id)
        && !l.bot_visibility.is_retaliating(b.id)
        && crate::game_server::bots::chatter::adventurer(b)
}

pub(super) fn spot<'a>(l: &'a LivingWorld, key: &str, npc: u32) -> Option<&'a BotSpot> {
    let anchor = l.hunt_index.saved(&l.spots, key)?;
    if anchor.npc_id == npc {
        return Some(anchor);
    }
    l.hunt_index
        .arrivals(&l.spots, key)
        .find(|s| s.npc_id == npc)
}

pub(super) fn allowed(l: &LivingWorld, b: &BotState, s: &BotSpot, grouped: bool) -> bool {
    s.habitat.ground.allows_roster(b, grouped)
        && !l.contests.holds.repels(b, s, l.held_from(b))
        && b.risk.permits(&l.hunt_index, &l.spots, b.level, s)
}

pub(super) fn admitted(l: &LivingWorld, gate: &Roster, s: &BotSpot) -> bool {
    l.earning_index
        .opponent(s.npc_id)
        .is_some_and(|npc| gate.allows(npc, s.habitat.pulls.as_deref()))
}

impl LivingWorld {
    /// One opportunity per ordinary economic review. A supply shortage
    /// and an already executable order both take precedence.
    pub(in crate::game_server::bots::living_world) fn review_material(
        &mut self,
        w: &LoadedWorldData,
        i: usize,
        now: i64,
        busy: bool,
        room: &mut usize,
    ) -> bool {
        let b = &self.bots[i];
        if b.party_id.is_some()
            || *room == 0
            || !b.extra_stats.contains_key(PLAN) && held(b).is_none()
        {
            return false;
        }
        if b.extra_stats
            .get(REQUEST)
            .is_some_and(|r| !r.is_null() && held(b).is_none())
        {
            return false;
        }
        if !usable(self, b) {
            return false;
        }
        *room -= 1;
        let Some(goal) = Project::read(w, b) else {
            clear(&mut self.bots[i]);
            return false;
        };
        let Some((stored, quote)) = self.suppliers.material_progress(w, b, goal) else {
            clear(&mut self.bots[i]);
            return false;
        };
        let owned = b.spare(goal.item);
        let needed = goal.remaining(b, stored, None);
        if needed <= 0 {
            clear(&mut self.bots[i]);
            return false;
        }
        let held = held(b).filter(|v| matches_goal(v, goal));
        if busy {
            if let Some(key) = b
                .extra_stats
                .get("nativePurchase")
                .and_then(|p| p["stock"].as_str())
                && let Some(old) = held
                && policy::craft_party_supply_pause_eligible(&policy::SupplyPauseCheckInput {
                    held_status: old["status"].as_str().map(str::to_owned),
                    step_root_key: Some(key.into()),
                    has_party: false,
                    activity: Some(b.activity.clone()),
                    has_recipe: true,
                    has_clan_goal: false,
                    leveling_recovery: false,
                    plan_status: b.extra_stats[PLAN]["status"].as_str().map(str::to_owned),
                    remaining: needed as f64,
                    incoming: stored as f64,
                    required_total: goal.total as f64,
                    owned: owned as f64,
                })
            {
                let key = key.to_owned();
                let row = self.bots[i]
                    .extra_stats
                    .get_mut(REQUEST)
                    .expect("material request is active");
                row["status"] = json!("closed");
                row["suspendedFor"] = json!(key);
            } else {
                clear(&mut self.bots[i]);
            }
            return false;
        }
        if quote.is_some_and(|(units, _)| units >= needed) {
            clear(&mut self.bots[i]);
            return false;
        }
        let attempts = held.and_then(|v| v["attempts"].as_u64()).unwrap_or(0);
        let (rows, done) =
            self.sources
                .camps(w, &self.spots, goal.item, b.level, b.spoiler(w).is_some());
        self.work.material_reviews += 1;
        if !done {
            let b = &mut self.bots[i];
            b.next_review_ms = b.next_review_ms.min(now.saturating_add(5000));
            if rows.is_empty() {
                return false;
            }
        }
        let Some(chosen) = rows.get(attempts as usize % rows.len().max(1)) else {
            clear(&mut self.bots[i]);
            return false;
        };
        let b = &self.bots[i];
        let Some(gate) = Roster::new(w, std::iter::once(b), now) else {
            return false;
        };
        let solo = rows.iter().find_map(|r| {
            let s = spot(self, &r.spot_id, r.npc_id as u32)?;
            (allowed(self, b, s, false) && admitted(self, &gate, s)).then_some(s)
        });
        if let Some(s) = solo {
            let idx = self.hunt_index.saved(&self.spots, &s.key);
            let b = &mut self.bots[i];
            clear(b);
            if let Some(s) = idx
                && b.spot_id != s.key
            {
                economy::travel_to_field(b, s, now);
                self.work.material_solo += 1;
            }
            return true;
        }
        if !self.material_index.accepting() {
            clear(&mut self.bots[i]);
            return false;
        }
        let req = json!({
            "materialParty":true,"status":"open","reason":"craft_material","strategy":"craft","priority":"required",
            "objectiveKey":format!("craft-material:{}",chosen.spot_id),
            "spotId":chosen.spot_id,"npcId":chosen.npc_id as u32,"sourceKind":chosen.source_kind,
            "itemId":goal.item,"npcLevel":chosen.npc_level,"rate":chosen.rate,"amount":needed,
            "targetId":goal.target,"requiredTotal":goal.total,"attempts":attempts,
            "materialCash":null,"materialSoloHours":null
        });
        self.material_index.announce(self.bots[i].id);
        self.bots[i].extra_stats.insert(REQUEST.into(), req);
        self.work.material_requests += 1;
        true
    }
}

const SHARE: &str = "nativeMaterialContract";

pub(super) fn number(v: &Value) -> Option<u32> {
    u32::try_from(v.as_u64()?).ok().filter(|&id| id != 0)
}

impl BotState {
    pub(in crate::game_server::bots) fn material_team(&self) -> bool {
        self.party_id.as_ref().is_some_and(|p| {
            self.extra_stats
                .get(SHARE)
                .is_some_and(|v| v["partyId"] == *p)
        })
    }
    pub(in crate::game_server::bots::living_world) fn material_request(&self) -> bool {
        held(self).is_some_and(|v| matches!(v["status"].as_str(), Some("open" | "closed")))
    }
}

fn retry(b: &mut BotState, now: i64) {
    if held(b).is_none() {
        return;
    }
    let request = b.extra_stats.get_mut(REQUEST).expect("material request is active");
    request["attempts"] = json!(policy::craft_party_departure_attempts(
        request["attempts"].as_f64().unwrap_or(0.)
    ) as u64);
    request["status"] = json!("closed");
    if let Some(r) = request.as_object_mut() {
        r.remove("suspendedFor");
        r.remove("helpDeal");
    }
    b.next_review_ms = now.saturating_add(15_000 + (hash64(b.id as u64) % 15_000) as i64);
}

mod assembly;
pub(in crate::game_server::bots::living_world) use assembly::Register;
mod contracts;
mod loot;
pub(in crate::game_server::bots::living_world) use loot::distribute;

#[cfg(test)]
mod reference;
