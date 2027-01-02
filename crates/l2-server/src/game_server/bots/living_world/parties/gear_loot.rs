//! Ordinary party pickups, shared by off-screen combat and visible corpses.
//! A material agreement takes precedence. For other drops, keep the original
//! roll unless the gear is an upgrade for a member who can actually take it.
use super::*;
use l2_bot_ai_core::gear_planner::{self as gear, GearItem};
use l2_bot_party_core::party_loot_pvp as policy;

pub(super) fn candidate(
    w: &LoadedWorldData,
    b: &BotState,
    pending: &[RolledItemSnapshot],
    item: &GearItem,
) -> Option<f64> {
    let kit = &b.profile.as_ref()?.kit.items;
    let class = Some(b.class_id as f64);
    let two_handed = item.slot == 8
        && kit
            .iter()
            .any(|i| i.equipped && i.amount > 0 && i.slot == 14);
    if !gear::suitable_item(
        item,
        &b.role,
        class,
        gear::grade_for_level(b.level as f64),
        two_handed,
    ) {
        return None;
    }
    // JS inventories include worn items, accepted drops in this round
    // and unequipped pieces. Do not score consumables or unrelated slots.
    let owned: Vec<_> = kit
        .iter()
        .filter(|r| {
            r.amount > 0 && (r.equipped || b.bag.amount(r.self_id) >= 0 || b.spare(r.self_id) > 0)
        })
        .map(|r| r.self_id)
        .chain(
            b.bag
                .edits
                .iter()
                .filter(|e| e.amount > 0)
                .map(|e| e.self_id),
        )
        .chain(pending.iter().filter(|p| p.amount > 0).map(|p| p.self_id))
        .filter(|&id| {
            w.static_world.get_item(id).is_some_and(|other| {
                let slot = other.slot as i32;
                slot == item.slot || (gear::is_weapon_slot(item.slot) && gear::is_weapon_slot(slot))
            })
        })
        .filter_map(|id| economy::gear_item(w, id))
        .collect();
    if !gear::is_slot_upgrade(item, &owned, &b.role, class) {
        return None;
    }
    let target = b
        .extra_stats
        .get("equipmentPlan")
        .and_then(|v| v["target"]["selfId"].as_f64())
        .unwrap_or_default();
    let received = b
        .extra_stats
        .get("partyGearReceived")
        .and_then(Value::as_f64)
        .unwrap_or_default();
    Some(policy::party_loot_recipient_score(
        &policy::PartyLootScoreInput {
            target_self_id: target,
            item_self_id: item.self_id,
            item_slot: item.slot as f64,
            item_score: gear::item_score(item, &b.role, class),
            party_gear_received: received,
            owned: owned
                .iter()
                .map(|piece| policy::OwnedItemScoreEntry {
                    slot: piece.slot as f64,
                    score: gear::item_score(piece, &b.role, class),
                })
                .collect(),
        },
    ))
}

/// Index in the caller's array. No extra bag traversal or allocation for
/// ordinary materials, money, single hunters or a non-gear spoil stack.
pub(in crate::game_server::bots::living_world) fn recipient<'a>(
    w: &LoadedWorldData,
    item: u32,
    count: i64,
    actors: impl ExactSizeIterator<Item = (usize, &'a BotState, &'a [RolledItemSnapshot])>,
) -> Option<usize> {
    if actors.len() < 2 || count != 1 {
        return None;
    }
    let piece = economy::gear_item(w, item)?;
    if !policy::is_equipment_drop(&piece.kind) {
        return None;
    }
    let mut candidates = [policy::PartyLootCandidate {
        member_index: 0,
        character_id: 0.,
        score: 0.,
    }; BACKGROUND_PARTY_LIMIT];
    let mut n = 0;
    for (i, b, pending) in actors.take(BACKGROUND_PARTY_LIMIT) {
        if let Some(score) = candidate(w, b, pending, &piece)
            && fits(w, (b, pending), item, count, false)
        {
            candidates[n] = policy::PartyLootCandidate {
                member_index: i as u32,
                character_id: b.id as f64,
                score,
            };
            n += 1;
        }
    }
    let choice = policy::party_loot_decide_drop(&candidates[..n], 0, false);
    (choice.action == policy::PartyLootDropAction::Transfer)
        .then_some(choice.recipient_index as usize)
}

impl BotState {
    pub(in crate::game_server::bots) fn note_gear_received(&mut self, n: u64) {
        if n == 0 {
            return;
        }
        let total = self
            .extra_stats
            .get("partyGearReceived")
            .and_then(Value::as_u64)
            .unwrap_or_default()
            .saturating_add(n);
        self.extra_stats
            .insert("partyGearReceived".into(), json!(total));
    }
}

impl LivingWorld {
    /// Also used for instant spoil collection. Only members already in
    /// pickup range are eligible. Returning false preserves normal pickup.
    pub(in crate::game_server::bots) fn gear_pickup(
        &mut self,
        w: &LoadedWorldData,
        slots: &[usize],
        item: u32,
        name: &str,
        amount: i64,
        preferred: i64,
    ) -> bool {
        if slots.len() < 2 || self.bots[slots[0]].material_team() {
            return false;
        }
        let Some(i) = recipient(
            w,
            item,
            amount,
            slots.iter().map(|&i| (i, &self.bots[i], &[][..])),
        ) else {
            return false;
        };
        let bot = &mut self.bots[i];
        bot.bag.push(crate::persistence::AddItemSpec {
            self_id: item,
            name: name.to_owned(),
            amount,
            enchant: 0,
            slot: w.item_wire.get(&item).map_or(0, |m| m.slot as i32),
            stackable: false,
        });
        if bot.id != preferred {
            bot.note_gear_received(1);
            self.work.party_gear_transfers += 1;
        }
        self.work.loot_stacks += 1;
        bot.gear_progress(&mut self.work, self.last_tick_ms, 0, 0, false);
        true
    }
}
