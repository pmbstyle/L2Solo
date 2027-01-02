//! Companions use the same paperdoll and set optimizer as autonomous
//! hunters. The chat layer keeps a short list of choices. A choice is
//! recomputed, checked against committed items and consumed at most once.
use super::*;
const CAP: usize = 16;
#[derive(Debug, PartialEq, Eq, Clone)]
pub(in crate::game_server::bots) struct GearChoice {
    pub name: String,
    pub slot: i32,
    item: u32,
    enchant: i16,
    changes: Vec<EquipStateChange>,
}
#[derive(Debug)]
pub(in crate::game_server::bots) struct GearReview {
    pub individual: Vec<GearChoice>,
    pub count: usize,
    plan: Vec<EquipStateChange>,
}
impl Policy<'_> {
    fn review(&self, items: &[ItemRecord]) -> GearReview {
        let plan = self.best(items);
        let worn = self.worn(items);
        let value = self.score(&worn);
        let mut individual = Vec::new();
        for step in plan.iter().filter(|p| p.equipped) {
            let Some(it) = items
                .iter()
                .find(|i| i.id == step.item_id && !i.equipped && i.amount == 1)
            else {
                continue;
            };
            let Some(piece) = self.piece(it.self_id, it.id, None, it.enchant) else {
                continue;
            };
            let Some(next) = Self::replace(&worn, piece) else {
                continue;
            };
            // Never split a coordinated torso or armor set. For paired
            // jewelry, show only the legal destination on the current kit.
            let armor = |slot| {
                matches!(
                    slot,
                    SLOT_CHEST | SLOT_PANTS | SLOT_FULL_ARMOR | SLOT_HEAD | SLOT_FEET | SLOT_HANDS
                )
            };
            if armor(step.slot) && plan.iter().filter(|p| p.equipped && armor(p.slot)).count() > 1 {
                continue;
            }
            if self.score(&next) <= value
                || !next
                    .iter()
                    .any(|p| p.object == it.id && p.slot == step.slot)
            {
                continue;
            }
            let changes = changes(&worn, &next);
            if changes.iter().any(|c| !plan.contains(c)) {
                continue;
            }
            let mut name = self
                .world
                .item_wire
                .get(&it.self_id)
                .map_or(&it.name, |i| &i.name)
                .clone();
            if it.enchant > 0 {
                name = format!("+{} {name}", it.enchant)
            }
            individual.push(GearChoice {
                name,
                slot: step.slot,
                item: it.self_id,
                enchant: it.enchant,
                changes,
            });
            if individual.len() == CAP {
                break;
            }
        }
        GearReview {
            count: plan.iter().filter(|c| c.equipped).count(),
            individual,
            plan,
        }
    }
}

impl LivingWorld {
    fn ready_for_gear(&self, id: i64) -> Option<&BotState> {
        let b = self.bots.get(*self.by_id.get(&id)?)?;
        (!b.dead
            && b.hp > 0.
            && b.phase == "hot"
            && b.activity == "party_companion"
            && b.karma == 0
            && b.errand.is_none()
            && !b.extra_stats.contains_key("nativeOrderItem")
            && !self.pending_training.contains(&id)
            && !self.is_trading(id)
            && !self.changing_kit(id)
            && b.bag.upgrade.is_none()
            && b.bag.unseals.is_empty()
            && !self.bot_visibility.is_retaliating(id)
            && !self.bot_visibility.must_finish(id)
            && !self.bot_visibility.is_pve_active(id))
        .then_some(b)
    }
    /// A shopping receipt can only authorize that particular new object.
    /// Gifts and coordinated armor changes remain available through chat.
    pub(in crate::game_server::bots::living_world::economy) fn wear_purchase(
        &mut self,
        w: &LoadedWorldData,
        id: i64,
        item: u32,
        object: i64,
    ) -> Option<()> {
        let b = self.ready_for_gear(id)?;
        let items = &b.profile.as_ref()?.kit.items;
        let p = Policy::new(w, b);
        let worn = p.worn(items);
        let copy = items
            .iter()
            .find(|q| q.self_id == item && q.id == object && !q.equipped && q.amount == 1)?;
        let piece = p.piece(item, object, None, copy.enchant)?;
        let next = Policy::replace(&worn, piece)?;
        if p.score(&next) <= p.score(&worn) || !next.iter().any(|q| q.object == object) {
            return None;
        }
        let order = KitOrder::equip(id, items, changes(&worn, &next));
        self.queue_gear(vec![order]).ok()
    }
    pub(in crate::game_server::bots) fn companion_gear(
        &self,
        w: &LoadedWorldData,
        id: i64,
    ) -> Option<GearReview> {
        let b = self.ready_for_gear(id)?;
        Some(Policy::new(w, b).review(&b.profile.as_ref()?.kit.items))
    }
    pub(in crate::game_server::bots) fn equip_companion(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        id: i64,
        requested: Option<&GearChoice>,
    ) -> Option<usize> {
        let review = self.companion_gear(w, id)?;
        let plan = if let Some(want) = requested {
            &review.individual.iter().find(|it| *it == want)?.changes
        } else {
            &review.plan
        };
        let count = plan.iter().filter(|p| p.equipped).count();
        if count == 0 {
            return Some(0);
        }
        let i = self.by_id[&id];
        let previous = &self.bots[i].profile.as_ref()?.kit.items;
        // Neither the worn set nor the chosen objects may have changed
        // while a checkpoint, reward or other inventory write was pending.
        if db.apply_reviewed_equip_changes(id, plan, previous).is_err() {
            return None;
        }
        self.finish_equipment(i, plan);
        self.work.gear_upgrades += 1;
        self.reload_committed_kits(w, db);
        self.link_snapshot(id);
        Some(count)
    }
}
