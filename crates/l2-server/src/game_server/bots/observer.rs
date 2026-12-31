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
            "isPk": bot.karma > 0,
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
            "source": listing.source,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::bots::living_world::BotState;
    use crate::game_server::{
        geodata, GroundItemWorld, HotWorldEngine, MultiRateClock, NpcWorld, SpatialGrid2D,
        WallClock, WorldSim, WorldState, DEFAULT_SPATIAL_CELL_SIZE,
    };
    use l2_sim_clock::SimClock;

    #[test]
    fn bot_observer_overlay_sets_is_pk_from_karma() {
        let world = LoadedWorldData::minimal_builtin();
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut peaceful = BotState {
            id: 1,
            account: "bot_1".to_string(),
            name: "Peaceful".to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            level: 10,
            exp: 0,
            sp: 0,
            adena: 0,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            home_region: "human".to_string(),
            current_region: "Talking Island".to_string(),
            spot_id: String::new(),
            spot_x: 0,
            spot_y: 0,
            spot_z: 0,
            mob_id: 0,
            mob_name: String::new(),
            mob_level: 1.0,
            mob_exp: 0.0,
            mob_sp: 0.0,
            mob_max_hp: 1.0,
            activity: "hunting".to_string(),
            phase: "cold".to_string(),
            role: "dps".to_string(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            target_x: 0,
            target_y: 0,
            target_z: 0,
            kill_progress: 0.0,
            next_resolve_ms: 0,
            last_resolved_ms: 0,
            activity_started_ms: 0,
            clan_id: 0,
            karma: 0,
            pvp: 0,
            party_id: None,
            dead: false,
            respawn_at_ms: 0,
            kills: 0,
            deaths: 0,
            town: "Talking Island".to_string(),
            merchant_title: None,
            market_stock: None,
            market_revision: 1,
            move_started_ms: 0,
            move_ends_ms: 0,
            move_from: (0, 0, 0),
            move_progress_sample_ms: 0,
            move_progress_loc: (0, 0, 0),
            move_stalled_samples: 0,
            observing_raid: None,
            route: Vec::new(),
            next_ambient_move_ms: 0,
            needs_geo_snap: false,
            geo_snap_epoch: 0,
            extra_stats: serde_json::Map::new(),
            afk_shop: None,
            afk_shop_backoff_until_ms: 0,
        };
        let mut chaotic = peaceful.clone();
        chaotic.id = 2;
        chaotic.name = "Chaotic".to_string();
        chaotic.karma = 240;
        peaceful.id = 1;
        state.sim.living.add_bot(peaceful);
        state.sim.living.add_bot(chaotic);
        let overlay = collect_observer_overlay(&state, &world, 1_000);
        let p_json = overlay
            .bots
            .iter()
            .find(|b| b.get("id").and_then(Value::as_i64) == Some(1))
            .unwrap();
        let c_json = overlay
            .bots
            .iter()
            .find(|b| b.get("id").and_then(Value::as_i64) == Some(2))
            .unwrap();
        assert_eq!(p_json.get("isPk").and_then(Value::as_bool), Some(false));
        assert_eq!(c_json.get("isPk").and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn bot_observer_overlay_projects_real_market_listing_enchant() {
        let world = LoadedWorldData::minimal_builtin();
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        state
            .sim
            .living
            .market
            .push(crate::game_server::bots::living_world::MarketListing {
                id: 77,
                afk_line_id: Some(12),
                source: crate::game_server::bots::living_world::MARKET_SOURCE_AFK_TRADE,
                owner_id: 77,
                owner_name: "Seller77".to_string(),
                self_id: 75,
                name: "Caliburs".to_string(),
                count: 1,
                price: 5_000_000,
                enchant: 7,
                town: "Giran".to_string(),
                store_type: 1,
                loc_x: 82_000,
                loc_y: 148_000,
                loc_z: -3460,
            });
        let overlay = collect_observer_overlay(&state, &world, 1_000);
        assert_eq!(overlay.market_stores.len(), 1);
        assert_eq!(
            overlay.market_stores[0]["source"].as_str(),
            Some("afk_trade")
        );
        assert_eq!(
            overlay.market_stores[0]["items"][0]["enchant"].as_i64(),
            Some(7)
        );
    }

    #[test]
    fn bot_observer_overlay_distinguishes_afk_trade_and_fallback_sources() {
        let world = LoadedWorldData::minimal_builtin();
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        state
            .sim
            .living
            .market
            .push(crate::game_server::bots::living_world::MarketListing {
                id: 101,
                afk_line_id: Some(501),
                source: crate::game_server::bots::living_world::MARKET_SOURCE_AFK_TRADE,
                owner_id: 101,
                owner_name: "PersistedShop".to_string(),
                self_id: 75,
                name: "Caliburs".to_string(),
                count: 1,
                price: 5_000_000,
                enchant: 0,
                town: "Giran".to_string(),
                store_type: 1,
                loc_x: 82_000,
                loc_y: 148_000,
                loc_z: -3460,
            });
        state
            .sim
            .living
            .market
            .push(crate::game_server::bots::living_world::MarketListing {
                id: 102,
                afk_line_id: None,
                source: crate::game_server::bots::living_world::MARKET_SOURCE_BOT_MERCHANT_FALLBACK,
                owner_id: 102,
                owner_name: "FallbackShop".to_string(),
                self_id: 1835,
                name: "Soulshot: No Grade".to_string(),
                count: 100,
                price: 10,
                enchant: 0,
                town: "Giran".to_string(),
                store_type: 1,
                loc_x: 82_050,
                loc_y: 148_000,
                loc_z: -3460,
            });
        let overlay = collect_observer_overlay(&state, &world, 1_000);
        assert_eq!(overlay.market_stores.len(), 2);
        assert_eq!(
            overlay.market_stores[0]["source"].as_str(),
            Some("afk_trade")
        );
        assert_eq!(
            overlay.market_stores[1]["source"].as_str(),
            Some("bot_merchant_fallback")
        );
    }
}
