//! PartyWaitFallback. A temporary field does not replace the request or
//! increment its target counters. The next admission still uses the original
//! camp, fee and deadline. Visible and cold bots use the same travel order.
use super::*;
use l2_bot_party_core::pop_planning_ext::req_waiting;

impl BotState {
    pub(in crate::game_server::bots) fn waiting_for_hunt(&self) -> bool {
        if self.party_id.is_some() {
            return false;
        }
        let Some(r) = self.extra_stats.get(REQUEST) else {
            return false;
        };
        let p = self.extra_stats.get(PLAN).unwrap_or(&Value::Null);
        req_waiting(
            false,
            r["materialParty"] == true,
            r["suspendedFor"].as_str().is_some_and(|s| !s.is_empty()),
            r["priority"].as_str(),
            r["status"].as_str(),
            p["partyNeed"].as_str(),
            p["requiresParty"] == true,
        )
    }

    /// A voluntary scan must not immediately pull the dangerous target
    /// while walking around the selected field. Retaliation is separate.
    pub(in crate::game_server::bots) fn waiting_prey(&self) -> Option<u32> {
        if !self.waiting_for_hunt() {
            return None;
        }
        number(&self.extra_stats[REQUEST]["npcId"]).filter(|&id| id != self.mob_id)
    }
}

impl LivingWorld {
    /// Called only between pulls, when no companion, clan or raid has
    /// precedence. Return true when this bot may not open a fight here.
    pub(in crate::game_server::bots) fn route_waiter(
        &mut self,
        w: &LoadedWorldData,
        i: usize,
        now: i64,
    ) -> bool {
        let b = &self.bots[i];
        if grounds::earning::commanded(b) || b.on_ambition() || b.karma > 0 {
            return false;
        }
        let r = &b.extra_stats[REQUEST];
        // A full bag, a solo preference or a stale admission stamp can
        // prevent even the first matching attempt. Bound the whole wait,
        // including time outside the shortlist. Use the existing recovery
        // record to avoid immediately requesting the same route again.
        const MAX_PERSONAL_WAIT_MS: i64 = 5 * 60_000;
        if personal(r) && r["status"] == "open" && r["priority"] == "required"
            && r["reason"] == "gear_acquisition" && !b.has_escrow()
            && b.direct_item().is_some_and(|id| number(&r["targetId"]) == Some(id))
        {
            match r["requestedAt"].as_i64() {
                Some(start) if now.saturating_sub(start) >= MAX_PERSONAL_WAIT_MS => {
                    self.bots[i].gear_progress(&mut self.work, now, 0, 0, false);
                    self.bots[i].finish_direct(&mut self.work, now, "party_route_unavailable");
                    self.leave_ground(w, i, now);
                    return true;
                }
                // A restored accelerated world may have a new clock origin.
                Some(start) if start <= now => {}
                _ => self.bots[i].extra_stats.get_mut(REQUEST).expect("material request is active")["requestedAt"] = json!(now),
            }
        }
        let b = &self.bots[i];
        let r = &b.extra_stats[REQUEST];
        let required = number(&r["npcId"]);
        let material = r["materialParty"] == true;
        let level = b.risk.target(b.level);
        let item = if material {
            number(&r["itemId"])
        } else {
            b.direct_item()
        };
        let rows = item.map(|item| {
            self.sources
                .camps_above(
                    w,
                    &self.spots,
                    item,
                    b.level,
                    b.spoiler(w).is_some(),
                    if material { -15 } else { -7 },
                )
                .0
        });
        let roster = Roster::new(w, std::iter::once(b), now);
        let safe = |s: &BotSpot| {
            (s.habitat.field == 0 || s.habitat.production > 0.)
                && grounds::earning::local(b, s)
                && (level == b.level || s.npc_level <= f64::from(level))
                && allowed(self, b, s, false)
                && roster.as_ref().is_some_and(|g| admitted(self, g, s))
        };
        let planned = rows.as_deref().and_then(|rows| {
            let ready = economy::readiness(w, b)?;
            rows.iter()
                .filter(|r| gear::solo_safe_at_level(&ready, r.npc_level))
                .filter_map(|r| Some((r, spot(self, &r.spot_id, r.npc_id as u32)?)))
                .filter(|(_, s)| safe(s))
                .max_by(|(a, _), (b, _)| a.rate.total_cmp(&b.rate))
                .map(|(_, s)| s)
        });
        let ordinary = |s: &BotSpot| {
            Some(s.npc_id) != required
                && (-15.0..=2.0).contains(&(s.npc_level - f64::from(level)))
                && safe(s)
        };
        let dest = planned
            .or_else(|| {
                self.hunt_index
                    .saved(&self.spots, &b.spot_id)
                    .filter(|s| s.npc_id == b.mob_id && ordinary(s))
            })
            .or_else(|| {
                self.hunt_index
                    .pick_available(&self.spots, level, b.id as u64 ^ b.deaths, ordinary)
            });
        let same = dest.is_some_and(|s| s.key == b.spot_id && s.npc_id == b.mob_id);
        let source = planned.is_some();
        let key = dest.filter(|_| !same).map(|s| s.key.clone());
        self.work.party_wait_reviews += 1;
        if same {
            return false;
        }
        let Some(s) = key
            .as_deref()
            .and_then(|k| self.hunt_index.saved(&self.spots, k))
        else {
            // Do not bank damage, casts or cooldown-free catch-up time.
            self.work.party_wait_holds += 1;
            reset_bot_resolve_window(&mut self.bots[i], now);
            return true;
        };
        self.work.party_wait_source_moves += u64::from(source);
        self.work.party_wait_moves += 1;
        economy::travel_to_field(&mut self.bots[i], s, now);
        true
    }
}
