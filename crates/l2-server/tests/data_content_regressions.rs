//! Data/content regression tests for C4 datapack and pure-core catalogs.
//! Covers TON14/L2Solo issues 119, 150, 157, 161, 178, 198, 211, 212, 219, 220, and 290.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use l2_items_core::extractable_items::{parse_extractable_csv, ExtractableEntry};
use l2_items_core::npc_shop_buy_lists;
use l2_server::data_loader::LoadedWorldData;
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_siege_core::manor::{self, strong_multiplier};
use l2_siege_core::manor_data::MANOR_SEEDS;
use serde_json::Value;

type MinionRow = (i64, i64, i64);
type MinionSuite = (i64, &'static [MinionRow]);
type CastleSeedRow = (i64, i64, i64, i64, i64, i64, i64);

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn read_json(rel: &str) -> Value {
    let path = data_dir().join(rel);
    let raw = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn load_world() -> LoadedWorldData {
    LoadedWorldData::load_from_dir(&data_dir()).expect("load real data dir")
}

fn array<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("expected array at {key}"))
}

#[test]
fn issue_119_sealed_armor_slots_match_c4() {
    let s_grade = read_json("Items/Armors/c4_s_grade.json");
    let sealed_a = read_json("Items/Armors/c4_sealed_a_grade.json");
    let rows_s = s_grade.as_array().expect("c4_s_grade array");
    let rows_a = sealed_a.as_array().expect("c4_sealed_a_grade array");
    let slot_of = |rows: &[Value], id: i64| -> u32 {
        rows.iter()
            .find(|row| row.get("selfId").and_then(Value::as_i64) == Some(id))
            .unwrap_or_else(|| panic!("missing item {id}"))
            .get("etc")
            .and_then(|etc| etc.get("slot"))
            .and_then(Value::as_u64)
            .expect("slot") as u32
    };
    // C4: Sealed Imperial Crusader Breastplate/Gaiters pair with 6373 (chest) / 6374 (legs).
    assert_eq!(slot_of(rows_s, 6674), 10);
    assert_eq!(slot_of(rows_s, 6675), 11);
    // C4: Sealed Dark Crystal and Tallum two-piece sets keep chest=10 and legs=11.
    for (id, expected) in [(5287, 10), (5288, 11), (5297, 10), (5298, 11), (5304, 10), (5305, 11)] {
        assert_eq!(slot_of(rows_a, id), expected, "sealed armor {id}");
    }
    // Positive control: unsealed counterparts in armors.json/c4_unsealed.json keep 10/11.
    let armors = read_json("Items/Armors/armors.json");
    let unsealed = read_json("Items/Armors/c4_unsealed.json");
    assert_eq!(slot_of(armors.as_array().unwrap(), 365), 10);
    assert_eq!(slot_of(armors.as_array().unwrap(), 388), 11);
    assert_eq!(slot_of(unsealed.as_array().unwrap(), 6373), 10);
    assert_eq!(slot_of(unsealed.as_array().unwrap(), 6374), 11);
}

#[test]
fn issue_150_dragon_pet_curves_match_c4() {
    const EXP_WIND: [i64; 81] = [0, 7, 42, 140, 357, 769, 1481, 2629, 4388, 6980, 10682, 15295, 21417, 29393, 39618, 51729, 67878, 87835, 112262, 141904, 177595, 212623, 350264, 466190, 596387, 741894, 903774, 1083117, 1281033, 1498658, 1737148, 1997679, 2281450, 2589677, 2923598, 3284467, 3673557, 4092158, 4541577, 5023138, 5538179, 6088054, 6674132, 7297797, 7960445, 8663488, 9408349, 10196465, 11029284, 11908268, 13298199, 14761810, 16301345, 17919061, 19617231, 21991783, 24479731, 27084166, 29808197, 32654950, 37113882, 41766357, 46617143, 51671033, 56932842, 64232264, 71821844, 79708094, 87897553, 96396787, 105212391, 116635633, 130837978, 147995918, 168290997, 191909837, 224471019, 260926132, 301480548, 346344812, 395734658];
    const FEED_WIND: [i64; 81] = [508, 492, 608, 756, 932, 1124, 1200, 1336, 1432, 1492, 1784, 1796, 1724, 1664, 1608, 1548, 1512, 1464, 1456, 1460, 1908, 1912, 1804, 1900, 1896, 1896, 1844, 1856, 1848, 1880, 2384, 2376, 2416, 2452, 2488, 2524, 2516, 2548, 2584, 2576, 3156, 3200, 3244, 3244, 3292, 3332, 3328, 3368, 3376, 3416, 4084, 4132, 4148, 4200, 4208, 4264, 4316, 4328, 4384, 4392, 5164, 5232, 5300, 5328, 5400, 5472, 5544, 5576, 5648, 5728, 5948, 6028, 6116, 6200, 6288, 6376, 6468, 6556, 6656, 6748, 6748];
    const EXP_STAR: [i64; 81] = [0, 7, 42, 140, 357, 769, 1481, 2629, 4388, 6980, 10682, 15295, 21417, 29393, 39618, 51729, 67878, 87835, 112262, 141904, 177595, 212623, 409075, 501816, 605973, 722379, 851883, 995357, 1153690, 1327790, 1518582, 1727007, 1954023, 2200605, 2467742, 2756437, 3067709, 3402590, 3762126, 4147374, 4559407, 4999307, 5468169, 5967101, 6497220, 7059654, 7655543, 8286036, 8952291, 9655478, 10767423, 11938312, 13169940, 14464112, 15822648, 17722290, 19712649, 21796197, 23975421, 26252824, 29819969, 33541949, 37422578, 41465690, 45675137, 51514675, 57586339, 63895339, 70446906, 77246293, 84298776, 93437370, 104799246, 118525598, 134761662, 153656733, 179705679, 208869769, 241313302, 277204713, 316716590];
    const FEED_STAR: [i64; 81] = [696, 676, 892, 1112, 1428, 1740, 1944, 2228, 2392, 2584, 2840, 2824, 2788, 2772, 2760, 2716, 2700, 2664, 2636, 2620, 3040, 3112, 3004, 3208, 3256, 3312, 3344, 3396, 3432, 3472, 3992, 4100, 4224, 4324, 4436, 4548, 4652, 4752, 4860, 4952, 5584, 5700, 5828, 5944, 6068, 6184, 6292, 6408, 6520, 6636, 7380, 7512, 7648, 7788, 7920, 8056, 8196, 8328, 8464, 8600, 9468, 9632, 9796, 9964, 10136, 10308, 10480, 10656, 10832, 11024, 10864, 11048, 11240, 11428, 11628, 11824, 12028, 12236, 12448, 12664, 12664];
    let stats = read_json("Pets/c4-stats.json");
    let rows = array(&stats, "rows");
    let mut by_pet: HashMap<i64, Vec<(i64, i64, i64)>> = HashMap::new();
    for row in rows {
        let npc = row.get("npcId").and_then(Value::as_i64).unwrap();
        let level = row.get("level").and_then(Value::as_i64).unwrap();
        let exp = row.get("exp").and_then(Value::as_i64).unwrap();
        let feed = row.get("maxFeed").and_then(Value::as_i64).unwrap();
        by_pet.entry(npc).or_default().push((level, exp, feed));
    }
    for (npc, expected_exp, expected_feed) in [
        (12311_i64, &EXP_WIND, &FEED_WIND),
        (12312_i64, &EXP_STAR, &FEED_STAR),
        (12526_i64, &EXP_WIND, &FEED_WIND),
        (12527_i64, &EXP_STAR, &FEED_STAR),
    ] {
        let mut levels = by_pet.get(&npc).unwrap_or_else(|| panic!("pet {npc}")).clone();
        levels.sort_by_key(|row| row.0);
        assert_eq!(levels.len(), 81, "pet {npc} row count");
        for (idx, (level, exp, feed)) in levels.iter().enumerate() {
            assert_eq!(*level, (idx + 1) as i64, "pet {npc} level order");
            assert_eq!(
                *exp, expected_exp[idx],
                "pet {npc} exp at level {level}"
            );
            assert_eq!(
                *feed, expected_feed[idx],
                "pet {npc} maxFeed at level {level}"
            );
        }
    }
    // Positive control: Wolf (12077) was already C4-exact and must stay untouched.
    let wolf = by_pet.get(&12077).unwrap();
    assert!(wolf.iter().any(|&(level, exp, feed)| level == 1 && exp == 0 && feed == 248));
    assert!(wolf.iter().any(|&(level, _, feed)| level == 23 && feed == 1468));
}

#[test]
fn issue_157_clanhall_doors_and_dwarf_starter_match_c4() {
    let doors = read_json("ClanHalls/doors.json");
    let doors = doors.as_array().expect("doors array");
    assert_eq!(doors.len(), 58);
    for door in doors {
        let id = door.get("id").and_then(Value::as_i64).unwrap();
        let hp = door.get("maxHp").and_then(Value::as_i64).unwrap();
        assert_eq!(hp, 126_600, "clan hall door {id} maxHp");
    }
    let items = read_json("Templates/Items/items.json");
    let classes = items.as_array().expect("classes array");
    let class_items = |class_id: i64| -> Vec<(i64, bool)> {
        let class = classes
            .iter()
            .find(|row| row.get("classId").and_then(Value::as_i64) == Some(class_id))
            .unwrap_or_else(|| panic!("missing class {class_id}"));
        array(class, "items")
            .iter()
            .map(|item| {
                (
                    item.get("selfId").and_then(Value::as_i64).unwrap(),
                    item.get("equipped").and_then(Value::as_bool).unwrap(),
                )
            })
            .collect()
    };
    let dwarf = class_items(53);
    let ids: Vec<i64> = dwarf.iter().map(|&(id, _)| id).collect();
    assert_eq!(ids, vec![10, 1146, 1147, 2370, 5588], "Dwarf starter set");
    assert_eq!(dwarf[0], (10, false));
    assert_eq!(dwarf[3], (2370, true));
    assert_eq!(dwarf[4], (5588, false));
    // Positive control: Human Fighter keeps Squire's Sword (2369), Dagger (10), and Tutorial Guide (5588).
    let human = class_items(0);
    assert!(human.contains(&(2369, true)));
    assert!(human.contains(&(10, false)));
    assert!(human.contains(&(5588, false)));
}

fn minion_counts(file: &str, boss_id: i64) -> HashMap<i64, (i64, i64)> {
    let rows = read_json(file);
    let rows = rows.as_array().expect("minion rows");
    let mut out = HashMap::new();
    for row in rows {
        if row.get("bossId").and_then(Value::as_i64) != Some(boss_id) {
            continue;
        }
        let minion = row.get("minionId").and_then(Value::as_i64).unwrap();
        let min = row.get("min").and_then(Value::as_i64).unwrap();
        let max = row.get("max").and_then(Value::as_i64).unwrap();
        out.insert(minion, (min, max));
    }
    out
}

#[test]
fn issue_161_group_leader_minion_counts_match_c4() {
    let expected: &[MinionSuite] = &[
        (1434, &[(1435, 1, 1), (1436, 4, 4), (1823, 2, 2)]),
        (947, &[(945, 2, 2), (946, 1, 1)]),
        (950, &[(948, 1, 1), (949, 2, 2)]),
        (953, &[(951, 2, 2), (952, 1, 1)]),
        (963, &[(960, 2, 2), (961, 1, 1), (962, 1, 1)]),
        (973, &[(970, 2, 2), (971, 1, 1), (972, 1, 1)]),
        (974, &[(975, 2, 2), (976, 3, 3)]),
        (991, &[(992, 2, 2), (993, 3, 3)]),
        (1512, &[(1518, 4, 4)]),
        (1517, &[(1519, 4, 4)]),
    ];
    for (boss, rows) in expected {
        let got = minion_counts("Npcs/Minions/c4_group_leaders.json", *boss);
        let want: HashMap<i64, (i64, i64)> = rows.iter().map(|&(id, min, max)| (id, (min, max))).collect();
        assert_eq!(got, want, "group leader {boss} minion suite");
    }
    // Positive control: an unrelated group leader retains its C4 suite.
    let untouched = minion_counts("Npcs/Minions/c4_group_leaders.json", 117);
    assert_eq!(untouched.get(&118), Some(&(1, 3)));
}

#[test]
fn issue_178_gludio_door_hp_and_manor_seed_6734() {
    let expected_doors = |doors: &[l2_siege_core::catalog_data::CatalogDoorDef]| -> HashMap<u32, i64> {
        doors.iter().map(|door| (door.id, door.hp)).collect()
    };
    let gludio = expected_doors(GLUDIO_DEF.doors);
    for id in [19210007_u32, 19210008, 19210009] {
        assert_eq!(gludio.get(&id), Some(&126_600_i64), "Gludio service door {id} HP");
    }
    // Positive control: Gludio outer doors use canonical C4 HP (253200, without legacy 2.5x scaling).
    assert_eq!(gludio.get(&19210001), Some(&253_200_i64));
    // Non-Gludio castle service doors must not retain legacy 1.25x, 2.5x, or 15x multipliers.
    for castle in CASTLE_DEFS {
        for door in castle.doors.iter().filter(|door| door.group == "service") {
            assert_ne!(door.hp, 158_250, "castle {} door {} still 1.25x HP", castle.id, door.id);
            assert_ne!(door.hp, 316_500, "castle {} door {} still 2.5x HP", castle.id, door.id);
            assert_ne!(door.hp, 8_146_080, "castle {} door {} still 15x HP", castle.id, door.id);
        }
    }
    let aden = expected_doors(CASTLE_DEFS.iter().find(|c| c.id == 5).expect("Aden").doors);
    for id in [24180018_u32, 24180019, 24180020, 24180021] {
        assert_eq!(aden.get(&id), Some(&543_072_i64), "Aden side door {id} HP");
    }
    for id in [24180007_u32, 24180008, 24180009, 24180010, 24180012, 24180013, 24180014, 24180015, 24180016] {
        assert_eq!(aden.get(&id), Some(&90_521_i64), "Aden service door {id} exact C4 HP");
    }
    // World/dungeon doors must match vanilla C4 HP (no legacy 1.25x scaling).
    for (file, expected_len, expected_hp) in [
        ("World/garden_of_eva_doors.json", 24usize, 150_000_i64),
        ("World/colosseum_doors.json", 4, 550_000),
        ("World/sepulcher_doors.json", 24, 126_600),
        ("World/valakas_doors.json", 3, 126_600),
        ("World/cruma_doors.json", 3, 150_000),
    ] {
        let json = read_json(file);
        let doors = array(&json, "doors");
        assert_eq!(doors.len(), expected_len, "{file} door count");
        for door in doors {
            assert_eq!(
                door.get("maxHp").and_then(Value::as_i64),
                Some(expected_hp),
                "{file} door {:?}",
                door.get("id")
            );
        }
    }
    let seed = manor::seed_by_id(6734).expect("Goddard Lv70 seed 6734 must exist");
    assert_eq!(seed.level, 70);
    assert_eq!(seed.crop_id, 6549);
    assert!(seed.alternative);
    // Positive control: neighbouring Goddard seed 6731 is present and unchanged.
    assert_eq!(manor::seed_by_id(6731).map(|s| s.level), Some(70));
    // Every C4 manor seed must also resolve as an item template (6734 was the last missing seed item).
    let world = load_world();
    let seed_item_6734 = world
        .static_world
        .get_item(6734)
        .expect("C4 seed item 6734 must resolve in data/Items");
    assert_eq!(seed_item_6734.price, 500.0);
    assert_eq!(seed_item_6734.mass, 1.0);
    assert!(seed_item_6734.is_stackable());
    let missing_seed_items: Vec<u32> = MANOR_SEEDS
        .iter()
        .map(|entry| entry.seed_id as u32)
        .filter(|id| world.static_world.get_item(*id).is_none())
        .collect();
    assert!(
        missing_seed_items.is_empty(),
        "manor seed items missing from data/Items: {missing_seed_items:?}"
    );
}

#[test]
fn issue_198_beast_shots_exist_and_pet_managers_stock_them() {
    let world = load_world();
    for id in [6645_u32, 6646, 6647] {
        let item = world
            .static_world
            .get_item(id)
            .unwrap_or_else(|| panic!("Beast shot item template {id} must exist"));
        assert!(item.is_stackable(), "Beast shot {id} must be stackable");
    }
    assert_eq!(world.static_world.get_item(6645).unwrap().price, 20.0);
    assert_eq!(world.static_world.get_item(6645).unwrap().mass, 1.0);
    assert_eq!(world.static_world.get_item(6646).unwrap().price, 40.0);
    assert_eq!(world.static_world.get_item(6647).unwrap().price, 100.0);
    // Pet Managers (Adventure Guild / Pet Manager NPCs) must stock all three shots.
    let pet_managers = [7731_i32, 7827, 7828, 7829, 7830, 7831, 7869, 8265, 8309];
    for npc in pet_managers {
        let entries = npc_shop_buy_lists::fetch_for_npc(npc);
        let ids: HashSet<i32> = entries.iter().map(|entry| entry.self_id).collect();
        for shot in [6645_i32, 6646, 6647] {
            assert!(ids.contains(&shot), "Pet Manager {npc} must stock beast shot {shot}");
        }
        // Positive control: existing pet food remains in every Pet Manager list.
        assert!(ids.contains(&2515), "Pet Manager {npc} must still stock Wolf Food");
    }
    // Prices follow the existing 1.2x Pet Manager markup (20/40/100 -> 24/48/120).
    let giran = npc_shop_buy_lists::fetch_for_npc(7827);
    let price_of = |id: i32| giran.iter().find(|entry| entry.self_id == id).and_then(|entry| entry.base_price);
    assert_eq!(price_of(6645), Some(24.0));
    assert_eq!(price_of(6646), Some(48.0));
    assert_eq!(price_of(6647), Some(120.0));
    // Negative control: an unrelated shop does not stock beast shots.
    let unrelated = npc_shop_buy_lists::fetch_for_npc(7001);
    assert!(!unrelated.iter().any(|entry| entry.self_id == 6645));
}

#[test]
fn issue_211_manor_catalog_and_sow_formula_match_c4() {
    assert_eq!(MANOR_SEEDS.len(), 190, "C4 manor seed count");
    assert!(manor::seed_by_id(5045).is_none(), "extra pre-cutover non-C4 seed 5045 must be removed");
    assert!(manor::seed_by_id(5679).is_none(), "extra pre-cutover non-C4 seed 5679 must be removed");
    let seed_6734 = manor::seed_by_id(6734).expect("C4 seed 6734");
    assert_eq!((seed_6734.level, seed_6734.crop_id, seed_6734.alternative), (70, 6549, true));
    // Positive controls on unchanged seeds.
    assert_eq!(manor::seed_by_id(5016).map(|s| (s.level, s.crop_id)), Some((10, 5073)));
    assert_eq!(manor::seed_by_id(6750).map(|s| (s.level, s.crop_id)), Some((73, 6550)));
    // Sow chance: C4 patch notes apply -5% per level beyond +/-5 from the seed level.
    assert_eq!(manor::sow_success_chance(5016, 10, 10), 90, "in-band positive control");
    assert_eq!(manor::sow_success_chance(5650, 10, 10), 20, "alternative seed positive control");
    assert_eq!(manor::sow_success_chance(5016, 10, 6), 90, "edge of +-5 band is free");
    assert_eq!(manor::sow_success_chance(5016, 10, 5), 90, "edge of +-5 band is free");
    // Isolate the seed-vs-target band by keeping player level equal to target level.
    assert_eq!(manor::sow_success_chance(5016, 4, 4), 85, "one level below band");
    assert_eq!(manor::sow_success_chance(5016, 0, 0), 65, "five levels below band");
    assert_eq!(manor::sow_success_chance(5016, 20, 20), 65, "five levels above band");
    assert_eq!(manor::sow_success_chance(5016, 20, 10), 65, "player-target diff still -5%/level");
    assert_eq!(
        manor::sow_success_chance(5016, 10, 20),
        40,
        "both seed-band and player-target penalties apply"
    );
    assert_eq!(manor::sow_success_chance(5017, 100, 0), 1, "clamped at 1%");
    // Strong Type skills 4303..=4311 (s_d2..s_dh) multiply harvest yield; 4311 was missed.
    assert_eq!(strong_multiplier(&[4303]), 2);
    assert_eq!(strong_multiplier(&[4303, 4304]), 6);
    assert_eq!(strong_multiplier(&[4311]), 10);
    assert_eq!(strong_multiplier(&[4305, 4311]), 40);
    assert_eq!(strong_multiplier(&[4312]), 1, "non-Strong-Type skill must not multiply");
    // Per-castle C4 seed lists, limits and seed placement.
    let services = read_json("World/c4_castle_services.json");
    let castles = array(&services, "castles");
    let mut by_castle: HashMap<i64, Vec<CastleSeedRow>> = HashMap::new();
    for castle in castles {
        let id = castle.get("id").and_then(Value::as_i64).unwrap();
        let rows = array(castle, "seeds")
            .iter()
            .map(|row| {
                let cols = row.as_array().expect("seed row");
                (
                    cols[0].as_i64().unwrap(),
                    cols[1].as_i64().unwrap(),
                    cols[2].as_i64().unwrap(),
                    cols[5].as_i64().unwrap(),
                    cols[6].as_i64().unwrap(),
                    cols[3].as_i64().unwrap(),
                    cols[4].as_i64().unwrap(),
                )
            })
            .collect();
        by_castle.insert(id, rows);
    }
    let counts: Vec<usize> = (1..=7).map(|id| by_castle[&id].len()).collect();
    assert_eq!(counts, vec![32, 24, 32, 36, 30, 20, 16], "C4 seeds per castle");
    let mut seen = HashSet::new();
    for rows in by_castle.values() {
        for row in rows {
            assert!(seen.insert(row.0), "duplicate seed {} across castles", row.0);
        }
    }
    assert_eq!(seen.len(), 190);
    let seed_row = |castle: i64, seed: i64| -> (i64, i64, i64, i64, i64) {
        by_castle[&castle]
            .iter()
            .find(|row| row.0 == seed)
            .map(|row| (row.1, row.2, row.3, row.4, row.5))
            .unwrap_or_else(|| panic!("castle {castle} missing seed {seed}"))
    };
    // Oren (castle 4) must not carry the extra pre-cutover non-C4 seeds; Innadril (6) owns 6750; Goddard (7) owns 6734.
    assert!(!by_castle[&4].iter().any(|row| row.0 == 5045 || row.0 == 5679));
    assert_eq!(seed_row(6, 6750).0, 6550);
    assert_eq!((seed_row(6, 6750).2, seed_row(6, 6750).3), (271, 103));
    assert_eq!(seed_row(7, 6734), (6549, 6563, 439, 167, 1888));
    assert!(!by_castle[&7].iter().any(|row| row.0 == 6750));
    // Material C4 limit corrections (pre-cutover non-C4 values were off up to 4.4x).
    assert_eq!((seed_row(3, 6769).2, seed_row(3, 6769).3), (360, 400));
    assert_eq!((seed_row(3, 6757).2, seed_row(3, 6757).3), (301, 334));
    assert_eq!((seed_row(3, 6773).2, seed_row(3, 6773).3), (257, 286));
    assert_eq!((seed_row(4, 6762).2, seed_row(4, 6762).3), (180, 200));
    assert_eq!((seed_row(4, 6754).2, seed_row(4, 6754).3), (160, 178));
    assert_eq!((seed_row(5, 6755).2, seed_row(5, 6755).3), (299, 332));
    assert_eq!((seed_row(6, 5700).2, seed_row(6, 5700).3), (3600, 360));
    assert_eq!((seed_row(6, 6759).2, seed_row(6, 6759).3), (432, 480));
    assert_eq!((seed_row(7, 6767).2, seed_row(7, 6767).3), (360, 400));
    assert_eq!((seed_row(7, 6756).2, seed_row(7, 6756).3), (401, 445));
    assert_eq!((seed_row(7, 6753).2, seed_row(7, 6753).3), (328, 364));
    assert_eq!((seed_row(3, 5672).2, seed_row(3, 5672).3), (2500, 250));
    assert_eq!((seed_row(1, 6768).2, seed_row(1, 6768).3), (324, 360));
}

#[test]
fn issue_212_castle_support_bless_shield_mp_costs() {
    let services = read_json("World/c4_castle_services.json");
    let support = services.get("support").and_then(Value::as_object).expect("support tiers");
    // C4 skill 4353 (agit_bless_shield) Lv2 = 200 MP, Lv6 = 400 MP (not player 1243 44/65).
    let bless_shield = |tier: &str| -> (i64, i64) {
        let rows = support[tier].as_array().unwrap();
        let row = rows
            .iter()
            .find(|row| row.get("id").and_then(Value::as_i64) == Some(1243))
            .unwrap_or_else(|| panic!("missing Bless Shield in support tier {tier}"));
        (
            row.get("level").and_then(Value::as_i64).unwrap(),
            row.get("mp").and_then(Value::as_i64).unwrap(),
        )
    };
    assert_eq!(bless_shield("2"), (2, 200));
    assert_eq!(bless_shield("3"), (6, 400));
    assert_eq!(bless_shield("4"), (6, 400));
    // Positive controls: tier 1 has no Bless Shield; other support buffs keep their C4 MP tiers.
    assert!(support["1"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row.get("id").and_then(Value::as_i64) != Some(1243)));
    for tier in ["1", "2", "3", "4"] {
        let rows = support[tier].as_array().unwrap();
        let mp_of = |id: i64| {
            rows.iter()
                .find(|row| row.get("id").and_then(Value::as_i64) == Some(id))
                .and_then(|row| row.get("mp"))
                .and_then(Value::as_i64)
        };
        assert_eq!(mp_of(1204), Some(100), "tier {tier} Wind Walk");
        assert_eq!(mp_of(1040), Some(100), "tier {tier} Shield");
        if tier != "1" {
            assert_eq!(mp_of(1045), Some(if tier == "2" { 150 } else { 300 }));
            assert_eq!(mp_of(1078), Some(if tier == "2" { 200 } else { 400 }));
        }
    }
}

fn find_extractable(entries: &[ExtractableEntry], id: i32) -> ExtractableEntry {
    entries
        .iter()
        .find(|entry| entry.self_id == id)
        .cloned()
        .unwrap_or_else(|| panic!("missing extractable entry {id}"))
}

fn product_amounts(entry: &ExtractableEntry) -> Vec<(i32, i32, f64)> {
    let mut out = Vec::new();
    for group in &entry.products {
        if let Some(single) = group.single {
            out.push((single.self_id, single.amount, group.chance));
        }
        for item in &group.items {
            out.push((item.self_id, item.amount, group.chance));
        }
    }
    out
}

#[test]
fn issue_220_fishing_container_samples_match_c4() {
    let raw = fs::read_to_string(data_dir().join("ExtractableItems/extractable_items.csv")).unwrap();
    let entries = parse_extractable_csv(&raw);
    assert_eq!(entries.len(), 246);
    let amounts = |id: i32| -> Vec<(i32, i32, f64)> { product_amounts(&find_extractable(&entries, id)) };
    // 6481 Big White Ugly Fish: 6905 count 0 -> 1.
    assert_eq!(amounts(6481).iter().find(|&&(item, _, _)| item == 6905).map(|&(_, count, _)| count), Some(1));
    // 6453 Big Orange Swift Fish: 6912 (Shiny Fish Scale) -> 6914 (Shiny Fish Gem), count 2.
    let a6453 = amounts(6453);
    assert!(a6453.iter().any(|&(item, count, _)| item == 6914 && count == 2));
    assert!(!a6453.iter().any(|&(item, _, _)| item == 6912));
    // 6516 Small Black Treasure Box: 6910 count 1 -> 6.
    assert_eq!(amounts(6516).iter().find(|&&(item, _, _)| item == 6910).map(|&(_, count, _)| count), Some(6));
    // 7748 / 7751 Easy/Big Blue Ugly Fish: 6920 -> 6921.
    assert!(amounts(7748).iter().any(|&(item, count, _)| item == 6921 && count == 1));
    assert!(!amounts(7748).iter().any(|&(item, _, _)| item == 6920));
    assert!(amounts(7751).iter().any(|&(item, count, _)| item == 6921 && count == 2));
    assert!(!amounts(7751).iter().any(|&(item, _, _)| item == 6920));
    // 7757 Easy Yellow Ugly Fish: 6909 count 16 -> 2 (6908 stays 16).
    let a7757 = amounts(7757);
    assert_eq!(a7757.iter().find(|&&(item, _, _)| item == 6909).map(|&(_, count, _)| count), Some(2));
    assert_eq!(a7757.iter().find(|&&(item, _, _)| item == 6908).map(|&(_, count, _)| count), Some(16));
    // Positive controls: already-fixed non-fishing containers keep C4 values.
    let yellow = amounts(7631);
    assert!(yellow.iter().any(|&(item, count, chance)| item == 57 && count == 93_000 && chance == 20.0));
    let blue = amounts(7630);
    assert!(blue.iter().any(|&(item, count, chance)| item == 57 && count == 292_000 && chance == 15.0));
}

#[test]
fn issue_290_all_summon_skill_npc_templates_exist() {
    let world = load_world();
    for skill_id in [1331_u32, 1332, 1277, 299, 301] {
        let skill = world
            .skill_defs
            .get(&skill_id)
            .unwrap_or_else(|| panic!("missing summon skill {skill_id}"));
        assert!(!skill.level_defs.is_empty(), "skill {skill_id} must have levels");
        for level in &skill.level_defs {
            assert_ne!(level.npc_id, 0, "skill {skill_id} L{} has no npcId", level.level);
            assert!(
                world.npc_templates.contains_key(&level.npc_id),
                "skill {skill_id} L{} references missing summon template {}",
                level.level,
                level.npc_id
            );
        }
    }
    // Explicit endpoints from the issue: 1331/1332 (10 levels), 1277 (14 levels incl. 12537), 299/301.
    for id in [13137_u32, 13146, 13151, 13160, 12490, 12502, 12537, 12375, 12517, 12521] {
        assert!(world.npc_templates.contains_key(&id), "missing summon template {id}");
    }
    // Positive control: existing summon families 1276/1278/1333 keep their templates.
    for id in [12477_u32, 12536, 12503, 12538, 13165, 13174] {
        assert!(world.npc_templates.contains_key(&id), "existing summon {id} regressed");
    }
    // Source value anchors for the added C4 summon templates (level, vitals, combat stats, movement/collision).
    let tpl = |id: u32| {
        world
            .npc_templates
            .get(&id)
            .unwrap_or_else(|| panic!("missing summon template {id}"))
    };
    for (id, level, max_hp, max_mp, p_atk, p_def, atk_spd, cast_spd) in [
        (13137_u32, 58, 2889.0, 1251.0, 313.0, 349.0, 278, 253),
        (13160_u32, 76, 4297.0, 1972.0, 577.0, 534.0, 278, 253),
        (12502_u32, 74, 4990.0, 1888.0, 1664.0, 512.0, 278, 253),
        (12537_u32, 76, 5157.0, 1972.0, 1775.0, 534.0, 278, 253),
        (12375_u32, 60, 3153.0, 1327.0, 888.0, 709.0, 278, 253),
        (12517_u32, 60, 3054.0, 1327.0, 860.0, 368.0, 278, 253),
    ] {
        let npc = tpl(id);
        assert_eq!(npc.kind, "Summon", "summon {id} kind");
        assert_eq!(npc.level, level, "summon {id} level");
        assert_eq!(npc.max_hp, max_hp, "summon {id} maxHp");
        assert_eq!(npc.max_mp, max_mp, "summon {id} maxMp");
        assert_eq!(npc.p_atk, p_atk, "summon {id} pAtk");
        assert_eq!(npc.p_def, p_def, "summon {id} pDef");
        assert_eq!(npc.atk_spd, atk_spd, "summon {id} atkSpd");
        assert_eq!(npc.cast_spd, cast_spd, "summon {id} castSpd");
        assert_eq!(npc.exp, 0.0, "summon {id} exp");
        assert_eq!(npc.sp, 0, "summon {id} sp");
    }
    assert_eq!((tpl(13137).name.as_str(), tpl(13137).run_spd, tpl(13137).radius, tpl(13137).size), ("Cat Queen", 198, 8.0, 15.0));
    assert_eq!((tpl(12375).walk_spd, tpl(12375).run_spd, tpl(12375).radius, tpl(12375).size), (11, 11, 93.0, 90.0));
    assert_eq!((tpl(12537).walk_spd, tpl(12537).run_spd), (52, 209));
    assert_eq!((tpl(12517).run_spd, tpl(12517).radius, tpl(12517).size), (154, 6.0, 13.0));
}

#[test]
fn grand_boss_overlay_data_replaces_placeholders_and_preserves_public_provenance() {
    let overlay = read_json("RaidBoss/c4_grand_bosses.json");
    assert_eq!(
        overlay.get("revision").and_then(Value::as_str),
        Some("fdc7e33af5d69067b41a6ee7cc7c07fe7aa35975"),
        "overlay must pin the public Lisvus npc.sql revision"
    );
    assert_eq!(
        overlay.get("source").and_then(Value::as_str),
        Some("https://gitlab.com/TheDnR/l2j-lisvus"),
        "overlay must name its public source repository"
    );
    let hashes = overlay
        .get("sourceHashes")
        .and_then(Value::as_object)
        .expect("sourceHashes map");
    assert_eq!(hashes.len(), 7, "overlay pins 7 public source file SHA-256 anchors");
    assert_eq!(
        hashes.get("npc.sql").and_then(Value::as_str),
        Some("fa33458eab63e843c6b163b8e7110ddeb7448aacbd48611c41d7eaf8e0ba5f53")
    );
    assert_eq!(
        hashes.get("npcskills.sql").and_then(Value::as_str),
        Some("5d42d74acd1666a9a5bee91ffbb51156186c3c3f4857f4b4c432ef73c37c4ff9")
    );

    let npc_rows = array(&overlay, "npcs");
    assert_eq!(npc_rows.len(), 12, "overlay carries 12 NPC rows");
    // Overlay sections beyond the modeled NPC rows remain data-only in this
    // slice and are pinned here so an unexpected data change is visible.
    assert_eq!(array(&overlay, "skillRows").len(), 39);
    assert_eq!(array(&overlay, "skillTemplates").len(), 11);
    assert_eq!(array(&overlay, "minions").len(), 9);
    assert_eq!(array(&overlay, "ambientSpawns").len(), 27);
    assert_eq!(array(&overlay, "epicDrops").len(), 3);
    assert_eq!(array(&overlay, "items").len(), 3);
    assert_eq!(overlay.get("respawnHours").and_then(Value::as_object).map(|m| m.len()), Some(3));
    assert_eq!(overlay.get("locations").and_then(Value::as_object).map(|m| m.len()), Some(3));

    let npcs = read_json("Npcs/npcs.json");
    let placeholders = npcs.as_array().expect("npcs.json array");
    let placeholder = |id: i64| -> &Value {
        placeholders
            .iter()
            .find(|row| row.get("selfId").and_then(Value::as_i64) == Some(id))
            .unwrap_or_else(|| panic!("npcs.json placeholder for {id}"))
    };
    let world = load_world();

    // Issue 328 examples: npcs.json placeholder values vs overlay-loaded values.
    for (id, old_hp, old_patk, old_exp, old_sp, new_hp, new_patk, new_exp, new_sp, raid_boss) in [
        (12001_i64, 60000.0, 210.0483158, 10.0, 1500_i64, 229898.0, 329.0, 1362.209375, 140740_i64, true),
        (12052, 90000.0, 158.478296408802, 10.0, 1800, 162561.0, 535.0, 816.5628, 153786, true),
        (12169, 120000.0, 610.0, 10.0, 1800, 325124.0, 553.0, 816.5628, 153786, true),
    ] {
        let ph = placeholder(id);
        assert_eq!(ph.pointer("/vitals/maxHp").and_then(Value::as_f64), Some(old_hp), "placeholder {id} maxHp");
        assert_eq!(ph.pointer("/stats/pAtk").and_then(Value::as_f64), Some(old_patk), "placeholder {id} pAtk");
        assert_eq!(ph.pointer("/rewards/exp").and_then(Value::as_f64), Some(old_exp), "placeholder {id} exp coefficient");
        assert_eq!(ph.pointer("/rewards/sp").and_then(Value::as_i64), Some(old_sp), "placeholder {id} sp");
        let tmpl = world.npc_templates.get(&(id as u32)).expect("overlay template");
        assert_eq!(tmpl.max_hp, new_hp, "overlay {id} maxHp");
        assert_eq!(tmpl.p_atk, new_patk, "overlay {id} pAtk");
        assert_eq!(tmpl.exp, new_exp, "overlay {id} exp coefficient");
        assert_eq!(tmpl.sp, new_sp, "overlay {id} sp");
        assert_eq!(tmpl.raid_boss, raid_boss, "overlay {id} raidBoss flag");
    }

    // Every overlay row replaces its npcs.json placeholder and keeps the
    // overlay clan metadata, EXP/SP coefficients and unscaled base max HP.
    for row in npc_rows {
        let id = row.get("selfId").and_then(Value::as_i64).expect("selfId") as u32;
        let template = row.get("template").expect("template");
        let overlay_hp = row.pointer("/vitals/maxHp").and_then(Value::as_f64).expect("maxHp");
        let placeholder_hp = placeholder(i64::from(id))
            .pointer("/vitals/maxHp")
            .and_then(Value::as_f64)
            .expect("placeholder maxHp");
        assert_ne!(placeholder_hp, overlay_hp, "overlay {id} must displace the placeholder max HP");
        let tmpl = world.npc_templates.get(&id).unwrap_or_else(|| panic!("loaded overlay template {id}"));
        assert_eq!(tmpl.max_hp, overlay_hp, "loaded {id} maxHp");
        assert_eq!(tmpl.max_mp, row.pointer("/vitals/maxMp").and_then(Value::as_f64).unwrap());
        assert_eq!(tmpl.p_atk, row.pointer("/stats/pAtk").and_then(Value::as_f64).unwrap());
        assert_eq!(tmpl.p_def, row.pointer("/stats/pDef").and_then(Value::as_f64).unwrap());
        assert_eq!(tmpl.m_atk, row.pointer("/stats/mAtk").and_then(Value::as_f64).unwrap());
        assert_eq!(tmpl.m_def, row.pointer("/stats/mDef").and_then(Value::as_f64).unwrap());
        assert_eq!(tmpl.exp, row.pointer("/rewards/exp").and_then(Value::as_f64).unwrap());
        assert_eq!(tmpl.sp, row.pointer("/rewards/sp").and_then(Value::as_i64).unwrap());
        assert_eq!(tmpl.hostile, template.get("hostile").and_then(Value::as_bool).unwrap_or(false));
        assert_eq!(tmpl.raid_boss, template.get("raidBoss").and_then(Value::as_bool).unwrap_or(false));
        assert_eq!(tmpl.strong_type_max_hp_mul, 1.0);
        assert_eq!(tmpl.effective_max_hp(), overlay_hp, "{id} effective HP must equal overlay base HP");
        let clan = row.get("clan").expect("clan");
        let meta = world.npc_clans.get(&id).unwrap_or_else(|| panic!("clan meta {id}"));
        assert_eq!(meta.clan_name, clan.get("clanName").and_then(Value::as_str).unwrap());
        assert_eq!(meta.help_radius, clan.get("helpRadius").and_then(Value::as_f64).unwrap());
        // The grandBoss/raidCurse flags and traits.race values are present in the
        // overlay data but are not fields of NpcTemplate in this slice.
        let grand_boss = template.get("grandBoss").and_then(Value::as_bool).unwrap_or(false);
        assert_eq!(
            grand_boss,
            template.get("raidBoss").and_then(Value::as_bool).unwrap_or(false),
            "{id} grandBoss and raidBoss flags must agree across the overlay"
        );
        if grand_boss {
            assert_eq!(template.get("raidCurse").and_then(Value::as_bool), Some(false), "{id} raidCurse");
            assert!(template.get("ai").and_then(Value::as_str).is_some(), "{id} ai presence");
        }
    }

    // No overlay skill row and no native Strong Type binding source carries a
    // maxHpMul skill for the 12 overlay ids, so max HP/EXP/SP must not be scaled
    // a second time.
    let strong_type_ids = [4303_i64, 4304, 4305, 4306, 4307, 4310, 4311];
    for row in array(&overlay, "skillRows") {
        let skill_id = row.get("skillId").and_then(Value::as_i64).unwrap_or(0);
        assert!(!strong_type_ids.contains(&skill_id), "overlay skillRows must not bind Strong Type {skill_id}");
    }
    let overlay_ids: HashSet<i64> = npc_rows.iter().filter_map(|r| r.get("selfId").and_then(Value::as_i64)).collect();
    let check_bindings = |rows: &[Value], source: &str| {
        for row in rows {
            let Some(npc_id) = row.get("npcId").and_then(Value::as_i64) else { continue; };
            if !overlay_ids.contains(&npc_id) { continue; }
            let skill_id = row.get("skillId").and_then(Value::as_i64).unwrap_or(0);
            assert!(!strong_type_ids.contains(&skill_id), "{source}: Strong Type {skill_id} bound to overlay NPC {npc_id}");
        }
    };
    let skills_dir = data_dir().join("Npcs").join("Skills");
    for entry in fs::read_dir(&skills_dir).expect("read Npcs/Skills") {
        let path = entry.expect("Skills entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
        let doc: Value = serde_json::from_str(&fs::read_to_string(&path).expect("read skill source")).expect("parse skill source");
        let rows = doc.as_array().map(Vec::as_slice).or_else(|| doc.get("rows").and_then(Value::as_array).map(Vec::as_slice)).unwrap_or(&[]);
        check_bindings(rows, path.file_name().and_then(|n| n.to_str()).unwrap_or("Skills"));
    }
    let quest_npcs = read_json("Pets/c4-quest-npcs.json");
    check_bindings(quest_npcs.get("skills").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]), "c4-quest-npcs.json");
}

#[test]
fn full_c4_7849_item_catalog_loads_cleanly_with_explicit_stackable() {
    let world = load_world();
    assert_eq!(
        world.item_wire.len(),
        7849,
        "full C4 catalog must load all 7,849 items (7,846 data/Items + 3 grand-boss overlay)"
    );
    for id in 1_u32..=7849 {
        let tmpl = world
            .static_world
            .get_item(id)
            .unwrap_or_else(|| panic!("missing C4 item template {id}"));
        let wire = world
            .item_wire
            .get(&id)
            .unwrap_or_else(|| panic!("missing C4 item wire meta {id}"));
        assert!(tmpl.price.is_finite() && tmpl.price >= 0.0, "bad price on item {id}");
        assert!(tmpl.mass.is_finite() && tmpl.mass >= 0.0, "bad mass on item {id}");
        assert!(!wire.name.is_empty(), "empty name on item {id}");
    }
    // Positive controls: stackable items remain stackable (both strict and permissive).
    for id in [57_u32, 5567, 6734] {
        let tmpl = world.static_world.get_item(id).unwrap();
        let wire = world.item_wire.get(&id).unwrap();
        assert!(tmpl.is_stackable(), "item {id} must be stackable");
        assert!(tmpl.is_stackable_strict(), "item {id} must be strictly stackable");
        assert!(wire.stackable, "item {id} wire meta must be stackable");
    }
    // Negative controls: backfilled equipment and newly imported weapons/armors are non-stackable.
    for (id, expected_slot) in [
        (18_u32, 8),    // Leather Shield (backfilled in armors.json)
        (6364, 7),      // Forgotten Blade (backfilled in c4_s_grade.json)
        (6841, 16),     // The Lord's Crown (backfilled in c4_castle_services.json)
        (4903, 14),     // Dasparion's Staff (imported in c4_missing_weapons.json)
        (6408, 15),     // Formal Wear (imported in c4_missing_armors.json)
        (7849, 16),     // pccafe daisy hairpin (imported four-build-only in c4_missing_armors.json)
    ] {
        let tmpl = world.static_world.get_item(id).unwrap();
        let wire = world.item_wire.get(&id).unwrap();
        assert!(!tmpl.is_stackable(), "equipment item {id} must not be stackable");
        assert!(!tmpl.is_stackable_strict(), "equipment item {id} must not be strictly stackable");
        assert!(!wire.stackable, "equipment item {id} wire meta must not be stackable");
        assert_eq!(wire.slot, expected_slot, "equipment item {id} paperdoll slot");
    }
}

#[test]
fn c4_skills_exclude_non_c4_leaks_and_match_canonical_params() {
    use l2_skills_core::skill_rules::resolve_rule;
    use l2_skills_core::skill_rules_data::RULES;

    let world = load_world();

    // Negative controls: dead passive 167 and post-C4 Hero skills 395/396/1374/1375/1376
    // must be absent from loaded skill templates and rule metadata.
    for absent_id in [167_u32, 395, 396, 1374, 1375, 1376] {
        assert!(
            !world.skill_defs.contains_key(&absent_id),
            "non-C4/dead skill {absent_id} must not be loaded"
        );
        assert!(
            RULES.binary_search_by_key(&(absent_id as i32), |r| r.skill_id).is_err(),
            "non-C4/dead skill {absent_id} must not remain in SKILL_RULES"
        );
        // Positive control on items: removing skill IDs must never drop item IDs.
        assert!(
            world.item_wire.contains_key(&absent_id),
            "item {absent_id} must remain intact in loaded item catalog"
        );
    }

    let castle_services = read_json("World/c4_castle_services.json");
    let castle_raw = castle_services.to_string();
    for item_id in ["167", "1374", "1375"] {
        assert!(
            castle_raw.contains(item_id),
            "c4_castle_services.json must retain item/row id {item_id}"
        );
    }

    // Positive controls for corrected C4 skill parameters (cast_range, mp_consume, hit_time).
    let def_of = |id: u32| world.skill_defs.get(&id).unwrap_or_else(|| panic!("missing skill {id}"));
    let mp_of = |id: u32, lv: i32| {
        def_of(id)
            .level_defs
            .iter()
            .find(|l| l.level == lv)
            .unwrap_or_else(|| panic!("missing skill {id} lv {lv}"))
            .mp
    };
    let sem_of = |id: u32, lv: i32| {
        let def = def_of(id);
        let power = def.level_defs.iter().find(|l| l.level == lv).unwrap().power;
        resolve_rule(
            id as i32,
            lv,
            &def.name,
            power,
            f64::from(def.buff.max(0)),
            def.spell,
            f64::from(def.distance),
        )
    };

    assert_eq!((def_of(3).distance, def_of(3).hit_time), (40, 1080));
    assert_eq!(mp_of(4025, 8), 138.0);
    assert_eq!(mp_of(4178, 6), 89.0);
    assert_eq!(mp_of(4236, 1), 0.0);
    assert_eq!((mp_of(4237, 1), def_of(4237).hit_time), (0.0, 4000));
    for lv in 1..=12 {
        let expected_range = match lv {
            1 => 600.0,
            2..=3 => 750.0,
            _ => 900.0,
        };
        assert_eq!(sem_of(4261, lv).cast_range, Some(expected_range), "4261 lv {lv} cast_range");
        assert_eq!(sem_of(4261, lv).effect_range, Some(1100.0), "4261 lv {lv} effect_range");
    }
    let mp_4315 = [17.0, 29.0, 39.0, 53.0, 67.0, 83.0, 97.0, 103.0, 108.0, 112.0, 115.0, 116.0];
    for (idx, exp) in mp_4315.into_iter().enumerate() {
        assert_eq!(mp_of(4315, (idx + 1) as i32), exp, "4315 lv {}", idx + 1);
    }
    for sid in [4320_u32, 4586] {
        assert_eq!(mp_of(sid, 10), 83.0, "{sid} lv 10");
        assert_eq!(mp_of(sid, 11), 77.0, "{sid} lv 11");
        assert_eq!(mp_of(sid, 12), 78.0, "{sid} lv 12");
    }
    let mp_4353 = [0.0, 200.0, 0.0, 0.0, 0.0, 400.0];
    for (idx, exp) in mp_4353.into_iter().enumerate() {
        assert_eq!(mp_of(4353, (idx + 1) as i32), exp, "4353 lv {}", idx + 1);
    }
    assert_eq!((def_of(4567).distance, def_of(4567).hit_time), (1000, 2500));
    assert_eq!(sem_of(4567, 1).cast_range, Some(1000.0));
    assert_eq!(sem_of(4567, 1).effect_range, Some(1500.0));
    assert_eq!((def_of(4604).distance, def_of(4604).hit_time), (1000, 2000));
    assert_eq!(sem_of(4604, 1).cast_range, Some(1000.0));
    assert_eq!(sem_of(4604, 1).effect_range, Some(1500.0));
    assert_eq!((mp_of(4607, 1), def_of(4607).hit_time), (0.0, 1500));
    let mp_4623 = [18.0, 29.0, 40.0, 53.0, 68.0, 83.0, 98.0, 104.0, 109.0, 113.0, 115.0, 117.0];
    for (idx, exp) in mp_4623.into_iter().enumerate() {
        assert_eq!(mp_of(4623, (idx + 1) as i32), exp, "4623 lv {}", idx + 1);
    }
    for sid in 4657_u32..=4662 {
        assert_eq!(mp_of(sid, 3), 53.0, "{sid} lv 3");
    }
    assert_eq!(mp_of(7006, 13), 239.0);
}

#[test]
fn c4_npc_con_scaled_max_hp_for_guards_summons_and_half_hp_mobs() {
    // Runtime maxHp stores CON-scaled C4 values (CON 43 => +58%) because
    // NpcTemplate::effective_max_hp only applies strong_type_max_hp_mul.
    let world = load_world();
    let expected: &[(u32, &str, f64)] = &[
        (7039, "Gilbert", 4551.0),
        (12006, "Cat The Cat A", 978.0),
        (12411, "Cat The Cat J", 4887.0),
        (12438, "Unicorn Boxer J", 4887.0),
        (12184, "Dark Panther A", 1826.0),
        (12192, "Reanimated Man A", 2915.0),
        (12194, "Corrupted Man A", 2490.0),
        (7732, "Ol Mahum Pilgrim", 1279.0),
        // Positive controls: unchanged CON-scaled guard and monster templates.
        (8292, "Andrei", 4551.0),
        (122, "Aracne", 2245.18),
    ];
    for &(id, name, expected_hp) in expected {
        let tmpl = world
            .npc_templates
            .get(&id)
            .unwrap_or_else(|| panic!("missing NPC template {id}"));
        assert_eq!(tmpl.name, name, "npc {id} name");
        assert_eq!(tmpl.base_con, 43, "npc {id} base_con");
        assert_eq!(tmpl.strong_type_max_hp_mul, 1.0, "npc {id} strong_type_max_hp_mul");
        assert_eq!(tmpl.max_hp, expected_hp, "npc {id} max_hp");
        assert_eq!(
            tmpl.effective_max_hp(),
            expected_hp.round(),
            "npc {id} effective_max_hp"
        );
    }
    // Both town guard Gilbert (7039) and Goddard guard Andrei (8292) share level 80 C4 guard HP.
    assert_eq!(
        world.npc_templates[&7039].effective_max_hp(),
        world.npc_templates[&8292].effective_max_hp()
    );
    // 922 carries C4 Strong Type 0.5x (skill 4311) with pre-0.5x stored maxHp so effective HP is 385.
    let liz = world.npc_templates.get(&922).expect("missing NPC template 922");
    assert_eq!(liz.name, "Maille Lizardman Warrior");
    assert_eq!(liz.base_con, 43);
    assert_eq!(liz.strong_type_max_hp_mul, 0.5);
    assert_eq!(liz.max_hp, 770.0);
    assert_eq!(liz.effective_max_hp(), 385.0);
}

#[test]
fn c4_world_doors_and_environmental_zones_load_with_vanilla_stats_and_guards() {
    use std::collections::HashSet;

    let world = load_world();
    let env = &world.env_zones;
    assert_eq!(env.poison.len(), 156, "poison zone count");
    assert_eq!(env.damage.len(), 50, "damage zone count");
    assert_eq!(env.swamp.len(), 22, "swamp zone count");
    assert_eq!(env.mother_tree.len(), 16, "mother tree zone count");

    let check_poly = |label: &str, name: &str, s: &l2_world_data::zones::PolygonZone| {
        assert!(!name.is_empty(), "{label}: empty zone name");
        assert!(s.outline.len() >= 3, "{label} ({name}): < 3 outline points");
        assert!(
            s.min_x.is_finite()
                && s.max_x.is_finite()
                && s.min_y.is_finite()
                && s.max_y.is_finite()
                && s.min_z.is_finite()
                && s.max_z.is_finite(),
            "{label} ({name}): non-finite bounds"
        );
        assert!(s.min_z <= s.max_z, "{label} ({name}): inverted z bounds");
        assert!(
            s.min_x <= s.max_x && s.min_y <= s.max_y,
            "{label} ({name}): inverted xy bounds"
        );
    };
    let centroid = |s: &l2_world_data::zones::PolygonZone| {
        let n = s.outline.len() as f64;
        let x = s.outline.iter().map(|p| f64::from(p.x)).sum::<f64>() / n;
        let y = s.outline.iter().map(|p| f64::from(p.y)).sum::<f64>() / n;
        (x, y, (s.min_z + s.max_z) * 0.5)
    };

    let mut seen_ids = HashSet::new();
    let mut seen_names = HashSet::new();
    for z in &env.poison {
        assert!(seen_ids.insert(z.id), "duplicate poison id {}", z.id);
        assert!(seen_names.insert(z.name.as_str()), "duplicate poison name {}", z.name);
        check_poly("poison", &z.name, &z.shape);
    }
    seen_ids.clear();
    seen_names.clear();
    for z in &env.damage {
        assert!(seen_ids.insert(z.id), "duplicate damage id {}", z.id);
        assert!(seen_names.insert(z.name.as_str()), "duplicate damage name {}", z.name);
        check_poly("damage", &z.name, &z.shape);
    }
    seen_ids.clear();
    seen_names.clear();
    for z in &env.swamp {
        assert!(seen_ids.insert(z.id), "duplicate swamp id {}", z.id);
        assert!(seen_names.insert(z.name.as_str()), "duplicate swamp name {}", z.name);
        check_poly("swamp", &z.name, &z.shape);
    }
    seen_ids.clear();
    seen_names.clear();
    for z in &env.mother_tree {
        assert!(seen_ids.insert(z.id), "duplicate mother_tree id {}", z.id);
        assert!(
            seen_names.insert(z.name.as_str()),
            "duplicate mother_tree name {}",
            z.name
        );
        check_poly("mother_tree", &z.name, &z.shape);
    }

    // Positive controls for newly added active zones.
    let lava = env.poison.iter().find(|z| z.name == "balakas_lava_1").expect("balakas_lava_1");
    assert!(lava.default_enabled && lava.skill_id == 4150 && lava.skill_level == 7);
    let (lx, ly, lz) = centroid(&lava.shape);
    assert!(env.active_poison_zones_at(lx, ly, lz).any(|z| z.name == "balakas_lava_1"));

    let swamp_pc = env.poison.iter().find(|z| z.name == "godad_swamp_pc1").expect("godad_swamp_pc1");
    assert!(swamp_pc.default_enabled && swamp_pc.skill_id == 4148 && swamp_pc.skill_level == 7);
    assert_eq!(swamp_pc.extra_skills.len(), 1, "godad_swamp_pc1 serial pd_down extra skill");
    assert_eq!(swamp_pc.extra_skills[0].skill_id, 4146);
    assert_eq!(swamp_pc.extra_skills[0].skill_level, 3);
    assert_eq!(swamp_pc.extra_skills[0].p_def_mul, Some(0.77));
    assert_eq!(swamp_pc.extra_skills[0].abnormal.as_deref(), Some("pd_down"));
    let serial_swamp_count = env
        .poison
        .iter()
        .filter(|z| z.name.starts_with("godad_swamp_pc"))
        .inspect(|z| {
            assert_eq!(z.extra_skills.len(), 1, "{} missing extraSkills", z.name);
            assert_eq!(z.extra_skills[0].skill_id, 4146);
        })
        .count();
    assert_eq!(serial_swamp_count, 26, "all 26 godad_swamp_pc* zones carry 4146:3");

    let spa11 = env.poison.iter().find(|z| z.name == "spa_11").expect("spa_11");
    assert!(spa11.default_enabled && spa11.skill_id == 4559 && spa11.chance_pct == 100);

    let spore_swamp = env
        .swamp
        .iter()
        .find(|z| z.name == "spore_boss_swamp_zone")
        .expect("spore_boss_swamp_zone");
    assert!(spore_swamp.default_enabled && spore_swamp.move_bonus == 0.5);
    let (bsx, bsy, bsz) = centroid(&spore_swamp.shape);
    assert_eq!(env.swamp_move_mul_at(bsx, bsy, bsz), 0.5);

    let ssq_mt = env
        .mother_tree
        .iter()
        .find(|z| z.name == "ssq_main_event_17_20_01")
        .expect("ssq_main_event_17_20_01");
    let (mx, my, mz) = centroid(&ssq_mt.shape);
    assert_eq!(ssq_mt.affected_race, None);
    assert_eq!(ssq_mt.hp_regen_bonus, 0.0);
    assert_eq!(ssq_mt.mp_regen_bonus, 2.0);
    assert!(env.mother_tree_at(mx, my, mz, 0).is_some());
    assert!(env.mother_tree_at(mx, my, mz, 1).is_some());

    // Negative controls: inactive castle traps, NPC-only poison zones, and damage-backed fire zones stay off.
    let aden_dmg = env.damage.iter().find(|z| z.name == "aden_damage_1").expect("aden_damage_1");
    assert!(!aden_dmg.default_enabled && aden_dmg.dmg_hp_per_sec == 200.0);
    let (dx, dy, dz) = centroid(&aden_dmg.shape);
    assert!(env.active_damage_zones_at(dx, dy, dz).all(|z| z.name != "aden_damage_1"));

    let aden_slow = env.swamp.iter().find(|z| z.name == "aden_slow_1").expect("aden_slow_1");
    assert!(!aden_slow.default_enabled && aden_slow.move_bonus == 0.2);
    let (sx, sy, sz) = centroid(&aden_slow.shape);
    assert_eq!(env.swamp_move_mul_at(sx, sy, sz), 1.0);

    for name in [
        "godad_swamp_monster1",
        "fire_pot_god_hp_regen1",
        "fireswamp_1",
        "godad_fire_zone3",
        "conquerors_weakness",
    ] {
        let z = env.poison.iter().find(|z| z.name == name).unwrap_or_else(|| panic!("missing {name}"));
        assert!(!z.default_enabled, "poison zone {name} must remain disabled for PC ticks");
    }

    // World doors: 34 existing + 38 newly added = 72; timed Garden of Eva stays exactly 24.
    assert_eq!(world.world_doors.len(), 72, "total loaded world doors");
    assert_eq!(world.garden_of_eva_doors.len(), 24, "timed GoE door count");

    let extra_json = read_json("World/world_doors.json");
    let extra_doors = array(&extra_json, "doors");
    assert_eq!(extra_doors.len(), 38, "World/world_doors.json count");
    let goe_ids: HashSet<u32> = world.garden_of_eva_doors.iter().map(|d| d.id).collect();
    let loaded_world_ids: HashSet<u32> = world.world_doors.iter().map(|d| d.id).collect();
    for raw in extra_doors {
        let id = raw.get("id").and_then(Value::as_u64).expect("door id") as u32;
        let max_hp = raw.get("maxHp").and_then(Value::as_i64).expect("maxHp");
        let p_def = raw.get("pDef").and_then(Value::as_i64).expect("pDef");
        let m_def = raw.get("mDef").and_then(Value::as_i64).expect("mDef");
        let b = raw.get("bounds").and_then(Value::as_object).expect("bounds");
        assert!(loaded_world_ids.contains(&id), "door {id} not loaded via load_world_doors");
        assert!(!goe_ids.contains(&id), "door {id} must not collide with timed GoE doors");
        assert!(matches!(max_hp, 126_600 | 150_000), "door {id} unexpected HP {max_hp}");
        assert!(p_def > 0 && m_def > 0, "door {id} missing positive defenses");
        assert!(b["minX"].as_i64().unwrap() <= b["maxX"].as_i64().unwrap());
        assert!(b["minY"].as_i64().unwrap() <= b["maxY"].as_i64().unwrap());
        assert!(b["minZ"].as_i64().unwrap() <= b["maxZ"].as_i64().unwrap());
    }
    for eva_secret in 22_250_025_u32..=22_250_028 {
        assert!(loaded_world_ids.contains(&eva_secret), "Eva secret door {eva_secret} missing");
        assert!(!goe_ids.contains(&eva_secret), "Eva secret door {eva_secret} must not be timed");
    }
}

#[test]
fn c4_special_zones_and_town_peace_subpolygons_load_with_guards() {
    use std::collections::HashSet;

    let world = load_world();
    assert_eq!(world.zones.towns.len(), 16, "town count stays 16");
    assert_eq!(world.zones.peace_zones.len(), 107, "61 base + 46 town peace sub-polygons");
    // Floran Village stays non-peace despite being a town zone.
    assert!(world.zones.is_in_town_zone(16579.0, 170398.0, Some(-3600)));
    assert!(!world.zones.is_in_peace_zone(16579.0, 170398.0, Some(-3600)));
    // Heine north expansion covered by heiness_peace1 (beyond legacy Lisvus outline).
    assert!(world.zones.is_in_peace_zone(111_000.0, 227_500.0, Some(-3600)));
    // Giran Arena remains non-peace inside combat bounds.
    assert!(!world.zones.is_in_peace_zone(73_000.0, 142_760.0, Some(-3700)));

    let sp = &world.special_zones;
    assert_eq!(sp.no_restart.len(), 47, "no_restart zone count");
    assert_eq!(sp.ssq.len(), 41, "ssq_zone count");
    assert_eq!(sp.instant_skill.len(), 10, "instant_skill zone count");

    let mut seen_names = HashSet::new();
    for z in &sp.no_restart {
        assert!(!z.name.is_empty() && seen_names.insert(z.name.as_str()));
        assert!(z.shape.outline.len() >= 3 && z.shape.min_z <= z.shape.max_z);
    }
    seen_names.clear();
    for z in &sp.ssq {
        assert!(!z.name.is_empty() && seen_names.insert(z.name.as_str()));
        assert!(z.shape.outline.len() >= 3 && z.shape.min_z <= z.shape.max_z);
        assert!(!z.item_drop, "ssq_zone {} should disable item drop", z.name);
        assert!(matches!(z.exp_penalty_pct, 25 | 100));
    }
    seen_names.clear();
    for z in &sp.instant_skill {
        assert!(!z.name.is_empty() && seen_names.insert(z.name.as_str()));
        assert!(z.shape.outline.len() >= 3 && z.shape.min_z <= z.shape.max_z);
        assert!(matches!(z.skill_id, 4556..=4558));
        assert_eq!(z.dispel_skill_ids.len(), 2);
        assert!(z.default_enabled);
    }

    // Positive & negative controls for lair vs active no_restart zones.
    let zaken = sp.no_restart.iter().find(|z| z.name == "zaken_no_restart").expect("zaken_no_restart");
    assert_eq!(zaken.restart_time_sec, 1800);
    assert_eq!(zaken.restart_allowed_time_sec, 1800);
    assert!(!zaken.default_enabled);
    assert!(sp.no_restart_lair_at(54_000.0, 217_000.0, -3000.0).is_some());
    assert!(sp.active_no_restart_at(54_000.0, 217_000.0, -3000.0).is_none());

    let rift = sp
        .no_restart
        .iter()
        .find(|z| z.name == "space_of_dimension_no_restart1")
        .expect("space_of_dimension_no_restart1");
    assert!(rift.default_enabled);
    let rx = rift.shape.outline.iter().map(|p| f64::from(p.x)).sum::<f64>() / rift.shape.outline.len() as f64;
    let ry = rift.shape.outline.iter().map(|p| f64::from(p.y)).sum::<f64>() / rift.shape.outline.len() as f64;
    let rz = (rift.shape.min_z + rift.shape.max_z) * 0.5;
    assert_eq!(sp.active_no_restart_at(rx, ry, rz).map(|z| z.name.as_str()), Some("space_of_dimension_no_restart1"));

    // Positive control for spa_12 (100% dispel chance for 4552/4554).
    let spa12 = sp.instant_skill.iter().find(|z| z.name == "spa_12").expect("spa_12");
    assert_eq!(spa12.skill_id, 4557);
    assert_eq!(spa12.skill_prob, 100);
    assert_eq!(spa12.dispel_skill_ids, vec![4552, 4554]);
    let sx = spa12.shape.outline.iter().map(|p| f64::from(p.x)).sum::<f64>() / spa12.shape.outline.len() as f64;
    let sy = spa12.shape.outline.iter().map(|p| f64::from(p.y)).sum::<f64>() / spa12.shape.outline.len() as f64;
    let sz = (spa12.shape.min_z + spa12.shape.max_z) * 0.5;
    assert!(sp.active_instant_skill_zones_at(sx, sy, sz).any(|z| z.name == "spa_12"));

    // Positive control for ssq_main_pvp_1720_01 (25% EXP penalty) vs space_of_dimension_ssq1 (100%).
    let ssq_pvp = sp.ssq.iter().find(|z| z.name == "ssq_main_pvp_1720_01").expect("ssq_main_pvp_1720_01");
    assert_eq!(ssq_pvp.exp_penalty_pct, 25);
    let ssq_dim = sp.ssq.iter().find(|z| z.name == "space_of_dimension_ssq1").expect("space_of_dimension_ssq1");
    assert_eq!(ssq_dim.exp_penalty_pct, 100);
}

#[test]
fn c4_itemdata_bulk_sync_regressions() {
    use l2_items_core::equipment_skills;
    use l2_items_core::item_skills;

    let world = load_world();

    // 1. Stackable flags: quest/trade loot stackable, compressed shot packages and starter village scrolls non-stackable.
    for id in [3444_u32, 3445, 4438, 4439, 4666, 4673] {
        let item = world
            .static_world
            .get_item(id)
            .unwrap_or_else(|| panic!("missing item {id}"));
        assert!(item.is_stackable(), "item {id} must be stackable");
    }
    for id in [990_u32, 1000, 5134, 5140, 5146, 5250, 5256, 5262, 7554, 7555, 7556, 7557, 7558] {
        let item = world
            .static_world
            .get_item(id)
            .unwrap_or_else(|| panic!("missing item {id}"));
        assert!(!item.is_stackable(), "item {id} must not be stackable");
    }
    assert_eq!(world.static_world.get_item(990).unwrap().price, 37.0);
    assert_eq!(world.static_world.get_item(990).unwrap().mass, 60.0);

    // 2. Fist/pet/event weapons and fishing rods consume 0 soulshots/spiritshots; 6717 consumes 2.
    for id in [244_u32, 248, 252, 749, 2505, 4027, 4202, 5176, 5191, 6529, 7560] {
        let item = world
            .static_world
            .get_item(id)
            .unwrap_or_else(|| panic!("missing weapon {id}"));
        assert_eq!((item.soulshots, item.spiritshots), (0, 0), "weapon {id} shots");
    }
    let w6717 = world.static_world.get_item(6717).expect("weapon 6717");
    assert_eq!((w6717.soulshots, w6717.spiritshots), (2, 2));
    // Positive control: standard Short Sword (1) still consumes 1/1 shots.
    let w1 = world.static_world.get_item(1).expect("weapon 1");
    assert_eq!((w1.soulshots, w1.spiritshots), (1, 1));

    // 3. Crystal grades on arrows, crystals, shots, and fishing shots.
    for (id, grade) in [
        (1341_u32, l2_world_data::ITEM_RANK_D),
        (1345, l2_world_data::ITEM_RANK_S),
        (1458, l2_world_data::ITEM_RANK_D),
        (1462, l2_world_data::ITEM_RANK_S),
        (1463, l2_world_data::ITEM_RANK_D),
        (1467, l2_world_data::ITEM_RANK_S),
        (1468, l2_world_data::ITEM_RANK_S),
        (2510, l2_world_data::ITEM_RANK_D),
        (3952, l2_world_data::ITEM_RANK_S),
        (6536, l2_world_data::ITEM_RANK_D),
        (6540, l2_world_data::ITEM_RANK_S),
    ] {
        let item = world
            .static_world
            .get_item(id)
            .unwrap_or_else(|| panic!("missing item {id}"));
        assert_eq!(item.rank_code, grade, "item {id} crystal grade");
    }

    // 4. Armor/shield defense and weapon damage/accuracy/speed/mp stats.
    assert_eq!(world.static_world.get_item(1308).unwrap().p_def, 51.0);
    assert_eq!(world.static_world.get_item(1308).unwrap().rank_code, l2_world_data::ITEM_RANK_NONE);
    assert_eq!(world.static_world.get_item(1328).unwrap().p_def, 71.0);
    assert_eq!(world.static_world.get_item(4234).unwrap().m_def, 50.0);
    assert_eq!(world.static_world.get_item(5299).unwrap().p_def, 45.0);
    assert_eq!(world.static_world.get_item(5321).unwrap().p_def, 48.0);
    assert_eq!(world.static_world.get_item(5799).unwrap().p_def, 142.0);
    assert_eq!(world.static_world.get_item(7014).unwrap().p_def, 230.0);
    assert_eq!(world.static_world.get_item(4237).unwrap().p_atk, 24.0);
    assert_eq!(world.static_world.get_item(5129).unwrap().p_atk, 200.0);
    assert_eq!(world.static_world.get_item(5133).unwrap().atk_spd, 325.0);
    assert_eq!(world.static_world.get_item(5794).unwrap().p_atk, 156.0);
    assert_eq!(world.static_world.get_item(6529).unwrap().accur, -3.75);
    assert_eq!(world.static_world.get_item(5133).unwrap().accur, 4.75);
    assert_eq!(world.static_world.get_item(7823).unwrap().bow_mp, 4.0);
    assert_eq!(world.static_world.get_item(7827).unwrap().crit, 80.0);

    // 5. Passive SA skill IDs (equipment_skills_data.rs + weapon_sa.json) preserve runtime stats.
    for (wid, expected_sk) in [
        (4689_i32, 3036_i32),
        (4755, 3036),
        (4787, 3019),
        (5817, 3599),
        (6307, 3007),
        (6310, 3076),
        (6356, 3033),
        (6357, 3033),
        (6601, 3601),
        (6605, 3564),
    ] {
        let eq = equipment_skills::resolve_item(wid)
            .unwrap_or_else(|| panic!("equipment skill {wid}"));
        assert_eq!(eq.skill_id, expected_sk, "equipment skill {wid}");
    }
    let haste_3036 =
        equipment_skills::stats_for(3036, 2, equipment_skills::EvalContext::default())
            .expect("3036 lv 2 stats");
    assert!(
        haste_3036.stats.iter().any(|&(k, v)| k == "pAtkSpdMul" && (v - 1.07).abs() < 1e-6),
        "3036 lv 2 must retain pAtkSpdMul=1.07"
    );
    for (lv, expected_matk) in [
        (1, 20.36_f64),
        (2, 22.51),
        (3, 24.59),
        (4, 26.53),
        (5, 28.27),
        (6, 29.7),
    ] {
        let emp = equipment_skills::stats_for(3076, lv, equipment_skills::EvalContext::default())
            .expect("3076 stats");
        assert!(
            emp.stats.iter().any(|&(k, v)| k == "mAtkAdd" && (v - expected_matk).abs() < 1e-6),
            "3076 lv {lv} mAtkAdd must be {expected_matk}"
        );
    }
    let wsa = read_json("Items/weapon_sa.json");
    assert_eq!(wsa["weapons"]["4689"]["passive"]["skillId"].as_i64(), Some(3036));
    assert_eq!(wsa["weapons"]["5627"]["passive"]["level"].as_i64(), Some(2));
    assert_eq!(wsa["weapons"]["6307"]["passive"]["level"].as_i64(), Some(3));
    assert_eq!(wsa["weapons"]["6310"]["passive"]["level"].as_i64(), Some(3));
    assert_eq!(wsa["weapons"]["6348"]["passive"]["level"].as_i64(), Some(4));
    assert_eq!(wsa["weapons"]["6356"]["passive"]["level"].as_i64(), Some(1));
    assert_eq!(wsa["weapons"]["6601"]["passive"]["level"].as_i64(), Some(9));
    assert_eq!(wsa["weapons"]["6605"]["passive"]["level"].as_i64(), Some(1));
    assert_eq!(wsa["weapons"]["7704"]["passive"]["level"].as_i64(), Some(3));
    assert_eq!(wsa["weapons"]["4759"]["oncrit"]["skillId"].as_i64(), Some(3020));
    assert_eq!(wsa["weapons"]["4760"]["oncrit"]["skillId"].as_i64(), Some(3041));
    assert_eq!(wsa["weapons"]["4789"]["oncrit"]["skillId"].as_i64(), Some(3039));
    assert_eq!(wsa["weapons"]["4790"]["oncrit"]["skillId"].as_i64(), Some(3040));
    assert_eq!(wsa["weapons"]["4835"]["oncrit"]["skillId"].as_i64(), Some(3016));
    assert_eq!(wsa["weapons"]["4865"]["oncast"]["chance"].as_i64(), Some(50));
    assert_eq!(wsa["weapons"]["4866"]["oncast"]["skillId"].as_i64(), Some(1201));
    assert_eq!(wsa["weapons"]["5616"]["oncrit"]["skillId"].as_i64(), Some(3054));
    assert_eq!(wsa["weapons"]["6589"]["oncast"]["chance"].as_i64(), Some(20));
    assert_eq!(wsa["weapons"]["6604"]["oncrit"]["skillId"].as_i64(), Some(3571));
    assert_eq!(wsa["weapons"]["7812"]["oncast"]["skillId"].as_i64(), Some(3074));
    assert_eq!(wsa["procs"]["3074-2"]["buffTime"].as_i64(), Some(120_000));
    assert_eq!(wsa["procs"]["3074-2"]["semantic"]["magicLevel"].as_i64(), Some(67));
    assert_eq!(wsa["procs"]["3016-1"]["semantic"]["baseLandRate"].as_i64(), Some(34));
    assert_eq!(wsa["procs"]["3016-1"]["semantic"]["magicLevel"].as_i64(), Some(46));
    assert_eq!(wsa["procs"]["1201-1"]["semantic"]["baseLandRate"].as_i64(), Some(80));
    assert_eq!(wsa["procs"]["1201-1"]["semantic"]["magicLevel"].as_i64(), Some(23));
    // Every weapon oncrit/oncast binding must resolve to a proc entry in weapon_sa.json.
    let procs = wsa["procs"].as_object().expect("procs object");
    for (wid, entry) in wsa["weapons"].as_object().expect("weapons object") {
        for slot in ["oncrit", "oncast"] {
            if let Some(trig) = entry.get(slot).and_then(Value::as_object) {
                let key = format!(
                    "{}-{}",
                    trig["skillId"].as_i64().unwrap(),
                    trig["level"].as_i64().unwrap()
                );
                assert!(procs.contains_key(&key), "weapon {wid} {slot} proc {key} missing");
            }
        }
    }

    // 6. Consumable/package/seed/soul-crystal item_skills entries stay sorted and omit colliding gourd IDs.
    for pair in item_skills::ITEM_SKILLS.windows(2) {
        assert!(pair[0].self_id < pair[1].self_id, "ITEM_SKILLS unsorted");
    }
    for (item_id, skill_id, level) in [
        (5134_i32, 2078_i32, 1_i32),
        (5135, 2079, 1),
        (5250, 2104, 1),
        (5251, 2105, 1),
        (5906, 2096, 1),
        (5967, 2176, 2),
        (5968, 2176, 3),
        (5969, 2176, 4),
        (6008, 2174, 2),
        (6009, 2174, 3),
        (6409, 2166, 2),
        (6410, 2038, 1),
        (6411, 2190, 1),
        (7630, 2217, 2),
        (7631, 2217, 3),
        (7632, 2217, 4),
        (7633, 2217, 5),
        (7635, 2219, 2),
        (7637, 2218, 2),
        (7725, 2218, 3),
    ] {
        let def = item_skills::resolve(item_id).unwrap_or_else(|| panic!("item_skills {item_id}"));
        assert_eq!((def.skill_id, def.level), (skill_id, level), "item_skills {item_id}");
    }
    for (item_id, skill_id, level) in [
        (4677_i32, 2074_i32, 1_i32),
        (6389, 2003, 1),
        (6390, 2004, 1),
        (6391, 2005, 1),
        (6569, 2027, 1),
        (6571, 2028, 1),
        (6573, 2029, 1),
        (6575, 2030, 1),
        (6577, 2026, 1),
        (6645, 2033, 1),
        (6646, 2008, 1),
        (6647, 2009, 1),
    ] {
        let def = item_skills::resolve(item_id).unwrap_or_else(|| panic!("aligned item_skills {item_id}"));
        assert_eq!((def.skill_id, def.level), (skill_id, level), "aligned item_skills {item_id}");
    }
    for unlinked_item in [65_i32, 725, 726, 727, 728, 1062] {
        assert!(
            item_skills::resolve(unlinked_item).is_none(),
            "colliding/unlinked item {unlinked_item} must stay unlinked"
        );
    }
}

#[test]
fn c4_water_zone_surfaces_and_shaft_bounds_match_c4() {
    use l2_world_data::zones::{point_in_water_zones, WaterZoneShape};
    let world = load_world();
    assert_eq!(world.water_zones.len(), 189);
    let npoly_count = world
        .water_zones
        .iter()
        .filter(|z| z.shape == WaterZoneShape::NPoly)
        .count();
    let cuboid_count = world
        .water_zones
        .iter()
        .filter(|z| z.shape == WaterZoneShape::Cuboid)
        .count();
    assert_eq!((npoly_count, cuboid_count), (161, 28));

    // Open ocean surface (zone 15000): C4 surface is -3780 (was shifted -30u to -3810).
    let z15000 = world.water_zones.iter().find(|z| z.id == 15000).expect("zone 15000");
    assert_eq!((z15000.min_z, z15000.max_z), (-4780, -3780));
    assert!(point_in_water_zones(&world.water_zones, -110_000, 110_000, -4780));
    assert!(!point_in_water_zones(&world.water_zones, -110_000, 110_000, -4781));
    assert!(point_in_water_zones(&world.water_zones, -110_000, 110_000, -3780));
    assert!(!point_in_water_zones(&world.water_zones, -110_000, 110_000, -3779));

    // Catacomb entrance water shaft (zone 15024): submerged pool at -3088, dry rim at -3008.
    let z15024 = world.water_zones.iter().find(|z| z.id == 15024).expect("zone 15024");
    assert_eq!((z15024.min_z, z15024.max_z), (-5408, -3088));
    assert!(point_in_water_zones(&world.water_zones, -55_600, 79_100, -5408));
    assert!(!point_in_water_zones(&world.water_zones, -55_600, 79_100, -5409));
    assert!(point_in_water_zones(&world.water_zones, -55_600, 79_100, -3088));
    assert!(!point_in_water_zones(&world.water_zones, -55_600, 79_100, -3087));
    assert!(!point_in_water_zones(&world.water_zones, -55_600, 79_100, -3008));

    // Catacomb entrance water shaft (zone 15079): submerged pool at -3728, dry rim at -3648.
    let z15079 = world.water_zones.iter().find(|z| z.id == 15079).expect("zone 15079");
    assert_eq!((z15079.min_z, z15079.max_z), (-6048, -3728));
    assert!(point_in_water_zones(&world.water_zones, 39_600, 143_900, -6048));
    assert!(!point_in_water_zones(&world.water_zones, 39_600, 143_900, -6049));
    assert!(point_in_water_zones(&world.water_zones, 39_600, 143_900, -3728));
    assert!(!point_in_water_zones(&world.water_zones, 39_600, 143_900, -3727));
    assert!(!point_in_water_zones(&world.water_zones, 39_600, 143_900, -3648));

    // Deep shaft floor (zone 15040): covers geodata floor -5664 (old -5660 clipped 4u short).
    let z15040 = world.water_zones.iter().find(|z| z.id == 15040).expect("zone 15040");
    assert_eq!((z15040.min_z, z15040.max_z), (-5754, -3434));
    assert!(point_in_water_zones(&world.water_zones, -41_500, 206_300, -5754));
    assert!(!point_in_water_zones(&world.water_zones, -41_500, 206_300, -5755));
    assert!(point_in_water_zones(&world.water_zones, -41_500, 206_300, -5664));
    assert!(point_in_water_zones(&world.water_zones, -41_500, 206_300, -3434));
    assert!(!point_in_water_zones(&world.water_zones, -41_500, 206_300, -3433));
    assert!(!point_in_water_zones(&world.water_zones, -41_500, 206_300, -3400));
}
