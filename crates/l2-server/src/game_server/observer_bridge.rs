//! Publishes the native game/living-world state into the `WorldObserver`
//! projection (`ObserverLive`).

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::data_loader::LoadedWorldData;
use crate::observer::ObserverLive;
use crate::persistence::WorldStore;
use l2_bot_party_core::bot_status_brain::bot_status_ratio;

use super::*;

const RACE_NAMES: [&str; 5] = ["Human", "Elf", "Dark Elf", "Orc", "Dwarf"];

fn race_name(race: i32) -> &'static str {
    RACE_NAMES
        .get(race.clamp(0, 4) as usize)
        .copied()
        .unwrap_or("Human")
}

fn class_name(world: &LoadedWorldData, class_id: i32) -> String {
    world
        .class_motion
        .get(&(class_id.max(0) as u32))
        .map(|m| m.class_name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("Class {class_id}"))
}

/// Clans the observer may merge as player-managed: not owned by the live bot
/// simulation, not registered in `clan_simulation_clans`, and not a legacy bot
/// clan (bot leader or every member is a bot account / `bot_life_state` row).
/// Legacy rows stay in SQLite untouched; they are only left out of the
/// player-managed observer projection.
fn fetch_player_managed_clans(
    store: &WorldStore,
    live_bot_clan_ids: &HashSet<i64>,
) -> Vec<(
    crate::persistence::ClanRecord,
    Vec<crate::persistence::ClanMemberRow>,
)> {
    let autonomous_ids = store.autonomous_clan_ids();
    store
        .fetch_clans()
        .into_iter()
        .filter(|clan| {
            !live_bot_clan_ids.contains(&clan.id) && !autonomous_ids.contains(&clan.id)
        })
        .filter_map(|clan| {
            let members = store.fetch_clan_members(clan.id);
            let leader_is_bot = members
                .iter()
                .find(|member| member.id == clan.leader_id)
                .map(|member| member.is_bot)
                .unwrap_or_else(|| store.character_is_bot(clan.leader_id));
            let all_members_are_bots =
                !members.is_empty() && members.iter().all(|member| member.is_bot);
            if leader_is_bot || all_members_are_bots {
                return None;
            }
            Some((clan, members))
        })
        .collect()
}

pub(super) fn build_players(state: &WorldState, world: &LoadedWorldData, now_ms: u64) -> Vec<Value> {
    let mut players = Vec::new();
    for session in state.sessions.values() {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        let snap = state.hot_world.get_entity(actor.char_id as u32);
        let (hp, max_hp, mp, max_mp, cp, max_cp) = snap
            .map(|s| {
                (
                    f64::from(s.hp),
                    f64::from(s.max_hp),
                    f64::from(s.mp),
                    f64::from(s.max_mp),
                    f64::from(s.cp),
                    f64::from(s.max_cp),
                )
            })
            .unwrap_or((0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
        let hp_pct = if max_hp > 0.0 { (hp / max_hp * 100.0).round() } else { 0.0 };
        let mp_pct = if max_mp > 0.0 { (mp / max_mp * 100.0).round() } else { 0.0 };
        let (loc_x, loc_y, loc_z) = snap
            .map(|s| (s.x as i32, s.y as i32, s.z as i32))
            .unwrap_or((0, 0, 0));
        players.push(json!({
            "id": actor.char_id,
            "name": actor.name,
            "kind": "player",
            "phase": "player",
            "mode": "online",
            "intent": "online",
            "role": "player",
            "level": actor.level,
            "classId": actor.class_id,
            "className": class_name(world, actor.class_id),
            "raceId": actor.race,
            "raceName": race_name(actor.race),
            "exp": 0,
            "adena": 0,
            "equipmentValue": 0,
            "loc": {"locX": loc_x, "locY": loc_y, "locZ": loc_z},
            "area": null,
            "region": null,
            "partner": null,
            "party": null,
            "clan": if actor.clan_id > 0 { json!({"id": actor.clan_id}) } else { Value::Null },
            "online": true,
            "staticService": false,
            "isPk": actor.karma > 0,
            "blockers": [],
            "vitals": {
                "hp": hp,
                "maxHp": max_hp,
                "hpPct": hp_pct,
                "mp": mp,
                "maxMp": max_mp,
                "mpPct": mp_pct,
                "cp": cp,
                "maxCp": max_cp
            },
            "updatedAt": now_ms
        }));
    }

    players
}

pub(super) fn build_live(
    state: &WorldState,
    world: &LoadedWorldData,
    now_ms: u64,
    store: &Arc<Mutex<WorldStore>>,
) -> ObserverLive {
    let living = &state.sim.living;
    let players = build_players(state, world, now_ms);
    let mut bots = Vec::new();
    for bot in &living.bots {
        let hp_pct = (bot_status_ratio(bot.hp, bot.max_hp) * 100.0).round();
        let mp_pct = (bot_status_ratio(bot.mp, bot.max_mp) * 100.0).round();
        let party = bot
            .party_id
            .as_ref()
            .map(|id| json!({"id": id, "leader": false}));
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

    let hot = bots
        .iter()
        .filter(|b| b.get("phase").and_then(Value::as_str) == Some("hot"))
        .count();
    let merchants = bots
        .iter()
        .filter(|b| b.get("trade").map(|v| !v.is_null()).unwrap_or(false))
        .count();
    let total = bots.len() + players.len();
    let population = json!({
        "hot": hot,
        "active": hot,
        "warm": 0,
        "cold": bots.len().saturating_sub(hot),
        "parties": living.parties.len(),
        "merchants": merchants,
        "services": merchants,
        "total": total,
        "persisted": bots.len(),
    });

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

    let mut clans = Vec::new();
    let mut total_members = 0usize;
    let mut total_bots = 0usize;
    let mut total_players = 0usize;
    let mut total_online = 0usize;
    let mut autonomous_clans = 0usize;
    let mut player_clans = 0usize;
    let mut levels: serde_json::Map<String, Value> = serde_json::Map::new();
    let bump_level = |map: &mut serde_json::Map<String, Value>, level: i32| {
        let key = level.to_string();
        let next = map.get(&key).and_then(Value::as_i64).unwrap_or(0) + 1;
        map.insert(key, Value::from(next));
    };
    for clan in &living.clans {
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
        total_members += members.len();
        total_bots += members.len();
        total_online += members.len();
        autonomous_clans += 1;
        bump_level(&mut levels, clan.level);
        clans.push(json!({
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
            "atWarWith": clan.at_war_with,
            "foundedAt": clan.founded_at,
        }));
    }
    // Player-managed clans live in the shared database; merge them read-only
    // into the observer projection without feeding them into the bot simulation.
    let bot_clan_ids: HashSet<i64> = living.clans.iter().map(|c| c.id).collect();
    let player_clan_rows: Vec<(
        crate::persistence::ClanRecord,
        Vec<crate::persistence::ClanMemberRow>,
    )> = match store.lock() {
        Ok(st) => fetch_player_managed_clans(&st, &bot_clan_ids),
        Err(_) => Vec::new(),
    };
    for (clan, member_rows) in player_clan_rows {
        let bot_members = member_rows.iter().filter(|m| m.is_bot).count();
        let player_members = member_rows.len().saturating_sub(bot_members);
        let members: Vec<Value> = member_rows
            .iter()
            .map(|m| {
                json!({
                    "id": m.id,
                    "name": m.name,
                    "level": m.level,
                    "classId": m.class_id,
                    "className": class_name(world, m.class_id),
                    "online": state.char_to_conn.contains_key(&m.id),
                    "leader": m.id == clan.leader_id,
                })
            })
            .collect();
        let online = member_rows
            .iter()
            .filter(|m| state.char_to_conn.contains_key(&m.id))
            .count();
        total_members += members.len();
        total_bots += bot_members;
        total_players += player_members;
        total_online += online;
        player_clans += 1;
        bump_level(&mut levels, clan.level);
        clans.push(json!({
            "id": clan.id,
            "name": clan.name,
            "level": clan.level,
            "leaderId": clan.leader_id,
            "crestId": clan.crest_id,
            "allyId": clan.ally_id,
            "allyName": clan.ally_name,
            "members": members,
            "memberCount": members.len(),
            "bots": bot_members,
            "players": player_members,
            "online": online,
            "autonomous": false,
            "playerManaged": true,
            "atWarWith": [],
            "foundedAt": 0,
        }));
    }
    let clan_totals = json!({
        "members": total_members,
        "bots": total_bots,
        "players": total_players,
        "online": total_online,
        "autonomous": autonomous_clans,
        "playerManaged": player_clans,
        "levels": levels,
    });
    let war_events: Vec<Value> = living
        .events
        .iter()
        .filter(|e| e.get("type").and_then(Value::as_str) == Some("clan_war"))
        .cloned()
        .collect();
    let clan_wars = json!({
        "enabled": state.sim.config.clan_wars.enabled,
        "revision": living.revision,
        "declarations": [],
        "clans": [],
        "events": war_events,
        "campaigns": null,
    });

    let mut sieges = Vec::new();
    // `Repository.castleTaxIncome24h`: credited tax buckets for the last 24h.
    let tax_income_24h: HashMap<u32, i64> = store
        .lock()
        .ok()
        .and_then(|st| st.castle_tax_income_24h(now_ms as i64).ok())
        .unwrap_or_default();
    for castle in &living.sieges {
        let owner = castle.owner_clan_id.and_then(|id| {
            living
                .clans
                .iter()
                .find(|c| c.id == id)
                .map(|c| json!({"id": c.id, "name": c.name}))
        });
        // Pre-cutover `WorldObserver/CastleSieges.js`: ownerless castles report
        // 0 tax/treasury; an owned castle reports its raw residence tax and treasury.
        let owned = castle.owner_clan_id.is_some();
        sieges.push(json!({
            "id": castle.id,
            "name": castle.name,
            "startsAt": castle.starts_at,
            "endsAt": castle.ends_at,
            "nextSiegeAt": castle.starts_at,
            "active": castle.active,
            "registrationOpen": !castle.active && (now_ms as i64) < castle.starts_at.saturating_sub(castle.lead_ms),
            "owner": owner.unwrap_or(Value::Null),
            "taxRate": if owned { castle.tax_percent } else { 0 },
            "treasury": if owned { castle.treasury } else { 0 },
            "taxIncome24h": tax_income_24h.get(&castle.id).copied().unwrap_or(0),
            "registrations": castle.registrations.iter().map(|(clan_id, side)| json!({"clanId": clan_id, "side": side})).collect::<Vec<_>>(),
        }));
    }

    let mut stores = Vec::new();
    for listing in living.market.iter().take(300) {
        let kind = world
            .static_world
            .get_item_meta(listing.self_id)
            .map(|m| m.kind.clone())
            .unwrap_or_else(|| "Other".to_string());
        let side = if listing.store_type == 3 { "wtb" } else { "wts" };
        stores.push(json!({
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

    ObserverLive {
        epoch: format!("native-{:x}", living.started_ms.max(0) as u64),
        revision: living.revision,
        updated_at_ms: now_ms,
        players,
        bots,
        population,
        raid_bosses,
        clans,
        clan_totals,
        clan_wars,
        clan_social: json!({"enabled": false}),
        sieges,
        market_stores: stores,
        market_transactions_recent,
        market_transactions_by_item,
        bots_enabled: state.sim.config.bot_population.enabled,
        events,
        ..ObserverLive::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::BotLifeRow;
    use std::path::PathBuf;

    fn temp_store(tag: &str) -> (PathBuf, Arc<Mutex<WorldStore>>) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "l2-observer-clans-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        (dir, Arc::new(Mutex::new(store)))
    }

    fn bot_life_row(character_id: i64, account: &str, name: &str) -> BotLifeRow {
        BotLifeRow {
            character_id,
            account_name: account.to_string(),
            character_name: name.to_string(),
            level: 10,
            class_id: 0,
            exp: 500,
            sp: 0,
            adena: 0,
            home_region: Some("human".to_string()),
            current_region: Some("Talking Island".to_string()),
            spot_id: Some("native_spot_test".to_string()),
            activity: "hunting".to_string(),
            phase: "cold".to_string(),
            loc_x: -71_338,
            loc_y: 258_271,
            loc_z: -3_104,
            hp: 400.0,
            max_hp: 400.0,
            mp: 300.0,
            max_mp: 300.0,
            party_id: None,
            stats_json: "{}".to_string(),
            updated_at: 1,
        }
    }

    #[test]
    fn player_managed_clan_merge_skips_legacy_bot_and_autonomous_clans() {
        let (dir, store) = temp_store("legacy");
        let db_path = dir.join("world.sqlite");
        let (player_id, player_clan_id, legacy_clan_id, sim_clan_id) = {
            let mut st = store.lock().unwrap();
            let player_id = st
                .create_bot_character(
                    "headless_1",
                    "HeadlessOne",
                    0,
                    0,
                    0,
                    10,
                    (-71_338, 258_271, -3_104),
                    400.0,
                    400.0,
                    300.0,
                    300.0,
                )
                .unwrap();
            let player_clan = st.create_clan("PlayerClan", player_id).unwrap();
            // A real player-managed clan may contain bot members; it must stay
            // player-managed and count those members as bots, not players.
            let member_id = st
                .create_bot_character(
                    "bot_member_1",
                    "BotMember",
                    0,
                    0,
                    0,
                    10,
                    (-71_338, 258_271, -3_104),
                    400.0,
                    400.0,
                    300.0,
                    300.0,
                )
                .unwrap();
            assert!(st.add_clan_member(member_id, player_clan.id, 0).unwrap());
            let legacy_id = st
                .create_bot_character(
                    "bot_legacy_2",
                    "LegacyBot2",
                    0,
                    0,
                    0,
                    10,
                    (-71_338, 258_271, -3_104),
                    400.0,
                    400.0,
                    300.0,
                    300.0,
                )
                .unwrap();
            st.upsert_bot_life_states(&[bot_life_row(legacy_id, "bot_legacy_2", "LegacyBot2")])
                .unwrap();
            let legacy_clan = st.create_clan("LegacyClan2", legacy_id).unwrap();
            let sim_leader = st
                .create_bot_character(
                    "headless_2",
                    "HeadlessTwo",
                    0,
                    0,
                    0,
                    10,
                    (-71_338, 258_271, -3_104),
                    400.0,
                    400.0,
                    300.0,
                    300.0,
                )
                .unwrap();
            let sim_clan = st.create_clan("SimClan", sim_leader).unwrap();
            (player_id, player_clan.id, legacy_clan.id, sim_clan.id)
        };
        // Mark SimClan as an autonomous clan-simulation clan in SQLite.
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute(
                "INSERT INTO clan_simulation_clans(clanId, mode, createdAt, updatedAt) \
                 VALUES (?1, 'autonomous', 0, 0)",
                rusqlite::params![sim_clan_id],
            )
            .unwrap();
        }
        let rows = {
            let st = store.lock().unwrap();
            fetch_player_managed_clans(&st, &HashSet::new())
        };
        assert_eq!(rows.len(), 1, "only the player-managed clan is merged");
        assert_eq!(rows[0].0.id, player_clan_id);
        assert_eq!(rows[0].1.len(), 2);
        assert_eq!(
            rows[0].1.iter().filter(|member| member.is_bot).count(),
            1,
            "bot members keep their marker inside a real player clan"
        );
        assert!(rows[0]
            .1
            .iter()
            .any(|member| member.id == player_id && !member.is_bot));
        // Legacy/autonomous rows stay in SQLite; only the observer merge skips them.
        {
            let st = store.lock().unwrap();
            let clans = st.fetch_clans();
            for name in ["PlayerClan", "LegacyClan2", "SimClan"] {
                assert!(
                    clans.iter().any(|clan| clan.name == name),
                    "{name} must remain in SQLite"
                );
            }
            assert!(clans.iter().any(|clan| clan.id == legacy_clan_id));
            assert_eq!(st.load_bot_life_states().len(), 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
