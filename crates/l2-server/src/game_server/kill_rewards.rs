//! NPC kill side effects: C4 drop/Adena ground rewards and quest kill credit.
//!
//! Mirrors the pre-cutover `NpcDied -> World.removeNpc -> NpcRewards` (drop/Adena
//! groups spawned as ground items around the corpse) and `QuestService.onKill`
//! hooks. Single-player native kills only: the last-hit player (or a summon's
//! owner) is the killer. Spoil marking and Sweep rewards live in
//! `spoil_sweep.rs`.

use l2_cold_world_core::rates::{
    deep_blue_highest_level, reward_group_roll, roll_drop_amount, select_drop_item, RateProfile,
};
use l2_cold_world_core::rewards::{
    drop_instance_plan, progression_preset_multiplier, scatter_drop_point, DropScatterOrder,
};
use l2_cold_world_core::rng::{ColdRng, FnRng};
use l2_hot_world_core::FLAG_ALIVE;
use l2_world_data::DropGroup;

use super::*;

/// One rolled reward carried from the pure roll stage to ground-item spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RolledDrop {
    item_id: u32,
    amount: u64,
}

/// Builds `ProgressionRates.profile()` drop rates from the live config.
///
/// `adena`/`drop`/`spoil` scale with the progression preset; epic jewelry keeps
/// C4's independent one-item rate (`epicDropChanceRate`, 1.0 by default).
pub(super) fn reward_rate_profile(general: &crate::config::GeneralConfig) -> RateProfile {
    let preset = progression_preset_multiplier(&general.progression_preset);
    RateProfile {
        exp: general.exp_rate * preset,
        sp: general.sp_rate * preset,
        adena: general.adena_rate * preset,
        drop: general.drop_rate * preset,
        epic_drop: general.epic_drop_rate,
        spoil: general.spoil_rate * preset,
    }
}

/// Rolls an NPC's normal reward groups with the exact JS draw order:
/// `rewardGroupRoll` -> `selectDropItem` -> `rollDropAmount` per group.
///
/// `killer_level` is the last-hit player's level and `attacker_levels` carries
/// the highest/last levels recorded across every damaging hit on the NPC. The
/// JS `deepBlueRule` takes the maximum over `killerLevel` and every
/// `dropAttackerLevels` entry, so a higher-level attacker who did not land the
/// last hit still applies its Deep Blue penalty to normal drops and Adena.
fn roll_reward_groups(
    rewards: &[DropGroup],
    npc_level: f64,
    killer_level: f64,
    attacker_levels: &[f64],
    rates: &RateProfile,
    rng: &mut impl ColdRng,
) -> Vec<RolledDrop> {
    let deep_blue_level = deep_blue_highest_level(killer_level, attacker_levels);
    let mut out = Vec::new();
    for group in rewards {
        let roll = reward_group_roll(group, false, npc_level, deep_blue_level, rates, rng);
        if !roll.hit {
            continue;
        }
        let Some(index) = select_drop_item(group, roll.item_rate, rng) else {
            continue;
        };
        let Some(item) = group.items.get(index) else {
            continue;
        };
        let amount = roll_drop_amount(group, item, roll.item_rate, rng);
        if amount > 0 {
            out.push(RolledDrop {
                item_id: item.item_id,
                amount,
            });
        }
    }
    out
}

/// Picks a point in the 50-radius scatter circle (`SpeckMath.Circle`): the RNG
/// draw order is angle then radius, then integer rounding of both coordinates.
/// Known simplification: JS `NpcRewards.spawnGroundDrop` additionally runs a
/// geodata straight-move landing check; the native hot path scatters at the
/// corpse Z without geodata, so a drop can land inside an obstacle/water tile.
pub(super) fn scatter_point(x: i32, y: i32, rng: &mut impl ColdRng) -> (i32, i32) {
    let out = scatter_drop_point(
        x,
        y,
        rng.next_f64(),
        rng.next_f64(),
        DropScatterOrder::NativeAngleRadius,
    );
    (out.x, out.y)
}

/// Resolves ground-item metadata from the item wire table (falling back to
/// the static item catalog when a test world only registers one of them).
pub(super) fn dropped_item_meta(world_data: &LoadedWorldData, item_id: u32) -> (String, bool, f64) {
    let wire = world_data.item_wire.get(&item_id);
    let name = wire
        .map(|w| w.name.clone())
        .or_else(|| world_data.static_world.get_item_meta(item_id).map(|m| m.name.clone()))
        .unwrap_or_else(|| format!("item {item_id}"));
    let stackable = wire
        .map(|w| w.stackable)
        .unwrap_or_else(|| world_data.static_world.is_item_stackable(item_id));
    let mass = wire.map(|w| w.mass.max(0.0)).unwrap_or(0.0);
    (name, stackable, mass)
}

/// Number of ground-item instances for one rolled drop: stackable rewards spawn
/// as one stack of `amount`, non-stackable rewards as `amount` single items
/// (`NpcRewards.awardDrop`).
pub(super) fn drop_instances(amount: u64, stackable: bool) -> impl ExactSizeIterator<Item = i64> {
    let (count, per_instance) = drop_instance_plan(stackable, amount.min(i64::MAX as u64));
    // One roll cannot leave more objects than the whole ground can hold.
    // Avoid allocating a vector per stack or iterating a malformed huge count.
    let limit = super::ground_items::MAX_GROUND_ITEMS as u64;
    std::iter::repeat_n(per_instance as i64, count.min(limit) as usize)
}

/// Resolves the killing player's session/character for a lethal NPC hit.
///
/// Direct player hits use the attacker char id; summon hits credit the
/// summon's owner. Returns `(conn_id, char_id, killer_level, killer_alive)`.
fn resolve_player_killer(state: &WorldState, attacker_id: u32) -> Option<(u64, i64, f64, bool)> {
    let attacker_char_id = i64::from(attacker_id);
    let owner_char_id = if state.char_to_conn.contains_key(&attacker_char_id) {
        attacker_char_id
    } else {
        state
            .npc_world
            .summons
            .get(&attacker_id)
            .map(|s| s.owner_char_id)?
    };
    let conn_id = *state.char_to_conn.get(&owner_char_id)?;
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    let actor = session.actor.as_ref()?;
    let killer_level = f64::from(actor.level.max(1));
    let killer_alive = state
        .hot_world
        .get_entity(owner_char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    Some((conn_id, owner_char_id, killer_level, killer_alive))
}

/// Runs the player-facing consequences of a lethal NPC hit in the same order
/// as the pre-cutover JS death chain: spawn normal drop/Adena ground items
/// around the corpse, then deliver quest kill credit to the living killer.
///
/// Calls are made only when the NPC actually transitioned to dead (the damage
/// path guards re-entry), so a corpse can never roll rewards twice. EXP/SP is
/// handled by the progression hook and is intentionally not duplicated here;
/// Spoil/Sweeper remains a follow-up.
pub(super) fn on_npc_killed(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
    _now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((npc_self_id, npc_level, is_attackable, is_sown)) = state
        .npc_world
        .npcs
        .get(&npc_id)
        .map(|npc| {
            (
                npc.template.self_id,
                npc.template.level,
                npc.template.is_attackable(),
                npc.sown.is_some(),
            )
        })
    else {
        return;
    };
    if !l2_cold_world_core::rewards::should_roll_corpse_rewards(is_attackable, false) {
        return;
    }
    let Some((conn_id, killer_char, killer_level, killer_alive)) =
        resolve_player_killer(state, attacker_id)
    else {
        return;
    };
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return;
    };
    #[cfg(feature = "bots")]
    if killer_alive
        && world_data.souls.sources.get(&npc_self_id).is_some_and(|r| r.boss())
    {
        super::bots::raid_crystals(world_data, state, killer_char, npc_id, npc_self_id);
    }
    let (npc_x, npc_y, npc_z) = (
        f64_to_i32(f64::from(npc_snap.x)),
        f64_to_i32(f64::from(npc_snap.y)),
        f64_to_i32(f64::from(npc_snap.z)),
    );

    if super::seven_signs::handle_festival_mob_kill(
        world_data,
        store,
        state,
        conn_id,
        killer_char,
        npc_id,
        npc_x,
        npc_y,
        npc_z,
        killer_alive,
        outbound,
    ) {
        return;
    }

    if super::sepulchers::on_npc_killed(
        world_data,
        store,
        state,
        npc_id,
        npc_self_id,
        npc_x,
        npc_y,
        outbound,
    ) && !super::sepulchers::allows_sepulcher_kill_rewards(npc_self_id)
    {
        // Sepulcher wave mobs skip normal XP/drop rolls, but still grant quest progress
        // (e.g. Q619 Broken Relic Parts / Entrance Pass and Q620 Sealed Boxes).
        if killer_alive {
            let kill_hook = super::quest_adapters::QuestHookTarget {
                npc_object_id: Some(npc_id),
                source_id: Some(attacker_id),
                damage: 0,
                skill_id: 0,
                is_party_credit: false,
            };
            super::quests::on_npc_kill(
                world_data, store, state, conn_id, npc_self_id, kill_hook, outbound,
            );
            let party_hook = super::quest_adapters::QuestHookTarget {
                is_party_credit: true,
                ..kill_hook
            };
            let party_recipients =
                super::party_rewards::party_quest_recipients(state, killer_char, npc_id);
            for (member_conn, _member_char) in party_recipients {
                super::quests::on_npc_kill(
                    world_data, store, state, member_conn, npc_self_id, party_hook, outbound,
                );
            }
        }
        return;
    }

    // Q234 (Fate's Whisper): spawn the matching public quest chest at the raid boss death spot (120s TTL).
    let q234_chest = match npc_self_id {
        10035 => Some(8027), // Shilen's Messenger Cabrio -> Coffer of the Dead
        10054 => Some(8028), // Kernon -> Chest of Kernon
        10126 => Some(8029), // Longhorn Golkonda -> Chest of Golkonda
        10220 => Some(8030), // Death Lord Hallate -> Chest of Hallate
        _ => None,
    };
    if let Some(chest_id) = q234_chest {
        let _ = super::npc_world::spawn_public_temp_npc(
            world_data,
            state,
            234,
            chest_id,
            npc_x,
            npc_y,
            npc_z,
            120_000,
            outbound,
        );
    }

    let rolled = match world_data.static_world.get_reward(npc_self_id) {
        Some(record) => {
            let rates = reward_rate_profile(&state.sim.config.general);
            // Deep Blue uses the highest level across the killer and all
            // attackers recorded on the kill (`Npc.dropLastAttackerLevel` /
            // `dropAttackerLevels`). For the three Grand Bosses (12001, 12052,
            // 12169), C4 uses the main damage contributor as killer level and
            // filters attacker levels to `<= npc_level + 8`.
            let (effective_killer_level, attacker_levels): (f64, Vec<f64>) =
                if world_data.grand_bosses.by_id.contains_key(&npc_self_id) {
                    super::combat::grand::drop_context(state, npc_id, npc_level, killer_level)
                } else if l2_world_data::spawn::grand_boss_respawn_hours(npc_self_id).is_some() {
                    state
                        .npc_world
                        .grand_boss_drop_context(npc_id, npc_level, killer_level)
                } else {
                    let levels = state
                        .npc_world
                        .drop_attacker_levels_for(npc_id)
                        .map(|levels| vec![levels.highest, levels.last])
                        .unwrap_or_default();
                    (killer_level, levels)
                };
            let mut rng = FnRng(|| state.npc_world.rng.next_f64());
            roll_reward_groups(
                &record.rewards,
                f64::from(npc_level),
                effective_killer_level,
                &attacker_levels,
                &rates,
                &mut rng,
            )
        }
        None => Vec::new(),
    };

    let aoi_radius = state.npc_world.aoi_radius;
    for drop in rolled {
        if is_sown && drop.item_id != 57 {
            continue;
        }
        let (name, stackable, mass) = dropped_item_meta(world_data, drop.item_id);
        for amount in drop_instances(drop.amount, stackable) {
            let (drop_x, drop_y) = {
                let mut scatter_rng = FnRng(|| state.npc_world.rng.next_f64());
                scatter_point(npc_x, npc_y, &mut scatter_rng)
            };
            let _ground = super::ground_items::spawn_ground_item_and_notify(
                state,
                Some(conn_id),
                aoi_radius,
                drop.item_id,
                name.clone(),
                amount,
                0,
                stackable,
                mass,
                drop_x,
                drop_y,
                npc_z,
                outbound,
            );
            #[cfg(feature = "bots")]
            super::bots::companion_loot::register(state, killer_char, _ground);
        }
    }

    // A dead killer earns no quest credit (JS `NpcDied` returns after drops
    // when `actor.isDead()`); living killers always receive their kill credit.
    // Eligible living party members within range/height also receive credit
    // (JS `NpcDied` passes the party participants to `QuestService.onKill`).
    if killer_alive {
        let kill_hook = super::quest_adapters::QuestHookTarget {
            npc_object_id: Some(npc_id),
            source_id: Some(attacker_id),
            damage: 0,
            skill_id: 0,
            is_party_credit: false,
        };
        super::quests::on_npc_kill(
            world_data, store, state, conn_id, npc_self_id, kill_hook, outbound,
        );
        let party_hook = super::quest_adapters::QuestHookTarget {
            is_party_credit: true,
            ..kill_hook
        };
        let party_recipients = super::party_rewards::party_quest_recipients(state, killer_char, npc_id);
        for (member_conn, _member_char) in party_recipients {
            super::quests::on_npc_kill(
                world_data, store, state, member_conn, npc_self_id, party_hook, outbound,
            );
        }
    }
}

/// Executes the production `scatter_point` helper with two deterministic rolls
/// and `drop_instances` for `(stackable, amount)` (used by C4 conformance).
pub fn probe_drop_scatter_and_instances(
    x: i32,
    y: i32,
    roll1: f64,
    roll2: f64,
    stackable: bool,
    amount: u64,
) -> ((i32, i32), Vec<i64>) {
    let mut idx = 0usize;
    let rolls = [roll1, roll2];
    let mut rng = FnRng(|| {
        let val = rolls.get(idx).copied().unwrap_or(0.0);
        idx += 1;
        val
    });
    let point = scatter_point(x, y, &mut rng);
    let instances = drop_instances(amount, stackable).collect();
    (point, instances)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{ItemWireMeta, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, NpcTerritoryBound, SpawnPeriod};
    use crate::persistence::{AddItemSpec, NewCharacterSpec, WorldStore};
    use l2_c4_protocol::unframe_body;
    use l2_cold_world_core::rates::reward_group_chance;
    use l2_cold_world_core::rng::SliceRng;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use l2_world_data::{DropGroup, DropItemEntry};
    use std::collections::{BTreeMap, HashMap};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(1);

    const WOLF_SELF_ID: u32 = 120;
    const HELPER_SELF_ID: u32 = 7009;
    const GOLEM_SELF_ID: u32 = 121;
    const NONSTACK_ITEM_ID: u32 = 999;
    const WOLF_X: i32 = -71300;
    const WOLF_Y: i32 = 258271;
    const WOLF_Z: i32 = -3104;
    const PLAYER_X: i32 = -71300;
    const PLAYER_Y: i32 = 258200;

    struct Fixture {
        world_data: LoadedWorldData,
        store: Arc<Mutex<WorldStore>>,
        state: WorldState,
        player_id: u32,
        wolf_id: u32,
        helper_id: u32,
        golem_id: u32,
        db_dir: PathBuf,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // Remove the per-test SQLite database directory (and WAL sidecars).
            let _ = std::fs::remove_dir_all(&self.db_dir);
        }
    }

    fn test_npc(self_id: u32, kind: &str, name: &str, level: i32, max_hp: f64) -> NpcTemplate {
        NpcTemplate {
            self_id,
            display_id: None,
            kind: kind.to_string(),
            name: name.to_string(),
            title: String::new(),
            level,
            hostile: kind == "Monster",
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 9.0,
            p_atk_rnd: 30.0,
            p_def: 39.0,
            m_atk: 3.0,
            m_def: 32.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 278,
            cast_spd: 253,
            atk_radius: 40,
            walk_spd: 22,
            run_spd: 55,
            max_hp,
            max_mp: 44.0,
            rev_hp: 3.16,
            rev_mp: 0.91,
            corpse_time_ms: 1000,
            radius: 10.0,
            size: 15.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp: 0.0,
            sp: 0,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
            passive_abnormal_mods: Default::default(),
        }
    }

    fn spawn_area(area_id: &str, self_id: u32, name: &str) -> crate::data_loader::NpcSpawnArea {
        crate::data_loader::NpcSpawnArea {
            self_id: area_id.to_string(),
            bounds: vec![NpcTerritoryBound {
                loc_x: WOLF_X,
                loc_y: WOLF_Y,
                min_z: WOLF_Z,
                max_z: WOLF_Z,
            }],
            spawns: vec![NpcSpawnDef {
                self_id,
                name: name.to_string(),
                coords: vec![NpcSpawnCoord {
                    loc_x: WOLF_X,
                    loc_y: WOLF_Y,
                    loc_z: WOLF_Z,
                    head: 0,
                }],
                total: 1,
                respawn_sec: 1,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        }
    }

    fn item_wire(self_id: u32, name: &str, stackable: bool) -> ItemWireMeta {
        ItemWireMeta {
            self_id,
            name: name.to_string(),
            class1: 4,
            class2: 5,
            slot: 0,
            stackable,
            mass: 0.0,
            price: 0.0,
        }
    }

    fn adena_reward_group() -> DropGroup {
        DropGroup {
            overall: 100.0,
            stream_overall: 100.0,
            epic: false,
            has_adena: true,
            items: vec![DropItemEntry {
                item_id: 57,
                min: 7,
                max: 7,
                chance: 100.0,
            }],
        }
    }

    fn non_stackable_reward_group() -> DropGroup {
        DropGroup {
            overall: 100.0,
            stream_overall: 100.0,
            epic: false,
            has_adena: false,
            items: vec![DropItemEntry {
                item_id: NONSTACK_ITEM_ID,
                min: 2,
                max: 2,
                chance: 100.0,
            }],
        }
    }

    /// Builds a world with one Wolf (120, drops 7 Adena at 100%), one
    /// non-attackable Newbie Helper (7009), and one player near the Wolf.
    fn fixture(with_q258: bool, pelts_before: i64) -> Fixture {
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.add_test_npc(
            test_npc(WOLF_SELF_ID, "Monster", "Wolf", 3, 100.0),
            spawn_area("kill_rewards_wolf", WOLF_SELF_ID, "Wolf"),
        );
        world_data.add_test_npc(
            test_npc(HELPER_SELF_ID, "Npc", "Newbie Helper", 1, 100.0),
            spawn_area("kill_rewards_helper", HELPER_SELF_ID, "Newbie Helper"),
        );
        world_data.add_test_npc(
            test_npc(GOLEM_SELF_ID, "Monster", "Test Claymore Golem", 5, 100.0),
            spawn_area("kill_rewards_golem", GOLEM_SELF_ID, "Test Claymore Golem"),
        );
        world_data.add_test_item_wire(item_wire(57, "Adena", true));
        world_data.add_test_item_wire(item_wire(702, "Wolf Pelt", true));
        world_data.add_test_item_wire(item_wire(NONSTACK_ITEM_ID, "Test Claymore", false));
        world_data.add_test_reward(WOLF_SELF_ID, vec![adena_reward_group()], Vec::new());
        world_data.add_test_reward(
            GOLEM_SELF_ID,
            vec![non_stackable_reward_group()],
            Vec::new(),
        );

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(7);
        let spawned = spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert_eq!(spawned, 3);
        let wolf_id = npc_world.npcs.values().find(|n| n.template.self_id == WOLF_SELF_ID).unwrap().id;
        let helper_id = npc_world.npcs.values().find(|n| n.template.self_id == HELPER_SELF_ID).unwrap().id;
        let golem_id = npc_world.npcs.values().find(|n| n.template.self_id == GOLEM_SELF_ID).unwrap().id;

        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let seq = FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed);
        let db_dir = std::env::temp_dir().join(format!(
            "l2_kill_rewards_{}_{}_{nanos}",
            std::process::id(),
            seq
        ));
        std::fs::create_dir_all(&db_dir).unwrap();
        let db_path = db_dir.join("world.sqlite");
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.ensure_account("headless_1", "test").unwrap();
        let created = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "Fighter".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 5,
                hp: 200.0,
                max_hp: 200.0,
                mp: 80.0,
                max_mp: 80.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: PLAYER_X,
                loc_y: PLAYER_Y,
                loc_z: WOLF_Z,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let char_id = created.id;
        if pelts_before > 0 {
            store
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 702,
                        name: "Wolf Pelt".to_string(),
                        amount: pelts_before,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
        }
        if with_q258 {
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "1".to_string());
            vars.insert("revision".to_string(), "0".to_string());
            store
                .apply_quest_step(
                    char_id,
                    258,
                    "created",
                    &BTreeMap::new(),
                    "started",
                    &vars,
                    &[],
                    &[],
                    0,
                    0,
                    None,
                    78,
                )
                .unwrap();
        }
        let store = Arc::new(Mutex::new(store));

        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);
        let player_id = char_id as u32;
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 200.0,
                max_hp: 200.0,
                mp: 80.0,
                max_mp: 80.0,
                cp: 50.0,
                max_cp: 50.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: PLAYER_X as f32,
                y: PLAYER_Y as f32,
                z: WOLF_Z as f32,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, f64::from(PLAYER_X), f64::from(PLAYER_Y));

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_npcs.insert(wolf_id);
        session.known_npcs.insert(helper_id);
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(char_id, 1u64);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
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
        Fixture { world_data, store, state, player_id, wolf_id, helper_id, golem_id, db_dir }
    }

    /// Adds a second in-world player at `level` standing beside the Wolf and
    /// opens its session on `conn_id`, mirroring the single-player fixture.
    fn add_second_player(
        f: &mut Fixture,
        username: &str,
        name: &str,
        level: i32,
        conn_id: u64,
    ) -> u32 {
        f.store.lock().unwrap().ensure_account(username, "test").unwrap();
        let created = f
            .store
            .lock()
            .unwrap()
            .create_character(NewCharacterSpec {
                username: username.to_string(),
                name: name.to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 200.0,
                max_hp: 200.0,
                mp: 80.0,
                max_mp: 80.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: PLAYER_X,
                loc_y: PLAYER_Y,
                loc_z: WOLF_Z,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let ch = f.store.lock().unwrap().character_by_id(created.id).unwrap();
        let (_, view) = build_user_info_and_view(&ch, &f.world_data, 0);
        let player_id = created.id as u32;
        f.state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 200.0,
                max_hp: 200.0,
                mp: 80.0,
                max_mp: 80.0,
                cp: 50.0,
                max_cp: 50.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: PLAYER_X as f32,
                y: PLAYER_Y as f32,
                z: WOLF_Z as f32,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        f.state.aoi_grid.upsert(player_id, f64::from(PLAYER_X), f64::from(PLAYER_Y));
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_npcs.insert(f.wolf_id);
        f.state.sessions.insert(conn_id, session);
        f.state.char_to_conn.insert(created.id, conn_id);
        player_id
    }

    fn opcodes(out: &[OutboundCmd]) -> Vec<u8> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().and_then(|b| b.first().copied()),
                _ => None,
            })
            .collect()
    }

    fn spawn_item_bodies(out: &[OutboundCmd]) -> Vec<Vec<u8>> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().filter(|b| b.first() == Some(&0x0b)).map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    fn first_ground_item(state: &WorldState) -> Option<&GroundItem> {
        state.ground_items.get(INITIAL_GROUND_ITEM_OBJECT_ID)
    }

    fn quest_cond(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> Option<String> {
        store
            .lock()
            .unwrap()
            .quests_for_character(char_id)
            .unwrap()
            .into_iter()
            .find(|r| r.quest_id == 258)
            .and_then(|r| r.variables.get("cond").cloned())
    }

    fn item_amount(store: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32) -> i64 {
        store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == self_id)
            .map(|i| i.amount)
            .sum()
    }

    #[test]
    fn wolf_kill_spawns_adena_ground_item_and_grants_q258_pelt() {
        let mut f = fixture(true, 0);
        let mut out = Vec::new();
        let dealt = super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.wolf_id,
            1000,
            10_000,
            &mut out,
        );
        assert_eq!(dealt, 100);
        let ops = opcodes(&out);
        assert!(ops.contains(&0x06), "Die packet expected, got {ops:?}");
        let spawns = spawn_item_bodies(&out);
        assert_eq!(spawns.len(), 1, "one Adena ground drop expected, opcodes {ops:?}");
        let item = first_ground_item(&f.state).expect("ground item must be present");
        assert_eq!(item.self_id, 57);
        assert_eq!(item.amount, 7);
        assert!(!spawns[0].is_empty());
        let killer = f.state.sessions.get(&1).unwrap();
        assert!(killer.known_ground_items.contains(&item.id));
        // Quest 258: Wolf 120 drops Wolf Pelt (702) at 100%.
        assert_eq!(item_amount(&f.store, f.player_id as i64, 702), 1);
        assert_eq!(quest_cond(&f.store, f.player_id as i64).as_deref(), Some("1"));
        assert!(ops.contains(&0x98), "quest item sound expected, opcodes {ops:?}");
    }

    #[test]
    fn wolf_kill_completing_q258_advances_cond_and_sends_quest_list() {
        let mut f = fixture(true, 39);
        let mut out = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.wolf_id,
            1000,
            10_000,
            &mut out,
        );
        assert_eq!(item_amount(&f.store, f.player_id as i64, 702), 40);
        assert_eq!(quest_cond(&f.store, f.player_id as i64).as_deref(), Some("2"));
        let ops = opcodes(&out);
        assert!(ops.contains(&0x80), "QuestList update expected when cond changes, opcodes {ops:?}");
        let ql = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().filter(|b| b.first() == Some(&0x80)).map(|b| b.to_vec()),
                _ => None,
            })
            .next()
            .expect("QuestList body");
        assert_eq!(i16::from_le_bytes([ql[1], ql[2]]), 1);
        assert_eq!(i32::from_le_bytes([ql[3], ql[4], ql[5], ql[6]]), 258);
        assert_eq!(i32::from_le_bytes([ql[7], ql[8], ql[9], ql[10]]), 2);
    }

    #[test]
    fn non_attackable_helper_never_dies_or_drops_rewards() {
        let mut f = fixture(true, 0);
        let mut out = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.helper_id,
            1000,
            10_000,
            &mut out,
        );
        let helper = f.state.npc_world.npcs.get(&f.helper_id).unwrap();
        assert!(!helper.dead, "non-attackable NPC is immortal");
        assert_eq!(first_ground_item(&f.state).map(|i| i.id), None);
        assert!(!opcodes(&out).contains(&0x0b), "no SpawnItem for an immortal NPC");
        assert_eq!(item_amount(&f.store, f.player_id as i64, 702), 0);
        assert_eq!(quest_cond(&f.store, f.player_id as i64).as_deref(), Some("1"));
    }

    #[test]
    fn second_hit_on_dead_corpse_does_not_roll_rewards_again() {
        let mut f = fixture(false, 0);
        let mut first = Vec::new();
        let dealt = super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.wolf_id,
            1000,
            10_000,
            &mut first,
        );
        assert_eq!(dealt, 100);
        assert_eq!(spawn_item_bodies(&first).len(), 1);
        assert!(first_ground_item(&f.state).is_some());
        let mut second = Vec::new();
        let dealt_again = super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.wolf_id,
            1000,
            10_100,
            &mut second,
        );
        assert_eq!(dealt_again, 0, "dead NPC takes no further damage");
        assert!(spawn_item_bodies(&second).is_empty(), "corpse must not drop again");
        assert_eq!(f.state.ground_items.len(), 1);
    }

    #[test]
    fn kill_without_player_killer_drops_nothing() {
        let mut f = fixture(true, 0);
        let mut out = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            9_999_999,
            f.wolf_id,
            1000,
            10_000,
            &mut out,
        );
        assert!(spawn_item_bodies(&out).is_empty());
        assert_eq!(f.state.ground_items.len(), 0);
        assert_eq!(item_amount(&f.store, f.player_id as i64, 702), 0);
    }

    #[test]
    fn far_bystander_gets_no_ground_item_and_no_quest_credit() {
        let mut f = fixture(true, 0);
        // Second character with its own started Q258, standing far outside AoI.
        f.store.lock().unwrap().ensure_account("headless_2", "test").unwrap();
        let bystander = f
            .store
            .lock()
            .unwrap()
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "Bystander".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 5,
                hp: 200.0,
                max_hp: 200.0,
                mp: 80.0,
                max_mp: 80.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: PLAYER_X + 5000,
                loc_y: PLAYER_Y,
                loc_z: WOLF_Z,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let mut vars = BTreeMap::new();
        vars.insert("cond".to_string(), "1".to_string());
        vars.insert("revision".to_string(), "0".to_string());
        f.store
            .lock()
            .unwrap()
            .apply_quest_step(bystander.id, 258, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78)
            .unwrap();
        let ch2 = f.store.lock().unwrap().character_by_id(bystander.id).unwrap();
        let (_, view2) = build_user_info_and_view(&ch2, &f.world_data, 0);
        let bystander_id = bystander.id as u32;
        f.state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: bystander_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 200.0,
                max_hp: 200.0,
                mp: 80.0,
                max_mp: 80.0,
                cp: 50.0,
                max_cp: 50.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: (PLAYER_X + 5000) as f32,
                y: PLAYER_Y as f32,
                z: WOLF_Z as f32,
                move_speed: view2.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        f.state.aoi_grid.upsert(bystander_id, f64::from(PLAYER_X + 5000), f64::from(PLAYER_Y));
        let mut s2 = ConnSession::new([0u8; 8]);
        s2.phase = ConnPhase::InWorld;
        s2.actor = Some(view2);
        f.state.sessions.insert(2, s2);
        f.state.char_to_conn.insert(bystander.id, 2);

        let mut out = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.wolf_id,
            1000,
            10_000,
            &mut out,
        );
        let killer = f.state.sessions.get(&1).unwrap();
        assert!(killer.known_ground_items.contains(&INITIAL_GROUND_ITEM_OBJECT_ID));
        let bystander_session = f.state.sessions.get(&2).unwrap();
        assert!(bystander_session.known_ground_items.is_empty(), "far bystander must not see SpawnItem");
        assert!(!out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(2, frame) if unframe_body(frame).ok().and_then(|b| b.first().copied()) == Some(0x0b))));
        assert_eq!(item_amount(&f.store, bystander.id, 702), 0, "bystander gets no quest item");
        assert_eq!(quest_cond(&f.store, bystander.id).as_deref(), Some("1"));
    }

    fn prize_group(overall: f64, item_id: u32, min: u32, max: u32, adena: bool) -> DropGroup {
        DropGroup {
            overall,
            stream_overall: overall,
            epic: false,
            has_adena: adena,
            items: vec![DropItemEntry {
                item_id,
                min,
                max,
                chance: 100.0,
            }],
        }
    }

    #[test]
    fn reward_roll_matches_js_group_item_amount_order() {
        let rates = RateProfile::default();
        // overall 100 -> hit, first item selected, guaranteed 1 draw of min=max=5.
        let group = prize_group(100.0, 57, 5, 5, true);
        let mut rng = SliceRng::new(&[0.0, 0.0, 0.0], 0.0);
        let drops = roll_reward_groups(&[group], 10.0, 10.0, &[], &rates, &mut rng);
        assert_eq!(drops, vec![RolledDrop { item_id: 57, amount: 5 }]);

        // overall 50 -> a 0.60 roll (60 > 50) misses and draws nothing else.
        let miss_group = prize_group(50.0, 57, 5, 5, true);
        let mut rng = SliceRng::new(&[0.60], 0.60);
        let drops = roll_reward_groups(&[miss_group], 10.0, 10.0, &[], &rates, &mut rng);
        assert!(drops.is_empty(), "a 60% roll must miss a 50%-overall group");
    }

    #[test]
    fn adena_and_drop_rates_scale_chance_and_amount() {
        let group = prize_group(50.0, 57, 10, 10, true);
        let base = RateProfile::default();
        assert!((reward_group_chance(&group, false, 10.0, 10.0, &base) - 50.0).abs() < 1e-9);
        let doubled = RateProfile { adena: 2.0, ..RateProfile::default() };
        assert!((reward_group_chance(&group, false, 10.0, 10.0, &doubled) - 100.0).abs() < 1e-9);
        // A 0.75 roll misses at x1 but hits at adena x2 (chance 100%).
        let mut rng = SliceRng::new(&[0.75, 0.0, 0.0], 0.0);
        assert!(roll_reward_groups(std::slice::from_ref(&group), 10.0, 10.0, &[], &base, &mut rng).is_empty());
        let mut rng = SliceRng::new(&[0.75, 0.0, 0.0], 0.0);
        assert_eq!(
            roll_reward_groups(&[group], 10.0, 10.0, &[], &doubled, &mut rng),
            vec![RolledDrop { item_id: 57, amount: 10 }],
            "50% overall x2 = 100% chance, still one guaranteed 10-amount draw"
        );
        // overall 100 at x2: base item chance 100*2 -> two guaranteed draws.
        let amount_group = prize_group(100.0, 57, 10, 10, true);
        let mut rng = SliceRng::new(&[0.0, 0.0, 0.0], 0.0);
        assert_eq!(
            roll_reward_groups(std::slice::from_ref(&amount_group), 10.0, 10.0, &[], &base, &mut rng),
            vec![RolledDrop { item_id: 57, amount: 10 }]
        );
        let mut rng = SliceRng::new(&[0.0, 0.0, 0.0], 0.0);
        assert_eq!(
            roll_reward_groups(&[amount_group], 10.0, 10.0, &[], &doubled, &mut rng),
            vec![RolledDrop { item_id: 57, amount: 20 }],
            "x2 rate doubles guaranteed quantity for a 100%-overall item"
        );
    }

    #[test]
    fn deep_blue_penalty_reduces_drop_chance_but_not_adena_after_rate_split() {
        let rates = RateProfile::default();
        // npc L10 vs killer L20: gap 10 -> 18% penalty -> chance x (82/100)/3.
        let group = prize_group(100.0, 1060, 1, 1, false);
        let chance = reward_group_chance(&group, false, 10.0, 20.0, &rates);
        assert!((chance - (100.0 * 0.82 / 3.0)).abs() < 1e-9, "got {chance}");
        // 0.30 roll (30) fails, 0.20 roll (20) lands at the same deep-blue chance.
        let mut rng = SliceRng::new(&[0.30, 0.30, 0.30], 0.30);
        assert!(roll_reward_groups(std::slice::from_ref(&group), 10.0, 20.0, &[], &rates, &mut rng).is_empty());
        let mut rng = SliceRng::new(&[0.20, 0.0, 0.0], 0.0);
        assert_eq!(
            roll_reward_groups(&[group], 10.0, 20.0, &[], &rates, &mut rng),
            vec![RolledDrop { item_id: 1060, amount: 1 }]
        );
        // No deep-blue penalty at gap 8 (L10 vs L18): chance stays 100%.
        let near = prize_group(100.0, 1060, 1, 1, false);
        assert!((reward_group_chance(&near, false, 10.0, 18.0, &rates) - 100.0).abs() < 1e-9);
    }

    /// D2-2 regression: normal drops must consume the highest recorded attacker
    /// level like JS `NpcRewards` -> `deepBlueRule({attackerLevels})`, not only
    /// the level of the last hitter. A Lv12 player damages a Lv3 Wolf first
    /// (gap 9 -> 9% penalty, chance 30.333%), then the Lv5 player lands the
    /// killing hit. With the bug the normal drop used Lv5 (gap 2, chance 100%)
    /// and always spawned Adena; with the fix the first roll (0.5665) misses.
    #[test]
    fn normal_drop_deep_blue_uses_highest_attacker_level_not_last_hitter() {
        let seed = 1u64;
        let mut probe = l2_hot_combat_core::CombatRng::new(seed);
        let first_roll = probe.next_f64();
        assert!(
            first_roll > 0.31,
            "seed 1 first drop roll must exceed the 30.333% Deep Blue chance (got {first_roll})"
        );

        let mut f = fixture(false, 0);
        let high_id = add_second_player(&mut f, "headless_2", "HighAttacker", 12, 2);
        f.state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
        // Lv12 hits the Lv3 Wolf for 10 damage (HP 100 -> 90); not lethal.
        let mut out = Vec::new();
        let dealt = super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            high_id,
            f.wolf_id,
            10,
            10_000,
            &mut out,
        );
        assert_eq!(dealt, 10);
        assert!(!f.state.npc_world.npcs.get(&f.wolf_id).unwrap().dead);
        assert_eq!(
            f.state.npc_world.drop_attacker_levels_for(f.wolf_id).map(|levels| levels.highest),
            Some(12.0),
            "the non-lethal hit must record the Lv12 attacker level"
        );
        assert!(spawn_item_bodies(&out).is_empty(), "no drop before the kill");

        // Lv5 lands the killing hit: Deep Blue from the Lv12 attacker applies to
        // the normal drop/Adena roll, so the 0.5665 roll misses.
        out.clear();
        let dealt = super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.wolf_id,
            1000,
            10_100,
            &mut out,
        );
        assert_eq!(dealt, 90, "overkill reports the remaining 90 HP as the lethal loss");
        assert!(f.state.npc_world.npcs.get(&f.wolf_id).unwrap().dead);
        assert!(
            spawn_item_bodies(&out).is_empty(),
            "Lv12 non-last attacker must trigger Deep Blue on normal drops"
        );
        assert_eq!(f.state.ground_items.len(), 0);

        // Positive control: the same Lv5 last hitter alone (gap 2, no Deep
        // Blue) still drops the 7 Adena at the very same RNG seed.
        let mut solo = fixture(false, 0);
        solo.state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
        let mut solo_out = Vec::new();
        let dealt = super::super::combat::apply_damage_with_stats(
            &solo.world_data,
            &solo.store,
            &mut solo.state,
            solo.player_id,
            solo.wolf_id,
            1000,
            10_000,
            &mut solo_out,
        );
        assert_eq!(dealt, 100);
        assert_eq!(spawn_item_bodies(&solo_out).len(), 1, "solo Lv5 kill drops Adena");
        assert_eq!(first_ground_item(&solo.state).map(|i| (i.self_id, i.amount)), Some((57, 7)));
    }

    #[test]
    fn drop_instances_split_stackable_and_non_stackable_rewards() {
        assert!(drop_instances(7, true).eq([7]));
        assert!(drop_instances(3, false).eq([1, 1, 1]));
        assert!(drop_instances(1, false).eq([1]));
        assert_eq!(drop_instances(0, true).len(), 0);
        assert!(drop_instances(u64::MAX, true).eq([i64::MAX]));
        assert_eq!(drop_instances(u64::MAX, false).len(), crate::game_server::ground_items::MAX_GROUND_ITEMS);
    }

    #[test]
    fn scatter_point_stays_inside_the_50_radius_circle() {
        for i in 0..32 {
            let a = (i as f64) / 32.0;
            let rolls = [a, 0.999];
            let mut rng = SliceRng::new(&rolls, 0.0);
            let (x, y) = scatter_point(1000, -2000, &mut rng);
            let dist = ((f64::from(x) - 1000.0).powi(2) + (f64::from(y) + 2000.0).powi(2)).sqrt();
            // Protocol coordinates are integer, so rounding can add up to
            // sqrt(0.5^2 + 0.5^2) ~= 0.71 beyond the continuous radius.
            assert!(
                dist <= l2_cold_world_core::rewards::DROP_SCATTER_RADIUS + 0.75,
                "scatter dist {dist} exceeded radius"
            );
        }
    }

    #[test]
    fn preset_multiplier_and_rate_profile_mirror_progression_rates() {
        assert_eq!(progression_preset_multiplier("x1"), 1.0);
        assert_eq!(progression_preset_multiplier(" X10 "), 10.0);
        assert_eq!(progression_preset_multiplier("x50"), 50.0);
        assert_eq!(progression_preset_multiplier("custom"), 1.0);
        assert_eq!(progression_preset_multiplier("x0"), 1.0);
        let general = crate::config::GeneralConfig {
            progression_preset: "x10".to_string(),
            adena_rate: 2.0,
            epic_drop_rate: 2.5,
            ..crate::config::GeneralConfig::default()
        };
        let rates = reward_rate_profile(&general);
        assert_eq!(rates.adena, 20.0);
        assert_eq!(rates.drop, 10.0);
        assert_eq!(rates.spoil, 10.0);
        assert_eq!(rates.epic_drop, 2.5);
    }

    #[test]
    fn dead_killer_still_drops_loot_but_gets_no_quest_credit() {
        let mut f = fixture(true, 0);
        assert!(f.state.hot_world.set_flags(f.player_id, 0));
        let mut out = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.wolf_id,
            1000,
            10_000,
            &mut out,
        );
        // Drops are a consequence of the kill and still spawn (JS runs
        // NpcRewards before the dead-killer quest/EXP guards).
        let spawns = spawn_item_bodies(&out);
        assert_eq!(spawns.len(), 1, "dead killer still gets the Adena drop");
        assert_eq!(first_ground_item(&f.state).map(|i| i.self_id), Some(57));
        // Quest credit and EXP require a living killer.
        assert_eq!(item_amount(&f.store, f.player_id as i64, 702), 0);
        assert_eq!(quest_cond(&f.store, f.player_id as i64).as_deref(), Some("1"));
        let ops = opcodes(&out);
        assert!(!ops.contains(&0x98), "dead killer must not get the quest sound");
        assert!(!ops.contains(&0x64), "dead killer must not get ConsoleText 54/95");
    }

    #[test]
    fn non_stackable_drop_spawns_one_ground_item_per_unit() {
        let mut f = fixture(false, 0);
        let mut out = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.player_id,
            f.golem_id,
            1000,
            10_000,
            &mut out,
        );
        let spawns = spawn_item_bodies(&out);
        assert_eq!(spawns.len(), 2, "amount 2 non-stackable -> two SpawnItem packets");
        assert_eq!(f.state.ground_items.len(), 2);
        for offset in 0..2u32 {
            let item = f
                .state
                .ground_items
                .get(INITIAL_GROUND_ITEM_OBJECT_ID + offset)
                .unwrap_or_else(|| panic!("ground item {offset}"));
            assert_eq!(item.self_id, NONSTACK_ITEM_ID);
            assert_eq!(item.amount, 1);
            assert!(!item.stackable);
        }
    }

    #[test]
    fn epic_jewelry_drop_metadata_resolves_from_loaded_catalog() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        for (item_id, expected_name, expected_mass) in [
            (6660, "Ring of Queen Ant", 150.0),
            (6661, "Earring of Orfen", 150.0),
            (6662, "Ring of Core", 150.0),
        ] {
            let (name, stackable, mass) = dropped_item_meta(&world, item_id);
            assert_eq!(name, expected_name);
            assert!(!stackable, "{expected_name} is non-stackable");
            assert_eq!(mass, expected_mass, "{expected_name} mass");
        }
    }

    #[test]
    fn grand_boss_deep_blue_uses_main_contributor_and_level_filter() {
        let seed = 1u64;
        let mut probe = l2_hot_combat_core::CombatRng::new(seed);
        let first_roll = probe.next_f64();
        assert!(
            first_roll > 0.31,
            "seed 1 first drop roll must exceed Deep Blue threshold (got {first_roll})"
        );

        let setup_boss = |self_id: u32| {
            let mut f = fixture(false, 0);
            // Adjust player 1 to Lv45 and spawn Lv78 non-main attacker.
            f.state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 45;
            let high_id = add_second_player(&mut f, "headless_2", "HighAttacker", 78, 2);
            // Reconfigure wolf_id as a L40 target with 100% Adena drop.
            let npc = f.state.npc_world.npcs.get_mut(&f.wolf_id).unwrap();
            let mut tmpl = (*npc.template).clone();
            tmpl.self_id = self_id;
            tmpl.level = 40;
            tmpl.max_hp = 2000.0;
            npc.template = Arc::new(tmpl);
            f.state.hot_world.set_vitals(f.wolf_id, 2000.0, 2000.0, 100.0, 100.0, 0.0, 0.0);
            let raw_rewards = vec![(self_id, vec![adena_reward_group()], Vec::new())];
            f.world_data.static_world = Arc::new(l2_world_data::StaticWorldData::new(
                1,
                HashMap::new(),
                raw_rewards,
                l2_world_data::ExperienceTable::default(),
            ));
            f.state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            (f, high_id)
        };

        // Positive control: Queen Ant 12001 (L40), main L45 (1000 dmg) + non-main L78 (100 dmg).
        // Main contributor is L45 and L78 is filtered out (> 40 + 8 = 48), so Deep Blue stays inactive.
        let (mut qa, qa_high) = setup_boss(12001);
        let mut out = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &qa.world_data, &qa.store, &mut qa.state, qa.player_id, qa.wolf_id, 1000, 10_000, &mut out,
        );
        super::super::combat::apply_damage_with_stats(
            &qa.world_data, &qa.store, &mut qa.state, qa_high, qa.wolf_id, 100, 10_050, &mut out,
        );
        out.clear();
        super::super::combat::apply_damage_with_stats(
            &qa.world_data, &qa.store, &mut qa.state, qa.player_id, qa.wolf_id, 2000, 10_100, &mut out,
        );
        assert_eq!(
            qa.state.ground_items.len(),
            1,
            "Queen Ant 12001 must filter L78 attacker out of Deep Blue context and drop Adena"
        );
        assert!(
            !spawn_item_bodies(&out).is_empty(),
            "Queen Ant 12001 drop must broadcast SpawnItem"
        );

        // Negative control: regular L40 mob with the same L45 + L78 attackers triggers Deep Blue.
        let (mut reg, reg_high) = setup_boss(WOLF_SELF_ID);
        let mut out_reg = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &reg.world_data, &reg.store, &mut reg.state, reg.player_id, reg.wolf_id, 1000, 10_000, &mut out_reg,
        );
        super::super::combat::apply_damage_with_stats(
            &reg.world_data, &reg.store, &mut reg.state, reg_high, reg.wolf_id, 100, 10_050, &mut out_reg,
        );
        out_reg.clear();
        super::super::combat::apply_damage_with_stats(
            &reg.world_data, &reg.store, &mut reg.state, reg.player_id, reg.wolf_id, 2000, 10_100, &mut out_reg,
        );
        assert_eq!(
            reg.state.ground_items.len(),
            0,
            "regular L40 mob must keep L78 attacker in Deep Blue context and suppress Adena"
        );
        assert!(
            spawn_item_bodies(&out_reg).is_empty(),
            "regular L40 mob must not broadcast SpawnItem under Deep Blue"
        );
    }

    #[test]
    fn sepulcher_treasure_box_13091_drops_rewards_while_wave_mob_skips() {
        let setup_sepulcher_npc = |self_id: u32| {
            let mut f = fixture(false, 0);
            let npc = f.state.npc_world.npcs.get_mut(&f.wolf_id).unwrap();
            let mut tmpl = (*npc.template).clone();
            tmpl.self_id = self_id;
            tmpl.level = 75;
            tmpl.max_hp = 100.0;
            npc.template = Arc::new(tmpl);
            let _ = f.state.hot_world.set_vitals(f.wolf_id, 100.0, 100.0, 0.0, 0.0, 0.0, 0.0);
            let raw_rewards = vec![(self_id, vec![adena_reward_group()], Vec::new())];
            f.world_data.static_world = Arc::new(l2_world_data::StaticWorldData::new(
                1,
                HashMap::new(),
                raw_rewards,
                l2_world_data::ExperienceTable::default(),
            ));
            f.state.sim.sepulchers.wings[0] = Some(super::super::sepulchers::SepulcherRun {
                party_id: 1,
                members: vec![i64::from(f.player_id)],
                deadline_ms: i64::MAX,
                stage: 5,
                wave_variant: None,
                wave_substage: 0,
                trigger_npc_id: None,
                keybox_npc_id: None,
                lock_npc_id: None,
                boss_npc_id: None,
                boss_self_id: None,
                boss_killed: true,
                exit_ghost_npc_id: None,
                wave_alive: std::collections::HashSet::new(),
                spawned_npcs: vec![f.wolf_id],
            });
            f.state.sim.sepulchers.npc_to_wing.insert(f.wolf_id, 0);
            f.state.npc_world.rng = l2_hot_combat_core::CombatRng::new(7);
            f
        };

        // Positive control: halisha_treasurebox (13091) drops rewards through the sepulcher gate.
        let mut box_fx = setup_sepulcher_npc(super::super::sepulchers::NPC_HALISHA_TREASUREBOX);
        let mut out_box = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &box_fx.world_data, &box_fx.store, &mut box_fx.state, box_fx.player_id, box_fx.wolf_id, 200, 10_000, &mut out_box,
        );
        assert_eq!(
            box_fx.state.ground_items.len(),
            1,
            "halisha_treasurebox (13091) must drop rewards"
        );
        assert!(
            !spawn_item_bodies(&out_box).is_empty(),
            "halisha_treasurebox (13091) must broadcast SpawnItem"
        );

        // Negative control: regular wave mob inside sepulcher skips kill rewards.
        let mut mob_fx = setup_sepulcher_npc(WOLF_SELF_ID);
        let mut out_mob = Vec::new();
        super::super::combat::apply_damage_with_stats(
            &mob_fx.world_data, &mob_fx.store, &mut mob_fx.state, mob_fx.player_id, mob_fx.wolf_id, 200, 10_000, &mut out_mob,
        );
        assert_eq!(
            mob_fx.state.ground_items.len(),
            0,
            "regular sepulcher wave mob must skip kill rewards"
        );
        assert!(
            spawn_item_bodies(&out_mob).is_empty(),
            "regular sepulcher wave mob must not broadcast SpawnItem"
        );
    }
}
