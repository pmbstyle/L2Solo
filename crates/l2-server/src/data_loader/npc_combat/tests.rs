use super::*;
use crate::data_loader::{collect_npc_skill_bindings, load_skill_catalogues};
use std::process::{Command, Stdio};

#[test]
fn field_skills_have_real_costs_resistance_periods_and_self_buff_stats() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let data = manifest.join("../../data");
    let rows = collect_npc_skill_bindings(&data).unwrap();
    let (defs, overrides) = load_skill_catalogues(&data).unwrap();
    let catalogue = catalogue(&rows, |id| overrides.get(&id).or_else(|| defs.get(&id)));
    // C4 656 supplies the full poison duration in both catalogues. An
    // identical NPC record can now share the generic definition.
    assert_eq!(defs[&4320].buff, 30000);
    assert_eq!(overrides.get(&4320).unwrap_or(&defs[&4320]).buff, 30000);
    assert!(
        catalogue
            .values()
            .flat_map(|a| a.iter())
            .any(|s| s.self_id == 4320 && s.duration_ms == 30000.)
    );

    let skills = || catalogue.values().flat_map(|list| list.iter());
    let Some(nuke) = skills().find(|s| s.self_id == 4001) else {
        panic!("Wind Strike missing")
    };
    assert_ne!(nuke.flags & NPC_SKILL_FLAG_ROLLS_MAGIC_LEVEL, 0);
    assert!(skills().any(|s| s.vuln_idx == 4 && s.flags & NPC_SKILL_FLAG_SPELL != 0));
    assert!(skills().any(|s| s.flags & NPC_SKILL_FLAG_HOT != 0));
    assert!(skills().any(|s| s.category == SKILL_CAT_HARD_CONTROL
        && s.resist_stat_name == "stunResist"
        && s.resist_stat_code == RESIST_STAT_CON
        && s.duration_ms > 0.));
    assert!(skills().any(|s| s.flags & NPC_SKILL_FLAG_BUFF_EFFECT != 0 && s.buff_muls[0] > 1.));
    assert!(skills().any(|s| s.flags & NPC_SKILL_FLAG_BUFF_EFFECT != 0 && s.buff_adds[2] > 0.));
    assert!(skills().any(|s| s.flags & NPC_SKILL_FLAG_HAS_DOT != 0
        && s.dot_count > 0
        && s.dot_interval_ms > 0.
        && s.dot_damage > 0.));

    // Cursed Man was added after the JS snapshot. Its Strike has
    // a damaging component even against a stun-immune target.
    for (idx, (strike_power, blow_power)) in [1046, 1230, 1425, 1626, 1727, 1827, 1925]
        .into_iter()
        .zip([4181, 4920, 5700, 6503, 6906, 7305, 7698])
        .enumerate()
    {
        let skills = &catalogue[&(13179 + idx as u32)];
        for (id, power) in [(4708, strike_power), (4709, blow_power)] {
            let skill = skills.iter().find(|s| s.self_id == id).unwrap();
            assert_eq!(skill.target_kind, SKILL_TARGET_ENEMY);
            assert_eq!(skill.level, 1 + idx as u32);
            assert_eq!(skill.power, f64::from(power));
            assert_eq!(skill.magic_level, [58., 62., 66., 70., 72., 74., 76.][idx]);
            if id == 4708 {
                assert_eq!(skill.effect_name, "stun");
                assert_ne!(skill.flags & NPC_SKILL_FLAG_DAMAGE_EFFECT, 0);
                assert_eq!(skill.duration_ms, 9000.);
                assert_eq!(skill.base_land_rate, 50.);
            } else {
                assert_eq!(skill.category, SKILL_CAT_DAMAGE);
                assert_eq!(skill.flags & NPC_SKILL_FLAG_BLOW, 0);
            }
        }
    }

    let Some(root) = std::env::var_os("L2SOLO_NPC_JS") else {
        return;
    };
    let mut ids = rows.iter().map(|r| r.0).collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    let script = std::path::PathBuf::from(
        std::env::var_os("L2SOLO_BOT_REFERENCE_DIR")
            .expect("set L2SOLO_BOT_REFERENCE_DIR to the external bot lab scripts directory"),
    )
    .join("bot-npc-reference.js");
    let mut node = Command::new("node")
        .arg(script)
        .arg(root)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writer = std::io::BufWriter::new(node.stdin.take().unwrap());
    use std::io::Write;
    writer.write_all(b"[").unwrap();
    for (i, id) in ids.into_iter().enumerate() {
        if i != 0 {
            writer.write_all(b",").unwrap();
        }
        // Heal actions (including pet Bright Heal) are selected separately. The JS
        // field monster controller consumes the self and enemy rows.
        let actions = catalogue.get(&id).map_or(&[][..], |s| s.as_ref());
        let rows = actions
            .iter()
            .filter(|s| s.category != SKILL_CAT_HEAL)
            .map(view)
            .collect::<Vec<_>>();
        serde_json::to_writer(&mut writer, &(id, rows)).unwrap();
    }
    writer.write_all(b"]").unwrap();
    writer.flush().unwrap();
    drop(writer);
    assert!(node.wait().unwrap().success());
}

fn view(s: &NpcCombatSkill) -> serde_json::Value {
    serde_json::json!({
        "id": s.self_id, "rank": s.level, "target": s.target_kind,
        "category": s.category, "flags": s.flags & !NPC_SKILL_FLAG_DAMAGE_EFFECT,
        "vuln": s.vuln_idx, "cost": s.consumed_mp, "power": s.power, "cast": s.hit_time_ms,
        "reuse": s.reuse_ms, "reach": s.distance, "raw": s.raw_distance, "duration": s.duration_ms,
        "magicLevel": s.magic_level, "levelDepend": s.level_depend, "depend": s.eff_level_depend,
        "chance": s.base_land_rate, "dot": [s.dot_count, s.dot_interval_ms, s.dot_damage],
        "effect": s.effect_name, "resist": s.resist_stat_name, "weak": s.vuln_stat_name,
        "mul": s.buff_muls, "add": s.buff_adds,
    })
}
