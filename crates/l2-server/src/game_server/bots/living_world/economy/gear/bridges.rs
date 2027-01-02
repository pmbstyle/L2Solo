//! Financed NPC replacements from GearAcquisitionPlanner.equipmentBridgeReason.
//! Use the same physical paperdoll, prices, route and seller as the trip.
use super::*;
use l2_bot_party_core::stay::Bridge;

pub(in crate::game_server::bots::living_world::economy) enum Trip {
    Single(Bridge, Offer, routes::Route),
    Pair(luxury::Plan),
}

fn weapon(slot: i32) -> bool {
    matches!(slot, SLOT_WEAPON | SLOT_DUAL)
}
fn body(slot: i32) -> bool {
    matches!(slot, SLOT_CHEST | SLOT_PANTS | SLOT_FULL_ARMOR)
}

#[derive(Default)]
struct Missing {
    weapon: bool,
    armor: bool,
    dual: bool,
}

fn needs(policy: &Policy<'_>) -> Missing {
    let b = policy.bot;
    let Some(p) = b.profile.as_ref() else {
        return Missing::default();
    };
    let dual = policy.kinds.weapon_kinds.as_slice() == ["Weapon.Dual"];
    let mut armed = false;
    let mut wrong = false;
    for item in &p.kit.items {
        if item.amount <= 0 {
            continue;
        }
        let slot = if item.equipped {
            item.slot
        } else {
            // An unworn weapon waiting for the paperdoll update is sufficient.
            if armed {
                continue;
            }
            let Some(w) = policy.world.item_wire.get(&item.self_id) else {
                continue;
            };
            w.slot as i32
        };
        if weapon(slot) && !armed {
            armed = policy
                .piece(item.self_id, item.id, None, item.enchant)
                .is_some()
                && (!dual
                    || policy
                        .world
                        .static_world
                        .get_item_meta(item.self_id)
                        .is_some_and(|m| m.kind == "Weapon.Dual"));
        } else if item.equipped && body(slot) {
            wrong |= policy
                .piece(item.self_id, item.id, None, item.enchant)
                .is_none();
        }
    }
    Missing {
        weapon: !armed && !dual,
        armor: wrong,
        dual: !armed && dual,
    }
}

fn wallet(shops: &Suppliers, b: &BotState, reason: Bridge) -> i64 {
    let free = b
        .adena
        .saturating_sub(funding::clan_credit(b).ceil() as i64)
        .max(0);
    match reason {
        Bridge::Weapon => free,
        Bridge::ClassArmor => free.min(budget(shops, b).unwrap_or(0)),
    }
}

pub(in crate::game_server::bots::living_world::economy) fn find(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
) -> Option<Trip> {
    if b.adena <= 0
        || b.level < 2
        || b.dead
        || b.kills == 0
        || b.clan_duty()
        || b.material_team()
        || b.observing_raid.is_some()
        || b.on_ambition()
        || l2_world_data::restart::closes_towns(b.karma)
        || b.bag.edits.iter().any(|v| !v.stackable && v.amount > 0)
    {
        return None;
    }
    let policy = Policy::new(w, b);
    let need = needs(&policy);
    if need.dual
        && let Some(f) = Fitting::new(w, b)
        && let Some(funds) = budget(shops, b)
        && let Some(plan) = shops.forges.plan(w, shops, b, &f, funds)
    {
        return Some(Trip::Pair(plan));
    }
    if !need.weapon && !need.armor {
        return None;
    }
    let here = (b.loc_x, b.loc_y, b.loc_z);
    if need.weapon {
        let funds = wallet(shops, b, Bridge::Weapon);
        let mut quotes = vendors::Quotes::default();
        let mut best = None;
        let mut key = (false, i64::MAX, i64::MAX, 0.);
        for row in shops.equipment.weapons(funds) {
            let id = row[0].id;
            if key.0 && row[0].price > key.1 {
                break;
            }
            let Some(p) = policy.piece(id, -1, None, 0) else {
                continue;
            };
            let Some(m) = w.static_world.get_item_meta(id) else {
                continue;
            };
            let grade = roles::rank_index(shots::normalize_rank(&m.rank));
            let desired = grade >= policy.band.min(2);
            if desired < key.0 || b.spare(id) > 0 {
                continue;
            }
            let Some((q, route)) = quotes.best(b, row, funds, funds) else {
                continue;
            };
            let total = q.price.saturating_add(route.fee());
            if desired == key.0 && (total, route.duration, -p.value) >= (key.1, key.2, -key.3)
                || quantity(w, b, id, q.price, 1) != 1
            {
                continue;
            }
            best = Some(Trip::Single(Bridge::Weapon, q, route));
            key = (desired, total, route.duration, p.value);
        }
        if best.is_some() {
            return best;
        }
    }
    // As in npcClassArmorBridgePlan, the next normal upgrade must
    // itself be a body piece. Do not invent a second upgrade order.
    if need.armor {
        let q = upgrade(w, shops, b, None)?;
        if q.supplier.is_some() || !body(w.item_wire.get(&q.id)?.slot as i32) || b.spare(q.id) > 0 {
            return None;
        }
        let route = routes::Route::town(b, here, q.at, b.spare(routes::SCROLL) > 0)?;
        if q.price.saturating_add(route.fee()) <= wallet(shops, b, Bridge::ClassArmor) {
            return Some(Trip::Single(Bridge::ClassArmor, q, route));
        }
    }
    None
}

// Keep first-grade purchases separate from emergency arming: a working
// NG weapon must not consume clan money or the combat refill reserve.
fn missing_grade(policy: &Policy<'_>) -> bool {
    let b = policy.bot;
    if b.level < 20 {
        return false;
    }
    let Some(profile) = &b.profile else {
        return false;
    };
    let mut armed = false;
    for it in &profile.kit.items {
        if it.amount <= 0 || !(if it.equipped {
            weapon(it.slot)
        } else {
            policy.world.item_wire.get(&it.self_id).is_some_and(|v| weapon(v.slot as i32))
        }) {
            continue;
        }
        let Some(m) = policy.world.static_world.get_item_meta(it.self_id) else {
            continue;
        };
        let rank = roles::rank_index(shots::normalize_rank(&m.rank));
        // An inherited sword still needs upgrading even when a starter
        // dagger in the bag satisfies the emergency arming check.
        if it.equipped {
            if rank >= 1 {
                return false;
            }
            armed |= rank == 0;
        } else if rank >= 1 && policy.piece(it.self_id, it.id, None, it.enchant).is_some() {
            return false;
        }
    }
    armed
}

fn grade_funds(shops: &Suppliers, b: &BotState) -> Option<i64> {
    Some(budget(shops, b)?.saturating_sub(funding::clan_credit(b).ceil() as i64))
}

pub(in crate::game_server::bots::living_world::economy) fn first_grade(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
) -> Option<Trip> {
    if b.level < 20
        || !shops.equipment.affordable_d(b.adena)
        || b.kills == 0
        || b.material_team()
        || b.observing_raid.is_some()
        || b.on_ambition()
        || b.clan_duty()
        || b.dead
        || l2_world_data::restart::closes_towns(b.karma)
        || b.kill_progress > 0.
        || b.hunt.as_ref().is_some_and(|m| m.engaged())
        || b.empty_quiver()
    {
        return None;
    }
    let policy = Policy::new(w, b);
    // Review the first C pair as a weapon purchase even when the bot
    // already owns D duals or its wish queue is saving for a dearer pair.
    if b.level >= 40 && policy.kinds.weapon_kinds.as_slice() == ["Weapon.Dual"]
        && b.profile.as_ref().is_some_and(|p| p.ammo.rank == "d")
    {
        let funds = grade_funds(shops,b)?;
        let fit = Fitting::new(w,b)?;
        return shops.forges.plan(w,shops,b,&fit,funds).map(Trip::Pair);
    }
    if !missing_grade(&policy) {
        return None;
    }
    let funds = grade_funds(shops, b)?;
    if !shops.equipment.affordable_d(funds) {
        return None;
    }
    let fit = Fitting::new(w, b)?;
    if policy.kinds.weapon_kinds.as_slice() == ["Weapon.Dual"] {
        return shops.forges.plan(w, shops, b, &fit, funds).map(Trip::Pair);
    }
    let space = surplus::weapon::Space::new(w, shops, b)?;
    let mut quotes = vendors::Quotes::default();
    let mut best = None;
    let dual = blades::future_dualist(b);
    let mut key = (true, i64::MAX, i64::MAX, i64::MAX, 0.);
    for row in shops.equipment.weapons(funds) {
        let id = row[0].id;
        if !vendors::is_d(w, id) {
            continue;
        }
        let Some(gain) = fit.gain(id) else { continue };
        let Some((q, route)) = quotes.best(b, row, funds, funds) else {
            continue;
        };
        let price = q.price.saturating_add(route.fee());
        let partner = dual.then(|| shops.forges.partner(id)).flatten();
        // Compare the whole pair, with the ordinary D route as fallback.
        let score = (partner.is_none(), partner.map_or(0, |p|price.saturating_add(p)),
            route.duration, price, -gain);
        if score < key && space.plan(&[id]).is_some() {
            key = score;
            best = Some(Trip::Single(Bridge::Weapon, q, route));
        }
    }
    best
}

pub(in crate::game_server::bots::living_world::economy) fn resolve(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    goal: Point,
    npc: u32,
    item: u32,
    price: i64,
) -> Option<(Offer, Vec<surplus::weapon::Sale>)> {
    if b.dead
        || b.party_id.is_some()
        || b.clan_duty()
        || b.on_ambition()
        || b.observing_raid.is_some()
        || b.spare(item) > 0
        || l2_world_data::restart::closes_towns(b.karma)
        || b.bag.edits.iter().any(|v| !v.stackable && v.amount > 0)
    {
        return None;
    }
    // A gate transfer can change regions. Validate the actual destination,
    // including the precise NPC and counter, not the hunter's old region.
    let town = regional_town(goal.0 as f64, goal.1 as f64, goal.2 as f64).town;
    let offer = shops
        .towns
        .get(town.name)?
        .gear
        .iter()
        .find(|q| {
            q.npc == npc && q.at == goal && q.id == item && q.price == price && q.available > 0
        })?;
    let policy = Policy::new(w, b);
    let need = needs(&policy);
    let piece = policy.piece(item, -1, None, 0)?;
    if weapon(piece.slot) && vendors::is_d(w, item) && missing_grade(&policy) {
        if price <= 0 || price > grade_funds(shops, b)? || !worth_buying(w, shops, b, item, price) {
            return None;
        }
        let space = surplus::weapon::Space::new(w, shops, b)?;
        return Some((*offer, space.plan(&[item])?.to_vec()));
    }
    let reason = if weapon(piece.slot) && need.weapon {
        Bridge::Weapon
    } else if body(piece.slot) && need.armor && worth_buying(w, shops, b, item, price) {
        Bridge::ClassArmor
    } else {
        return None;
    };
    (price > 0 && price <= wallet(shops, b, reason) && quantity(w, b, item, price, 1) == 1)
        .then_some((*offer, Vec::new()))
}

impl Suppliers {
    /// The same physical checks used for departure. A recruit who
    /// would immediately leave gets an economy review before forming.
    pub(in crate::game_server::bots::living_world) fn would_stay(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
    ) -> bool {
        self.recruit_facts(w, b).joins()
    }

    pub(in crate::game_server::bots::living_world) fn recruit_facts(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
    ) -> l2_bot_party_core::stay::Facts {
        use l2_bot_party_core::stay::{Bag, Facts};
        let bag = b
            .inventory_limits(w)
            .map_or(Bag::Free, |(n, kg, limit, max)| {
                self.sale_need(b, n, kg, limit, max).0
            });
        if bag != Bag::Free {
            return Facts {
                bag,
                ..Default::default()
            };
        }
        let bridge = find(w, self, b).map(|q| match q {
            Trip::Single(reason, ..) => reason,
            Trip::Pair(_) => Bridge::Weapon,
        });
        Facts {
            bag,
            bridge,
            ..Default::default()
        }
    }
}
