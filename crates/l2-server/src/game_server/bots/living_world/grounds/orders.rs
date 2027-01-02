//! JS BotBrain.candidateSpots and BotAgentTools.move_to_spot. The world
//! supplies ids. A reply can select one id from a short-lived offer only.
use super::*;
const LIMIT: usize = 6;
#[derive(Debug, Clone, PartialEq)]
pub(in crate::game_server::bots) struct Place {
    pub key: String,
    pub mob: String,
    pub low: i32,
    pub high: i32,
    pub distance: u32,
}
#[derive(Debug, Clone, PartialEq)]
pub(in crate::game_server::bots) struct Offer {
    pub player: i64,
    pub id: i64,
    pub at: i64,
    pub source: String,
    pub level: i32,
    pub places: Vec<Place>,
}

impl Offer {
    pub(in crate::game_server::bots) fn live(&self, now: i64) -> bool {
        now >= self.at && now.saturating_sub(self.at) <= 120_000
    }
}

impl LivingWorld {
    fn receives_order(&self, b: &BotState, player: i64, now: i64) -> bool {
        player > 0
            && !b.dead
            && b.hp > 0.
            && b.karma == 0
            && b.phase == "hot"
            && b.activity == "hunting"
            && !b.clan_duty()
            && !b.war_patrol()
            && b.party_id.is_none()
            && b.observing_raid.is_none()
            && !b.on_ambition()
            && b.merchant_title.is_none()
            && b.afk_shop.is_none()
            && b.errand.is_none()
            && b.profile.is_some()
            && b.kill_progress <= 0.
            && !b.hunt.as_ref().is_some_and(|h| h.engaged())
            && !is_seated_bot(b)
            && b.order_wait_until_ms <= now
            && !self.bot_visibility.must_finish(b.id)
            && !self.bot_visibility.is_retaliating(b.id)
            && !self.bot_visibility.field_orders.contains_key(&b.id)
            && !b.extra_stats.get("earning").is_some_and(|v| {
                v["command"] == true
                    && v["by"]
                        .as_i64()
                        .is_some_and(|owner| owner > 0 && owner != player)
            })
    }
    fn ordered_places(&self, b: &BotState) -> Vec<Place> {
        let Some(near) = self.hunt_index.near_level.get(b.level as usize) else {
            return Vec::new();
        };
        // There is one row per field, however many aliases an NPC has.
        let mut best = Vec::with_capacity(LIMIT + 1);
        for &i in near {
            let s = &self.spots[i];
            let h = &s.habitat;
            if !h.ground.allows(b)
                || !self
                    .hunt_index
                    .arrivals(&self.spots, &s.key)
                    .any(|dest| self.order_target(b, dest))
            {
                continue;
            }
            let dx = f64::from(b.loc_x) - f64::from(h.band.x);
            let dy = f64::from(b.loc_y) - f64::from(h.band.y);
            let key = (
                dx.hypot(dy).round() as u32,
                std::cmp::Reverse(h.density),
                h.field,
                i,
            );
            let pos = best.partition_point(|k| *k < key);
            if pos < LIMIT {
                best.insert(pos, key);
                best.truncate(LIMIT);
            }
        }
        best.into_iter()
            .filter_map(|(distance, _, _, i)| {
                let h = &self.spots[i].habitat;
                let a = self
                    .hunt_index
                    .arrivals(&self.spots, &self.spots[i].key)
                    .filter(|s| self.order_target(b, s))
                    .min_by_key(|s| {
                        (
                            (s.npc_level - b.level as f64).abs() as u32,
                            std::cmp::Reverse(s.habitat.species),
                            s.npc_id,
                        )
                    })?;
                Some(Place {
                    key: a.key.clone(),
                    mob: a.npc_name.clone(),
                    low: h.band.min,
                    high: h.band.max,
                    distance,
                })
            })
            .collect()
    }
    fn order_target(&self, b: &BotState, s: &BotSpot) -> bool {
        (s.npc_level - f64::from(b.level)).abs() <= 8.
            && b.risk.permits(&self.hunt_index, &self.spots, b.level, s)
    }
    pub(in crate::game_server::bots) fn offer_fields(
        &self,
        player: i64,
        id: i64,
        at: i64,
    ) -> Option<Offer> {
        let b = &self.bots[*self.by_id.get(&id)?];
        if !self.receives_order(b, player, at) {
            return None;
        }
        let places = self.ordered_places(b);
        (!places.is_empty()).then(|| Offer {
            player,
            id,
            at,
            source: b.spot_id.clone(),
            level: b.level,
            places,
        })
    }
    pub(in crate::game_server::bots) fn order_field(
        &mut self,
        offer: &Offer,
        position: usize,
        player: i64,
        id: i64,
        now: i64,
    ) -> Option<&'static str> {
        if offer.player != player || offer.id != id || !offer.live(now) {
            return None;
        }
        let entry = offer.places.get(position)?;
        let i = *self.by_id.get(&id)?;
        let b = &self.bots[i];
        if !self.receives_order(b, player, now)
            || b.spot_id != offer.source
            || b.level != offer.level
        {
            return None;
        }
        let target = self.hunt_index.saved(&self.spots, &entry.key)?;
        if !target.habitat.ground.allows(b) || !self.order_target(b, target) {
            return None;
        }
        let b = &mut self.bots[i];
        let held = b.extra_stats.get("earning");
        let mut command = json!({"spotId":target.key,"at":now,"by":player,"command":true,
            "shots":held.is_none_or(|v|v["shots"]!=false),"drinks":false,"income":0,"expected":0,
            "earning":held.and_then(|v|v.get("earning")).filter(|v|v.is_number()).cloned().unwrap_or(json!(0)),
            "error":held.and_then(|v|v.get("error")).filter(|v|v.is_number()).cloned().unwrap_or(json!(0))});
        if let Some(kind) = held
            .and_then(|v| v["shotKind"].as_str())
            .filter(|s| !s.is_empty())
        {
            command["shotKind"] = json!(kind);
        }
        let moved = target.key != b.spot_id;
        if moved {
            economy::travel_to_field(b, target, now);
            if b.errand.is_none() {
                return None;
            }
        }
        b.signal(&mut self.trace, situations::Event::Command, now);
        b.decided(&mut self.trace, situations::EARNING, "player_command", |b|
            json!({"answer":target.key,"was":b.extra_stats.get("earning").and_then(|p|p["spotId"].as_str()).unwrap_or("")}));
        b.decisions.mind.clear(situations::EARNING);
        b.extra_stats.insert("earning".into(), command);
        self.work.spot_orders += 1;
        self.bot_visibility.invalidate_view(id);
        self.link_snapshot(id);
        Some(if moved { "travel" } else { "stay" })
    }
}

impl LivingWorld {
    /// End the instruction, preserving the current destination and a paid trip.
    pub(in crate::game_server::bots) fn release_hunt_order(
        &mut self,
        id: i64,
        player: i64,
    ) -> bool {
        let Some(&slot) = self.by_id.get(&id) else {
            return false;
        };
        let b = &mut self.bots[slot];
        let Some(held) = b
            .extra_stats
            .get_mut("earning")
            .and_then(Value::as_object_mut)
        else {
            return false;
        };
        if player <= 0
            || !held.get("command").is_some_and(|c| c == true)
            || held.get("by").and_then(Value::as_i64) != Some(player)
        {
            return false;
        }
        held.remove("command");
        held.remove("by");
        b.extra_stats.insert("nativeReconsider".into(), json!(true));
        self.link_snapshot(id);
        true
    }
}
