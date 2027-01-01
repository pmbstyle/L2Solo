//! Select a drop route only after the higher-priority supply and workshop
//! choices. Empty gear slots, forecasts and expected drops are never receipts.
use super::*;
use economy::hunt_goals::{self as choices, Target};
use l2_bot_ai_core::gear_planner as gear;
use l2_bot_party_core::pop_planning_ext::CampRow;

const LIMIT: usize = 12;

struct Route {
    item: Target,
    row: CampRow,
    need: &'static str,
    reason: &'static str,
    effort: f64,
}

impl Route {
    fn packet(&self, b: &BotState, now: i64) -> Value {
        let row = &self.row;
        json!({
            "nativeDirect":true,"heldAtStart":owns(b,self.item.id),"status":"active","strategy":"direct_drop",
            "startedAt":now,"plannedForLevel":b.level,"plannedForClass":b.class_id,
            "rateModelVersion":gear::RATE_MODEL_VERSION,
            "target":{"selfId":self.item.id,"slot":self.item.slot},
            "next":{"itemId":self.item.id,"amount":1,"spotId":row.spot_id,
                "npcId":row.npc_id as u32,"npcLevel":row.npc_level,"sourceKind":row.source_kind,"expectedYield":row.rate},
            "expectedKills":1./row.rate.max(0.000001),"expectedEffort":self.effort,
            "partyNeed":self.need,"partyNeedReason":self.reason,"requiresParty":self.need=="required",
            "targetProgress":{"npcId":row.npc_id as u32,"resolves":0,"targetKills":0}
        })
    }
}

fn search(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    i: usize,
    now: i64,
    excluded: &[f64],
) -> Option<Route> {
    let b = &l.bots[i];
    let targets = choices::shortlist(l, w, b, excluded);
    if targets.is_empty() {
        return None;
    }
    let ready = economy::readiness(w, b)?;
    let gate = Roster::new(w, std::iter::once(b), now)?;
    let party = l.material_index.accepting() && !b.prefers_solo(now);
    let spoiler = b.spoiler(w).is_some();
    let mut ranked = Vec::new();
    let mut found = Vec::new();
    let skip = if targets.len() <= LIMIT {
        0
    } else {
        (hash64(b.id as u64) as usize + now.max(0) as usize / 90_000 * LIMIT) % targets.len()
    };
    for item in targets
        .iter()
        .cycle()
        .skip(skip)
        .take(targets.len().min(LIMIT))
    {
        let (rows, _) = l
            .sources
            .camps_above(w, &l.spots, item.id, b.level, spoiler, -7);
        let row = rows
            .iter()
            .filter_map(|r| {
                let s = spot(l, &r.spot_id, r.npc_id as u32)?;
                let (mut need, mut reason) =
                    gear::party_need_assessment(false, &ready, r.npc_level);
                if need != "required" && !(allowed(l, b, s, false) && admitted(l, &gate, s)) {
                    need = "required";
                    reason = "unsafe_pull";
                }
                if need == "required" && (!party || !allowed(l, b, s, true)) {
                    return None;
                }
                let effort = gear::source_effort(r.rate, false, 0., None, need == "solo_ok");
                Some((r, need, reason, effort))
            })
            .min_by(|a, b| {
                // As in bestSourceForState, give a viable solo source first
                // refusal over going straight to assembly for the same item.
                (a.1 != "solo_ok")
                    .cmp(&(b.1 != "solo_ok"))
                    .then_with(|| a.3.total_cmp(&b.3))
            });
        let Some((row, need, reason, effort)) = row else {
            continue;
        };
        let score = gear::opportunity_score(
            item.score,
            item.current,
            gear::slot_priority(item.slot).into(),
            item.price,
            effort,
            false,
        );
        if !score.is_finite() || score <= 0. {
            continue;
        }
        ranked.push(gear::EvaluatedCandidateInput {
            index: found.len(),
            self_id: item.id.into(),
            slot: item.slot,
            price: item.price,
            score,
            effort,
        });
        found.push(Route {
            item: *item,
            row: row.clone(),
            need,
            reason,
            effort,
        });
    }
    let chosen = gear::pick_preferred_candidate(ranked, true, b.id as f64)?;
    Some(found.swap_remove(chosen))
}

impl LivingWorld {
    /// A bounded number per service step. Never replace a clan assignment,
    /// a craft plan or a shopping errand with a speculative drop.
    pub(in crate::game_server::bots::living_world) fn review_direct(
        &mut self,
        w: &LoadedWorldData,
        i: usize,
        now: i64,
        room: &mut usize,
    ) -> bool {
        let b = &self.bots[i];
        if b.level < gear::GEAR_FOCUS_LEVEL as i32
            || b.party_id.is_some()
            || b.has_escrow()
            || b.order_wait_until_ms > now
            || b.recruit_review.is_some()
            || b.extra_stats
                .get("clanPartyObjective")
                .is_some_and(|r| !r.is_null())
            || !usable(self, b)
            || b.risk.evacuating
            || b.extra_stats
                .get("nativePurchase")
                .is_some_and(|v| v["item"].as_u64().is_some_and(|id| id > 0))
        {
            return false;
        }
        if active(b).is_some() {
            let b = &mut self.bots[i];
            b.gear_progress(&mut self.work, now, 0, 0, false);
            if let Some(p) = active(b) {
                let valid = number(&p["target"]["selfId"])
                    .is_some_and(|item| choices::still_improves(w, b, item));
                if valid && (self.material_index.accepting() || p["requiresParty"] != true) {
                    return true;
                }
                b.finish_direct(&mut self.work, now, "changed");
            }
        }
        if *room == 0 {
            return false;
        }
        let b = &self.bots[i];
        if b.extra_stats
            .get(PLAN)
            .is_some_and(|p| !p.is_null() && p["status"] != "complete" && p["nativeDirect"] != true)
            || b.extra_stats
                .get(REQUEST)
                .is_some_and(|r| !r.is_null() && !personal(r))
        {
            return false;
        }
        *room -= 1;
        self.work.gear_hunt_reviews += 1;
        let exclude = excluded(&mut self.bots[i], now);
        let Some(route) = search(self, w, i, now, &exclude) else {
            return false;
        };
        let b = &self.bots[i];
        let mut p = route.packet(b, now);
        let req =
            if route.need != "solo_ok" && self.material_index.accepting() && !b.prefers_solo(now) {
                let (budget, worth, hours) = choices::fee_terms(self, w, b, route.item.id);
                if hours > 0. {
                    p["valueHours"] = json!(hours);
                }
                let budget = if route.need == "required" { budget } else { 0 };
                request::ask(b.id, &p, b.extra_stats.get(REQUEST), budget, worth, now)
            } else {
                None
            };
        if route.need == "required" && req.is_none() {
            return false;
        }
        let key = spot(self, &route.row.spot_id, route.row.npc_id as u32).map(|s| s.key.clone());
        let b = &mut self.bots[i];
        b.extra_stats.insert(PLAN.into(), p);
        if let Some(r) = req {
            b.extra_stats.insert(REQUEST.into(), r);
            self.work.gear_hunt_requests += 1;
        } else if b.extra_stats.get(REQUEST).is_some_and(personal) {
            b.extra_stats.remove(REQUEST);
        }
        if route.need != "required" {
            if let Some(d) = key
                .as_ref()
                .and_then(|k| self.hunt_index.saved(&self.spots, k))
                && b.spot_id != d.key
            {
                economy::travel_to_field(b, d, now);
            }
            self.work.gear_hunt_solo += 1;
        }
        true
    }
}
