//! Physical overflow and refill of shot stock. Use the C4 warehouse
//! (including its fee and slot limit) so unloaded goods survive handoffs
//! without showing up as a sale in the supplier ledger.
use super::*;
use crate::persistence::{WAREHOUSE_DEPOSIT_FEE_PER_SLOT as FEE, bot_storage::Transfer};
use l2_bot_economy_core::merchant_stock::{self as stock, GRADED_SHOTS};
use l2_items_core::eligibility::{can_deposit_item, can_withdraw_item};

pub(super) fn available(bot: &BotState, id: u32) -> i64 {
    bot.warehouse
        .as_ref()
        .and_then(|s| s.stacks.get(&id))
        .copied()
        .unwrap_or_default()
}

pub(super) fn move_stack(
    world: &LoadedWorldData,
    b: &mut BotState,
    id: u32,
    amount: i64,
    work: &mut BotWork,
) -> bool {
    transfer(world, b, id, amount, work, false)
}

pub(super) fn take_companion_shots(
    world: &LoadedWorldData,
    b: &mut BotState,
    id: u32,
    missing: i64,
    work: &mut BotWork,
) -> bool {
    if b.activity != "party_companion" || b.phase != "hot" || !stock::is_graded_shot(id) {
        return false;
    }
    let take = available(b, id).min(missing).min(room(world, b, id));
    take > 0 && transfer(world, b, id, -take, work, true)
}

fn transfer(
    world: &LoadedWorldData,
    b: &mut BotState,
    id: u32,
    amount: i64,
    work: &mut BotWork,
    companion: bool,
) -> bool {
    let Some(wire) = world.item_wire.get(&id) else {
        return false;
    };
    let Some(p) = &b.profile else { return false };
    let shots = stock::is_graded_shot(id);
    let kind = world
        .static_world
        .get_item_meta(id)
        .map(|m| m.kind.as_str());
    if b.dead
        || !wire.stackable
        || (!shots && kind != Some("Other.Material"))
        || (shots && b.phase != "cold" && !companion)
        || b.afk_shop.is_some()
        || b.observing_raid.is_some()
        || l2_world_data::restart::closes_towns(b.karma)
        || p.kit
            .items
            .iter()
            .any(|i| i.self_id == id && i.enchant != 0)
    {
        return false;
    }
    if b.warehouse.as_ref().is_some_and(|w| w.split.contains(&id)) {
        return false;
    }
    let parked = available(b, id);
    let Some(next) = parked
        .checked_add(amount)
        .filter(|n| (0..=i64::from(i32::MAX)).contains(n))
    else {
        return false;
    };
    if amount == 0 || parked < 0 {
        return false;
    }
    if amount > 0 {
        let expand = p.kit.skills.iter().find(|s| s.0 == 1371).map_or(0, |s| s.1);
        let limit = crate::warehouse_limits::personal_warehouse_capacity(b.race, expand);
        let slots = b.warehouse.as_ref().map_or(0, |s| s.occupied);
        if !can_deposit_item(id, amount, false, wire.class2.into(), kind, false)
            || !crate::warehouse_limits::warehouse_deposit_fits(
                limit,
                slots,
                usize::from(parked == 0),
            )
            || b.spare(id) < amount
            || b.adena < FEE
        {
            return false;
        }
        b.adena -= FEE;
        work.storage_fees += FEE as u64;
        if shots {
            work.stored_shots += amount as u64;
        } else {
            work.stored_materials += amount as u64;
            work.stored_stacks += 1;
        }
    } else {
        if !can_withdraw_item(true, false, true, parked, -amount)
            || !b.can_receive(world, id, -amount, true)
        {
            return false;
        }
        if shots {
            work.retrieved_shots += amount.unsigned_abs();
        } else {
            work.retrieved_materials += amount.unsigned_abs();
        }
    }
    let vault = b.warehouse.get_or_insert_with(Default::default);
    if parked == 0 {
        vault.occupied += 1;
    }
    if next == 0 {
        vault.stacks.remove(&id);
        vault.occupied -= 1;
    } else {
        vault.stacks.insert(id, next);
    }
    b.bag.store(Transfer {
        id,
        amount,
        name: wire.name.clone(),
    });
    b.bag.push(AddItemSpec {
        self_id: id,
        amount: -amount,
        name: wire.name.clone(),
        stackable: true,
        enchant: 0,
        slot: wire.slot as i32,
    });
    true
}

/// Keep one personal refill of each reachable type, then allocate full
/// JS lots to the grades actually worn. One pass per market interval.
pub(super) fn targets(bots: &[BotState]) -> HashMap<u32, f64> {
    let mut users = HashMap::<u32, usize>::new();
    let mut suppliers = 0;
    for bot in bots {
        if bot.dead {
            continue;
        }
        if has_open_craft_shop(bot) {
            suppliers += 1;
            continue;
        }
        if !matches!(
            bot.activity.as_str(),
            "hunting" | "traveling" | "raid" | "party_companion" | "resting"
        ) {
            continue;
        }
        let Some(p) = &bot.profile else { continue };
        let kind = ammo::kind(bot, p.ammo);
        let id = shots::shot_id_for(kind, p.ammo.rank) as u32;
        if stock::is_graded_shot(id) {
            *users.entry(id).or_default() += 1;
        }
    }
    GRADED_SHOTS
        .into_iter()
        .map(|id| {
            let refills = 1 + users
                .get(&id)
                .copied()
                .unwrap_or_default()
                .div_ceil(suppliers.max(1));
            (id, stock::SHOT_STOCK_UNITS.min(refills as f64 * 3000.))
        })
        .collect()
}

fn room(world: &LoadedWorldData, b: &BotState, id: u32) -> i64 {
    let Some((_, load, _, max)) = b.inventory_limits(world) else {
        return 0;
    };
    let mass = world.item_wire.get(&id).map_or(0., |w| w.mass);
    if mass <= 0. {
        return i32::MAX.into();
    }
    (((max * 0.5).ceil() - 1. - load).max(0.) / mass).floor() as i64
}

fn refill(world: &LoadedWorldData, b: &mut BotState, id: u32, missing: i64, work: &mut BotWork) {
    let parked = available(b, id);
    if parked <= 0 || missing <= 0 {
        return;
    }
    let take = parked.min(missing).min(room(world, b, id));
    if take > 0 {
        move_stack(world, b, id, -take, work);
    }
}

pub(super) fn supplier_visit(
    world: &LoadedWorldData,
    b: &mut BotState,
    targets: &HashMap<u32, f64>,
    work: &mut BotWork,
) {
    if b.phase != "cold" {
        return;
    }
    for id in GRADED_SHOTS {
        let Some(&target) = targets.get(&id) else {
            continue;
        };
        let surplus = b.spare(id) - target as i64;
        // Ignore small changes at a level boundary to avoid repeated fees.
        if surplus >= 1_000 {
            move_stack(world, b, id, surplus, work);
        }
    }
    if b.warehouse.is_some() {
        for id in GRADED_SHOTS {
            let Some(&target) = targets.get(&id) else {
                continue;
            };
            refill(world, b, id, target as i64 - b.spare(id), work);
        }
    }
}

/// An ordinary hunter keeps the compatible grade. Recover personal stock
/// before spending at an NPC or another bot's counter.
pub(super) fn hunter_visit(world: &LoadedWorldData, b: &mut BotState, work: &mut BotWork) {
    if b.phase != "cold" || b.observing_raid.is_some() {
        return;
    }
    let Some([_, shots, ..]) = Need::current(b) else {
        return;
    };
    let mut unwanted = Vec::new();
    if let Some(p) = &b.profile {
        for row in &p.kit.items {
            if !row.equipped
                && row.self_id != shots.id
                && stock::is_graded_shot(row.self_id)
                && ![
                    ShotKind::BlessedSpiritshot,
                    ShotKind::Spiritshot,
                    ShotKind::Soulshot,
                ]
                .into_iter()
                .any(|kind| shots::is_compatible(kind, row.self_id as i32, p.ammo.rank))
            {
                unwanted.push(row.self_id);
            }
        }
    }
    for id in unwanted {
        move_stack(world, b, id, b.spare(id), work);
    }
    refill(world, b, shots.id, shots.missing, work);
}
