#![forbid(unsafe_code)]

//! Pure-safe Rust cold-world simulation engine (`l2-cold-world-core`).
//!
//! Zero `napi-rs` or IO dependencies. Operates directly over process-shared
//! `Arc<StaticWorldData>` (`l2-world-data`) and `l2-c4-rules-core` to execute
//! cold progression/drop/spoil rolls, C4 combat hit math, monster skill choice,
//! and cold monster actions with bit-for-bit parity against the JS rules.

pub mod clan_war_pvp;
pub mod fight_loop;
pub mod hit_rules;
pub mod mob_action;
pub mod npc_choice;
pub mod rates;
pub mod rewards;
pub mod rng;
pub mod death;
pub mod karma;
pub mod pk_drop;
pub mod resurrect;

#[cfg(test)]
mod tests {
    use crate::hit_rules::{
        effect_land_chance, expected_hit_chance, expected_magic_skill, expected_melee,
        expected_physical_skill, hit_succeeds, melee, melee_reflection, normal_attack_ms,
        physical_skill, CombatView, SHIELD_DEFENSE_FAILED,
    };
    use crate::mob_action::{action_mix, cold_mob_action, melee_only, mob_attack_ms, reach_of, ActionMixInput, ColdMobActionInput};
    use crate::npc_choice::{SelectedActionKind, TargetImpairments};
    use crate::rates::{
        deep_blue_highest_level, deep_blue_rule, deep_blue_rule_for_levels, RateProfile,
    };
    use crate::rewards::{
        calc_acquired_exp, calc_spoil_magic_success, mob_experience_rewards, progression_for_fight,
        progression_preset_multiplier, resolve_overhit, resolve_reward_ordinal, roll_cold_kills,
        roll_rewards_for_fight, roll_spoil_for_fight, solo_kill_experience, ColdKillSpec,
        ColdSpoilerInput, OverhitInput, SpotRewardInput,
    };
    use crate::rng::{js_round, ColdRng, FastRng, SliceRng};
    use l2_world_data::{
        drop_name_override_key, DropGroup, DropItemEntry, ExperienceTable, ItemTemplate,
        ItemTextMeta, NpcBaseMeta, NpcColdRecord, NpcCombatSkill, RawNpcRewardInput,
        StaticWorldData, ADENA_ITEM_ID, CHOICE_AI_FIGHTER, CHOICE_AI_MAGE, CHOICE_AI_NONE,
        ITEM_FLAG_QUEST, ITEM_FLAG_STACKABLE, ITEM_FLAG_STACKABLE_STRICT, NPC_SKILL_FLAG_BLOW,
        NPC_SKILL_FLAG_HAS_DOT, NPC_SKILL_FLAG_HAS_EFFECT, NPC_SKILL_FLAG_SPELL, RESIST_STAT_CON,
        RESIST_STAT_MEN, RESIST_STAT_NONE, RESIST_STAT_WIT, SKILL_CAT_DAMAGE, SKILL_CAT_DEBUFF,
        SKILL_TARGET_ENEMY,
    };
    use std::collections::HashMap;
    use std::sync::Arc;

    fn make_item(id: u32, stackable: bool, quest: bool) -> (ItemTemplate, ItemTextMeta) {
        let mut flags = if stackable {
            ITEM_FLAG_STACKABLE | ITEM_FLAG_STACKABLE_STRICT
        } else {
            0
        };
        if quest {
            flags |= ITEM_FLAG_QUEST;
        }
        (
            ItemTemplate {
                self_id: id,
                price: 100.0,
                mass: 10.0,
                p_atk: 0.0,
                p_atk_rnd: 0.0,
                m_atk: 0.0,
                p_def: 0.0,
                m_def: 0.0,
                crit: 0.0,
                atk_spd: 0.0,
                accur: 0.0,
                evasion: 0.0,
                attack_range: 0.0,
                reuse_delay: 0.0,
                shield_rate: 0.0,
                max_mp: 0.0,
                bow_mp: 0.0,
                cristals: 0,
                slot: 0,
                rank_code: 0,
                soulshots: 0,
                spiritshots: 0,
                flags,
            },
            ItemTextMeta {
                name: format!("Test Item {}", id),
                kind: if quest {
                    "Other.Quest".into()
                } else {
                    "Other.Material".into()
                },
                rank: "none".into(),
            },
        )
    }

    fn build_test_world() -> StaticWorldData {
        let mut items = HashMap::new();
        let mut meta = HashMap::new();
        for (id, st, q) in [(57, true, false), (1121, false, false), (1864, true, false), (9999, true, true)] {
            let (t, m) = make_item(id, st, q);
            items.insert(id, t);
            meta.insert(id, m);
        }
        let raw_rewards = vec![
            RawNpcRewardInput {
                npc_id: 1,
                name_lower: "gremlin".into(),
                rewards: vec![
                    DropGroup {
                        overall: 70.0,
                        stream_overall: 70.0,
                        epic: false,
                        has_adena: true,
                        items: vec![DropItemEntry {
                            item_id: ADENA_ITEM_ID,
                            min: 7,
                            max: 10,
                            chance: 100.0,
                        }],
                    },
                    DropGroup {
                        overall: 50.0,
                        stream_overall: 50.0,
                        epic: false,
                        has_adena: false,
                        items: vec![
                            DropItemEntry {
                                item_id: 1121,
                                min: 1,
                                max: 1,
                                chance: 60.0,
                            },
                            DropItemEntry {
                                item_id: 9999,
                                min: 1,
                                max: 1,
                                chance: 40.0,
                            },
                        ],
                    },
                ],
                spoils: vec![DropGroup {
                    overall: 100.0,
                    stream_overall: 100.0,
                    epic: false,
                    has_adena: false,
                    items: vec![DropItemEntry {
                        item_id: 1864,
                        min: 1,
                        max: 3,
                        chance: 80.0,
                    }],
                }],
            },
            RawNpcRewardInput {
                npc_id: 2,
                name_lower: "empty mob".into(),
                rewards: vec![],
                spoils: vec![],
            },
        ];
        let mut npc_base = HashMap::new();
        npc_base.insert(
            1,
            NpcBaseMeta {
                level: 1.0,
                exp_mod: 30.0,
                sp: 2.0,
                has_exact_rewards: true,
                name_lower: "gremlin".into(),
            },
        );
        npc_base.insert(
            2,
            NpcBaseMeta {
                level: 5.0,
                exp_mod: 10.0,
                sp: 1.0,
                has_exact_rewards: true,
                name_lower: "empty mob".into(),
            },
        );
        let world = StaticWorldData::with_full_data(
            1,
            items,
            meta,
            raw_rewards,
            HashMap::new(),
            npc_base,
            ExperienceTable::default(),
            HashMap::new(),
            Default::default(),
            HashMap::new(),
            HashMap::new(),
        );
        world
            .register_npc_cold(
                1,
                NpcColdRecord {
                    max_hp_mul: 2.0,
                    combat_skills: Arc::from([]),
                },
            )
            .unwrap();
        world
    }

    #[test]
    fn js_round_matches_ecmascript() {
        assert_eq!(js_round(0.5), 1.0);
        let neg_half = js_round(-0.5);
        assert_eq!(neg_half, 0.0);
        assert!(neg_half.is_sign_negative(), "Math.round(-0.5) must preserve -0.0");
        assert_eq!(js_round(-1.5), -1.0);
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
    }

    #[test]
    fn deep_blue_and_rewards_parity() {
        let world = build_test_world();
        let db = deep_blue_rule(10.0, 20.0);
        assert!(db.active);
        assert_eq!(db.level_gap, 10.0);
        assert_eq!(db.penalty_percent, 18.0);
        assert!((db.chance_multiplier - (0.82 / 3.0)).abs() < 1e-12);

        // `deepBlueRule({attackerLevels})`: the highest recorded attacker level
        // drives the penalty even when a lower-level player lands the last hit
        // (pre-cutover JS `NpcRewards` passes `dropAttackerLevels` into the rule).
        assert_eq!(deep_blue_highest_level(10.0, &[20.0]), 20.0);
        assert_eq!(deep_blue_highest_level(20.0, &[10.0, 5.0]), 20.0);
        assert_eq!(deep_blue_highest_level(10.0, &[0.0, -3.0, f64::NAN]), 10.0);
        assert_eq!(deep_blue_highest_level(0.0, &[]), 0.0);
        // NPC L10, last hitter L10, non-last attacker L20: gap 10 -> 18% penalty.
        let multi = deep_blue_rule_for_levels(10.0, 10.0, &[20.0]);
        assert!(multi.active, "non-last L20 attacker must activate Deep Blue");
        assert_eq!(multi.highest_level, 20.0);
        assert_eq!(multi.level_gap, 10.0);
        assert_eq!(multi.penalty_percent, 18.0);
        assert!((multi.chance_multiplier - (0.82 / 3.0)).abs() < 1e-12);
        // Positive control: the same last hitter alone (gap 0) stays unpenalized.
        let solo = deep_blue_rule_for_levels(10.0, 10.0, &[]);
        assert!(!solo.active);
        assert_eq!(solo.chance_multiplier, 1.0);
        // Boundary: L18 vs L10 is gap 8 (inactive); L19 is gap 9 -> 9% penalty.
        assert!(!deep_blue_rule_for_levels(10.0, 18.0, &[]).active);
        let gap9 = deep_blue_rule_for_levels(10.0, 10.0, &[19.0]);
        assert!(gap9.active);
        assert_eq!(gap9.penalty_percent, 9.0);
        assert!((gap9.chance_multiplier - (0.91 / 3.0)).abs() < 1e-12);

        let names = vec!["gremlin".to_string()];
        let spot = SpotRewardInput {
            avg_level: 1.0,
            fallback_exp: 10.0,
            fallback_sp: 2.0,
            adena_min: 5.0,
            adena_max: 10.0,
            npc_entries: &[(1, 1.0)],
            npc_names_lower: &names,
        };
        let mut rng = SliceRng::new(&[0.0; 16], 0.0);
        assert_eq!(resolve_reward_ordinal(&world, &spot, 2, &mut rng), Some(1));
        assert_eq!(rng.used(), 0, "empty defeated row must not consume RNG");

        let prog = progression_for_fight(&world, &spot, 1, &mut rng);
        assert!(prog.exact);
        assert_eq!(prog.exp, 60.0); // 1^2 * 30 * 2.0
        assert_eq!(prog.sp, 4.0); // 2 * 2.0

        let rates = RateProfile::default();
        let rolled = roll_rewards_for_fight(&world, &spot, 1.0, 1, usize::MAX, &rates, &mut rng).unwrap();
        assert_eq!(rolled.adena, 7);
        assert_eq!(rolled.items.len(), 1);
        assert_eq!(rolled.items[0].self_id, 1121);
        assert!(!rolled.items[0].stackable);

        let spoils = roll_spoil_for_fight(&world, &spot, 1.0, 1, usize::MAX, &rates, &mut rng);
        assert_eq!(spoils.len(), 1);
        assert_eq!(spoils[0].self_id, 1864);
        assert!(spoils[0].stackable);

        let kills = [ColdKillSpec {
            npc_self_id: 1,
            overhit: OverhitInput {
                eligible: true,
                overhit_damage: 10.0,
                target_max_hp: 100.0,
            },
        }];
        // With rng=0.0, spoil magic success roll (floor(0*10000) > 9) fails -> 0 spoils.
        let mut rng_no_spoil = SliceRng::new(&[0.0; 32], 0.0);
        let full_no_spoil = roll_cold_kills(
            &world,
            &spot,
            &kills,
            1.0,
            &rates,
            Some(ColdSpoilerInput {
                attacker_level: 10.0,
                magic_level: 10.0,
            }),
            2,
            &mut rng_no_spoil,
        );
        assert_eq!(full_no_spoil.loot[0].spoil.len(), 0);

        // With rng=0.05, drops + spoil magic success roll (500 > 9) + spoil group all land.
        let mut rng2 = SliceRng::new(&[0.05; 32], 0.05);
        let full = roll_cold_kills(
            &world,
            &spot,
            &kills,
            1.0,
            &rates,
            Some(ColdSpoilerInput {
                attacker_level: 10.0,
                magic_level: 10.0,
            }),
            2,
            &mut rng2,
        );
        assert_eq!(full.progression[0].overhit.bonus_exp, 6.0);
        assert_eq!(full.progression[0].exp, 66.0);
        assert_eq!(full.adena, 7);
        assert_eq!(full.loot[0].drops.len(), 1);
        assert_eq!(full.loot[0].spoil.len(), 1);
    }

    #[test]
    fn mob_experience_and_spoil_success() {
        let (e1, s1) = mob_experience_rewards(100.0, 20.0, 15.0, 10.0);
        assert_eq!((e1, s1), (100.0, 20.0));
        let (e2, _) = mob_experience_rewards(100.0, 20.0, 16.0, 10.0);
        assert!((e2 - 100.0 * (5.0 / 6.0)).abs() < 1e-12);
        let oh = resolve_overhit(
            OverhitInput {
                eligible: true,
                overhit_damage: 500.0,
                target_max_hp: 100.0,
            },
            100.0,
        );
        assert_eq!(oh.bonus_ratio, 0.25);
        assert_eq!(oh.adjusted_exp, 125.0);

        let mut hi = SliceRng::new(&[0.99], 0.99);
        assert!(calc_spoil_magic_success(10.0, 10.0, 10.0, &mut hi));
        let mut lo = SliceRng::new(&[0.0], 0.0);
        assert!(!calc_spoil_magic_success(10.0, 10.0, 10.0, &mut lo));
    }

    #[test]
    fn solo_kill_experience_matches_js_rounding_order() {
        // Standard presets plus the native QA numeric-preset extension.
        assert_eq!(progression_preset_multiplier("x1"), 1.0);
        assert_eq!(progression_preset_multiplier("x10"), 10.0);
        assert_eq!(progression_preset_multiplier(" X50 "), 50.0);
        assert_eq!(progression_preset_multiplier("x5"), 5.0);
        assert_eq!(progression_preset_multiplier("banana"), 1.0);
        assert_eq!(progression_preset_multiplier("x0"), 1.0);
        assert_eq!(progression_preset_multiplier("x-2"), 1.0);

        // Gremlin 5198 at x1: 29 EXP / 2 SP.
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0),
            (29, 2)
        );
        // x50 preset * expRate 2.0 = x100.
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 1.0, 1.0, 100.0, 100.0, 1.0),
            (2900, 200)
        );

        // Level-20 killer vs level-1 Gremlin: gapFactor (5/6)^14 = 0.0778...
        // The solo share rounds first: round(29 * 0.0778) = 2 EXP, round(2 * 0.0778) = 0 SP.
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 20.0, 1.0, 1.0, 1.0, 1.0),
            (2, 0)
        );
        // Then the rate multiplies the rounded share: 2 * 100 = 200 (not 226).
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 20.0, 1.0, 100.0, 100.0, 1.0),
            (200, 0)
        );

        // Grade penalty expMul 0.22 applies after rates: round(29 * 1 * 0.22) = 6.
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.22),
            (6, 2)
        );

        // C4 acquired EXP coefficient is level-squared: data/Npcs stores the
        // per-level coefficient, not the final reward.
        assert_eq!(calc_acquired_exp(1, 29.0), 29.0);
        assert!((calc_acquired_exp(41, 1.251041046996) - 2103.0).abs() < 1e-9);
        assert!((calc_acquired_exp(45, 1.28987654321) - 2612.0).abs() < 1e-9);
        // A level-20 mob with reward coefficient 100 grants 40000 base EXP.
        assert_eq!(
            solo_kill_experience(
                calc_acquired_exp(20, 100.0),
                10.0,
                20.0,
                20.0,
                1.0,
                1.0,
                1.0
            ),
            (40_000, 10)
        );
        // Real Blade Stakato (794): level 41, reward exp 1.251041046996, sp 137.
        // Equal-level killer: 2103 EXP / 137 SP. Level-78 killer (gap 37):
        // share rounds first -> round(2103*(5/6)^32)=6 EXP, round(137*(5/6)^32)=0 SP.
        let stakato_exp = calc_acquired_exp(41, 1.251041046996);
        assert_eq!(
            solo_kill_experience(stakato_exp, 137.0, 41.0, 41.0, 1.0, 1.0, 1.0),
            (2103, 137)
        );
        assert_eq!(
            solo_kill_experience(stakato_exp, 137.0, 78.0, 41.0, 1.0, 1.0, 1.0),
            (6, 0)
        );
    }

    #[test]
    fn combat_hits_and_cold_mob_action() {
        let att = CombatView {
            p_atk: 100.0,
            p_atk_rnd: 10.0,
            m_atk: 200.0,
            p_def: 100.0,
            m_def: 100.0,
            crit_rate: 80.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            m_crit_rate: 40.0,
            dex: 30.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
        };
        let def = CombatView {
            p_atk: 50.0,
            p_atk_rnd: 10.0,
            m_atk: 50.0,
            p_def: 100.0,
            m_def: 100.0,
            crit_rate: 40.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            m_crit_rate: 40.0,
            dex: 30.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
        };
        let mut rng = SliceRng::new(&[0.5, 0.5], 0.5);
        let hit = melee(&att, &def, false, true, false, 1.0, 0.0, &mut rng);
        assert_eq!(hit.shield, SHIELD_DEFENSE_FAILED);
        assert!(!hit.critical);
        assert_eq!(hit.damage, 70.0);

        let mut rng_sk = SliceRng::new(&[0.5], 0.5);
        let p_sk = physical_skill(&att, &def, 100.0, false, false, true, false, 0.0, 1.0, &mut rng_sk);
        assert_eq!(p_sk.damage, 140.0);

        let em = expected_melee(&att, &def, false, true, false, 1.0, 1.0);
        assert!(em > 70.0);
        let ep = expected_physical_skill(&att, &def, 100.0, false, false, true, false, 0.0, 1.0, 1.0);
        assert!((ep - 140.0).abs() < 1e-9);
        let emg = expected_magic_skill(&att, &def, 50.0, false, false, 1.0);
        assert!(emg > 0.0);
        assert_eq!(normal_attack_ms(300.0, false), 470000.0 / 300.0);
        assert_eq!(mob_attack_ms(300.0, false), 470000.0 / 300.0);
        assert_eq!(melee_reflection(100.0, 10.0, 500.0, false).reflected, 10.0);
        assert_eq!(melee_reflection(100.0, 10.0, 500.0, true).reflected, 0.0);

        let nuke = NpcCombatSkill {
            self_id: 4001,
            level: 1,
            target_kind: SKILL_TARGET_ENEMY,
            category: SKILL_CAT_DAMAGE,
            flags: NPC_SKILL_FLAG_SPELL,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp: 10.0,
            power: 50.0,
            hit_time_ms: 1500.0,
            reuse_ms: 4000.0,
            distance: 600.0,
            raw_distance: 600.0,
            duration_ms: 0.0,
            magic_level: 40.0,
            level_depend: 0.0,
            eff_level_depend: 2.0,
            base_land_rate: 80.0,
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            effect_name: String::new(),
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        };
        assert!(!melee_only(40.0, CHOICE_AI_NONE, &[nuke.clone()]));
        assert_eq!(reach_of(40.0, CHOICE_AI_NONE, &[nuke.clone()]), 600.0);

        let mix = action_mix(
            &ActionMixInput {
                mob: att,
                defender: def,
                mob_accur: 80.0,
                defender_evasion: 80.0,
                defender_max_hp: 1000.0,
                defender_level: 40.0,
                reflect_dam: 0.0,
                mob_level: 40.0,
                mob_pack: 1.0,
                mob_atk_spd: 300.0,
                mob_cast_spd: 333.0,
                mob_atk_radius: 40.0,
                mob_is_bow: false,
                mob_wpn_vuln_idx: 0,
                mob_explicit_ai: CHOICE_AI_NONE,
                defender_has_m_def: true,
                defender_vulns: [1.0; 9],
            },
            &[nuke.clone()],
        );
        assert!(mix.spell_share > 0.0 && mix.per_second > 0.0);

        // Missing profile.mDef must exclude spells even when CombatantView defaults m_def to 1.0.
        let mut def_no_mdef = def;
        def_no_mdef.m_def = 1.0;
        let mix_no_mdef = action_mix(
            &ActionMixInput {
                mob: att,
                defender: def_no_mdef,
                mob_accur: f64::NAN,
                defender_evasion: f64::NAN,
                defender_max_hp: 1000.0,
                defender_level: 40.0,
                reflect_dam: 0.0,
                mob_level: 40.0,
                mob_pack: 1.0,
                mob_atk_spd: 300.0,
                mob_cast_spd: 333.0,
                mob_atk_radius: 40.0,
                mob_is_bow: false,
                mob_wpn_vuln_idx: 0,
                mob_explicit_ai: CHOICE_AI_NONE,
                defender_has_m_def: false,
                defender_vulns: [1.0; 9],
            },
            &[nuke.clone()],
        );
        assert_eq!(mix_no_mdef.spell_share, 0.0);
        assert_eq!(mix_no_mdef.spell_per_action, 0.0);
        assert_eq!(expected_hit_chance(f64::NAN, 80.0), 1.0);
        assert_eq!(expected_hit_chance(80.0, f64::NAN), 1.0);
        let expected_80_80 = expected_hit_chance(80.0, 80.0);
        assert!((expected_80_80 - 0.9084615384615383).abs() < 1e-12);
        let rolls = [expected_80_80, expected_80_80 - 1e-7];
        let mut boundary_rng = SliceRng::new(&rolls, expected_80_80);
        assert!(!hit_succeeds(80.0, 80.0, &mut boundary_rng), "rng == hitChance must miss");
        assert!(hit_succeeds(80.0, 80.0, &mut boundary_rng), "rng < hitChance must hit");

        let poison = NpcCombatSkill {
            self_id: 4002,
            level: 1,
            target_kind: SKILL_TARGET_ENEMY,
            category: SKILL_CAT_DEBUFF,
            flags: NPC_SKILL_FLAG_SPELL | NPC_SKILL_FLAG_HAS_EFFECT | NPC_SKILL_FLAG_HAS_DOT,
            vuln_idx: 0,
            resist_stat_code: 1,
            consumed_mp: 5.0,
            power: 0.0,
            hit_time_ms: 1000.0,
            reuse_ms: 5000.0,
            distance: 400.0,
            raw_distance: 400.0,
            duration_ms: 15000.0,
            magic_level: 40.0,
            level_depend: 2.0,
            eff_level_depend: 2.0,
            base_land_rate: 80.0,
            dot_count: 5,
            dot_interval_ms: 3000.0,
            dot_damage: 25.0,
            effect_name: "poison".into(),
            resist_stat_name: "poisonResist".into(),
            vuln_stat_name: "poisonVuln".into(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        };
        let mut zero_rng = SliceRng::new(&[0.0; 8], 0.0);
        let act = cold_mob_action(
            &ColdMobActionInput {
                mob: att,
                defender: def,
                mob_accur: 80.0,
                defender_evasion: 80.0,
                defender_max_hp: 1000.0,
                defender_level: 40.0,
                reflect_dam: 0.0,
                mob_level: 40.0,
                mob_hp: 500.0,
                mob_max_hp: 500.0,
                mob_pack: 1.0,
                mob_atk_spd: 300.0,
                mob_cast_spd: 333.0,
                mob_is_bow: false,
                mob_wpn_vuln_idx: 0,
                mob_mp: 100.0,
                mob_mp_at: 0.0,
                mob_max_mp: 100.0,
                mob_rev_mp: 5.0,
                mob_last_debuff_at: f64::NEG_INFINITY,
                mob_ai_type: CHOICE_AI_MAGE,
                time: 0.0,
                impairments: TargetImpairments::default(),
                target_has_vitals: true,
                defender_vulns: [1.0; 9],
            },
            &[poison.clone()],
            |_| 0.0,
            |_| false,
            |_| Some((0.0, 1.0, Some(30.0))),
            &mut zero_rng,
        );
        assert_eq!(act.skill_kind, Some(SelectedActionKind::Debuff));
        assert!(act.effect_landed);
        assert!(act.dot_applied);
        assert_eq!(act.dot_effect_name, "poison");
        assert_eq!(act.dot_count, 5);
        assert_eq!(act.dot_damage, 25.0);

        // When read_target_resist returns None (error abort), rng must NOT be drawn again.
        let mut abort_rng = SliceRng::new(&[0.0; 8], 0.0);
        let aborted = cold_mob_action(
            &ColdMobActionInput {
                mob: att,
                defender: def,
                mob_accur: 80.0,
                defender_evasion: 80.0,
                defender_max_hp: 1000.0,
                defender_level: 40.0,
                reflect_dam: 0.0,
                mob_level: 40.0,
                mob_hp: 500.0,
                mob_max_hp: 500.0,
                mob_pack: 1.0,
                mob_atk_spd: 300.0,
                mob_cast_spd: 333.0,
                mob_is_bow: false,
                mob_wpn_vuln_idx: 0,
                mob_mp: 100.0,
                mob_mp_at: 0.0,
                mob_max_mp: 100.0,
                mob_rev_mp: 5.0,
                mob_last_debuff_at: f64::NEG_INFINITY,
                mob_ai_type: CHOICE_AI_MAGE,
                time: 0.0,
                impairments: TargetImpairments::default(),
                target_has_vitals: true,
                defender_vulns: [1.0; 9],
            },
            &[poison],
            |_| 0.0,
            |_| false,
            |_| None,
            &mut abort_rng,
        );
        assert!(!aborted.effect_landed);
        assert_eq!(abort_rng.used(), 1, "only select_skill roll should run before resist abort");

        // Verify exact C4 base-stat resist translation (CON / MEN / WIT / NONE).
        let con_ch = effect_land_chance(
            50.0, true, 100.0, 100.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0,
            RESIST_STAT_CON, Some(43.0),
        );
        let men_ch = effect_land_chance(
            50.0, true, 100.0, 100.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0,
            RESIST_STAT_MEN, Some(43.0),
        );
        let wit_ch = effect_land_chance(
            50.0, true, 100.0, 100.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0,
            RESIST_STAT_WIT, Some(43.0),
        );
        let none_ch = effect_land_chance(
            50.0, true, 100.0, 100.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0,
            RESIST_STAT_NONE, Some(43.0),
        );
        // Linear target-stat subtraction: (50 + 30 - 43) * sqrt(100)/100 * 11 = 40.7;
        // STAT_NONE stays neutral (30 - 30 = 0) -> 50 * 1.1 = 55.0.
        assert!((con_ch - 40.7).abs() < 1e-9, "CON resist mismatch: {}", con_ch);
        assert!((men_ch - 40.7).abs() < 1e-9, "MEN resist mismatch: {}", men_ch);
        assert!((wit_ch - 40.7).abs() < 1e-9, "WIT resist mismatch: {}", wit_ch);
        assert!((none_ch - 55.0).abs() < 1e-9, "NONE resist mismatch: {}", none_ch);

        // levelDepend: explicit 0 disables the level penalty; missing/non-finite
        // still resolves to the C4 default 2; explicit 2 applies the penalty.
        let zero_dep = effect_land_chance(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 50.0, 0.0, 0.0, 1.0,
            RESIST_STAT_NONE, None,
        );
        let two_dep = effect_land_chance(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 50.0, 0.0, 2.0, 1.0,
            RESIST_STAT_NONE, None,
        );
        let nan_dep = effect_land_chance(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 50.0, 0.0, f64::NAN, 1.0,
            RESIST_STAT_NONE, None,
        );
        assert!((zero_dep - 50.0).abs() < 1e-9, "explicit levelDepend 0 got {zero_dep}");
        assert!((two_dep - 36.0).abs() < 1e-9, "levelDepend 2 got {two_dep}");
        assert!((nan_dep - two_dep).abs() < 1e-9, "non-finite levelDepend must default to 2, got {nan_dep}");

        let mut fast = FastRng::from_seed(42);
        let v = fast.next_f64();
        assert!((0.0..1.0).contains(&v));
        let _ = CHOICE_AI_FIGHTER;
    }

    #[test]
    fn expected_rewards_and_derive_damage_skills() {
        let world = build_test_world();
        let rates = RateProfile::default();
        let npc_ev = crate::rewards::expected_npc_reward(&world, 0, 1.0, 1.0, &rates);
        // Group 0: 70% * avg(7, 10) = 0.7 * 8.5 = 5.95 adena
        assert!((npc_ev.adena - 5.95).abs() < 1e-12);
        // Group 1: 50% * (60/100) * 1 * npc_buy_price(100)=50 => 15.0 drop value (quest 9999 = 0)
        assert!((npc_ev.drop - 15.0).abs() < 1e-12);
        // Spoil: 80% * avg(1, 3) * 50 = 0.8 * 2.0 * 50 = 80.0
        assert!((npc_ev.spoil - 80.0).abs() < 1e-12);

        let spot_ev = crate::rewards::expected_spot_value(
            &[crate::rewards::SpotExpectedEntry {
                reward_ordinal: 0,
                npc_level: 1.0,
                count: 1.0,
            }],
            50.0,
            1.0,
            Some(10.0),
            10.0,
            &rates,
            |ord, lv| crate::rewards::expected_npc_reward(&world, ord, lv, 1.0, &rates),
        )
        .unwrap();
        assert!((spot_ev.adena - 5.95).abs() < 1e-12);
        assert!(spot_ev.spoil > 79.0 && spot_ev.spoil <= 80.0);

        // Spell flagged with BLOW must NOT set blow=true in derive_damage_skills.
        let spell_blow = NpcCombatSkill {
            self_id: 4003,
            level: 1,
            target_kind: SKILL_TARGET_ENEMY,
            category: SKILL_CAT_DAMAGE,
            flags: NPC_SKILL_FLAG_SPELL | NPC_SKILL_FLAG_BLOW,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp: 10.0,
            power: 50.0,
            hit_time_ms: 1500.0,
            reuse_ms: 4000.0,
            distance: 600.0,
            raw_distance: 600.0,
            duration_ms: 0.0,
            magic_level: 40.0,
            level_depend: 0.0,
            eff_level_depend: 2.0,
            base_land_rate: 80.0,
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            effect_name: String::new(),
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        };
        let (melee_only_flag, dmg, raw_hits) = crate::mob_action::derive_damage_skills(
            &[spell_blow],
            333.0,
            300.0,
            40.0,
            CHOICE_AI_NONE,
            0,
        );
        assert!(!melee_only_flag);
        assert_eq!(dmg.len(), 1);
        assert!(dmg[0].spell && !dmg[0].blow);
        assert_eq!(raw_hits, vec![1500.0]);
    }

    #[test]
    fn duplicate_self_id_empty_first_and_override_isolation() {
        let mut items = HashMap::new();
        let mut meta = HashMap::new();
        for (id, st) in [(57, true), (1864, true)] {
            let (t, m) = make_item(id, st, false);
            items.insert(id, t);
            meta.insert(id, m);
        }
        // Duplicate selfId 993001: Row 0 is empty, Row 1 has 500 Adena + Stem with custom name.
        // Duplicate selfId 993005: Row 2 has Stem without override, Row 3 has Stem WITH override.
        let raw_rewards = vec![
            RawNpcRewardInput {
                npc_id: 993001,
                name_lower: "dup mob".into(),
                rewards: vec![],
                spoils: vec![],
            },
            RawNpcRewardInput {
                npc_id: 993001,
                name_lower: "dup mob".into(),
                rewards: vec![DropGroup {
                    overall: 100.0,
                    stream_overall: 100.0,
                    epic: false,
                    has_adena: true,
                    items: vec![DropItemEntry {
                        item_id: ADENA_ITEM_ID,
                        min: 500,
                        max: 500,
                        chance: 100.0,
                    }],
                }],
                spoils: vec![],
            },
            RawNpcRewardInput {
                npc_id: 993005,
                name_lower: "override mob".into(),
                rewards: vec![DropGroup {
                    overall: 100.0,
                    stream_overall: 100.0,
                    epic: false,
                    has_adena: false,
                    items: vec![DropItemEntry {
                        item_id: 1864,
                        min: 1,
                        max: 1,
                        chance: 100.0,
                    }],
                }],
                spoils: vec![],
            },
            RawNpcRewardInput {
                npc_id: 993005,
                name_lower: "override mob".into(),
                rewards: vec![DropGroup {
                    overall: 100.0,
                    stream_overall: 100.0,
                    epic: false,
                    has_adena: false,
                    items: vec![DropItemEntry {
                        item_id: 1864,
                        min: 1,
                        max: 1,
                        chance: 100.0,
                    }],
                }],
                spoils: vec![],
            },
        ];
        let mut overrides = HashMap::new();
        // Attach override ONLY to ordinal 3 (Row 3), never ordinal 2 (Row 2).
        overrides.insert(drop_name_override_key(3, false, 0, 0).unwrap(), "BLEED_NAME".into());
        let world = StaticWorldData::with_full_data(
            2,
            items,
            meta,
            raw_rewards,
            overrides,
            HashMap::new(),
            ExperienceTable::default(),
            HashMap::new(),
            Default::default(),
            HashMap::new(),
            HashMap::new(),
        );
        let rates = RateProfile::default();
        let mut rng = SliceRng::new(&[0.0; 16], 0.0);

        // Name-only spot resolves to ordinal 1 (non-empty duplicate) and yields 500 Adena.
        let dup_names = vec!["dup mob".to_string()];
        let dup_spot = SpotRewardInput {
            avg_level: 10.0,
            fallback_exp: 0.0,
            fallback_sp: 0.0,
            adena_min: 0.0,
            adena_max: 0.0,
            npc_entries: &[],
            npc_names_lower: &dup_names,
        };
        assert_eq!(resolve_reward_ordinal(&world, &dup_spot, 0, &mut rng), Some(1));
        let rolled = roll_rewards_for_fight(&world, &dup_spot, 10.0, 0, usize::MAX, &rates, &mut rng).unwrap();
        assert_eq!(rolled.adena, 500);

        // ID lookup for 993005 resolves to ordinal 2 (first-match-wins) and must NOT inherit ordinal 3's override.
        let ov_spot = SpotRewardInput {
            avg_level: 10.0,
            fallback_exp: 0.0,
            fallback_sp: 0.0,
            adena_min: 0.0,
            adena_max: 0.0,
            npc_entries: &[(993005, 1.0)],
            npc_names_lower: &[],
        };
        let rolled_ov = roll_rewards_for_fight(&world, &ov_spot, 10.0, 993005, usize::MAX, &rates, &mut rng).unwrap();
        assert_eq!(rolled_ov.items.len(), 1);
        assert_eq!(rolled_ov.items[0].name, "Test Item 1864");
    }
}
