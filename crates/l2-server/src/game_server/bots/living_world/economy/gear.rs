//! Allocate paperdoll slots with the same C4 conflict rules as the player.
//! Only committed item IDs are eligible. Newly bought gear is considered
//! when its receipt arrives, and no speculative gear enters combat stats.
use super::*;
use crate::game_server::actor_stats::{effective_shield_rate, rules_weapon_kind_id};
pub(super) mod bridges;
pub(super) mod counter;
pub(super) mod vendors;
mod enchant;
pub(in crate::game_server::bots::living_world) mod writer;
mod companion;
pub(in crate::game_server::bots) use companion::GearChoice;
mod warehouse;
pub(in crate::game_server::bots::living_world) use warehouse::transferable;
use crate::persistence::{EquipStateChange, ItemRecord};
use l2_bot_ops_core::bot_roles::{self as roles, ArmorViewRow};
use l2_bot_policy_core::equip_compat;
use l2_items_core::{
    enchant_rules::{EnchantConfig, resolve_enchant_scroll},
    paperdoll::*,
};

struct Policy<'a> {
    bot: &'a BotState,
    world: &'a LoadedWorldData,
    class: Option<i64>,
    band: i32,
    kinds: equip_compat::EquipmentProfile,
}

#[derive(Clone, Copy)]
struct Piece {
    object: i64,
    id: u32,
    slot: i32,
    value: f64,
    mp: f64,
}
impl Piece {
    fn armor(self) -> ArmorViewRow {
        ArmorViewRow {
            id: self.id as f64,
            slot: self.slot,
            p_def: self.value,
            mp: self.mp,
            price: 0.,
        }
    }
    fn slot_item(self) -> EquippedSlotItem {
        EquippedSlotItem {
            item_id: self.object,
            self_id: self.id,
            slot: self.slot,
            is_wearable: true,
        }
    }
}

pub(super) fn priority(slot: i32) -> u8 {
    match slot {
        SLOT_WEAPON | SLOT_DUAL => 4,
        SLOT_CHEST | SLOT_PANTS | SLOT_FULL_ARMOR => 3,
        SLOT_HEAD | SLOT_FEET | SLOT_HANDS | SLOT_SHIELD => 2,
        _ => 1,
    }
}

pub(super) fn validated(world: &LoadedWorldData, id: u32) -> bool {
    !is_pet_gear(id)
        && !is_castle_regalia(id)
        && !l2_siege_core::olympiad::is_hero_weapon_id(id as i64)
        && !l2_items_core::enchant_rules::is_fishing_rod(id as i32)
        && world
            .static_world
            .get_item(id)
            .is_some_and(|it| !it.is_quest() && !it.is_stackable())
}

impl<'a> Policy<'a> {
    fn new(world: &'a LoadedWorldData, b: &'a BotState) -> Self {
        Self {
            bot: b,
            world,
            class: Some(b.class_id as i64),
            band: roles::rank_index(roles::grade_for_level(b.level as f64).rank),
            kinds: equip_compat::profile_for(&b.role, Some(b.class_id as f64)),
        }
    }

    fn piece(&self, id: u32, object: i64, slot: Option<i32>, enchant: i16) -> Option<Piece> {
        let additional = slot.is_none();
        let etc = self.world.static_world.get_item(id)?;
        let meta = self.world.static_world.get_item_meta(id)?;
        let kind = meta.kind.as_str();
        let slot = slot.unwrap_or(etc.slot as i32);
        let level = enchant.max(0) as i32;
        if additional {
            let rank = roles::rank_index(shots::normalize_rank(&meta.rank));
            if rank < 0 || rank > self.band || !validated(self.world, id) || !is_wearable_kind(kind)
            {
                return None;
            }
        }
        let def = f64::from(l2_c4_rules_core::armor_enchant_def_bonus(level));
        let value = match slot {
            // A gladiator or dancer cannot use dual-only skills with the
            // inherited one-hand weapon or a shield, even with higher P.Atk.
            SLOT_WEAPON | SLOT_DUAL | SLOT_SHIELD if !additional
                && self.kinds.weapon_kinds.as_slice() == ["Weapon.Dual"]
                && kind != "Weapon.Dual" => 0.,
            // A promotion can overtake a pending D equip. Only score
            // the actual reserved sword above NG but below any dual.
            SLOT_WEAPON if additional && object > 0 && enchant == 0
                && self.kinds.weapon_kinds.as_slice() == ["Weapon.Dual"]
                && self.bot.profile.as_ref().is_some_and(|p| p.ammo.rank == "none")
                && blades::protected(self.world, self.bot) == Some(object) => 1.,
            SLOT_WEAPON | SLOT_DUAL => {
                if additional
                    && (!roles::not_quest_oddity(etc.price, etc.p_atk, etc.m_atk)
                        || !roles::is_suitable_weapon(
                            kind,
                            &meta.name,
                            etc.p_atk,
                            etc.m_atk,
                            &self.bot.role,
                            self.class,
                        ) && !(self.bot.class_id == 1 && blades::future_dualist(self.bot)
                            && blades::ingredient(self.world, id))
                        || (slot == SLOT_DUAL
                            && !self.kinds.two_handed_weapon_kinds.contains(&kind)))
                {
                    return None;
                }
                let bonus = |physical| {
                    f64::from(l2_c4_rules_core::enchant_stat_bonus(
                        true,
                        physical,
                        id,
                        rules_weapon_kind_id(kind),
                        etc.slot,
                        etc.rank_code,
                        level,
                        etc.p_atk,
                        etc.m_atk,
                    ))
                };
                roles::score_weapon(
                    etc.p_atk + bonus(true),
                    etc.m_atk + bonus(false),
                    &self.bot.role,
                    self.class,
                )
            }
            SLOT_SHIELD => {
                if additional && (kind != "Armor.Shield" || !self.kinds.shield) {
                    return None;
                }
                (etc.p_def + def) * effective_shield_rate(etc.shield_rate) / 100.
            }
            SLOT_EAR_R..=SLOT_FINGER_L => etc.m_def + def,
            SLOT_HEAD | SLOT_HANDS | SLOT_CHEST | SLOT_PANTS | SLOT_FEET | SLOT_FULL_ARMOR => {
                if additional && matches!(slot, SLOT_CHEST | SLOT_PANTS | SLOT_FULL_ARMOR) {
                    let armor = match self.kinds.armor_style {
                        "robe" => "Armor.Fabric",
                        "light" => "Armor.Leather",
                        _ => "Armor.Chain",
                    };
                    if kind != armor {
                        return None;
                    }
                }
                etc.p_def + def
            }
            _ => return None,
        };
        Some(Piece {
            object,
            id,
            slot,
            value,
            mp: etc.max_mp,
        })
    }
    fn worn(&self, items: &[ItemRecord]) -> Vec<Piece> {
        items
            .iter()
            .filter(|r| r.equipped && r.amount > 0)
            .filter_map(|r| self.piece(r.self_id, r.id, Some(r.slot), r.enchant))
            .collect()
    }
    fn score(&self, items: &[Piece]) -> f64 {
        let armor: Vec<_> = items
            .iter()
            .filter(|p| matches!(p.slot, 6 | 9..=12 | 15))
            .map(|p| p.armor())
            .collect();
        items
            .iter()
            .filter(|p| !matches!(p.slot, 6 | 9..=12 | 15))
            .map(|p| p.value)
            .sum::<f64>()
            + roles::score_armor(&armor, &self.bot.role, self.class)
    }
    fn replace(worn: &[Piece], mut piece: Piece) -> Option<Vec<Piece>> {
        let equipped: Vec<_> = worn.iter().map(|p| p.slot_item()).collect();
        let alternate = match piece.slot {
            1 => 2,
            2 => 1,
            4 => 5,
            5 => 4,
            s => s,
        };
        if alternate != piece.slot
            && let (Some(a), Some(b)) = (
                worn.iter().find(|p| p.slot == piece.slot),
                worn.iter().find(|p| p.slot == alternate),
            )
            && b.value < a.value
        {
            piece.slot = alternate;
        }
        let replace = plan_equip(&equipped, piece.object, piece.slot)?;
        if piece.slot == SLOT_SHIELD && worn.iter().any(|p| p.slot == SLOT_DUAL) {
            return None;
        }
        let mut result = worn
            .iter()
            .filter(|p| !replace.unequip_ids.contains(&p.object))
            .copied()
            .collect::<Vec<_>>();
        piece.slot = replace.target_slot;
        result.push(piece);
        Some(result)
    }
    fn best(&self, items: &[ItemRecord]) -> Vec<EquipStateChange> {
        let initial = self.worn(items);
        let spare = items
            .iter()
            .filter(|it| !it.equipped && it.amount == 1 && self.bot.bag.amount(it.self_id) >= 0)
            .filter_map(|it| self.piece(it.self_id, it.id, None, it.enchant))
            .collect::<Vec<_>>();
        if spare.is_empty() {
            return Vec::new();
        }
        let mut chosen = initial.clone();
        let mut value = self.score(&chosen);
        for piece in &spare {
            if let Some(next) = Self::replace(&chosen, *piece) {
                let score = self.score(&next);
                if score > value {
                    value = score;
                    chosen = next
                }
            }
        }
        // A complete set can be better even if one individual part looked worse.
        let mut pool: Vec<_> = initial
            .iter()
            .chain(&spare)
            .copied()
            .filter(|p| matches!(p.slot, 6 | 9..=12 | 15))
            .collect();
        pool.sort_by(|a, b| a.value.total_cmp(&b.value));
        let baseline: Vec<_> = chosen.iter().map(|p| p.armor()).collect();
        let available: Vec<_> = pool.iter().map(|p| p.armor()).collect();
        let optimized = roles::optimize_armor(
            &baseline,
            &available,
            &self.bot.role,
            self.class,
            f64::INFINITY,
        );
        let mut candidate = chosen.clone();
        for pick in optimized.into_iter().filter(|p| p.from_available) {
            let piece = pool[pick.index];
            if !candidate.iter().any(|w| w.object == piece.object)
                && let Some(next) = Self::replace(&candidate, piece)
            {
                candidate = next;
            }
        }
        if self.score(&candidate) > value {
            chosen = candidate;
        }
        changes(&initial, &chosen)
    }
}

fn changes(initial: &[Piece], chosen: &[Piece]) -> Vec<EquipStateChange> {
    let mut changes = Vec::new();
    for p in initial {
        if !chosen.iter().any(|w| w.object == p.object) {
            changes.push(EquipStateChange {
                item_id: p.object,
                equipped: false,
                slot: 0,
            });
        }
    }
    for p in chosen {
        if !initial
            .iter()
            .any(|w| w.object == p.object && w.slot == p.slot)
        {
            changes.push(EquipStateChange {
                item_id: p.object,
                equipped: true,
                slot: p.slot,
            });
        }
    }
    changes
}

impl LivingWorld {
    fn finish_equipment(&mut self, i: usize, plan: &[EquipStateChange]) {
        self.bots[i].risk.forget("gear_changed");
        self.bots[i].signal(&mut self.trace, situations::Event::GearChanged, self.last_tick_ms);
        self.bots[i].commissions.retain(|(_, object)| {
            let worn = plan.iter().any(|c| c.equipped && Some(c.item_id) == *object);
            self.work.craft_equipped += u64::from(worn);
            !worn
        });
    }

    /// Bound expensive decisions per tick and stop when the DB is busy. The
    /// regular changed-kit drain refreshes the profile and its visible actor.
    pub(in crate::game_server::bots::living_world) fn improve_kits(
        &mut self,
        world: &LoadedWorldData,
        db: &mut WorldStore,
        cfg: &EnchantConfig,
        now: i64,
    ) {
        if self.bots.is_empty() || self.receipt.is_some() || now < self.suppliers.gear_ms {
            return;
        }
        // At accelerated rates a snapshot may be due on every tick. Give
        // it priority after at most one gear batch in the same window.
        if self.persist_tx.is_some()
            && now >= self.next_persist_ms
            && self.suppliers.gear_window == Some(self.next_persist_ms)
        {
            return;
        }
        self.suppliers.gear_ms = now.saturating_add(500);
        use crate::game_server::perf::elapsed_us;
        use std::time::Instant;
        let tick = Instant::now();
        let mut orders = Vec::new();
        for _ in 0..self.bots.len().min(128) {
            let i = self.suppliers.cursor % self.bots.len();
            self.suppliers.cursor = i + 1;
            let b = &self.bots[i];
            if b.dead
                || !matches!(
                    b.activity.as_str(),
                    "hunting" | "traveling" | "shopping" | "resting" | "grouped"
                )
                || b.observing_raid.is_some()
                || b.extra_stats.contains_key("nativeOrderItem")
                || b.errand.as_ref().is_some_and(|e| e.holds_materials())
                || self.is_trading(b.id)
                || self.changing_kit(b.id)
                || b.bag.upgrade.is_some()
                || !b.bag.unseals.is_empty()
                || self.bot_visibility.is_retaliating(b.id)
                || self.bot_visibility.is_pve_active(b.id)
                || self.pending_training.contains(&b.id)
            {
                continue;
            }
            let Some(p) = b.profile.as_ref().filter(|p| !p.gear_reviewed) else { continue };
            self.work.kit_reviews += 1;
            let items = &p.kit.items;
            if !items.iter().any(|it| {
                !it.equipped
                    && it.amount > 0
                    && (resolve_enchant_scroll(it.self_id).is_some()
                        || (it.amount == 1
                            && world
                                .item_wire
                                .get(&it.self_id)
                                .is_some_and(|m| m.slot > 0 && !m.stackable)))
            }) {
                self.bots[i]
                    .profile
                    .as_mut()
                    .expect("bot profile was loaded")
                    .gear_reviewed = true;
                continue;
            }
            let plan = Policy::new(world, b).best(items);
            let order = if plan.is_empty() {
                let Some(enchant) = enchant::plan(self, world, b, items, cfg) else {
                    self.bots[i]
                        .profile
                        .as_mut()
                        .expect("bot profile was loaded")
                        .gear_reviewed = true;
                    continue;
                };
                match writer::Order::enchant(b.id, enchant, world, now) {
                    Ok(order) => order,
                    Err(err) => {
                        self.work.improvement_failures += 1;
                        eprintln!("[living-world] bot {} enchant plan: {err}", b.id);
                        continue;
                    }
                }
            } else {
                writer::Order::equip(b.id, items, plan)
            };
            orders.push(order);
            if orders.len() == 4 {
                break;
            }
        }
        let mut writes = 0;
        if !orders.is_empty() {
            if self.persist_tx.is_some() {
                if let Err(err) = self.queue_gear(orders) {
                    self.work.improvement_failures += 1;
                    eprintln!("[living-world] kit batch not queued: {err}");
                } else {
                    self.suppliers.gear_window = Some(self.next_persist_ms);
                }
            } else {
                writes = writer::Outcomes::apply(orders, db).finish(self, false);
            }
        }
        let peak = &mut self.work.peak_us;
        peak.kit_plan = peak.kit_plan.max(elapsed_us(tick).saturating_sub(writes));
    }
}

/// Keep a combat reserve even on the way back from a dealer. Check
/// eligibility twice because level, gear and burden can change en route.
pub(super) fn budget(shops: &Suppliers, b: &BotState) -> Option<i64> {
    if b.adena <= 0 || b.bag.edits.iter().any(|e| !e.stackable && e.amount > 0) {
        return None;
    }
    gear_funds(shops,b)
}

// Keep the second blade affordable without reducing the refill budget.
pub(super) fn optional_funds(shops: &Suppliers, b: &BotState, funds: i64) -> i64 {
    funds.saturating_sub(shops.forges.reserve(b)).max(0)
}

fn gear_funds(shops: &Suppliers, b: &BotState) -> Option<i64> {
    let plan = kit::read(b);
    let reserve = Need::current(b)?
        .iter()
        .take(if plan.is_some() { 1 } else { 4 })
        .filter(|n| n.minimum > 0)
        .filter_map(|n| {
            let q = shops
                .quote(b, n.id)
                .or_else(|| shops.workshops.quote(b, n.id))?;
            b.shot_budget
                .funds(q.id, q.price)
                .then(|| q.price.saturating_mul(n.minimum))
        })
        .fold(0i64, i64::saturating_add);
    let refill = plan.map_or(0, |k| k.reserve.ceil() as i64);
    Some(b.adena.saturating_sub(reserve.saturating_add(refill)))
}

impl Suppliers {
    /// Plan from the same stock, personal budget and routes used on a town
    /// visit. Choosing this objective never creates an item or debits a wallet.
    pub(in crate::game_server::bots::living_world) fn strategic_upgrade(
        &self,
        world: &LoadedWorldData,
        b: &BotState,
        role: &str,
    ) -> Option<l2_clan_core::strategy_equip::EquipmentTargetCandidateInput> {
        let (target, cost, route) = if let Some(plan) = luxury::plan(world, self, b) {
            (plan.order.target, plan.spend, "luxury")
        } else {
            let q = upgrade(world, self, b, None)?;
            (q.id, q.price, "market")
        };
        let slot = world.static_world.get_item(target)?.slot;
        Some(l2_clan_core::strategy_equip::EquipmentTargetCandidateInput {
            member_id: b.id as f64,
            item_id: target.into(),
            slot: slot as f64,
            role: role.to_owned(),
            plan_status: "active".into(),
            plan_strategy: route.into(),
            cost_raw: cost as f64,
            effort_raw: 0.,
            source_id: None,
            raid: false,
            already_equipped: false,
        })
    }

    /// Protect the same minimum combat supplies and funded gear upgrade
    /// that this member would buy on the next visit.
    pub(in crate::game_server::bots::living_world) fn contribution_budget(
        &self,
        world: &LoadedWorldData,
        b: &BotState,
    ) -> (i64, bool) {
        let Some(free) = budget(self, b).filter(|v| *v > 0) else {
            return (0, false);
        };
        if wishes::has_plan(b) {
            let held = self.order_budget(b).unwrap_or(0);
            return (held, held < free);
        }
        if let Some(plan) = luxury::plan(world, self, b) {
            return (free.saturating_sub(plan.spend).max(0), true);
        }
        if let Some(q) = upgrade(world, self, b, None) {
            let fee = routes::Route::town(
                b,
                (b.loc_x, b.loc_y, b.loc_z),
                q.at,
                b.spare(routes::SCROLL) > 0,
            )
            .map_or(0, |r| r.fee());
            (
                free.saturating_sub(q.price.saturating_add(fee)).max(0),
                true,
            )
        } else {
            (free, false)
        }
    }
}

fn benefit(policy: &Policy<'_>, worn: &[Piece], current: f64, id: u32) -> Option<f64> {
    benefit_at(policy, worn, current, id, 0)
}

fn benefit_at(policy: &Policy<'_>, worn: &[Piece], current: f64, id: u32, enchant: i16) -> Option<f64> {
    if policy.bot.spare(id) > 0 {
        return None;
    }
    let piece = policy.piece(id, -1, None, enchant)?;
    let trial = Policy::replace(worn, piece)?;
    let gain = policy.score(&trial) - current;
    (gain > 0.).then_some(gain)
}

/// Score a set of offers against one snapshot of the current paperdoll.
pub(super) struct Fitting<'a> {
    policy: Policy<'a>,
    worn: Vec<Piece>,
    score: f64,
}

impl<'a> Fitting<'a> {
    pub fn new(world: &'a LoadedWorldData, b: &'a BotState) -> Option<Self> {
        let policy = Policy::new(world, b);
        let worn = policy.worn(&b.profile.as_ref()?.kit.items);
        let score = policy.score(&worn);
        Some(Self { policy, worn, score })
    }

    fn rank(&self, slot: i32) -> Option<i32> {
        let piece = self.worn.iter().find(|p| p.slot == slot)?;
        let meta = self.policy.world.static_world.get_item_meta(piece.id)?;
        if self.policy.kinds.weapon_kinds.as_slice() == ["Weapon.Dual"]
            && matches!(slot, SLOT_WEAPON | SLOT_DUAL) && meta.kind != "Weapon.Dual" {
            return None;
        }
        Some(roles::rank_index(shots::normalize_rank(&meta.rank)))
    }

    /// C and then B are working-kit milestones, not limits on what may
    /// be worn from a drop. No luxury helmet exists to block progression.
    pub fn acquisition_cap(&self) -> i32 {
        for grade in [2, 3] {
            if self.policy.band <= grade { break; }
            let c = |slot| self.rank(slot).is_some_and(|r| r >= grade);
            if !((c(SLOT_WEAPON) || c(SLOT_DUAL))
                && (c(SLOT_FULL_ARMOR) || (c(SLOT_CHEST) && c(SLOT_PANTS)))
                && [SLOT_HANDS, SLOT_FEET, SLOT_EAR_L, SLOT_EAR_R, SLOT_FINGER_L, SLOT_FINGER_R, SLOT_NECK]
                    .into_iter().all(c)) {
                return grade;
            }
        }
        self.policy.band
    }

    pub fn dual_gap(&self) -> Option<(i32, i32)> {
        if self.policy.kinds.weapon_kinds.as_slice() != ["Weapon.Dual"] {
            return None;
        }
        let current = self.rank(SLOT_DUAL).unwrap_or(-1);
        let cap = self.acquisition_cap();
        (current < cap).then_some((current, cap))
    }

    pub fn enchanted_gain(&self, id: u32, enchant: i16) -> Option<f64> {
        benefit_at(&self.policy, &self.worn, self.score, id, enchant)
    }

    // Compare a committed spare with the worn kit. gain() deliberately
    // rejects owned items, so it cannot tell us which ones are safe to sell.
    pub(super) fn obsolete_armor(&self, row: &ItemRecord) -> bool {
        let Some(wire) = self.policy.world.item_wire.get(&row.self_id) else { return false };
        let slot = wire.slot as i32;
        if !matches!(slot, SLOT_HEAD | SLOT_CHEST | SLOT_PANTS | SLOT_HANDS | SLOT_FEET) {
            return false;
        }
        let Some(current) = self.worn.iter().find(|p| p.slot == slot) else { return false };
        let Some(spare) = self.policy.piece(row.self_id, row.id, Some(slot), 0) else { return false };
        if spare.value >= current.value || spare.mp > current.mp {
            return false;
        }
        // Keep set upgrades even if the single piece has lower P.Def.
        Policy::replace(&self.worn, spare).is_some_and(|kit| self.policy.score(&kit) <= self.score)
    }

    // Use the optimizer's exact replacement (including the weaker of
    // two accessories). Never liquidate a shield to pay for a weapon.
    pub(super) fn displaced(&self, id: u32) -> Option<(i32, i64, Option<i64>)> {
        let piece = self.policy.piece(id, -1, None, 0)?;
        let after = Policy::replace(&self.worn, piece)?;
        let slot = after.last()?.slot;
        let mut removed = self.worn.iter().filter(|old| !after.iter().any(|p| p.object == old.object));
        let first = removed.next()?;
        if let Some(second) = removed.next() {
            if slot != SLOT_FULL_ARMOR || removed.next().is_some() {
                return None;
            }
            return match (first.slot, second.slot) {
                (SLOT_CHEST, SLOT_PANTS) => Some((slot, first.object, Some(second.object))),
                (SLOT_PANTS, SLOT_CHEST) => Some((slot, second.object, Some(first.object))),
                _ => None,
            };
        }
        (slot == first.slot || matches!((slot, first.slot),
            (SLOT_WEAPON, SLOT_DUAL) | (SLOT_DUAL, SLOT_WEAPON) | (SLOT_FULL_ARMOR, SLOT_CHEST)))
            .then_some((slot, first.object, None))
    }

    pub fn gain(&self, id: u32) -> Option<f64> {
        benefit(&self.policy, &self.worn, self.score, id)
    }
}

/// A previous receipt can still be in the pending inventory edits.
/// Project its equip plan instead of treating the same slot as empty again.
pub(super) fn worth_next(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    id: u32,
    price: i64,
) -> bool {
    if price <= 0
        || !gear_funds(shops, b)
            .is_some_and(|n| optional_funds(shops,b,n).saturating_sub(funding::clan_credit(b).ceil() as i64) >= price)
    {
        return false;
    }
    let Some(p) = &b.profile else {
        return false;
    };
    let policy = Policy::new(world, b);
    let mut worn = policy.worn(&p.kit.items);
    let mut object = -2i64;
    for e in b.bag.edits.iter().filter(|e| !e.stackable && e.amount > 0) {
        if let Some(piece) = policy.piece(e.self_id, object, None, e.enchant as i16)
            && let Some(trial) = Policy::replace(&worn, piece)
            && policy.score(&trial) > policy.score(&worn)
        {
            worn = trial;
            object -= 1;
        }
    }
    benefit(&policy, &worn, policy.score(&worn), id).is_some()
}

pub(super) fn worth_buying(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    id: u32,
    price: i64,
) -> bool {
    let Some(p) = &b.profile else { return false };
    if !budget(shops, b).is_some_and(|funds| price > 0 && price <= optional_funds(shops,b,funds)) {
        return false;
    }
    let policy = Policy::new(world, b);
    let worn = policy.worn(&p.kit.items);
    benefit(&policy, &worn, policy.score(&worn), id).is_some()
}

pub(super) fn upgrade(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    seller: Option<u32>,
) -> Option<Offer> {
    let local = shops
        .towns
        .get(b.current_region.as_str())
        .map_or(&[][..], |t| t.gear.as_slice());
    let p = b.profile.as_ref()?;
    let funds = optional_funds(shops,b,budget(shops, b)?);
    // An empty region is a supplier-only request. At the counter never
    // substitute a different NPC for the seller the hunter walked to.
    let travel = seller.is_none() && b.level >= 20 && !b.current_region.is_empty();
    let mut quotes = vendors::Quotes::default();
    let policy = Policy::new(world, b);
    let worn = policy.worn(&p.kit.items);
    let current = policy.score(&worn);
    let mut best = None;
    let mut gain = 0.;
    let mut spent = i64::MAX;
    let mut consider = |id, npc: Option<&[Offer]>| {
        let Some(improvement) = benefit(&policy, &worn, current, id) else {
            return;
        };
        if improvement < gain {
            return;
        }
        let (mut q, fee) = match npc {
            Some(row) if seller.is_some() => (row[0], 0),
            Some(row) => {
                let Some((q, route)) = quotes.best(b, row, funds, funds) else { return };
                (q, route.fee())
            }
            None => {
                let Some(q) = shops.workshops.quote(b, id) else { return };
                let Some(route) = quotes.route(b, q.at) else { return };
                (q, route.fee())
            }
        };
        if quantity(world, b, id, q.price, 1) != 1 {
            return;
        }
        let total = fee.saturating_add(q.price);
        if total > funds || (improvement == gain && total >= spent) {
            return;
        }
        if q.supplier.is_some() {
            q.available = 1;
        }
        best = Some(q);
        gain = improvement;
        spent = total;
    };
    if travel {
        for row in shops.equipment.offers(funds) {
            consider(row[0].id, Some(row));
        }
    } else {
        for offer in local.iter().take_while(|q| q.price <= funds) {
            if seller.is_some_and(|id| {
                id != offer.npc
                    || distance(b, offer.at) > trips::REACH
                    || b.loc_z.abs_diff(offer.at.2) > 300
            }) {
                continue;
            }
            consider(offer.id, Some(std::slice::from_ref(offer)));
        }
    }
    if seller.is_none() {
        // One score per template, independent of the number of suppliers.
        for &(price, id) in &shops.workshops.gear {
            if price > funds {
                break;
            }
            consider(id, None);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    mod improvements;
    mod purchases;
    mod writer;
    use super::*;
    use crate::game_server::tests::TempDirGuard;
    use std::sync::OnceLock;

    fn setup(
        level: i32,
        class: u32,
    ) -> (
        TempDirGuard,
        Arc<LoadedWorldData>,
        Arc<Mutex<WorldStore>>,
        LivingWorld,
    ) {
        static DATA: OnceLock<Arc<LoadedWorldData>> = OnceLock::new();
        let world = std::sync::Arc::clone(DATA.get_or_init(|| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
            Arc::new(LoadedWorldData::load_from_dir(&path).unwrap())
        }));
        let dir = TempDirGuard::new("gear-policy");
        let mut store = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
        store.set_world_data(std::sync::Arc::clone(&world));
        let store = Arc::new(Mutex::new(store));
        let b = make_bot_with_class(
            &world,
            &[],
            &store,
            50,
            "human",
            50,
            Some(level),
            1000,
            78,
            Some(class),
            None,
            None,
        )
        .unwrap();
        let mut l = LivingWorld::default();
        l.suppliers = Suppliers::build(&world);
        l.add_bot(b);
        (dir, world, store, l)
    }
    fn reload(l: &mut LivingWorld, world: &LoadedWorldData, db: &mut WorldStore) {
        let b = &mut l.bots[0];
        let kit = Kit {
            items: db.load_items(b.id).unwrap(),
            skills: db.skills_for_character(b.id),
        };
        profile::refresh(b, world, kit, &[], false);
    }

    #[test]
    fn tank_values_an_ordinary_shield_at_its_combat_block_rate() {
        let (_dir, w, _store, living) = setup(40, 5);
        let policy = Policy::new(&w, &living.bots[0]);
        let shield = w.static_world.get_item(19).unwrap();
        assert_eq!(shield.shield_rate, 0.);
        let offer = policy.piece(19, 0, None, 0).expect("Small Shield for a Paladin");
        assert_eq!(offer.slot, SLOT_SHIELD);
        assert_eq!(offer.value, shield.p_def * l2_hot_combat_core::DEFAULT_SHIELD_RATE / 100.);
        assert!(policy.score(&[offer]) > policy.score(&[]));
        assert_eq!(effective_shield_rate(15.), 15.);
    }

    #[test]
    fn an_affordable_upgrade_uses_real_rows_and_obeys_grade_and_reserve() {
        let (_dir, world, store, mut l) = setup(12, 0);
        let b = &mut l.bots[0];
        b.current_region = "Giran".into();
        b.adena = 0;
        assert!(upgrade(&world, &l.suppliers, b, None).is_none());
        let p = Policy::new(&world, b);
        assert!(
            p.piece(129, -1, None, 0).is_none(),
            "no D sword at level 12"
        );
        b.adena = 1_000_000;
        let q = upgrade(&world, &l.suppliers, b, None).expect("available NG upgrade");
        let old = b.adena;
        assert_eq!(purchase(&world, b, &mut l.work, q, 1), 1);
        assert_eq!(b.adena, old - q.price);
        assert!(
            upgrade(&world, &l.suppliers, b, None).is_none(),
            "cannot order a second copy before receipt"
        );
        let mut db = store.lock().unwrap();
        let rows = l.snapshot_rows(&l.bots, 3000);
        l.commit_snapshot(&mut db, &rows, &[]).unwrap();
        let id = l.bots[0].id;
        let object = db
            .load_items(id)
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == q.id && !it.equipped)
            .unwrap()
            .id;
        let cfg = EnchantConfig::default();
        l.improve_kits(&world, &mut db, &cfg, 4000);
        let kit = db.load_items(id).unwrap();
        assert!(kit.iter().any(|it| it.id == object && it.equipped));
        let mut slots = HashSet::new();
        assert!(
            kit.iter()
                .filter(|it| it.equipped)
                .all(|it| slots.insert(it.slot))
        );
        assert_eq!(l.work.gear_upgrades, 1);
        reload(&mut l, &world, &mut db);
        l.improve_kits(&world, &mut db, &cfg, 5000);
        let reviews = l.work.kit_reviews;
        l.improve_kits(&world, &mut db, &cfg, 6000);
        assert_eq!(l.work.kit_reviews, reviews, "unchanged kit");
        let mut incoming = kit.iter().find(|it| it.id == object).unwrap().clone();
        incoming.equipped = false;
        incoming.id += 90_000;
        l.bots[0].apply_receipt(incoming);
        l.improve_kits(&world, &mut db, &cfg, 7000);
        assert_eq!(l.work.kit_reviews, reviews + 1, "new receipt");
        assert_eq!(
            l.work.gear_upgrades, 1,
            "a discarded item cannot win the same comparison"
        );
    }

    #[test]
    fn use_only_grade_matched_scrolls_to_the_configured_safe_cap() {
        let (_dir, world, store, mut l) = setup(32, 1);
        let id = l.bots[0].id;
        let mut db = store.lock().unwrap();
        for scroll in [951, 955] {
            db.add_item(
                id,
                AddItemSpec {
                    self_id: scroll,
                    name: world.item_wire[&scroll].name.clone(),
                    amount: 4,
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let mut cfg = EnchantConfig::default();
        cfg.safe_max = 2;
        for n in 1..=4 {
            reload(&mut l, &world, &mut db);
            l.improve_kits(&world, &mut db, &cfg, n * 1000);
        }
        assert_eq!(l.work.safe_enchants, 2);
        let kit = db.load_items(id).unwrap();
        assert_eq!(kit.iter().find(|it| it.self_id == 951).unwrap().amount, 4);
        assert_eq!(kit.iter().find(|it| it.self_id == 955).unwrap().amount, 2);
        assert!(
            kit.iter()
                .any(|it| it.equipped && it.enchant == 2 && matches!(it.slot, 7 | 14))
        );
    }
}
