use super::*;
use crate::data_loader::collect_npc_skill_bindings;
use std::process::{Command, Stdio};

#[test]
fn one_snapshot_combines_control_and_damage_without_confusing_zero_for_no_passive() {
    let p = Passives::compile(&[
        (1, 4045, 1),
        (1, 4274, 1),
        (1, 4284, 3),
        (1, 4303, 1),
        (1, 4285, 3),
        (2, 4287, 4),
    ]);
    assert_eq!(p.traits.terms(1, "shock"), (0., 0.1));
    assert_eq!(p.traits.terms(1, "paralyze"), (0., 0.1));
    assert_eq!(p.traits.terms(1, "confusion"), (0., 0.));
    assert_eq!(p.traits.terms(1, "sleep"), (0., 0.05));
    assert_eq!(p.traits.terms(1, "bleed"), (0., 0.5));
    assert_eq!(p.traits.terms(2, "root"), (0., 0.3));
    assert_eq!(p.traits.terms(2, "shock"), (0., 1.));
    assert_eq!(p.damage[&1].blunt_wpn_vuln_mul, 1.1);
    assert_eq!(p.hp[&1], 2.);
    assert_eq!(p.strong[&1], vec![4303]);
}

#[test]
fn all_bound_npcs_have_finite_passive_terms() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let rows = collect_npc_skill_bindings(&manifest.join("../../data")).unwrap();
    let p = Passives::compile(&rows);
    assert!(p.traits.protection.len() > 500);
    assert_eq!(p.traits.terms(12002, "shock"), (0., 0.1));
    for terms in p.traits.protection.values() {
        for t in terms {
            assert!(t.resist.is_finite() && t.vulnerability.is_finite());
            assert!(t.vulnerability >= 0.);
        }
    }
    assert!(p.traits.combat.len() > 300);
    assert_eq!(p.traits.combat(1087).p_def, 2.);
    assert_eq!(p.traits.combat(1087).crit_damage, 1.25);
    assert_eq!(p.traits.combat(959).m_def, 1.43);
    assert_eq!(p.traits.combat(1020).reflect, 20.);
    assert_eq!(p.traits.combat(1428).absorb, 15.);
    let Some(root) = std::env::var_os("L2SOLO_NPC_JS") else {
        return;
    };
    let mut ids: Vec<_> = rows.iter().map(|r| r.0).collect();
    ids.sort_unstable();
    ids.dedup();
    let script = std::path::PathBuf::from(
        std::env::var_os("L2SOLO_BOT_REFERENCE_DIR")
            .expect("set L2SOLO_BOT_REFERENCE_DIR to the external bot lab scripts directory"),
    )
    .join("bot-passive-reference.js");
    let mut node = Command::new("node")
        .arg(script)
        .arg(root)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let data: Vec<_> = ids
        .iter()
        .map(|id| {
            let traits = p
                .traits
                .protection
                .get(id)
                .into_iter()
                .flatten()
                .map(|t| (t.name.as_ref(), [t.resist, t.vulnerability]))
                .collect::<Vec<_>>();
            let c = p.traits.combat(*id);
            (
                id,
                p.hp.get(id).copied().unwrap_or(1.),
                traits,
                [
                    c.p_def,
                    c.m_def,
                    c.evasion,
                    c.crit_rate,
                    c.crit_damage,
                    c.cast_speed,
                    c.reflect,
                    c.absorb,
                ],
            )
        })
        .collect();
    let mut writer = std::io::BufWriter::new(node.stdin.take().unwrap());
    serde_json::to_writer(&mut writer, &data).unwrap();
    std::io::Write::flush(&mut writer).unwrap();
    drop(writer);
    assert!(node.wait().unwrap().success());
}
