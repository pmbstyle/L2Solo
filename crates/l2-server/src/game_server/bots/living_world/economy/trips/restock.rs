//! Forced normal restock from a visible hunter. No remote sale, no new
//! merchant price path. Take a paid town leg to an actual NPC counter and
//! use the same basket, load, reservation and wallet checks on arrival.
use super::*;

impl LivingWorld {
    #[cfg(test)]
    pub(in crate::game_server::bots) fn load_test_counters(&mut self, world: &LoadedWorldData) {
        self.suppliers = Suppliers::build(world);
    }
    pub(in crate::game_server::bots) fn requested_restock(&mut self, id: i64, now: i64) -> bool {
        let Some(&slot) = self.by_id.get(&id) else {
            return false;
        };
        if self.is_trading(id) || self.changing_kit(id) || self.bot_visibility.must_finish(id) {
            return false;
        }
        let b = &mut self.bots[slot];
        if b.phase != "hot"
            || b.activity != "hunting"
            || b.dead
            || b.hp <= 0.
            || b.profile.is_none()
            || b.errand.is_some()
            || b.karma > 0
            || b.party_id.is_some()
            || b.observing_raid.is_some()
            || b.clan_duty()
            || b.war_patrol()
            || b.on_ambition()
            || b.material_team()
            || b.material_request()
            || b.on_equipment_call()
            || b.kill_progress > 0.
            || b.hunt.as_ref().is_some_and(|m| m.engaged())
        {
            return false;
        }
        let Some(counter) = self.suppliers.nearest(b, 1060) else {
            return false;
        };
        let Some(route) = Route::town(b, here(b), counter.at, b.spare(SCROLL) > 0) else {
            return false;
        };
        if !depart(b, counter.at, Some(Seller::Npc(counter.npc)), route, now) {
            return false;
        }
        self.work.shopping_trips += 1;
        true
    }
}
