//! Explicit orders can reclaim background rosters. A party attached
//! to a player, a raid or an active expedition stays with its owner.
use super::*;
use l2_clan_core::goal::{OperationMemberInput, operation_members};

impl LivingWorld {
    fn background(&self, b: &BotState) -> bool {
        let Some(party) = &b.party_id else {
            return true;
        };
        if !party.starts_with("native_party_") {
            // Migrated IDs also have to be validated against the active
            // bot_background_parties row in the departure transaction.
            return !party.starts_with("native_") && !party.is_empty();
        }
        self.hunting_party(b.id).is_some_and(|group| {
            group.iter().all(|id| {
                let other = &self.bots[self.by_id[id]];
                !other.clan_duty()
                    && other.phase == "cold"
                    && other.observing_raid.is_none()
                    && !self.is_trading(*id)
                    && self.owns_balances(other)
            })
        }) && !self.raid_fights.iter().any(|raid| &raid.party_id == party)
    }
    pub(super) fn field_members(
        &mut self,
        o: &Job,
        roster: &[i64],
        now: i64,
    ) -> Option<(Vec<i64>, Vec<String>)> {
        let rules = self.campaign.rules;
        if rules.max < rules.min {
            return None;
        }
        let candidates: Vec<_> = roster
            .iter()
            .filter_map(|id| {
                let &i = self.by_id.get(id)?;
                let b = &self.bots[i];
                if !o.settings.assigned(*id)
                    || b.clan_id != o.clan_id
                    || !adventurer(b)
                    || b.activity != "hunting"
                    || b.phase != "cold"
                    || b.dead
                    || b.hp <= 0.
                    || b.karma > 0
                    || b.profile.is_none()
                    || b.merchant_title.is_some()
                    || b.afk_shop.is_some()
                    || b.errand.is_some()
                    || b.clan_duty()
                    || b.observing_raid.is_some()
                    || !self.owns_balances(b)
                    || self.is_trading(*id)
                    || is_seated_bot(b)
                    || self.bot_visibility.is_pve_active(*id)
                    || self.bot_visibility.is_retaliating(*id)
                    || !self.background(b)
                {
                    return None;
                }
                Some(OperationMemberInput {
                    id: *id as f64,
                    role: b.role.clone(),
                    level: b.level as f64,
                    available: true,
                })
            })
            .collect();
        let mut selected = operation_members(&candidates, rules.max as f64, 9.);
        if selected.len() < rules.min {
            return None;
        }
        // A spoil-only source requires the selected skill owner even when
        // the normal role ordering fills every slot with tanks and supports.
        if let Some(id) = o.plan["spoilMemberId"].as_i64() {
            let id = id as f64;
            if !candidates.iter().any(|c| c.id == id) {
                return None;
            }
            if !selected.contains(&id) {
                *selected.last_mut()? = id;
            }
        }
        let members: Vec<_> = selected.into_iter().map(|v| v as i64).collect();
        let mut displaced = Vec::new();
        let mut ready = true;
        for id in &members {
            let b = &mut self.bots[self.by_id[id]];
            if let Some(party) = &b.party_id {
                if !displaced.contains(party) {
                    displaced.push(party.clone());
                }
            } else {
                // Keep other available members free while the last one
                // finishes a paid pull. This lease is local and short.
                ready &= !b.wait_for_order(now);
            }
        }
        if !ready {
            for id in &members {
                let b = &mut self.bots[self.by_id[id]];
                if b.party_id.is_none() {
                    b.order_wait_until_ms = now.saturating_add(30_000);
                }
            }
            return None;
        }
        Some((members, displaced))
    }

    pub(in crate::game_server::bots::living_world::clans::campaign) fn disband_field_parties(
        &mut self,
        old: &[String],
        members: &[i64],
    ) {
        if old.is_empty() {
            return;
        }
        // A mission affects at most nine active parties. Repair just the
        // affected slots instead of visiting every player on every return.
        let mut slots: Vec<_> = members
            .iter()
            .filter_map(|id| self.party_slots.get(id).copied())
            .filter(|&slot| self.parties.get(slot).is_some_and(|p| old.contains(&p.id)))
            .collect();
        slots.sort_unstable();
        slots.dedup();
        let complete = slots.len() == old.len();
        for slot in slots.into_iter().rev() {
            let party = self.parties.swap_remove(slot);
            for id in party.members {
                self.party_slots.remove(&id);
                if let Some(&i) = self.by_id.get(&id) {
                    let bot = &mut self.bots[i];
                    if bot.party_id.as_ref() == Some(&party.id) {
                        bot.party_id = None;
                        bot.extra_stats.remove("nativePartySlot");
                    }
                }
            }
            if let Some(swapped) = self.parties.get(slot) {
                for &id in &swapped.members {
                    self.party_slots.insert(id, slot);
                }
            }
        }
        // Only imported JS groups lack an entry in the native roster.
        if !complete {
            self.parties.retain(|p| !old.contains(&p.id));
            for bot in &mut self.bots {
                if bot.party_id.as_ref().is_some_and(|id| old.contains(id)) {
                    bot.party_id = None;
                    bot.extra_stats.remove("nativePartySlot");
                }
            }
            self.index_parties();
        }
    }
}
