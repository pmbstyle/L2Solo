//! A manufacture stall is a real crafter with a book, MP and a wallet.
//! Do not fabricate a player connection for it. The visitor uses the same
//! recipe packets, range checks and material transaction as any other buyer.
use super::*;
use crate::game_server::craft::{self, PlayerManufactureEntry, PlayerManufactureShop};
use l2_world_data::restart::closes_towns;

/// Only seeded public stations have the infrastructure exemption.
/// A crafted title or an open manufacture window is not a station id.
pub(super) fn station(b: &living_world::BotState) -> bool {
    b.extra_stats
        .get("craftStationId")
        .and_then(|v| v.as_str())
        .is_some_and(|v| !v.is_empty())
        || l2_bot_economy_core::craft_shop_enchant::service_station_slot(
            Some(&b.account),
            None,
            b.extra_stats.get("generatedIndex").and_then(|v| v.as_f64()),
        )
        .is_some()
}

/// The same bounded, validated book is visible on the C4 wire and to
/// background customers. Never charge a recipe the owner cannot offer.
pub(super) fn entries(
    world: &LoadedWorldData,
    b: &living_world::BotState,
) -> Option<Vec<PlayerManufactureEntry>> {
    if b.dead
        || !living_world::has_open_craft_shop(b)
        || closes_towns(b.karma)
        || b.afk_shop.is_some()
    {
        return None;
    }
    read_book(world, b, b.extra_stats.get("craftShop")?)
}

pub(super) fn read_book(
    world: &LoadedWorldData,
    b: &living_world::BotState,
    service: &serde_json::Value,
) -> Option<Vec<PlayerManufactureEntry>> {
    let rank = b
        .profile
        .as_ref()?
        .kit
        .skills
        .iter()
        .find(|s| s.0 == 172)?
        .1;
    let mut entries = Vec::new();
    for row in service
        .get("entries")?
        .as_array()?
        .iter()
        .take(l2_bot_economy_core::craft_shop_enchant::MAX_PUBLIC_RECIPES)
    {
        let Some(recipe_id) = row["recipeId"]
            .as_i64()
            .and_then(|id| i32::try_from(id).ok())
        else {
            continue;
        };
        let Some(price) = row["price"]
            .as_i64()
            .filter(|p| (1..=i32::MAX as i64).contains(p))
        else {
            continue;
        };
        let Some(recipe) = world.recipe_by_id(recipe_id) else {
            continue;
        };
        if recipe.recipe_type != "dwarven"
            || recipe.level > rank
            || recipe.level < 1
            || recipe.product_count <= 0
            || !world.item_wire.contains_key(&(recipe.product_id as u32))
            || entries
                .iter()
                .any(|e: &PlayerManufactureEntry| e.recipe_id == recipe_id)
        {
            continue;
        }
        entries.push(PlayerManufactureEntry { recipe_id, price });
    }
    (!entries.is_empty()).then_some(entries)
}

pub(super) fn view(
    world: &LoadedWorldData,
    state: &WorldState,
    visitor: u64,
    id: i64,
) -> Option<(PlayerManufactureShop, i64)> {
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&id)?];
    if b.phase != "hot"
        || state.char_to_conn.contains_key(&id)
        || !l.bot_visibility.is_tracked(id)
        || !state.sessions.get(&visitor)?.known_bots.contains(&id)
    {
        return None;
    }
    let entries = entries(world, b)?;
    let service = b.extra_stats.get("craftShop")?;
    let title = service["title"]
        .as_str()
        .unwrap_or("Craft")
        .chars()
        .take(52)
        .collect();
    Some((
        PlayerManufactureShop {
            dwarven: true,
            title,
            entries,
        },
        b.adena,
    ))
}

pub(super) fn open(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    visitor: u64,
    buyer: i64,
    id: i64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((shop, _)) = view(world, state, visitor, id) else {
        return false;
    };
    craft::show_workshop(store, state, visitor, buyer, id, &shop, out)
}

pub(in crate::game_server) fn quote(
    world: &LoadedWorldData,
    state: &WorldState,
    visitor: u64,
    id: i64,
    recipe: i32,
) -> Option<(i64, i64, bool, (f64, f64))> {
    if state.sessions.get(&visitor)?.viewed_manufacture_crafter != Some(id) {
        return None;
    }
    let (shop, balance) = view(world, state, visitor, id)?;
    let bot = &state.sim.living.bots[*state.sim.living.by_id.get(&id)?];
    Some((
        shop.entries.iter().find(|e| e.recipe_id == recipe)?.price,
        balance,
        station(bot),
        (bot.mp.min(bot.max_mp), bot.max_mp),
    ))
}

pub(in crate::game_server) fn paid(
    state: &mut WorldState,
    id: i64,
    fee: i64,
    mp: f64,
    success: bool,
) {
    let l = &mut state.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    b.adena += fee;
    b.mp = mp.min(b.max_mp);
    l.work.player_craft_orders += 1;
    l.work.player_craft_successes += u64::from(success);
    l.work.player_craft_fees += fee as u64;
}
