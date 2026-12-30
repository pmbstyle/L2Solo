//! Data regression tests for C4 summon and NPC skill catalogs.
//! Covers TON14/L2Solo issues 191 and 192.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn read_json(rel: &str) -> Value {
    let path = data_dir().join(rel);
    let raw = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn descendants<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value
        .as_array()
        .or_else(|| value.get(key).and_then(Value::as_array))
        .unwrap_or_else(|| panic!("expected array for {key}"))
}

fn find_self_id(rows: &[Value], id: i64) -> &Value {
    rows.iter()
        .find(|row| row.get("selfId").and_then(Value::as_i64) == Some(id))
        .unwrap_or_else(|| panic!("missing skill/entity {id}"))
}

#[test]
fn issue_192_kat_and_unicorn_high_level_templates_and_master_recharge() {
    // C4 level 60-76 servitor tiers (skill levels 10-18) for Kat the Cat and Unicorn Boxer.
    type SummonTemplateRow = (i64, &'static str, i64, f64, f64, f64, i64, i64, i64, i64);
    let expected: &[SummonTemplateRow] = &[
        (12411, "Cat The Cat J", 60, 1036.8, 496.8834, 255.6443, 80, 120, 9, 16),
        (12412, "Cat The Cat K", 62, 1097.0, 537.9459, 265.6497, 80, 120, 9, 16),
        (12413, "Cat The Cat L", 64, 1158.0, 580.1649, 275.6649, 80, 120, 9, 16),
        (12414, "Cat The Cat M", 66, 1219.8, 623.2897, 285.6603, 80, 120, 9, 16),
        (12415, "Cat The Cat N", 68, 1282.4, 667.0384, 295.6053, 80, 120, 9, 16),
        (12416, "Cat The Cat O", 70, 1345.8, 711.1003, 305.4682, 80, 120, 9, 16),
        (12417, "Cat The Cat P", 72, 1410.0, 755.1388, 315.2165, 80, 120, 9, 16),
        (12418, "Cat The Cat Q", 74, 1475.0, 798.7949, 324.8171, 80, 120, 9, 16),
        (12419, "Cat The Cat R", 76, 1540.8, 841.6917, 334.2364, 80, 120, 9, 16),
        (12438, "Unicorn Boxer J", 60, 1036.8, 496.8834, 255.6443, 27, 140, 11, 18),
        (12439, "Unicorn Boxer K", 62, 1097.0, 537.9459, 265.6497, 27, 140, 11, 18),
        (12440, "Unicorn Boxer L", 64, 1158.0, 580.1649, 275.6649, 27, 140, 11, 18),
        (12441, "Unicorn Boxer M", 66, 1219.8, 623.2897, 285.6603, 27, 140, 11, 18),
        (12442, "Unicorn Boxer N", 68, 1282.4, 667.0384, 295.6053, 27, 140, 11, 18),
        (12443, "Unicorn Boxer O", 70, 1345.8, 711.1003, 305.4682, 27, 140, 11, 18),
        (12444, "Unicorn Boxer P", 72, 1410.0, 755.1388, 315.2165, 27, 140, 11, 18),
        (12445, "Unicorn Boxer Q", 74, 1475.0, 798.7949, 324.8171, 27, 140, 11, 18),
        (12446, "Unicorn Boxer R", 76, 1540.8, 841.6917, 334.2364, 27, 140, 11, 18),
    ];
    let npcs = read_json("Npcs/npcs.json");
    let rows = descendants(&npcs, "npcs");
    for &(id, name, level, max_mp, p_atk, p_def, walk, run, radius, size) in expected {
        let row = find_self_id(rows, id);
        let tmpl = row.get("template").unwrap();
        assert_eq!(tmpl.get("kind").and_then(Value::as_str), Some("Summon"), "{id} kind");
        assert_eq!(tmpl.get("name").and_then(Value::as_str), Some(name), "{id} name");
        assert_eq!(tmpl.get("level").and_then(Value::as_i64), Some(level), "{id} level");
        let stats = row.get("stats").unwrap();
        assert!((stats["pAtk"].as_f64().unwrap() - p_atk).abs() < 0.001, "{id} pAtk");
        assert!((stats["pDef"].as_f64().unwrap() - p_def).abs() < 0.001, "{id} pDef");
        assert_eq!(stats["atkSpd"].as_i64(), Some(257), "{id} atkSpd");
        let vitals = row.get("vitals").unwrap();
        assert!((vitals["maxMp"].as_f64().unwrap() - max_mp).abs() < 0.001, "{id} maxMp");
        assert_eq!(row["speed"]["walk"].as_i64(), Some(walk), "{id} walk");
        assert_eq!(row["speed"]["run"].as_i64(), Some(run), "{id} run");
        assert_eq!(row["collision"]["radius"].as_i64(), Some(radius), "{id} radius");
        assert_eq!(row["collision"]["size"].as_i64(), Some(size), "{id} size");
    }
    // Master Recharge (4025) bindings: skill level 6 for levels 60-68, 7 for levels 70-76.
    let skills = read_json("Npcs/Skills/skills.json");
    let skill_rows: &Vec<Value> = skills.as_array().expect("skills array");
    for &(id, _, _, _, _, _, _, _, _, _) in expected {
        let level = if id % 100 < 38 {
            if id <= 12415 { 6 } else { 7 }
        } else if id <= 12442 {
            6
        } else {
            7
        };
        let matches: Vec<&Value> = skill_rows
            .iter()
            .filter(|row| row["npcId"].as_i64() == Some(id) && row["skillId"].as_i64() == Some(4025))
            .collect();
        assert_eq!(matches.len(), 1, "{id} must have one Master Recharge binding");
        assert_eq!(matches[0]["level"].as_i64(), Some(level), "{id} Master Recharge level");
    }
    let npc_active = read_json("Npcs/Skills/active.json");
    let active_rows = descendants(&npc_active, "skills");
    let recharge = find_self_id(active_rows, 4025);
    let recharge_levels = recharge["levels"].as_array().unwrap();
    let level6 = recharge_levels.iter().find(|lv| lv["level"].as_i64() == Some(6)).unwrap();
    let level7 = recharge_levels.iter().find(|lv| lv["level"].as_i64() == Some(7)).unwrap();
    assert_eq!((level6["power"].as_i64(), level6["mp"].as_i64()), (Some(110), Some(110)));
    assert_eq!((level7["power"].as_i64(), level7["mp"].as_i64()), (Some(129), Some(130)));
}

#[test]
fn issue_191_cursed_man_exposes_cursed_strike_and_cursed_blow() {
    let npc_active = read_json("Npcs/Skills/active.json");
    let active_rows = descendants(&npc_active, "skills");
    // 4708 Cursed Strike: physical damage + shock/stun, 9s abnormal duration.
    let strike = find_self_id(active_rows, 4708);
    assert_eq!(strike["template"]["name"].as_str(), Some("Cursed Strike"));
    assert_eq!(strike["template"]["spell"].as_bool(), Some(false));
    assert_eq!(strike["template"]["distance"].as_i64(), Some(40));
    assert_eq!(strike["time"]["hitTime"].as_i64(), Some(2000));
    assert_eq!(strike["time"]["reuse"].as_i64(), Some(10000));
    assert_eq!(strike["time"]["buff"].as_i64(), Some(9000));
    let strike_levels = strike["levels"].as_array().unwrap();
    assert_eq!(strike_levels.len(), 10);
    assert_eq!(strike_levels[0]["power"].as_i64(), Some(1046));
    assert_eq!(strike_levels[0]["mp"].as_i64(), Some(65));
    assert_eq!(strike_levels[9]["power"].as_i64(), Some(2112));
    assert_eq!(strike_levels[9]["mp"].as_i64(), Some(89));
    // 4709 Cursed Blow: fatal blow damage with no stun duration.
    let blow = find_self_id(active_rows, 4709);
    assert_eq!(blow["template"]["name"].as_str(), Some("Cursed Blow"));
    assert_eq!(blow["template"]["spell"].as_bool(), Some(false));
    assert_eq!(blow["template"]["distance"].as_i64(), Some(40));
    assert_eq!(blow["time"]["hitTime"].as_i64(), Some(2000));
    assert_eq!(blow["time"]["reuse"].as_i64(), Some(10000));
    assert_eq!(blow["time"]["buff"].as_i64(), Some(0));
    let blow_levels = blow["levels"].as_array().unwrap();
    assert_eq!(blow_levels.len(), 10);
    assert_eq!(blow_levels[0]["power"].as_i64(), Some(4181));
    assert_eq!(blow_levels[0]["mp"].as_i64(), Some(65));
    assert_eq!(blow_levels[9]["power"].as_i64(), Some(8447));
    assert_eq!(blow_levels[9]["mp"].as_i64(), Some(89));
    // Cursed Man tiers 13179..13185 (summon skill 1334) bind both actions at levels 1..7.
    let skills = read_json("Npcs/Skills/skills.json");
    let skill_rows: &Vec<Value> = skills.as_array().expect("skills array");
    for (idx, npc_id) in (13179_i64..=13185).enumerate() {
        let level = idx as i64 + 1;
        for skill_id in [4708_i64, 4709_i64] {
            let matches: Vec<&Value> = skill_rows
                .iter()
                .filter(|row| row["npcId"].as_i64() == Some(npc_id) && row["skillId"].as_i64() == Some(skill_id))
                .collect();
            assert_eq!(matches.len(), 1, "npc {npc_id} skill {skill_id} binding");
            assert_eq!(matches[0]["level"].as_i64(), Some(level), "npc {npc_id} skill {skill_id} level");
        }
    }
    // Semantic C4 skill rules exist for both actions instead of only a cooldown entry.
    let rules = l2_skills_core::skill_rules_data::RULES;
    for skill_id in [4708_i32, 4709_i32] {
        let rule = rules
            .iter()
            .find(|entry| entry.skill_id == skill_id)
            .unwrap_or_else(|| panic!("missing semantic rule for skill {skill_id}"));
        assert!(!rule.attrs.is_empty(), "skill {skill_id} rule attrs");
    }
}

#[test]
fn all_active_skills_have_explicit_rules_in_skill_rules_data() {
    use l2_skills_core::skill_rules::{resolve_rule, StatValue};
    use l2_skills_core::skill_rules_data::RULES;

    // 1. RULES must be strictly sorted ascending by skill_id with zero duplicates.
    for pair in RULES.windows(2) {
        assert!(
            pair[0].skill_id < pair[1].skill_id,
            "SKILL_RULES unsorted or duplicate: {} >= {}",
            pair[0].skill_id,
            pair[1].skill_id
        );
    }

    // 2. Every single active skill in data/Skills/Active/active.json must have an explicit entry.
    let active = read_json("Skills/Active/active.json");
    let rows = active.as_array().expect("active.json array");
    assert_eq!(rows.len(), 1270, "expected 1,270 C4 active skills in active.json");

    let mut missing = Vec::new();
    for row in rows {
        let sid = row["selfId"]
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .expect("active skill selfId");
        match RULES.binary_search_by_key(&sid, |r| r.skill_id) {
            Ok(idx) => assert!(
                !RULES[idx].attrs.is_empty(),
                "active skill {sid} has empty RuleAttr slice"
            ),
            Err(_) => missing.push(sid),
        }
    }
    assert!(
        missing.is_empty(),
        "found {} unruled active skills in data/Skills/Active/active.json: {:?}",
        missing.len(),
        &missing[..missing.len().min(20)]
    );

    // 3. Positive & negative controls across all 3 newly ruled buckets.
    let s325 = resolve_rule(325, 1, "Strider Siege Assault", 15005.0, 0.0, false, 40.0);
    assert_eq!(s325.skill_type, "damage");
    assert_eq!(s325.target, "enemy");

    let s327 = resolve_rule(327, 1, "Wyvern Aegis", 0.0, 9000.0, false, -1.0);
    assert_eq!(s327.skill_type, "effect");
    assert_eq!(s327.effect_type.as_deref(), Some("buff"));

    let s1312 = resolve_rule(1312, 1, "Fishing", 0.0, 0.0, true, -1.0);
    assert_eq!(s1312.skill_type, "dummy");
    assert_ne!(s1312.target, "enemy");

    let s1324 = resolve_rule(1324, 1, "Summon CP Potion", 0.0, 0.0, false, -1.0);
    assert_eq!(s1324.skill_type, "createItem");
    assert_eq!(s1324.create_item_id, Some(5592.0));
    assert_eq!(s1324.create_item_count, Some(20.0));

    let s1326 = resolve_rule(1326, 1, "Harmony of Noblesse", 250.0, 0.0, true, 700.0);
    assert_eq!(s1326.skill_type, "damage");
    assert_eq!(s1326.source_target.as_deref(), Some("area"));

    let s2100 = resolve_rule(2100, 1, "Escape: 1 second", 0.0, 0.0, false, -1.0);
    assert_eq!(s2100.skill_type, "recall");
    assert_eq!(s2100.target, "self");

    let s2104 = resolve_rule(
        2104,
        1,
        "Greater Compressed Package of Soulshots: No-grade",
        0.0,
        0.0,
        false,
        -1.0,
    );
    assert_eq!(s2104.skill_type, "createItem");
    assert_eq!(s2104.create_item_id, Some(1835.0));

    let s4001 = resolve_rule(4001, 1, "NPC Wind Strike", 18.0, 0.0, true, 600.0);
    assert_eq!(s4001.skill_type, "damage");
    assert_eq!(s4001.trait_name, "wind");

    let s4046 = resolve_rule(4046, 1, "Sleep", 80.0, 30000.0, true, 600.0);
    assert_eq!(s4046.skill_type, "effect");
    assert_eq!(s4046.effect_type.as_deref(), Some("debuff"));

    let s4065 = resolve_rule(4065, 1, "NPC Heal", 83.0, 0.0, true, 600.0);
    assert_eq!(s4065.skill_type, "heal");
    assert_eq!(s4065.target, "friendly");

    let s4344 = resolve_rule(4344, 3, "Clan Hall: Shield", 0.0, 1200000.0, true, 400.0);
    assert_eq!(s4344.skill_type, "effect");
    assert!(s4344
        .stats
        .iter()
        .any(|(k, v)| k == "pDefMul" && *v == StatValue::Num(1.15)));

    // Negative control: unknown skill ID is absent from RULES
    assert!(RULES.binary_search_by_key(&999_999, |r| r.skill_id).is_err());
}

#[test]
fn c4_skill_tree_base_classes_include_expertise_and_common_craft_only() {
    let tree = read_json("Skills/Tree/tree.json");
    let classes = tree.as_array().expect("tree.json array");
    let base_classes = [0_i64, 10, 18, 25, 31, 38, 44, 49, 53];
    let expected_expertise: Vec<(i64, i64, i64)> =
        vec![(1, 20, 0), (2, 40, 0), (3, 52, 0), (4, 61, 0), (5, 76, 0)];
    let expected_common_craft: Vec<(i64, i64, i64)> = vec![
        (1, 5, 0),
        (2, 20, 0),
        (3, 28, 0),
        (4, 36, 0),
        (5, 43, 0),
        (6, 49, 0),
        (7, 55, 0),
        (8, 62, 0),
        (9, 70, 0),
    ];

    let levels_of = |class_id: i64, skill_id: i64| -> Option<Vec<(i64, i64, i64)>> {
        let cls = classes
            .iter()
            .find(|c| c.get("classId").and_then(Value::as_i64) == Some(class_id))?;
        let skill = cls["skills"]
            .as_array()?
            .iter()
            .find(|s| s.get("selfId").and_then(Value::as_i64) == Some(skill_id))?;
        Some(
            skill["levels"]
                .as_array()?
                .iter()
                .map(|lv| {
                    (
                        lv["level"].as_i64().unwrap(),
                        lv["pLevel"].as_i64().unwrap(),
                        lv["sp"].as_i64().unwrap(),
                    )
                })
                .collect(),
        )
    };

    for cid in base_classes {
        assert_eq!(
            levels_of(cid, 239).as_deref(),
            Some(expected_expertise.as_slice()),
            "base class {cid} Expertise (239)"
        );
        assert_eq!(
            levels_of(cid, 1320).as_deref(),
            Some(expected_common_craft.as_slice()),
            "base class {cid} Create Common Item (1320)"
        );
    }
    // Expand Dwarven Craft (1368) is present on Dwarven Fighter (classId 53) only,
    // and enforces exact C4 Proof of Catching a Fish (7609) counts per level (never free).
    let expected_expand_dwarven: Vec<(i64, i64, i64)> = vec![
        (1, 5, 0),
        (2, 20, 0),
        (3, 28, 0),
        (4, 36, 0),
        (5, 43, 0),
        (6, 49, 0),
        (7, 55, 0),
        (8, 62, 0),
    ];
    assert_eq!(
        levels_of(53, 1368).as_deref(),
        Some(expected_expand_dwarven.as_slice()),
        "Dwarven Fighter (53) Expand Dwarven Craft (1368) levels"
    );
    assert!(levels_of(0, 1368).is_none());

    let expected_ticket_counts = [
        (1, 2_000_i64),
        (2, 4_000),
        (3, 6_000),
        (4, 10_000),
        (5, 10_000),
        (6, 10_000),
        (7, 20_000),
        (8, 20_000),
    ];
    for (lv, count) in expected_ticket_counts {
        assert_eq!(
            l2_skills_core::lifecycle::skill_learn_item_override(1368, lv),
            Some((7609, count)),
            "1368 lv{lv} ticket count"
        );
    }

    let tmp_db = std::env::temp_dir().join(format!(
        "l2solo_expand_dwarven_1368_{}.sqlite",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_db);
    let (mut store, _) = l2_server::persistence::WorldStore::open(&tmp_db).expect("open temp store");
    store.ensure_account("headless_1368", "pass").expect("account");
    let ch = store
        .create_character(l2_server::persistence::NewCharacterSpec {
            username: "headless_1368".to_string(),
            name: "HeadlessDw1368".to_string(),
            race: 4,
            sex: 0,
            class_id: 53,
            hair: 0,
            hair_color: 0,
            face: 0,
            level: 20,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            starter_items: Vec::new(),
            starter_skills: Vec::new(),
            starter_shortcuts: Vec::new(),
        })
        .expect("create dwarf");
    let spec1 = l2_server::persistence::NewSkillSpec {
        self_id: 1368,
        name: "Expand Dwarven Craft".to_string(),
        passive: true,
        level: 1,
    };
    let spec2 = l2_server::persistence::NewSkillSpec {
        self_id: 1368,
        name: "Expand Dwarven Craft".to_string(),
        passive: true,
        level: 2,
    };
    let ticket_item = |amount: i64| l2_server::persistence::AddItemSpec {
        self_id: 7609,
        name: "Proof of Catching a Fish".to_string(),
        amount,
        enchant: 0,
        slot: 0,
        stackable: true,
    };
    store.add_item(ch.id, ticket_item(1)).expect("add 1 ticket");
    // 1 ticket fails lv1.
    assert_eq!(
        store.acquire_skill_atomic_with_count(ch.id, 0, Some((7609, 2_000)), &spec1),
        Err(l2_server::persistence::AcquireSkillError::MissingItem)
    );
    // 1999 tickets fails lv1.
    store.add_item(ch.id, ticket_item(1_998)).expect("add 1998 tickets");
    assert_eq!(
        store.acquire_skill_atomic_with_count(ch.id, 0, Some((7609, 2_000)), &spec1),
        Err(l2_server::persistence::AcquireSkillError::MissingItem)
    );
    // 2000 tickets passes lv1 and leaves 0 tickets.
    store.add_item(ch.id, ticket_item(1)).expect("add 1 ticket to reach 2000");
    assert!(store
        .acquire_skill_atomic_with_count(ch.id, 0, Some((7609, 2_000)), &spec1)
        .is_ok());
    // 0 tickets fails lv2 (multi-level gating enforced beyond known_lv == 0).
    assert_eq!(
        store.acquire_skill_atomic_with_count(ch.id, 0, Some((7609, 4_000)), &spec2),
        Err(l2_server::persistence::AcquireSkillError::MissingItem)
    );
    store.add_item(ch.id, ticket_item(4_000)).expect("add 4000 tickets");
    assert!(store
        .acquire_skill_atomic_with_count(ch.id, 0, Some((7609, 4_000)), &spec2)
        .is_ok());
    let _ = fs::remove_file(&tmp_db);
}

#[test]
fn c4_truncated_skills_reach_max_levels_and_added_skills_load() {
    use l2_server::data_loader::LoadedWorldData;
    use l2_skills_core::skill_rules_data::RULES;

    let world = LoadedWorldData::load_from_dir(&data_dir()).expect("load world data");
    let expected_levels: &[(u32, i32)] = &[
        (101, 40),
        (102, 16),
        (105, 24),
        (115, 17),
        (122, 15),
        (129, 5),
        (144, 37),
        (146, 45),
        (147, 51),
        (148, 8),
        (171, 8),
        (172, 9),
        (191, 6),
        (193, 6),
        (205, 45),
        (208, 52),
        (209, 45),
        (210, 45),
        (211, 10),
        (212, 8),
        (213, 8),
        (216, 45),
        (217, 45),
        (227, 50),
        (229, 7),
        (231, 50),
        (233, 47),
        (234, 41),
        (235, 41),
        (236, 41),
        (249, 42),
        (250, 42),
        (251, 45),
        (252, 45),
        (253, 43),
        (257, 45),
        (258, 33),
        (259, 33),
        (263, 37),
        (285, 27),
        (1069, 42),
        (4012, 6),
        (4051, 20),
        (4071, 6),
        (4084, 10),
        (4116, 10),
        (4118, 12),
        (4262, 2),
        (4265, 3),
        (4266, 3),
        (4710, 12),
        (4711, 12),
        (4712, 12),
        (4713, 12),
    ];
    for &(sid, expected_lv) in expected_levels {
        let def = world
            .skill_def(sid)
            .unwrap_or_else(|| panic!("missing loaded skill {sid}"));
        assert!(
            def.levels.contains(&expected_lv),
            "skill {sid} missing canonical level {expected_lv} (max={:?})",
            def.levels.iter().max()
        );
    }
    // Check Stun Shot (101) lv40 exact C4 values and negative control lv41.
    let stun = world.skill_def(101).unwrap();
    let lv40 = stun.level_defs.iter().find(|l| l.level == 40).unwrap();
    assert_eq!(lv40.power as i64, 1827);
    assert_eq!(lv40.mp as i64, 166);
    assert!(!stun.levels.contains(&41));

    // Cubic Heal (4051) lv20 carries newbie magicLevel 18; Holiday buffs are active spells
    // sharing exact stack families and resolved stack orders with Wind Walk / Might / Shield.
    let cubic = world.skill_def(4051).unwrap();
    let c20 = cubic.level_defs.iter().find(|l| l.level == 20).unwrap();
    assert_eq!(c20.magic_level, Some(18));
    assert_eq!(c20.power as i64, 68);
    for (sid, expected_lv, base_id, base_lv, fam, order) in [
        (4262_u32, 2, 1204_i32, 2, "SpeedUp", 33.0_f64),
        (4265, 3, 1068, 3, "pAtk", 1.15),
        (4266, 3, 1040, 3, "pDef", 3.0),
    ] {
        let def = world.skill_def(sid).unwrap();
        assert!(!def.passive, "holiday buff {sid} must be active");
        assert!(def.spell, "holiday buff {sid} must be magic");
        assert!(def.levels.contains(&expected_lv));
        let h_rule = l2_skills_core::skill_rules::resolve_rule(
            sid as i32, expected_lv, &def.name, 0.0, 1_200_000.0, true, 400.0,
        );
        let b_rule = l2_skills_core::skill_rules::resolve_rule(
            base_id, base_lv, "", 0.0, 1_200_000.0, true, 400.0,
        );
        assert_eq!(h_rule.stack_family.as_deref(), Some(fam));
        assert_eq!(h_rule.stack_order, Some(order));
        assert_eq!(h_rule.stack_family, b_rule.stack_family);
        assert_eq!(h_rule.stack_order, b_rule.stack_order);
    }

    // Pet skills 4710..4713 stay synchronized across Skills/Active and Npcs/Skills/active.
    let npc_active = read_json("Npcs/Skills/active.json");
    let npc_rows = descendants(&npc_active, "skills");
    for sid in 4710_i64..=4713 {
        let row = find_self_id(npc_rows, sid);
        let levels = row["levels"].as_array().unwrap();
        assert_eq!(levels.len(), 12, "npc active pet skill {sid} level count");
        assert!(levels.iter().any(|l| l["level"].as_i64() == Some(12)));
        assert!(!levels.iter().any(|l| l["level"].as_i64() == Some(13)));
    }

    // All 6 newly added real C4 skills load cleanly and 4217/4235 have explicit rules.
    for (sid, passive) in [
        (1316_u32, true),
        (1317, true),
        (1318, true),
        (1319, true),
        (4217, false),
        (4235, false),
    ] {
        let def = world
            .skill_def(sid)
            .unwrap_or_else(|| panic!("missing newly added skill {sid}"));
        assert_eq!(def.passive, passive, "skill {sid} passive flag");
        assert!(def.levels.contains(&1), "skill {sid} level 1");
    }
    for sid in [4217_i32, 4235] {
        assert!(
            RULES.binary_search_by_key(&sid, |r| r.skill_id).is_ok(),
            "missing rule entry for {sid}"
        );
    }
    // Negative control: deleted/unused skills remain excluded.
    for sid in 240_u32..=243 {
        assert!(world.skill_def(sid).is_none());
    }
}
