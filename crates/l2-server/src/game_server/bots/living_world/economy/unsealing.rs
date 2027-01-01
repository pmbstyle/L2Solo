//! The solo scheduler and the player's companion use the same local
//! counter. The normal trip carries the fare and return leg. Receipts
//! preserve each individual object, including equipped jewelry pairs.
use super::*;
use crate::game_server::{
    bots::{buffs, companions::gifts},
    giran_mammon::NPC,
};
use crate::persistence::{
    ItemRecord,
    giran_mammon::{Exchange, options},
};
use l2_bot_policy_core::equip_compat;

fn product(source: u32, style: &str, explicit: Option<u32>) -> Option<u32> {
    let recipes = options(source);
    explicit
        .filter(|&want| recipes.iter().any(|r| r.product_id == want))
        .or_else(|| {
            recipes
                .iter()
                .find(|r| r.style.as_deref().is_none_or(|s| s == style))
                .map(|r| r.product_id)
        })
}

fn requested(b: &BotState, source: u32) -> Option<u32> {
    let plan = b.extra_stats.get("equipmentPlan")?;
    let exchange = &plan["unseal"];
    let result = exchange["productId"].as_u64()?;
    (exchange["sourceId"].as_u64() == Some(source.into())
        && plan["target"]["selfId"].as_u64() == Some(result))
    .then(|| u32::try_from(result).ok())
    .flatten()
}

fn choice(w: &LoadedWorldData, b: &BotState, item: &ItemRecord) -> Option<Exchange> {
    let id = item.self_id;
    if options(id).is_empty() || b.bag.amount(id) != 0 || !gifts::transferable(b, id, Some(item.id))
    {
        return None;
    }
    let style = equip_compat::profile_for(&b.role, Some(b.class_id.into())).armor_style;
    Exchange::prepare(w, item, product(id, style, requested(b, id))?)
}

pub(super) fn destination(w: &LoadedWorldData, shops: &Suppliers, b: &BotState) -> Option<Point> {
    let at = shops.mammon?;
    if b.dead
        || b.hp <= 0.
        || b.karma > 0
        || b.clan_duty()
        || b.on_ambition()
        || b.observing_raid.is_some()
        || b.afk_shop.is_some()
        || b.errand.is_some()
        || b.bag.upgrade.is_some()
        || !b.bag.unseals.is_empty()
        || b.extra_stats.contains_key("nativeOrderItem")
    {
        return None;
    }
    b.profile
        .as_ref()?
        .kit
        .items
        .iter()
        .any(|i| choice(w, b, i).is_some())
        .then_some(at)
}

pub(super) fn station(locations: &HashMap<u32, Vec<Point>>) -> Option<Point> {
    locations
        .get(&NPC)?
        .iter()
        .copied()
        .find(|&(x, y, z)| regional_town(x.into(), y.into(), z.into()).town.name == "Giran")
}

pub(super) fn exchange(w: &LoadedWorldData, l: &mut LivingWorld, slot: usize) -> bool {
    let b = &l.bots[slot];
    let id = b.id;
    if l.is_trading(id)
        || l.changing_kit(id)
        || l.bot_visibility.is_retaliating(id)
        || l.bot_visibility.is_pve_active(id)
    {
        return false;
    }
    let Some(at) = destination(w, &l.suppliers, b) else {
        return false;
    };
    if distance(b, at) > 200. || b.loc_z.abs_diff(at.2) > 200 {
        return false;
    }
    let changes = b
        .profile
        .as_ref()
        .expect("bot profile was loaded")
        .kit
        .items
        .iter()
        .filter_map(|i| choice(w, b, i))
        .collect::<Vec<_>>();
    if changes.is_empty() {
        return false;
    }
    l.work.unsealed_items += changes.len() as u64;
    let b = &mut l.bots[slot];
    b.bag.unseals = changes;
    // Recalculate from the projected kit immediately. A refresh from the
    // old database while the checkpoint is in flight applies the same view.
    buffs::recompute_visible(b, w, &mut l.bot_visibility);
    b.risk.forget("unsealed");
    l.link_snapshot(id);
    true
}

#[cfg(test)]
mod tests;
