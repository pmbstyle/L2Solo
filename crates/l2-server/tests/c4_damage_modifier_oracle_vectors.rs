#![forbid(unsafe_code)]

//! Consumers for the D3a target/PvP/race/undead damage-modifier oracle vectors
//! in `verification/c4/oracle-vectors/damage-modifiers.json` (generated from
//! pre-cutover JS, public C4 references and repository data, never from Rust).
//! These tests compare the production pure helpers with the committed vectors.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use l2_hot_combat_core::{
    is_playable_entity_id, pvp_multiplier, target_modifier, DamageModifierStats,
    EffectStatModifiers, PvpDamageKind, TargetModifierHit, WeaponKind,
    ATTACKER_BONUS_STAT_KEYS, DAMAGE_VULN_STAT_KEYS, PVP_DAMAGE_STAT_KEYS,
    TRAIT_RESIST_STAT_KEYS,
};
use serde_json::Value;

fn vectors() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../verification/c4/oracle-vectors/damage-modifiers.json");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text).expect("parse damage-modifiers oracle vectors")
}

fn map(value: &Value) -> BTreeMap<String, f64> {
    value
        .as_object()
        .map(|obj| {
            obj.iter()
                .filter_map(|(key, raw)| raw.as_f64().map(|v| (key.clone(), v)))
                .collect()
        })
        .unwrap_or_default()
}

fn mods_from_map(value: &Value) -> EffectStatModifiers {
    let mut mods = EffectStatModifiers::default();
    for (key, raw) in map(value) {
        mods.apply_stat(&key, raw);
    }
    mods
}

fn expected_number(vector: &Value, key: &str) -> f64 {
    vector
        .get("expected")
        .and_then(|expected| expected.get(key))
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("vector {} missing expected.{key}", vector.get("id").unwrap_or(&Value::Null)))
}

fn close(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= 1e-12 * expected.abs().max(1.0),
        "{label}: expected {expected}, got {actual}"
    );
}

fn vec<'a>(root: &'a Value, id: &str) -> &'a Value {
    root.get("vectors")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|v| v.get("id").and_then(Value::as_str) == Some(id)))
        .unwrap_or_else(|| panic!("missing vector {id}"))
}

fn stat_value(mods: &EffectStatModifiers, key: &str) -> f64 {
    let snapshot = DamageModifierStats::from_modifiers(mods);
    if DAMAGE_VULN_STAT_KEYS.contains(&key) {
        snapshot.target_vuln_mul(key)
    } else if ATTACKER_BONUS_STAT_KEYS.contains(&key) {
        snapshot.attacker_bonus_mul(key)
    } else if PVP_DAMAGE_STAT_KEYS.contains(&key) {
        let kind = match key {
            "pvpPhysDmg" => PvpDamageKind::Melee,
            "pvpPhysSkillsDmg" => PvpDamageKind::PhysicalSkill,
            "pvpMagicalDmg" => PvpDamageKind::Magic,
            _ => unreachable!(),
        };
        snapshot.pvp_damage_mul(kind)
    } else if TRAIT_RESIST_STAT_KEYS.contains(&key) {
        mods.trait_resist_add(key)
    } else {
        panic!("unknown implemented modifier stat key {key}");
    }
}

#[test]
fn target_modifier_vectors_match_core_helper() {
    let root = vectors();
    let mut checked = 0;
    for vector in root.get("vectors").and_then(Value::as_array).unwrap() {
        if vector.get("ruleId").and_then(Value::as_str) != Some("damage.target_modifiers") {
            continue;
        }
        let inputs = vector.get("inputs").unwrap();
        let Some(hit) = inputs.get("hit") else {
            continue;
        };
        let target = DamageModifierStats::from_modifiers(&mods_from_map(inputs.get("targetStats").unwrap()));
        let attacker = DamageModifierStats::from_modifiers(&mods_from_map(inputs.get("attackerStats").unwrap()));
        let actual = target_modifier(
            TargetModifierHit {
                magic: hit.get("magic").and_then(Value::as_bool).unwrap_or(false),
                skill: hit.get("skill").and_then(Value::as_bool).unwrap_or(false),
                trait_name: hit.get("trait").and_then(Value::as_str).unwrap_or(""),
                weapon_kind: WeaponKind::from_kind_str(
                    hit.get("weaponKind").and_then(Value::as_str).unwrap_or(""),
                ),
                race: hit.get("race").and_then(Value::as_str).unwrap_or(""),
                undead: hit.get("undead").and_then(Value::as_bool).unwrap_or(false),
            },
            &target,
            &attacker,
        );
        close(
            actual,
            expected_number(vector, "modifier"),
            &format!("target modifier {}", vector.get("id").unwrap()),
        );
        checked += 1;
    }
    assert_eq!(checked, 53, "42 matrix cases + 11 real-NPC examples");
}

#[test]
fn pvp_multiplier_vectors_match_core_helper() {
    let root = vectors();
    let mut checked = 0;
    for vector in root.get("vectors").and_then(Value::as_array).unwrap() {
        if vector.get("ruleId").and_then(Value::as_str) != Some("pvp.damage_multiplier") {
            continue;
        }
        let inputs = vector.get("inputs").unwrap();
        let Some(kind_raw) = inputs.get("kind").and_then(Value::as_str) else {
            continue;
        };
        let kind = match kind_raw {
            "melee" => PvpDamageKind::Melee,
            "skill" => PvpDamageKind::PhysicalSkill,
            "magic" => PvpDamageKind::Magic,
            other => panic!("unknown PvP damage kind {other}"),
        };
        let attacker = DamageModifierStats::from_modifiers(&mods_from_map(inputs.get("attackerStats").unwrap()));
        let attacker_playable = inputs.get("attackerPlayable").and_then(Value::as_bool).unwrap();
        let target_playable = inputs.get("targetPlayable").and_then(Value::as_bool).unwrap();
        close(
            pvp_multiplier(attacker_playable, target_playable, kind, &attacker),
            expected_number(vector, "multiplier"),
            &format!("PvP multiplier {}", vector.get("id").unwrap()),
        );
        // The vector attacker/target ids must encode the same playable flags
        // under the pre-cutover JS id threshold.
        let attacker_id = inputs.get("attackerId").and_then(Value::as_u64).unwrap() as u32;
        let target_id = inputs.get("targetId").and_then(Value::as_u64).unwrap() as u32;
        assert_eq!(is_playable_entity_id(attacker_id), attacker_playable, "{}", vector.get("id").unwrap());
        assert_eq!(is_playable_entity_id(target_id), target_playable, "{}", vector.get("id").unwrap());
        checked += 1;
    }
    assert_eq!(checked, 19, "19 PvP formula/id vectors (one data-audit vector is checked separately)");
}

#[test]
fn stat_key_accumulation_vectors_match_accumulator() {
    let root = vectors();
    for id in [
        "multiplicative-target-pvp-stat-stacking",
        "additive-resist-stat-stacking",
    ] {
        let vector = vec(&root, id);
        let entries = vector
            .get("inputs")
            .and_then(|i| i.get("entries"))
            .and_then(Value::as_array)
            .unwrap();
        let mut mods = EffectStatModifiers::default();
        for entry in entries {
            let key = entry.get("key").and_then(Value::as_str).unwrap();
            let value = entry.get("value").and_then(Value::as_f64).unwrap();
            mods.apply_stat(key, value);
        }
        let expected = vector
            .get("expected")
            .and_then(|e| e.get("modifiers"))
            .and_then(Value::as_object)
            .unwrap();
        for (key, raw) in expected {
            close(stat_value(&mods, key), raw.as_f64().unwrap(), &format!("{id} {key}"));
        }
    }
}

#[test]
fn data_audit_vectors_are_consistent_with_loaded_data() {
    let root = vectors();

    let key_domain = vec(&root, "data-audit-modifier-key-domain");
    let expected = key_domain.get("expected").unwrap();
    assert_eq!(
        expected.get("implementedKeys").and_then(Value::as_array).unwrap().len(),
        33,
        "33 implemented modifier stat keys"
    );
    let unhandled = expected.get("unhandledModifierKeysBySource").unwrap();
    let handled_existing = expected
        .get("handledExistingModifierKeyOccurrences")
        .and_then(|v| v.get("reflectDam"))
        .unwrap();
    assert_eq!(handled_existing.get("weaponSa").and_then(Value::as_u64), Some(0));
    assert_eq!(handled_existing.get("equipmentSkills").and_then(Value::as_u64), Some(3));
    assert_eq!(handled_existing.get("armorSets").and_then(Value::as_u64), Some(1));
    assert_eq!(handled_existing.get("skillRules").and_then(Value::as_u64), Some(16));
    assert_eq!(
        expected
            .get("armorSetOccurrences")
            .and_then(|v| v.get("daggerWpnVuln"))
            .and_then(Value::as_u64),
        Some(1),
        "armor-set source contributes daggerWpnVuln"
    );
    let weapon_unhandled: Vec<&str> = unhandled
        .get("weaponSa")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(weapon_unhandled.contains(&"absorbDam"));
    assert!(weapon_unhandled.contains(&"atkReuseMul"));
    assert!(!unhandled.get("equipmentSkills").and_then(Value::as_array).unwrap().is_empty());
    assert!(!unhandled.get("skillRules").and_then(Value::as_array).unwrap().is_empty());
    let armor_unhandled: Vec<&str> = unhandled
        .get("armorSets")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for key in ["absorbDam", "bleedVuln", "breathAdd", "cancelAdd", "gainHpMul", "rootVuln"] {
        assert!(armor_unhandled.contains(&key), "armor-set unhandled key {key}");
    }
    let skill_unhandled: Vec<&str> = unhandled
        .get("skillRules")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(skill_unhandled.contains(&"valakasVuln"), "valakasVuln is an unhandled skill-rule vulnerability");
    assert!(
        skill_unhandled.contains(&"valakasPhysDmg"),
        "valakasPhysDmg (2232 Slay Valakas 1.11) is an unhandled skill-rule damage stat"
    );
    for list in [&weapon_unhandled, &armor_unhandled, &skill_unhandled] {
        assert!(!list.contains(&"reflectDam"), "reflectDam is handled by apply_stat, not unhandled");
        assert!(!list.contains(&"physicalDmg") && !list.contains(&"magicalDmg"));
    }
    let resist_without: Vec<&str> = expected
        .get("resistKeysWithoutDataSource")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(resist_without.len(), 6, "six of thirteen resist keys have no current data source");
    for key in ["fireResist", "waterResist", "windResist", "earthResist", "holyResist", "darkResist"] {
        assert!(resist_without.contains(&key), "no-source resist key {key}");
    }
    assert_eq!(
        expected
            .get("resistKeysWithDataSource")
            .and_then(Value::as_array)
            .unwrap()
            .len(),
        7
    );

    let traits = vec(&root, "data-audit-loaded-npc-traits").get("expected").unwrap().clone();
    let loaded = traits.get("loadedTemplates").and_then(Value::as_u64).unwrap();
    assert!(loaded >= 3000, "loaded NPC templates: {loaded}");
    let undead_flag = traits.get("undeadFlag").and_then(Value::as_u64).unwrap();
    let race_only = traits.get("raceOnlyUndead").and_then(Value::as_u64).unwrap();
    let undead_js = traits.get("undeadJs").and_then(Value::as_u64).unwrap();
    assert_eq!(undead_js, undead_flag + race_only, "NpcTraits.isUndead = flag + race-only");
    let mapped: u64 = traits
        .get("raceMappedByRace")
        .and_then(Value::as_object)
        .unwrap()
        .values()
        .map(|v| v.as_u64().unwrap())
        .sum();
    assert_eq!(mapped, traits.get("raceMapped").and_then(Value::as_u64).unwrap());

    let examples = traits.get("examples").and_then(Value::as_array).unwrap();
    let example = |id: u64| {
        examples
            .iter()
            .find(|e| e.get("selfId").and_then(Value::as_u64) == Some(id))
            .unwrap_or_else(|| panic!("missing NPC trait example {id}"))
    };
    assert_eq!(example(409).get("undead").and_then(Value::as_bool), Some(true));
    assert_eq!(example(409).get("undeadFlag").and_then(Value::as_bool), Some(false));
    assert_eq!(example(10044).get("undead").and_then(Value::as_bool), Some(true));
    assert_eq!(example(956).get("race").and_then(Value::as_str), Some("undead"));
    assert_eq!(example(5198).get("undead").and_then(Value::as_bool), Some(false));
    assert_eq!(example(5198).get("race").and_then(Value::as_str), Some("fairy"));
    assert_eq!(example(12001).get("undead").and_then(Value::as_bool), Some(false));
    assert_eq!(example(12001).get("race").and_then(Value::as_str), Some("insect"));
    assert_eq!(example(12169).get("race").and_then(Value::as_str), Some("spirit"));
    for id in [12054, 12055] {
        assert_eq!(example(id).get("undead").and_then(Value::as_bool), Some(true));
        assert_eq!(example(id).get("undeadFlag").and_then(Value::as_bool), Some(false));
        assert_eq!(example(id).get("race").and_then(Value::as_str), Some("undead"));
    }

    let passive = vec(&root, "data-audit-loaded-npc-passive-modifiers").get("expected").unwrap().clone();
    assert_eq!(
        passive.get("passiveModifiedTemplates").and_then(Value::as_u64),
        Some(1327),
        "grand-boss skillRows, Batch-2 NPC skills, NPC 860, and unspawned C4 templates bring passive target modifiers to 1327 loaded templates"
    );
    let p_examples = passive.get("examples").and_then(Value::as_array).unwrap();
    let p_example = |id: u64| {
        p_examples
            .iter()
            .find(|e| e.get("selfId").and_then(Value::as_u64) == Some(id))
            .unwrap_or_else(|| panic!("missing NPC passive example {id}"))
    };
    let past_knight = map(p_example(956).get("modifiers").unwrap());
    close(past_knight["bluntWpnVuln"], 1.1, "956 bluntWpnVuln");
    close(past_knight["holyVuln"], 1.2, "956 holyVuln");
    let liviona = map(p_example(1086).get("modifiers").unwrap());
    close(liviona["bowWpnVuln"], 1.1, "1086 bowWpnVuln");
    close(liviona["windVuln"], 1.15, "1086 windVuln");
    let alligator = map(p_example(135).get("modifiers").unwrap());
    close(alligator["bowWpnVuln"], 0.5, "135 bowWpnVuln");
    let queen_ant = map(p_example(12001).get("modifiers").unwrap());
    close(queen_ant["bowWpnVuln"], 0.2, "12001 bowWpnVuln");
    close(queen_ant["fireVuln"], 1.5, "12001 fireVuln");
    let orfen = map(p_example(12169).get("modifiers").unwrap());
    close(orfen["bowWpnVuln"], 0.2, "12169 bowWpnVuln");
    close(orfen["fireVuln"], 2.0, "12169 fireVuln");
    for id in [12054, 12055] {
        let boss = map(p_example(id).get("modifiers").unwrap());
        close(boss["holyVuln"], 1.2, &format!("{id} holyVuln"));
    }
    let contributing: Vec<&str> = passive
        .get("contributingSkills")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(contributing.len(), 25, "25 contributing passive skill bindings");
    assert_eq!(
        contributing.iter().map(|s| s.split(':').next().unwrap()).collect::<std::collections::BTreeSet<_>>().len(),
        18,
        "18 distinct contributing passive skills"
    );
    assert!(contributing.contains(&"4021:1") && contributing.contains(&"4062:1"));

    let pvp = vec(&root, "data-audit-pvp-damage-sources").get("expected").unwrap();
    let pvp_ids: Vec<u64> = pvp
        .get("weaponSaPvpWeaponIds")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(pvp_ids.len(), 48);
    assert_eq!(pvp.get("weaponSaPvpWeaponCount").and_then(Value::as_u64), Some(48));
    assert!(pvp_ids.contains(&6602) && pvp_ids.contains(&6607) && pvp_ids.contains(&4831));
    let pvp_values: Vec<f64> = pvp
        .get("weaponSaPvpValues")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(pvp_values, vec![1.05]);
    for key in PVP_DAMAGE_STAT_KEYS {
        assert_eq!(
            pvp.get("equipmentSkillPvpKeyOccurrences")
                .and_then(|e| e.get(key))
                .and_then(Value::as_u64),
            Some(68),
            "equipment occurrence count for {key}"
        );
    }
}
