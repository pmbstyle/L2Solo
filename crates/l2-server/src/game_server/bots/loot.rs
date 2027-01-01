//! Shared hot and background kill drops. The wallet, committed kit and
//! uncommitted item deltas have separate owners. Never represent Adena twice.
use super::living_world::BotState;
use crate::data_loader::LoadedWorldData;
use crate::persistence::{AddItemSpec, ItemRecord};
use l2_bot_economy_core::item_disposition::inventory_limit;
use l2_cold_world_core::{
    rates::RateProfile,
    rewards::{
        ColdSpoilerInput, RolledItemSnapshot, SpotRewardInput, calc_spoil_magic_success,
        roll_rewards_for_fight, roll_spoil_for_fight,
    },
    rng::ColdRng,
};
use l2_items_core::paperdoll::pickup_capacity_refusal;

#[derive(Clone, Debug, Default)]
pub(super) struct Bag {
    // Coalesced by template. Equipped items are never debited here.
    pub edits: Vec<AddItemSpec>,
    storage: Vec<crate::persistence::bot_storage::Transfer>,
    // Objects disappear from the live kit on reservation. Keep their exact
    // ids until the same transaction as the wallet has acknowledged them.
    objects: Vec<crate::persistence::bot_storage::Debit>,
    pub(super) blades: Vec<crate::persistence::bot_storage::Debit>,
    pub(super) souls: Vec<crate::persistence::bot_storage::soul::Action>,
    pub(super) upgrade: Option<Box<crate::persistence::bot_storage::trade_in::Upgrade>>,
    pub(super) unseals: Vec<crate::persistence::giran_mammon::Exchange>,
    pub(super) recipes: Vec<i32>,
}

impl Bag {
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
            && self.storage.is_empty()
            && self.objects.is_empty()
            && self.blades.is_empty()
            && self.souls.is_empty()
            && self.upgrade.is_none()
            && self.unseals.is_empty()
            && self.recipes.is_empty()
    }

    pub fn changes(&self, owner: i64) -> crate::persistence::bot_storage::Inventory<'_> {
        crate::persistence::bot_storage::Inventory {
            owner,
            items: &self.edits,
            storage: &self.storage,
            objects: &self.objects,
            blades: &self.blades,
            recipes: &self.recipes,
            souls: &self.souls,
            upgrade: self.upgrade.as_deref(),
            unseals: &self.unseals,
        }
    }

    pub(super) fn hide_reservations(&self, items: &mut Vec<ItemRecord>) {
        if let Some(change) = &self.upgrade {
            change.project(items);
        }
        for change in &self.unseals {
            change.project(items);
        }
        for change in &self.souls {
            change.project(items);
        }
        if !self.objects.is_empty() {
            items.retain(|r| !self.objects.iter().any(|o| o.object == r.id));
        }
    }

    pub(super) fn take_object(&mut self, item: &ItemRecord) {
        self.objects.push(crate::persistence::bot_storage::Debit {
            object: item.id,
            id: item.self_id,
        });
    }

    pub(super) fn store(&mut self, change: crate::persistence::bot_storage::Transfer) {
        if let Some(i) = self.storage.iter().position(|e| e.id == change.id) {
            self.storage[i].amount += change.amount;
            if self.storage[i].amount == 0 {
                self.storage.swap_remove(i);
            }
        } else {
            self.storage.push(change);
        }
    }

    pub(super) fn push(&mut self, change: AddItemSpec) {
        if let Some(i) = self.edits.iter().position(|e| e.self_id == change.self_id) {
            let total = self.edits[i].amount + change.amount;
            if total == 0 {
                self.edits.swap_remove(i);
            } else {
                // Crossing zero after restocking must restore the real
                // template, slot and stacking policy of the credited goods.
                if self.edits[i].amount < 0 && total > 0 {
                    self.edits[i] = change;
                }
                self.edits[i].amount = total;
            }
        } else {
            self.edits.push(change);
        }
    }

    pub fn amount(&self, id: u32) -> i64 {
        self.edits
            .iter()
            .find(|it| it.self_id == id)
            .map_or(0, |it| it.amount)
    }
}

impl BotState {
    pub(super) fn spare(&self, id: u32) -> i64 {
        let held = self.profile.as_ref().map_or(0, |p| {
            p.kit
                .items
                .iter()
                .filter(|i| i.self_id == id && !i.equipped)
                .map(|i| i.amount)
                .sum()
        });
        held + self.bag.amount(id)
    }

    // Called after a successful transaction. Preserve the identities of worn
    // copies. New copies use the IDs returned by SQLite, including first stacks.
    pub(super) fn apply_receipt(&mut self, row: ItemRecord) {
        let Some(p) = &mut self.profile else { return };
        if row.slot > 0
            || l2_items_core::enchant_rules::resolve_enchant_scroll(row.self_id).is_some()
        {
            p.gear_reviewed = false;
        }
        if !self.commissions.is_empty()
            && let Some((_, object)) = self
                .commissions
                .iter_mut()
                .find(|(item, object)| *item == row.self_id && object.is_none())
        {
            *object = Some(row.id);
        }
        if let Some(old) = p.kit.items.iter_mut().find(|i| i.id == row.id) {
            *old = row;
        } else {
            p.kit.items.push(row);
        }
    }

    pub(super) fn finish_bag(&mut self) {
        let committed = std::mem::take(&mut self.bag);
        self.apply_debits(&committed);
    }

    pub(super) fn finish_async_bag(&mut self, committed: Bag) {
        self.apply_debits(&committed);
        // A swing or pickup may have happened during the write. Subtract
        // exactly the delta that became durable, not the current balance.
        // New object reservations are appended while the write runs.
        debug_assert!(self.bag.objects.starts_with(&committed.objects));
        self.bag.objects.drain(..committed.objects.len());
        debug_assert!(self.bag.blades.starts_with(&committed.blades));
        self.bag.blades.drain(..committed.blades.len());
        debug_assert!(self.bag.souls.starts_with(&committed.souls));
        self.bag.souls.drain(..committed.souls.len());
        if committed.upgrade.is_some() {
            debug_assert_eq!(self.bag.upgrade, committed.upgrade);
            self.bag.upgrade = None;
        }
        debug_assert!(self.bag.unseals.starts_with(&committed.unseals));
        self.bag.unseals.drain(..committed.unseals.len());
        debug_assert!(self.bag.recipes.starts_with(&committed.recipes));
        self.bag.recipes.drain(..committed.recipes.len());
        for mut change in committed.storage {
            change.amount = -change.amount;
            self.bag.store(change);
        }
        for mut edit in committed.edits {
            edit.amount = -edit.amount;
            self.bag.push(edit);
        }
    }

    pub(super) fn apply_debits(&mut self, committed: &Bag) {
        if let Some(p) = &mut self.profile {
            for edit in committed.edits.iter().filter(|e| e.amount < 0) {
                let mut remaining = -edit.amount;
                for item in p
                    .kit
                    .items
                    .iter_mut()
                    .filter(|it| it.self_id == edit.self_id && !it.equipped)
                {
                    let n = remaining.min(item.amount);
                    item.amount -= n;
                    remaining -= n;
                    if remaining == 0 {
                        break;
                    }
                }
            }
            p.kit.items.retain(|it| it.amount > 0);
        }
    }

    pub(super) fn inventory_limits(
        &self,
        world: &LoadedWorldData,
    ) -> Option<(i64, f64, usize, f64)> {
        let profile = self.profile.as_ref()?;
        let items_held = &profile.kit.items;
        let expand = profile
            .kit
            .skills
            .iter()
            .find(|s| s.0 == 1372)
            .map_or(0, |s| s.1);
        let limit = inventory_limit(self.race, expand) as usize;
        let mass = |id: u32| world.item_wire.get(&id).map_or(0.0, |m| m.mass.max(0.0));
        let mut slots = 0_i64;
        let mut load = 0.0;
        for it in items_held
            .iter()
            .filter(|it| it.self_id != 57 && it.amount > 0)
        {
            slots += 1;
            load += mass(it.self_id) * it.amount as f64;
        }
        for edit in &self.bag.edits {
            let held = items_held
                .iter()
                .filter(|it| it.self_id == edit.self_id)
                .map(|it| it.amount)
                .sum::<i64>();
            slots += if edit.stackable {
                i64::from(held + edit.amount > 0) - i64::from(held > 0)
            } else {
                edit.amount
            };
            load += mass(edit.self_id) * edit.amount as f64;
        }
        Some((slots, load, limit, profile.max_load))
    }

    pub(super) fn can_receive(
        &self,
        world: &LoadedWorldData,
        id: u32,
        amount: i64,
        stackable: bool,
    ) -> bool {
        let Some((slots, load, limit, max_load)) = self.inventory_limits(world) else {
            return false;
        };
        let held = self.spare(id);
        let mass = world.item_wire.get(&id).map_or(0.0, |m| m.mass.max(0.0));
        !matches!(id, 0 | 57)
            && amount > 0
            && amount <= i64::from(i32::MAX) - held
            && pickup_capacity_refusal(
                slots.max(0) as usize,
                load,
                limit,
                max_load,
                held > 0,
                stackable,
                mass,
                amount,
            )
            .is_none()
    }

    pub(super) fn collect(
        &mut self,
        world: &LoadedWorldData,
        items: Vec<RolledItemSnapshot>,
    ) -> usize {
        self.collect_appraised(world, items, &[]).0
    }

    /// Record only drops accepted by the physical bag, at NPC buy-back.
    pub(super) fn collect_appraised(
        &mut self,
        world: &LoadedWorldData,
        items: Vec<RolledItemSnapshot>,
        gear_transfers: &[usize],
    ) -> (usize, f64, u64) {
        if items.is_empty() {
            return (0, 0., 0);
        }
        let Some((mut slots, mut load, limit, max_load)) = self.inventory_limits(world) else {
            return (0, 0., 0);
        };
        let mut accepted = 0;
        let mut value = 0.;
        let mut transferred = 0;
        for (index, it) in items.into_iter().enumerate() {
            if it.self_id == 0 || it.self_id == 57 || it.amount == 0 || it.amount > i32::MAX as u64
            {
                continue;
            }
            let template = world.item_wire.get(&it.self_id);
            let stackable = template.map_or(it.stackable, |m| m.stackable);
            let held = self.spare(it.self_id);
            let amount = it.amount as i64;
            let weight = template.map_or(0.0, |m| m.mass.max(0.0));
            if held + amount > i64::from(i32::MAX)
                || pickup_capacity_refusal(
                    slots.max(0) as usize,
                    load,
                    limit,
                    max_load,
                    held > 0,
                    stackable,
                    weight,
                    amount,
                )
                .is_some()
            {
                continue;
            }
            slots += if stackable {
                i64::from(held == 0)
            } else {
                amount
            };
            load += weight * amount as f64;
            self.credit_material(world,it.self_id,amount);
            self.bag.push(AddItemSpec {
                self_id: it.self_id,
                name: it.name,
                amount,
                enchant: 0,
                slot: template.map_or(0, |m| m.slot as i32),
                stackable,
            });
            value += (template.map_or(0., |m| m.price) * 0.5).floor().max(1.) * amount as f64;
            if !gear_transfers.is_empty() && gear_transfers.binary_search(&index).is_ok() {
                transferred += 1;
            }
            accepted += 1;
        }
        self.note_gear_received(transferred);
        (accepted, value, transferred)
    }

    pub(super) fn spoiler(&self, world: &LoadedWorldData) -> Option<ColdSpoilerInput> {
        let skills = &self.profile.as_ref()?.kit.skills;
        let rank = skills.binary_search_by_key(&254, |s| s.0).ok()?;
        let level = world.skill_def(254)?.resolve_level_def(skills[rank].1)?;
        Some(ColdSpoilerInput {
            attacker_level: self.level as f64,
            magic_level: level.magic_level.unwrap_or(self.level) as f64,
        })
    }
}

/// Same C4 order for a real NPC death and a background pull. The gap is
/// applied after party weights to each recipient. Solo kills use JS rounding.
pub(super) fn distribute_xp(
    levels: &[f64],
    npc_level: f64,
    pool: (f64, f64),
    rates: &RateProfile,
    overhit: l2_cold_world_core::rewards::OverhitInput,
    rng: &mut impl ColdRng,
    mut award: impl FnMut(usize, i64, i64),
) {
    use l2_cold_world_core::rewards::{
        c4_scale_kill_reward, c4_scale_kill_reward_trunc, mob_experience_rewards, resolve_overhit,
    };
    if let [level] = levels {
        let (exp, sp) = mob_experience_rewards(pool.0, pool.1, *level, npc_level);
        let exp = resolve_overhit(overhit, exp).adjusted_exp;
        let (xp, sp) = c4_scale_kill_reward(exp, sp, rates.exp, rates.sp, 1.);
        award(0, xp, sp);
        return;
    }
    let factor = 1. + resolve_overhit(overhit, 1.).bonus_ratio;
    for share in
        l2_party_core::shares_for_levels_with_rate_and_rng(levels, pool.0, pool.1, 1., |count| {
            if count <= 1 {
                0
            } else {
                (rng.next_f64() * count as f64) as usize
            }
        })
    {
        let (exp, sp) = mob_experience_rewards(
            share.exp as f64,
            share.sp as f64,
            levels[share.index].min(npc_level + 78.),
            npc_level,
        );
        let (xp, sp) = c4_scale_kill_reward_trunc(
            (exp.trunc() * factor).trunc(),
            sp.trunc(),
            rates.exp,
            rates.sp,
            1.,
        );
        award(share.index, xp, sp);
    }
}

#[derive(Default)]
pub(super) struct KillLoot {
    pub adena: i64,
    pub owner: usize,
    pub items: Vec<RolledItemSnapshot>,
    pub spoil: Vec<RolledItemSnapshot>,
}

/// BackgroundDropResolver. Strong Type EXP/SP are already resolved by the
/// native combat template. Only a missing reward table permits fallback cash.
pub(super) fn roll(
    world: &LoadedWorldData,
    npc: u32,
    level: f64,
    killer: i32,
    rates: &RateProfile,
    spoiler: Option<ColdSpoilerInput>,
    owners: usize,
    rng: &mut impl ColdRng,
) -> KillLoot {
    let mut result = KillLoot::default();
    let spot = SpotRewardInput {
        avg_level: level,
        fallback_exp: 0.0,
        fallback_sp: 0.0,
        adena_min: (level * 10.).floor(),
        adena_max: (level * 14.).floor(),
        npc_entries: &[(npc, 1.)],
        npc_names_lower: &[],
    };
    let data = &world.static_world;
    let killer = f64::from(killer);
    if let Some(drop) = roll_rewards_for_fight(data, &spot, killer, npc, usize::MAX, rates, rng) {
        result.adena = drop.adena.min(i32::MAX as u64) as i64;
        result.items = drop.items;
    } else {
        let cash =
            (rng.next_f64() * (spot.adena_max - spot.adena_min + 1.)).floor() + spot.adena_min;
        result.adena = (cash * rates.adena.max(0.)).round() as i64;
    }
    if owners > 0 && !result.items.is_empty() {
        result.owner = ((rng.next_f64() * owners as f64) as usize).min(owners - 1);
    }
    if let Some(sp) = spoiler {
        if calc_spoil_magic_success(sp.attacker_level, level, sp.magic_level, rng) {
            result.spoil = roll_spoil_for_fight(data, &spot, killer, npc, usize::MAX, rates, rng);
        }
    }
    result
}

use l2_hot_combat_core::shots::{self, LoadedShots, ShotKind};

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Ammunition {
    pub rank: &'static str,
    pub soul: u8,
    pub spirit: u8,
    pub arrow: u32,
    pub bow_mp: f64,
}

impl Ammunition {
    pub fn from_weapon(world: &LoadedWorldData, items: &[ItemRecord], bow: bool) -> Self {
        let Some(weapon) = items
            .iter()
            .filter(|it| it.equipped && matches!(it.slot, 7 | 14))
            .min_by_key(|it| it.slot)
        else {
            return Self::default();
        };
        let Some(etc) = world.static_world.get_item(weapon.self_id) else {
            return Self::default();
        };
        let rank = world
            .static_world
            .get_item_meta(weapon.self_id)
            .map_or("none", |meta| shots::normalize_rank(&meta.rank));
        Self {
            rank,
            soul: etc.soulshots,
            spirit: etc.spiritshots,
            arrow: if bow {
                shots::expected_arrow_item_id(rank)
            } else {
                0
            },
            bow_mp: etc.bow_mp.max(0.0),
        }
    }
}

impl Bag {
    /// Debits are local to this action window. A new swing can never borrow
    /// a charge already used in the same window or a pending checkpoint.
    pub fn spend(&mut self, bot: &BotState, id: u32, count: i64) -> bool {
        if count <= 0 || id == 0 || id == 57 || bot.spare(id) + self.amount(id) < count {
            return false;
        }
        self.push(AddItemSpec {
            self_id: id,
            amount: -count,
            stackable: true,
            slot: 0,
            enchant: 0,
            name: String::new(),
        });
        true
    }

    pub fn charge(&mut self, bot: &BotState, magic: bool) -> LoadedShots {
        self.charge_for(bot, magic, false)
    }

    pub fn charge_hunt(&mut self, bot: &BotState, magic: bool) -> LoadedShots {
        if bot.shot_budget.skips_charges(bot) {
            return LoadedShots::default();
        }
        self.charge_for(bot, magic, bot.observing_raid.is_none() && !bot.clan_duty())
    }

    fn charge_for(&mut self, bot: &BotState, magic: bool, personal: bool) -> LoadedShots {
        let mut out = LoadedShots::default();
        let Some(profile) = &bot.profile else {
            return out;
        };
        let ammo = profile.ammo;
        let kinds: &[ShotKind] = if magic {
            &[ShotKind::BlessedSpiritshot, ShotKind::Spiritshot]
        } else {
            &[ShotKind::Soulshot]
        };
        for &kind in kinds {
            let cost = shots::weapon_shot_cost(kind, ammo.soul, ammo.spirit);
            if cost == 0 {
                continue;
            }
            let beginner = kind
                .beginner_id()
                .filter(|id| shots::is_compatible(kind, *id, ammo.rank));
            for id in beginner
                .into_iter()
                .chain([shots::shot_id_for(kind, ammo.rank)])
            {
                let id = id as u32;
                if personal && !bot.shot_budget.loads(
                    shots::shot_id_for(kind, ammo.rank) as u32, beginner == Some(id as i32),
                ) {
                    continue;
                }
                let qty = bot.spare(id) + self.amount(id);
                let charge = shots::try_charge_shot(kind, qty, cost, &mut out);
                if charge.charged {
                    self.push(AddItemSpec {
                        self_id: id,
                        amount: -charge.consumed,
                        stackable: true,
                        slot: 0,
                        enchant: 0,
                        name: String::new(),
                    });
                    return out;
                }
            }
        }
        out
    }
}

impl BotState {
    pub(super) fn apply_soul(&mut self, action: crate::persistence::bot_storage::soul::Action) {
        if let Some(p) = &mut self.profile {
            action.project(&mut p.kit.items);
        }
        self.bag.souls.push(action);
    }

    pub(super) fn spend_bag(&mut self, expenses: Bag) {
        self.before_stock_debit(&expenses);
        for action in expenses.souls {
            self.apply_soul(action);
        }
        for change in expenses.edits {
            // Both combat paths pay from this bag. Keep an owner-local counter
            // in the same checkpoint, so a fully spent stack is auditable.
            if matches!(change.self_id, 5789 | 5790) && change.amount < 0 {
                let key = if change.self_id == 5789 {
                    "nativeBeginnerSoulUsed"
                } else {
                    "nativeBeginnerSpiritUsed"
                };
                let used = self
                    .extra_stats
                    .entry(key)
                    .or_insert(serde_json::Value::from(0));
                *used = serde_json::Value::from(
                    used.as_u64()
                        .unwrap_or(0)
                        .saturating_add(change.amount.unsigned_abs()),
                );
            }
            self.bag.push(change);
        }
    }

    pub(super) fn draw_arrow(&mut self) -> bool {
        let Some(p) = &self.profile else { return false };
        let ammo = p.ammo;
        let mut expenses = Bag::default();
        if self.mp < ammo.bow_mp || !expenses.spend(self, ammo.arrow, 1) {
            return false;
        }
        self.mp -= ammo.bow_mp;
        self.spend_bag(expenses);
        true
    }

    pub(super) fn charge_visible_hunt(&mut self, magic: bool) -> LoadedShots {
        if self.activity != "hunting" {
            return self.charge_attack(magic);
        }
        let mut expenses = Bag::default();
        let loaded = expenses.charge_hunt(self, magic);
        self.spend_bag(expenses);
        loaded
    }

    pub(super) fn charge_attack(&mut self, magic: bool) -> LoadedShots {
        let mut expenses = Bag::default();
        let loaded = expenses.charge(self, magic);
        self.spend_bag(expenses);
        loaded
    }
}
