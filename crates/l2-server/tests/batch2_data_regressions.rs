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
    assert_eq!(rows.len(), 1275, "expected 1,275 active skills in active.json");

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
