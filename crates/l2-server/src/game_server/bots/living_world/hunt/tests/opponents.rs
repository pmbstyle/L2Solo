use super::*;
use crate::game_server::bots::matchup;
use l2_cold_world_core::mob_action::{mob_attack_ms, mob_skill_cast_ms};
use l2_hot_combat_core::{DEFAULT_SHIELD_RATE, WeaponKind};
use l2_world_data::{NPC_SKILL_FLAG_DAMAGE_EFFECT, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY};

#[test]
fn field_gate_and_fight_share_level_dex_weapon_shield_and_usable_skills() {
    let w = world();
    let mut t = (*w.npc_templates[&MOB]).clone();
    t.base_dex = 36;
    t.base_wit = 24;
    t.accur = -6.;
    t.evasion = 3.;
    t.atk_radius = 600;
    t.weapon = 0;
    t.shield = 0;
    let long_reach = matchup::npc(w, &t);
    assert_eq!(long_reach.accur, 37.);
    assert_eq!(long_reach.evasion, 46.);
    assert!(
        !long_reach.is_bow,
        "range alone does not exempt a monster from reflection"
    );
    assert!(!long_reach.melee_only);
    assert_eq!(long_reach.shield_rate, 0.);
    assert_eq!(long_reach.melee_ms, mob_attack_ms(350., false));
    t.weapon = (1..9500)
        .find(|&id| {
            w.static_world
                .get_item_meta(id)
                .is_some_and(|m| WeaponKind::from_kind_str(&m.kind) == WeaponKind::Bow)
        })
        .unwrap() as i32;
    t.shield = 18; // Leather Shield, 47 P.Def, left hand slot 8.
    t.atk_radius = 40;
    let bow = matchup::npc(w, &t);
    let actor = actions::Opponent::new(&t, w, &Target::default());
    assert!(bow.is_bow);
    assert_eq!(bow.mob_weapon_vuln_idx, 1);
    assert_eq!(bow.melee_ms, mob_attack_ms(350., true));
    assert_eq!(bow.shield_rate, DEFAULT_SHIELD_RATE);
    assert_eq!(actor.stats.shield_p_def, bow.shield_p_def);
    assert_eq!(bow.shield_p_def, 47.);
    assert_eq!(bow.m_crit_rate, actor.stats.m_crit_rate);
    assert_eq!(actor.evasion, bow.evasion);

    let mut casts = 0;
    for t in w.npc_templates.values().filter(|n| n.is_attackable()) {
        let Some(list) = w.npc_combat_skills.get(&t.self_id) else {
            continue;
        };
        let gate = matchup::npc(w, t);
        let spells: Vec<_> = list
            .iter()
            .filter(|s| {
                s.target_kind == SKILL_TARGET_ENEMY
                    && (s.category == SKILL_CAT_DAMAGE
                        || (s.flags & NPC_SKILL_FLAG_DAMAGE_EFFECT != 0 && s.power > 0.))
            })
            .collect();
        assert_eq!(gate.skills.len(), spells.len(), "NPC {}", t.self_id);
        for (row, sk) in gate.skills.iter().zip(spells) {
            casts += 1;
            assert_eq!(
                row.cast_ms,
                mob_skill_cast_ms(t.cast_spd.max(1) as f64, t.atk_spd.max(1) as f64, sk)
            );
            assert_eq!(row.level_depend, sk.level_depend);
            assert_eq!(row.power, sk.power);
        }
    }
    assert!(casts > 200);
}

#[test]
fn pet_tables_include_their_level_and_dex_once() {
    let w = world();
    let mut t = (*w.npc_templates[&MOB]).clone();
    t.kind = "Pet".into();
    t.level = 53;
    t.base_dex = 40;
    t.accur = 91.;
    t.evasion = 87.;
    let pet = matchup::npc(w, &t);
    assert_eq!((pet.accur, pet.evasion), (91., 87.));
    t.kind = "Summon".into();
    let summon = matchup::npc(w, &t);
    assert!(summon.accur > pet.accur && summon.evasion > pet.evasion);
}
