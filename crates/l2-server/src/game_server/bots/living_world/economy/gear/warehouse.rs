//! Use the personal optimizer to evaluate a single physical clan item.
//! A warehouse object id must never alias an inventory object id.
use super::*;
use l2_clan_core::clan_rules_ext::warehouse_equip_conflict_slots;
use l2_items_core::eligibility::is_tradeable_item;

pub(in crate::game_server::bots::living_world) fn transferable(
    world: &LoadedWorldData,
    id: u32,
) -> bool {
    let Some(wire) = world.item_wire.get(&id) else {
        return false;
    };
    let Some(meta) = world.static_world.get_item_meta(id) else {
        return false;
    };
    wire.slot > 0
        && validated(world, id)
        && is_wearable_kind(&meta.kind)
        && is_tradeable_item(
            id,
            1,
            false,
            i32::from(wire.class2),
            Some(&meta.kind),
            false,
        )
}

impl BotState {
    /// A newly spawned or just refreshed member with no competing spare
    /// need not wait for its turn in the background optimizer.
    pub(in crate::game_server::bots::living_world) fn clan_kit_ready(&self) -> bool {
        self.profile.as_ref().is_some_and(|p| {
            p.gear_reviewed
                || !p
                    .kit
                    .items
                    .iter()
                    .any(|row| !row.equipped && row.amount == 1 && row.slot > 0)
        })
    }

    /// Return the target slot and the improvement of the WHOLE kit. A shield
    /// cannot silently displace a two-hander. Both armor pieces count when
    /// comparing a full suit and a split chest/legs set.
    pub(in crate::game_server::bots::living_world) fn clan_fit(
        &self,
        world: &LoadedWorldData,
        id: u32,
        enchant: i16,
    ) -> Option<(i32, f64)> {
        let p = self.profile.as_ref()?;
        if enchant < 0 || !self.clan_kit_ready() || self.bag.amount(id) != 0 {
            return None;
        }
        let policy = Policy::new(world, self);
        let piece = policy.piece(id, -1, None, enchant)?;
        let worn = policy.worn(&p.kit.items);
        let trial = Policy::replace(&worn, piece)?;
        let gain = policy.score(&trial) - policy.score(&worn);
        if !gain.is_finite() || gain <= 0. {
            return None;
        }
        let slot = trial.last()?.slot;
        let conflicts = warehouse_equip_conflict_slots(slot);
        let (mut slots, mut mass, max_slots, max_mass) = self.inventory_limits(world)?;
        for old in p
            .kit
            .items
            .iter()
            .filter(|it| it.equipped && conflicts.contains(&it.slot))
        {
            if old.amount != 1
                || !transferable(world, old.self_id)
                || materials::pledged(&self.extra_stats, old.self_id)
                || self.commissions.iter().any(|&(_, obj)| obj == Some(old.id))
            {
                return None;
            }
            slots -= 1;
            mass -= world.item_wire.get(&old.self_id)?.mass.max(0.);
        }
        if slots >= max_slots as i64 || mass + world.item_wire.get(&id)?.mass.max(0.) > max_mass {
            return None;
        }
        Some((slot, gain))
    }

    /// Escrow and accepted orders outrank optional hand-me-downs. Keep the
    /// member's own upgrades (including higher grades it cannot yet equip).
    pub(in crate::game_server::bots::living_world) fn clan_spare(
        &self,
        world: &LoadedWorldData,
        row: &ItemRecord,
    ) -> bool {
        self.profile.as_ref().is_some_and(|p| p.gear_reviewed)
            && self.spare_equipment(world, row)
    }

    /// A workshop may offer a better price for crystals than a town
    /// merchant, but it cannot dismantle a pending upgrade or a commission.
    pub(in crate::game_server::bots::living_world::economy) fn spare_equipment(
        &self,
        world: &LoadedWorldData,
        row: &ItemRecord,
    ) -> bool {
        if row.equipped
            || row.amount != 1
            || row.id <= 0
            || row.enchant != 0
            || self.bag.amount(row.self_id) != 0
            || !transferable(world, row.self_id)
            || self
                .commissions
                .iter()
                .any(|&(id, obj)| id == row.self_id && obj.is_none_or(|key| key == row.id))
            || materials::pledged(&self.extra_stats, row.self_id)
        {
            return false;
        }
        let Some(profile) = self.profile.as_ref() else {
            return false;
        };
        let Some(meta) = world.static_world.get_item_meta(row.self_id) else {
            return false;
        };
        let rank = roles::rank_index(shots::normalize_rank(&meta.rank));
        let policy = Policy::new(world, self);
        if rank < 0 || rank > policy.band {
            return false;
        }
        let Some(piece) = policy.piece(row.self_id, -1, None, row.enchant) else {
            return true;
        };
        let worn = policy.worn(&profile.kit.items);
        Policy::replace(&worn, piece).is_none_or(|next| policy.score(&next) <= policy.score(&worn))
    }
}
