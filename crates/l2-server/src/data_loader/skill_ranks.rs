//! Missing player ranks must be materialised before the profile, trainer or
//! spell book queries a rank. Keep authored ranks and every unrelated field
//! of the previous row exactly as C4SkillRules.expandSourcedLevels does.
use super::SkillDef;
use l2_skills_core::skill_rules::{materialize_sourced_level, sourced_max_level};

pub(super) fn expand(def: &mut SkillDef) {
    let id = def.self_id as i32;
    let end = sourced_max_level(id);
    if end <= 0 || def.level_defs.is_empty() {
        return;
    }
    def.level_defs.sort_by_key(|r| r.level);
    let mut previous = def.level_defs[0];
    let mut cursor = 0;
    let supplied = def.level_defs.len();
    // Walk the sorted authored prefix. Synthetic rows can be appended
    // without sorting the whole list every time a rank is missing.
    for rank in 1..=end {
        while cursor < supplied && def.level_defs[cursor].level < rank {
            cursor += 1
        }
        if cursor < supplied && def.level_defs[cursor].level == rank {
            previous = def.level_defs[cursor];
            continue;
        }
        let patch = materialize_sourced_level(id, rank);
        previous.level = rank;
        previous.power = patch.power.unwrap_or(previous.power);
        previous.mp = patch.mp.unwrap_or(previous.mp);
        previous.hp = patch.hp.unwrap_or(previous.hp);
        def.level_defs.push(previous);
    }
    if supplied != def.level_defs.len() {
        def.level_defs.sort_by_key(|r| r.level)
    }
    def.levels.clear();
    def.levels.extend(def.level_defs.iter().map(|r| r.level));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{load_skill_defs, parse_skill_def, read_json_file};
    use std::path::Path;

    #[test]
    fn rank_expansion_matches_js_and_never_replaces_authored_costs_or_stats() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let defs = load_skill_defs(&data).unwrap();
        let mut expanded = Vec::new();
        for path in [
            "Skills/Active/active.json",
            "Skills/Passive/passive.json",
            "Skills/Switch/switch.json",
        ] {
            let rows = read_json_file(&data.join(path)).unwrap();
            for row in rows.as_array().unwrap() {
                let mut def = parse_skill_def(row).unwrap();
                let old = def.level_defs.clone();
                expand(&mut def);
                let ranks = def.level_defs.iter().map(|l| l.level).collect::<Vec<_>>();
                assert_eq!(def.levels, ranks);
                for lv in old.iter() {
                    assert!(def.level_defs.contains(lv));
                }
                for lv in def
                    .level_defs
                    .iter()
                    .filter(|v| !old.iter().any(|o| o.level == v.level))
                {
                    assert_eq!(defs[&def.self_id].resolve_level_def(lv.level), Some(lv));
                    expanded.push((def.self_id, lv.level, lv.power, lv.mp, lv.hp));
                }
                let checkpoint = def.clone();
                expand(&mut def);
                assert_eq!(checkpoint, def);
            }
        }
        expanded.sort_by_key(|p| (p.0, p.1));
        let src = include_str!("../../tests/fixtures/bot-ranks.json");
        let reference: Vec<(u32, i32, f64, f64, f64)> = serde_json::from_str(src).unwrap();
        assert_eq!(expanded.len(), reference.len());
        for (got, js) in expanded.iter().zip(reference.iter()) {
            assert_eq!(got, js);
        }
        assert_eq!(defs[&101].resolve_level_def(25).unwrap().power, 1091.);
    }
}
