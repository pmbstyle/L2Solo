//! Personal gear goals shared by solo hunters and ordinary parties.
//! Only the owner thread changes plans. Worker results report real
//! kills and drops, not an expected item or an anticipated payment.
use super::*;
use hunt::pulls::Roster;
use l2_bot_ai_core::gear_planner as gear;
use materials::{admitted, allowed, number, spot, usable};
mod assembly;
pub(in crate::game_server::bots::living_world) mod request;
mod routes;
mod waiting;

const PLAN: &str = "equipmentPlan";
const REQUEST: &str = "partyRequest";
const FAILURE: &str = "nativeGearRecovery";

fn personal(r: &Value) -> bool {
    r["strategy"] == "direct_drop" && r["materialParty"] != true && r["clanGoalKey"].is_null()
}

fn active(b: &BotState) -> Option<&Value> {
    b.extra_stats.get(PLAN).filter(|p| {
        p["status"] == "active"
            && p["strategy"] == "direct_drop"
            && p["nativeDirect"] == true
            && matches!(p["clanGoal"], Value::Null | Value::Bool(false))
    })
}

fn weapon(b: &BotState) -> u32 {
    b.profile
        .as_ref()
        .and_then(|p| {
            p.kit
                .items
                .iter()
                .find(|r| r.equipped && matches!(r.slot, 7 | 14) && r.amount > 0)
        })
        .map_or(0, |r| r.self_id)
}

// The planner sleeps until the level, weapon grade or party context changes.
// A different object or enchant at the same grade cannot fix a failed route.
fn wake(b: &BotState) -> [i32; 3] {
    let grade = b
        .profile
        .as_ref()
        .filter(|p| {
            p.kit
                .items
                .iter()
                .any(|r| r.equipped && matches!(r.slot, 7 | 14) && r.amount > 0)
        })
        .map_or(-1, |p| i32::from(p.look.weapon));
    [b.level.max(1), grade, i32::from(b.party_id.is_some())]
}

fn prune(b: &mut BotState, now: i64) {
    if !b.extra_stats.contains_key(FAILURE) {
        return;
    }
    let current = wake(b);
    let level = b.level;
    let job = b.class_id;
    let old_weapon = weapon(b);
    let Some(rows) = b.extra_stats.get_mut(FAILURE).and_then(Value::as_array_mut) else {
        return;
    };
    rows.retain(|r| {
        if !r["until"].is_null() && r["until"].as_i64().is_none_or(|until| until <= now) {
            return false;
        }
        if let Some(saved) = r["wake"].as_array() {
            saved.len() == 3 && saved.iter().zip(current).all(|(v, n)| *v == n)
        } else if !r["weapon"].is_null() {
            // Older native saves used the exact weapon and class.
            r["level"] == level
                && r["classId"] == job
                && r["weapon"] == old_weapon
                && r["grouped"] == (current[2] != 0)
        } else {
            r["until"].as_i64().is_some_and(|until| until > now)
        }
    });
    if rows.is_empty() {
        b.extra_stats.remove(FAILURE);
    }
}

fn excluded(b: &mut BotState, now: i64) -> Vec<f64> {
    prune(b, now);
    b.extra_stats
        .get(FAILURE)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| r["itemId"].as_f64())
        .collect()
}

fn remember_failure(b: &mut BotState, item: u32, reason: &str, now: i64) {
    prune(b, now);
    let mut row = json!({"itemId":item,"reason":reason,"wake":wake(b),"failedAt":now});
    if reason == "party_route_unavailable"
        && let Some(refusal) = b
            .extra_stats
            .get(REQUEST)
            .and_then(|r| r["lastRefusal"].as_str())
    {
        row["lastRefusal"] = json!(refusal);
    }
    let data = b
        .extra_stats
        .entry(FAILURE)
        .or_insert_with(|| Value::Array(Vec::new()));
    if !data.is_array() {
        *data = Value::Array(Vec::new());
    }
    let rows = data.as_array_mut().expect("objectives are built as a JSON array");
    rows.retain(|r| r["itemId"] != item);
    rows.insert(0, row);
    rows.sort_by_key(|r| {
        std::cmp::Reverse(
            r["failedAt"]
                .as_i64()
                .or_else(|| r["at"].as_i64())
                .unwrap_or_default(),
        )
    });
    let mut held = 0;
    rows.retain(|r| {
        if r["wake"].is_null() && r["weapon"].is_null() {
            return true;
        }
        held += 1;
        held <= 4
    });
}

pub(in crate::game_server::bots::living_world) fn owns(b: &BotState, item: u32) -> i64 {
    b.spare(item)
        + b.profile.as_ref().map_or(0, |p| {
            p.kit
                .items
                .iter()
                .filter(|r| r.equipped && r.self_id == item)
                .map(|r| r.amount)
                .sum()
        })
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn direct_hunt(&self) -> bool {
        active(self).is_some()
    }

    pub(in crate::game_server::bots::living_world) fn direct_item(&self) -> Option<u32> {
        number(&active(self)?["target"]["selfId"])
    }

    /// Preserve the exact party id the need ended in. PartyStay can then
    /// decide at a safe boundary whether two other owners still need it.
    fn finish_direct(&mut self, work: &mut BotWork, now: i64, reason: &str) {
        let Some(p) = active(self) else {
            return;
        };
        let required = p["requiresParty"] == true;
        let item = number(&p["target"]["selfId"]).unwrap_or_default();
        self.post(if reason=="received" {situations::Event::GoalDone} else {situations::Event::GoalFailed});
        if reason == "received" {
            work.gear_hunt_received += 1;
            let plan = self.extra_stats.get_mut(PLAN).expect("objective plan was initialized");
            plan["status"] = json!("complete");
            plan["completedAt"] = json!(now);
            plan["requiresParty"] = json!(false);
            plan["partyNeed"] = json!("solo_ok");
        } else {
            if matches!(
                reason,
                "drop_exhausted" | "combat_unviable" | "party_route_unavailable" | "source_lost"
            ) {
                remember_failure(self, item, reason, now);
                work.gear_hunt_failures += 1;
            }
            self.extra_stats.remove(PLAN);
        }
        if self
            .extra_stats
            .get(REQUEST)
            .is_some_and(|r| personal(r) && r["targetId"] == item)
        {
            self.extra_stats.remove(REQUEST);
        }
        if required && let Some(id) = &self.party_id {
            self.extra_stats.insert("partyNeedEnded".into(), json!(id));
            self.post(situations::Event::NeedEnded);
        }
        self.next_review_ms = self.next_review_ms.min(now.saturating_add(5000));
    }

    pub(in crate::game_server::bots) fn gear_progress(
        &mut self,
        work: &mut BotWork,
        now: i64,
        npc: u32,
        kills: u64,
        resolved: bool,
    ) {
        let Some(p) = active(self) else {
            return;
        };
        let Some(item) = number(&p["target"]["selfId"]) else {
            self.finish_direct(work, now, "invalid");
            return;
        };
        if owns(self, item) > p["heldAtStart"].as_i64().unwrap_or(0) {
            self.finish_direct(work, now, "received");
            return;
        }
        if p["plannedForLevel"] != self.level || p["plannedForClass"] != self.class_id {
            self.finish_direct(work, now, "changed");
            return;
        }
        if !resolved || (p["requiresParty"] == true && self.party_id.is_none()) {
            return;
        }
        let wanted = number(&p["next"]["npcId"]) == Some(npc);
        let expected = p["expectedKills"].as_f64().unwrap_or(1.);
        let entry = &mut self
            .extra_stats
            .get_mut(PLAN)
            .expect("objective plan was initialized")["targetProgress"];
        let resolves = entry["resolves"].as_u64().unwrap_or(0).saturating_add(1);
        let hits = entry["targetKills"]
            .as_u64()
            .unwrap_or(0)
            .saturating_add(if wanted { kills } else { 0 });
        entry["resolves"] = json!(resolves);
        entry["targetKills"] = json!(hits);
        if let Some(reason) = gear::direct_progress_failure(resolves as f64, hits as f64, expected)
        {
            self.finish_direct(work, now, reason);
        }
    }
}
