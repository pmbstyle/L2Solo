//! Bot-specific WorldObserver projection extracted from `observer_bridge.rs`.

use std::collections::{BTreeSet, HashMap};

mod rows;
mod tracked;
use serde_json::{json, Value};

use crate::data_loader::LoadedWorldData;
use crate::game_server::observer_bridge::class_name;
use crate::game_server::WorldState;
use crate::observer::bot_row::BotRow;

/// Bot-owned fields merged into `observer_bridge::build_live`.
pub(in crate::game_server) struct BotObserverOverlay {
    pub epoch: String,
    pub revision: u64,
    pub bots: Vec<BotRow>,
    pub hot_bots: usize,
    pub merchants: usize,
    pub parties: usize,
    pub active_raids: usize,
    pub raid_bosses: Value,
    pub bot_clans: Vec<Value>,
    pub bot_clan_rows: Vec<Vec<usize>>,
    pub bot_members: usize,
    pub bot_level_counts: Vec<i32>,
    pub bot_war_pairs: BTreeSet<(i64, i64)>,
    pub war_events: Vec<Value>,
    pub market_stores: Vec<Value>,
    pub market_transactions_recent: Vec<Value>,
    pub market_transactions_by_item: Vec<Value>,
    pub market_trades: u64,
    pub market_volume: u64,
    pub market_adena: i64,
    pub total_bot_adena: i64,
    pub events: Vec<Value>,
    pub events_recorded: usize,
    pub bots_enabled: bool,
}

pub(super) fn collect_observer_overlay(
    state: &WorldState,
    world: &LoadedWorldData,
    now_ms: u64,
) -> BotObserverOverlay {
    let living = &state.sim.living;
    let mut bots = state.sim.config.observer.as_ref()
        .map(|observer| observer.take_bot_buffer())
        .unwrap_or_default();
    bots.resize_with(living.bots.len(), BotRow::default);
    let (hot_bots, merchants) = rows::fill(state, world, &mut bots);

    let mut alive = 0usize;
    let mut respawning = 0usize;
    let mut missing = 0usize;
    let mut bosses = Vec::with_capacity(living.raid_bosses.len());
    for boss in &living.raid_bosses {
        if boss.alive {
            alive += 1;
        } else if boss.respawn_at_ms > 0 {
            respawning += 1;
        } else {
            missing += 1;
        }
        let remaining = if boss.alive {
            0
        } else {
            boss.respawn_at_ms.saturating_sub(now_ms as i64).max(0)
        };
        bosses.push(json!({
            "id": boss.npc_id,
            "name": boss.name,
            "level": boss.level,
            "status": if boss.alive { "alive" } else if boss.respawn_at_ms>0 { "respawning" } else { "missing" },
            "objectId": boss.object_id,
            "hp": boss.hp,
            "maxHp": boss.max_hp,
            "loc": {"locX": boss.x, "locY": boss.y, "locZ": boss.z},
            "spawnLoc": {"locX": boss.x, "locY": boss.y, "locZ": boss.z},
            "location": {"name": "world", "area": null},
            "respawnAt": if boss.alive || boss.respawn_at_ms==0 { Value::Null } else { json!(boss.respawn_at_ms) },
            "remainingMs": remaining,
            "respawnMs": boss.respawn_ms
        }));
    }
    let raid_bosses = json!({
        "generatedAt": now_ms,
        "total": living.raid_bosses.len(),
        "counts": {"alive": alive, "respawning": respawning, "missing": missing},
        "bosses": bosses
    });

    let mut bot_war_pairs: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut war_map: HashMap<i64, BTreeSet<i64>> = HashMap::new();
    for c in &living.clans {
        for &target in &c.at_war_with {
            if target != c.id {
                bot_war_pairs.insert((c.id, target));
                war_map.entry(c.id).or_default().insert(target);
            }
        }
    }
    for &(att, def) in &state.sim.player_clan_wars {
        if att != def {
            war_map.entry(att).or_default().insert(def);
        }
    }
    let mut bot_clans = Vec::with_capacity(living.clans.len());
    let mut bot_clan_rows = Vec::with_capacity(living.clans.len());
    let mut bot_members = 0usize;
    let mut bot_level_counts = Vec::with_capacity(living.clans.len());
    for clan in &living.clans {
        let members: Vec<usize> = clan.members.iter()
            .filter_map(|id| living.by_id.get(id).copied())
            .collect();
        bot_members += members.len();
        bot_level_counts.push(clan.level);
        let auto_war_targets: Vec<i64> = war_map
            .get(&clan.id)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        bot_clans.push(json!({
            "id": clan.id,
            "name": clan.name,
            "level": clan.level,
            "leaderId": clan.leader_id,
            "crestId": 0,
            "allyId": 0,
            "allyName": "",
            "members": [],
            "memberCount": members.len(),
            "bots": members.len(),
            "players": 0,
            "online": members.len(),
            "autonomous": true,
            "playerManaged": false,
            "atWarWith": auto_war_targets,
            "foundedAt": clan.founded_at,
        }));
        bot_clan_rows.push(members);
    }

    let war_events: Vec<Value> = living
        .events
        .iter()
        .filter(|e| e.get("type").and_then(Value::as_str) == Some("clan_war"))
        .cloned()
        .collect();

    let mut market_stores = Vec::new();
    for listing in living.market.iter().take(300) {
        let kind = world
            .static_world
            .get_item_meta(listing.self_id)
            .map(|m| m.kind.clone())
            .unwrap_or_else(|| "Other".to_string());
        let side = if listing.store_type == 3 { "wtb" } else { "wts" };
        market_stores.push(json!({
            "id": format!("bot:{}", listing.id),
            "source": if listing.afk_line_id.is_some() { "afk_trade" } else { "bot_merchant_fallback" },
            "conditional": false,
            "kind": "shop",
            "custodyPolicy": null,
            "expiresAt": null,
            "ownerId": listing.owner_id,
            "ownerName": listing.owner_name,
            "storeType": listing.store_type,
            "side": side,
            "title": listing.name,
            "town": listing.town,
            "loc": {"locX": listing.loc_x, "locY": listing.loc_y, "locZ": listing.loc_z},
            "items": [{
                "selfId": listing.self_id,
                "name": listing.name,
                "kind": kind,
                "count": listing.count,
                "price": listing.price,
                "enchant": listing.enchant,
                "marketReason": null
            }]
        }));
    }

    let events = living
        .events
        .iter()
        .rev()
        .take(40)
        .cloned()
        .collect::<Vec<_>>();
    let market_transactions_recent = living.market_recent.clone();
    let mut by_item_pairs: Vec<(u32, (u64, u64, u64, String))> = living
        .market_by_item
        .iter()
        .map(|(self_id, value)| (*self_id, value.clone()))
        .collect();
    by_item_pairs.sort_by_key(|&(self_id, _)| self_id);
    let market_transactions_by_item: Vec<Value> = by_item_pairs
        .into_iter()
        .map(|(self_id, (trades, units, adena, name))| {
            json!({
                "selfId": self_id,
                "name": name,
                "trades": trades,
                "items": units,
                "adena": adena,
                "channels": {},
            })
        })
        .collect();

    BotObserverOverlay {
        epoch: format!("native-{:x}", living.started_ms.max(0) as u64),
        revision: living.revision,
        bots,
        hot_bots,
        merchants,
        parties: living.parties.len(),
        active_raids: living.raid_fights.len(),
        raid_bosses,
        bot_clans,
        bot_clan_rows,
        bot_members,
        bot_level_counts,
        bot_war_pairs,
        war_events,
        market_stores,
        market_transactions_recent,
        market_transactions_by_item,
        market_trades: living.market_trades,
        market_volume: living.market_volume,
        market_adena: living.market_adena,
        total_bot_adena: living
            .bots
            .iter()
            .map(|b| b.adena)
            .fold(0i64, i64::saturating_add),
        events,
        events_recorded: living.events.len(),
        bots_enabled: state.sim.config.bot_population.enabled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_observer_overlay_sets_is_pk_from_karma() {
        let (_dir, rt) = super::super::super::teleport::tests::setup_runtime();
        let mut state = rt.state.lock().unwrap();
        for (id, karma) in [(1, 0), (2, 240)] {
            let mut bot = super::super::bot_visibility::tests::make_test_bot(&rt.world_data, 0, 0, 0, 0);
            bot.id = id;
            bot.karma = karma;
            state.sim.living.add_bot(bot);
        }
        let overlay = collect_observer_overlay(&state, &rt.world_data, 1_000);
        for (id, pk) in [(1, false), (2, true)] {
            let row = overlay.bots.iter().find(|b| b.id == id).unwrap();
            assert_eq!(row.json(1_000, &overlay.bots)["isPk"], pk);
        }
    }
}
