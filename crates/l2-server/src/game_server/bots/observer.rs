//! Bot-specific WorldObserver projection extracted from `observer_bridge.rs`.

use std::collections::{BTreeSet, HashMap, HashSet};

use l2_bot_party_core::bot_status_brain::bot_status_ratio;
use serde_json::{json, Value};

use crate::data_loader::LoadedWorldData;
use crate::game_server::observer_bridge::{class_name, race_name};
use crate::game_server::WorldState;

/// Bot-owned fields merged into `observer_bridge::build_live`.
pub(in crate::game_server) struct BotObserverOverlay {
    pub epoch: String,
    pub revision: u64,
    pub bots: Vec<Value>,
    pub hot_bots: usize,
    pub merchants: usize,
    pub parties: usize,
    pub active_raids: usize,
    pub raid_bosses: Value,
    pub bot_clans: Vec<Value>,
    pub bot_clan_ids: HashSet<i64>,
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
    let mut bots = Vec::with_capacity(living.bots.len());
    let mut hot_bots = 0usize;
    let mut merchants = 0usize;
    for bot in &living.bots {
        let hp_pct = (bot_status_ratio(bot.hp, bot.max_hp) * 100.0).round();
        let mp_pct = (bot_status_ratio(bot.mp, bot.max_mp) * 100.0).round();
        let party = bot
            .party_id
            .as_ref()
            .map(|id| json!({"id": id, "leader": false}));
        if bot.phase == "hot" {
            hot_bots += 1;
        }
        if bot.merchant_title.is_some() {
            merchants += 1;
        }
        bots.push(json!({
            "id": bot.id,
            "name": bot.name,
            "kind": "bot",
            "phase": bot.phase,
            "mode": bot.activity,
            "intent": bot.activity,
            "role": if bot.merchant_title.is_some() { "merchant" } else { bot.role.as_str() },
            "level": bot.level,
            "classId": bot.class_id,
            "className": class_name(world, bot.class_id as i32),
            "raceId": bot.race,
            "raceName": race_name(bot.race),
            "exp": bot.exp,
            "adena": bot.adena,
            "equipmentValue": 0,
            "home": {"region": bot.home_region, "visitor": false},
            "region": bot.current_region,
            "area": null,
            "loc": {"locX": bot.loc_x, "locY": bot.loc_y, "locZ": bot.loc_z},
            "spot": {"id": bot.spot_id, "npcId": bot.mob_id, "name": bot.mob_name},
            "vitals": {"hp": bot.hp, "maxHp": bot.max_hp, "hpPct": hp_pct, "mp": bot.mp, "maxMp": bot.max_mp, "mpPct": mp_pct},
            "target": if bot.observing_raid.is_some() { json!({"kind": "raid", "id": bot.observing_raid}) } else { Value::Null },
            "party": party,
            "clanId": bot.clan_id,
            "movement": {"moving": false, "towards": bot.phase == "hot", "stuckTicks": 0},
            "nearby": null,
            "trade": bot.merchant_title.as_ref().map(|title| json!({"title": title})),
            "blockers": [],
            "lastSocialEvent": null,
            "roleDecision": null,
            "staticService": false,
            "isPk": false,
            "kills": bot.kills,
            "deaths": bot.deaths,
            "town": bot.town,
            "updatedAt": now_ms
        }));
    }

    let mut alive = 0usize;
    let mut respawning = 0usize;
    let mut bosses = Vec::with_capacity(living.raid_bosses.len());
    for boss in &living.raid_bosses {
        if boss.alive {
            alive += 1;
        } else {
            respawning += 1;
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
            "status": if boss.alive { "alive" } else { "respawning" },
            "objectId": null,
            "loc": {"locX": boss.x, "locY": boss.y, "locZ": boss.z},
            "spawnLoc": {"locX": boss.x, "locY": boss.y, "locZ": boss.z},
            "location": {"name": "world", "area": null},
            "respawnAt": if boss.alive { Value::Null } else { json!(boss.respawn_at_ms) },
            "remainingMs": remaining,
            "respawnMs": boss.respawn_ms
        }));
    }
    let raid_bosses = json!({
        "generatedAt": now_ms,
        "total": living.raid_bosses.len(),
        "counts": {"alive": alive, "respawning": respawning, "missing": 0},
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
    let mut bot_clan_ids = HashSet::with_capacity(living.clans.len());
    let mut bot_members = 0usize;
    let mut bot_level_counts = Vec::with_capacity(living.clans.len());
    for clan in &living.clans {
        bot_clan_ids.insert(clan.id);
        let members: Vec<Value> = clan
            .members
            .iter()
            .filter_map(|id| {
                let &idx = living.by_id.get(id)?;
                let bot = &living.bots[idx];
                Some(json!({
                    "id": bot.id,
                    "name": bot.name,
                    "level": bot.level,
                    "classId": bot.class_id,
                    "className": class_name(world, bot.class_id as i32),
                    "online": true,
                    "leader": bot.id == clan.leader_id,
                }))
            })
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
            "members": members,
            "memberCount": members.len(),
            "bots": members.len(),
            "players": 0,
            "online": members.len(),
            "autonomous": true,
            "playerManaged": false,
            "atWarWith": auto_war_targets,
            "foundedAt": clan.founded_at,
        }));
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
            "source": "afk_trade",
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
                "enchant": 0,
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
        bot_clan_ids,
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
