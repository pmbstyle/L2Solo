//! One result reader for a visible kill and a background round. Check
//! the retained earning spot and material route only on a level change.
use super::*;
use l2_bot_ai_core::gear_planner::source_floors_below;
use l2_bot_ai_planning_core::spot_table_math::outleveled;
use l2_bot_economy_core::decision_sections::grade_for_level;
use l2_bot_party_core::hunt_combat::MIN_LEVEL_GAP;
use l2_cold_world_core::rates::DEEP_BLUE_LEVEL_GAP;

impl BotState {
    pub(in crate::game_server::bots) fn fight_facts(&self) -> Facts {
        let mut a = self.risk.facts(self.party_id.is_some());
        a.karma = self.karma > 0;
        a
    }
    pub(in crate::game_server::bots) fn check_fight(
        &mut self,
        trace: &mut Trace,
        before: Facts,
        now: i64,
    ) {
        let mut after = self.fight_facts();
        if before.kills < after.kills {
            after.stall = self
                .extra_stats
                .get("equipmentPlan")
                .and_then(|p| p["stall"]["kills"].as_u64())
                .unwrap_or(0);
        }
        before.changes(after, false, |event| self.signal(trace, event, now));
    }

    fn earning_level(&self, map: &HuntingSpots, spots: &[BotSpot]) -> Option<f64> {
        if let Some(id) = self
            .extra_stats
            .get("earning")
            .and_then(|e| e["spotId"].as_str())
        {
            return map.saved(spots, id).map(|s| s.npc_level);
        }
        if self.spot_id.is_empty()
            || self.party_id.is_some()
            || !matches!(self.activity.as_str(), "hunting" | "resting")
        {
            return None;
        }
        map.saved(spots, &self.spot_id).map(|s| s.npc_level)
    }

    fn source_level(&self, w: &LoadedWorldData) -> Option<f64> {
        let p = self.extra_stats.get("equipmentPlan")?;
        let next = &p["next"];
        let dest = p["routedSpotId"].as_str()?;
        if p["status"] != "active"
            || self.party_id.is_some()
            || next["spotId"] != dest
            || next["sourceKind"] == "raid"
            || next["raidBoss"] == true
        {
            return None;
        }
        let id = u32::try_from(next["npcId"].as_u64()?).ok()?;
        let level = w.npc_templates.get(&id)?.level as f64;
        (level > 0.).then_some(level)
    }

    pub(in crate::game_server::bots) fn check_level(
        &mut self,
        trace: &mut Trace,
        from: i32,
        w: &LoadedWorldData,
        map: &HuntingSpots,
        spots: &[BotSpot],
        now: i64,
    ) {
        let (old, new) = (from as f64, self.level as f64);
        if grade_for_level(old) != grade_for_level(new) {
            self.signal(trace, Event::GradeChanged, now);
        }
        if from >= self.level {
            return;
        }
        if let Some(mob) = self.earning_level(map, spots) {
            let beyond = |level| outleveled(mob, 78., level, DEEP_BLUE_LEVEL_GAP);
            if beyond(new) > beyond(old) {
                self.signal(trace, Event::Outleveled, now);
            }
        }
        if let Some(npc) = self.source_level(w) {
            let floors = |level| source_floors_below(Some(npc - level), MIN_LEVEL_GAP);
            if floors(new) > floors(old) {
                self.signal(trace, Event::Stalled, now);
            }
        }
    }
}
