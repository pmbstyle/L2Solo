//! Regression tests for C4 quest reward values in `l2-quest-core`.
//! Covers TON14/L2Solo issues 218 (first/second profession quest rewards, Q003, Q011).

use l2_quest_core::declarative::QuestStatus;
use l2_quest_core::class_transfer_marks;
use l2_quest_core::scripted::{self, QuestAction, ScriptedContext};
use l2_quest_core::second_prof::{self, HStepSpec, SecondProfAction, SecondProfContext};

struct FirstProfCase {
    quest: i32,
    target_class: i32,
    final_npc: i32,
    class_id: i32,
    cond: i32,
    items: &'static [(i32, i64)],
    sp: i64,
}

fn scripted_context(cond: i32, class_id: i32, items: &[(i32, i64)]) -> ScriptedContext {
    let mut ctx = ScriptedContext {
        status: QuestStatus::Started,
        level: 40,
        class_id,
        ..Default::default()
    };
    ctx.variables.insert("cond".to_string(), cond);
    for &(id, count) in items {
        ctx.item_counts.insert(id, count);
    }
    ctx
}

fn run_scripted_talk(quest: i32, ctx: &ScriptedContext, npc_id: i32) -> Vec<QuestAction> {
    let mut rng = || 0.5_f64;
    scripted::on_talk(quest, ctx, npc_id, &mut rng).actions
}

fn has_reward(actions: &[QuestAction], exp: i64, sp: i64) -> bool {
    actions.iter().any(|action| {
        matches!(action, QuestAction::RewardExpSp { exp: got_exp, sp: got_sp } if *got_exp == exp && *got_sp == sp)
    })
}

fn has_first_prof_award(actions: &[QuestAction]) -> bool {
    actions
        .iter()
        .any(|action| matches!(action, QuestAction::AwardFirstProfession { .. }))
}

#[test]
fn first_profession_quests_award_c4_exp_and_sp() {
    // C4 first-profession completion rewards: 3200 EXP plus class-path SP.
    let cases: &[FirstProfCase] = &[
        FirstProfCase { quest: 401, target_class: 1, final_npc: 7010, class_id: 0, cond: 5, items: &[(1142, 1), (1144, 20)], sp: 1500 },
        FirstProfCase { quest: 403, target_class: 7, final_npc: 7379, class_id: 0, cond: 4, items: &[(1186, 1), (1187, 1), (1188, 1), (1189, 1)], sp: 1130 },
        FirstProfCase { quest: 404, target_class: 11, final_npc: 7391, class_id: 10, cond: 12, items: &[(1282, 1), (1285, 1), (1288, 1), (1291, 1)], sp: 2020 },
        FirstProfCase { quest: 405, target_class: 15, final_npc: 7022, class_id: 10, cond: 5, items: &[(1192, 1), (1200, 1)], sp: 5610 },
        FirstProfCase { quest: 406, target_class: 19, final_npc: 7327, class_id: 18, cond: 6, items: &[(1203, 1)], sp: 2280 },
        FirstProfCase { quest: 407, target_class: 22, final_npc: 7328, class_id: 18, cond: 5, items: &[(1216, 1)], sp: 1000 },
        FirstProfCase { quest: 408, target_class: 26, final_npc: 7414, class_id: 25, cond: 8, items: &[(1220, 1), (1221, 1), (1226, 1), (1229, 1)], sp: 1890 },
        FirstProfCase { quest: 409, target_class: 29, final_npc: 7293, class_id: 25, cond: 8, items: &[(1232, 1), (1233, 1), (1234, 1)], sp: 1130 },
        FirstProfCase { quest: 410, target_class: 32, final_npc: 7329, class_id: 31, cond: 7, items: &[(1243, 1)], sp: 3050 },
        FirstProfCase { quest: 411, target_class: 35, final_npc: 7416, class_id: 31, cond: 6, items: &[(1251, 1)], sp: 3930 },
        FirstProfCase { quest: 412, target_class: 39, final_npc: 7421, class_id: 38, cond: 8, items: &[(1253, 1), (1254, 1), (1255, 1), (1256, 1)], sp: 1650 },
        FirstProfCase { quest: 413, target_class: 42, final_npc: 7330, class_id: 38, cond: 6, items: &[(1265, 1), (1269, 1)], sp: 3120 },
        FirstProfCase { quest: 414, target_class: 45, final_npc: 7501, class_id: 44, cond: 7, items: &[(1589, 1), (1591, 2)], sp: 2360 },
        FirstProfCase { quest: 415, target_class: 47, final_npc: 7501, class_id: 44, cond: 8, items: &[(1603, 1), (1613, 1), (1614, 1)], sp: 3380 },
        FirstProfCase { quest: 416, target_class: 50, final_npc: 7502, class_id: 49, cond: 8, items: &[(1630, 1)], sp: 2600 },
        FirstProfCase { quest: 417, target_class: 54, final_npc: 7316, class_id: 53, cond: 6, items: &[(1645, 1)], sp: 7080 },
        FirstProfCase { quest: 418, target_class: 56, final_npc: 7317, class_id: 53, cond: 8, items: &[(1633, 1), (1634, 1), (1641, 1)], sp: 2790 },
    ];
    assert_eq!(cases.len(), 17, "all first-profession quests except Q402");
    for case in cases {
        let ctx = scripted_context(case.cond, case.class_id, case.items);
        let actions = run_scripted_talk(case.quest, &ctx, case.final_npc);
        let expected_proof = class_transfer_marks::first_prof_proof_item(case.target_class)
            .expect("canonical 1st-profession proof item");
        assert!(
            !has_first_prof_award(&actions),
            "quest {} must grant proof item {expected_proof} without auto-promoting: {actions:?}",
            case.quest
        );
        assert!(
            actions.iter().any(|a| matches!(a, QuestAction::GiveItem { item_id, amount: 1 } if *item_id == expected_proof)),
            "quest {} did not grant expected proof item {expected_proof}: {actions:?}",
            case.quest
        );
        assert!(
            has_reward(&actions, 3200, case.sp),
            "quest {} expected 3200 EXP / {} SP, got {actions:?}",
            case.quest,
            case.sp
        );
        let rewards = actions
            .iter()
            .filter(|action| matches!(action, QuestAction::RewardExpSp { .. }))
            .count();
        assert_eq!(rewards, 1, "quest {} must emit exactly one EXP/SP reward", case.quest);
    }
}

#[test]
fn q402_path_to_knight_awards_c4_exp_sp_scaling_for_three_to_six_coins() {
    // C4 Q402 grants 3200 EXP, SP = 1500 + 1920 * (coins - 3) for 3..=6 distinct coins,
    // Sword of Ritual (1161), and Human Knight (4).
    let all_coins = [1162, 1163, 1164, 1165, 1166, 1167];
    let mut rng = || 0.5_f64;

    for (count, expected_sp) in [(3, 1500), (4, 3420), (5, 5340)] {
        let mut items = vec![(1271, 1)];
        for &coin in &all_coins[..count] {
            items.push((coin, 1));
        }
        let ctx = scripted_context(1, 0, &items);
        let talk = scripted::on_talk(402, &ctx, 7417, &mut rng);
        assert!(talk.actions.is_empty(), "Q402 with {count} coins should offer finish choice");
        assert!(
            talk.html.as_deref().is_some_and(|h| h.contains("bypass -h quest 402 finish")),
            "Q402 with {count} coins must render finish link"
        );
        let finished = scripted::on_event(402, &ctx, "finish", &mut rng).actions;
        assert!(!has_first_prof_award(&finished), "Q402 ({count} coins) must grant Sword of Ritual without auto-promoting");
        assert!(
            has_reward(&finished, 3200, expected_sp),
            "Q402 ({count} coins) expected 3200 EXP / {expected_sp} SP, got {finished:?}"
        );
        assert!(finished
            .iter()
            .any(|a| matches!(a, QuestAction::GiveItem { item_id: 1161, amount: 1 })));
    }

    // 6 distinct coins completes immediately on talk.
    let mut six_items = vec![(1271, 1)];
    for &coin in &all_coins {
        six_items.push((coin, 1));
    }
    let ctx6 = scripted_context(1, 0, &six_items);
    let actions6 = run_scripted_talk(402, &ctx6, 7417);
    assert!(!has_first_prof_award(&actions6), "Q402 (6 coins) must grant Sword of Ritual without auto-promoting");
    assert!(
        has_reward(&actions6, 3200, 7260),
        "Q402 (6 coins) expected 3200 EXP / 7260 SP, got {actions6:?}"
    );
    assert!(actions6
        .iter()
        .any(|a| matches!(a, QuestAction::GiveItem { item_id: 1161, amount: 1 })));

    // Negative control: < 3 distinct coins (even stacked duplicates) must not complete or reward.
    let ctx_dup = scripted_context(1, 0, &[(1271, 1), (1162, 5), (1163, 2)]);
    assert!(run_scripted_talk(402, &ctx_dup, 7417).is_empty());
    assert!(scripted::on_event(402, &ctx_dup, "finish", &mut rng).actions.is_empty());
}

#[test]
fn q003_awards_enchant_armor_d_scroll_instead_of_adena_and_exp() {
    let mut ctx = scripted_context(2, 0, &[(1081, 1), (1082, 1), (1083, 1)]);
    ctx.race = 2;
    let actions = run_scripted_talk(3, &ctx, 7141);
    assert!(
        actions.iter().any(|action| matches!(action, QuestAction::GiveItem { item_id: 956, amount: 1 })),
        "Q003 must award Scroll: Enchant Armor (Grade D) 956: {actions:?}"
    );
    assert!(
        !actions.iter().any(|action| matches!(action, QuestAction::RewardAdena(_))),
        "Q003 must not award Adena: {actions:?}"
    );
    assert!(
        !actions.iter().any(|action| matches!(action, QuestAction::RewardExpSp { .. })),
        "Q003 must not award EXP/SP: {actions:?}"
    );
    // Negative control: missing ritual ingredients must not award the scroll.
    let incomplete = scripted_context(2, 0, &[(1081, 1), (1082, 1)]);
    let actions = run_scripted_talk(3, &incomplete, 7141);
    assert!(!actions.iter().any(|action| matches!(action, QuestAction::GiveItem { item_id: 956, .. })));
}

#[test]
fn q011_secret_meeting_reward_matches_c4() {
    // C4 audit (issue 218) and public L2InfoHub report Q011 = 22,787 EXP;
    // the legacy script paid 79,787.
    let ctx = scripted_context(2, 0, &[(7231, 1)]);
    let mut rng = || 0.5_f64;
    let outcome = scripted::on_event(11, &ctx, "reward", &mut rng);
    assert!(
        has_reward(&outcome.actions, 22787, 0),
        "Q011 expected 22787 EXP / 0 SP, got {:?}",
        outcome.actions
    );
    assert!(outcome.actions.iter().any(|action| matches!(action, QuestAction::Exit { .. })));
}

fn second_prof_context(cond: i32, class_id: i32, npc_id: i32, items: &[(i32, i64)]) -> SecondProfContext {
    let mut ctx = SecondProfContext {
        status: QuestStatus::Started,
        level: 40,
        class_id,
        active_npc_talk_id: npc_id,
        ..Default::default()
    };
    ctx.variables.insert("cond".to_string(), cond.to_string());
    for &(id, count) in items {
        ctx.item_counts.insert(id, count);
    }
    ctx
}

fn find_hstep(actions: &[SecondProfAction]) -> &HStepSpec {
    actions
        .iter()
        .find_map(|action| match action {
            SecondProfAction::HStep(step) => Some(step),
            _ => None,
        })
        .expect("expected an HStep action")
}

#[test]
fn q215_trial_of_the_pilgrim_reward_matches_c4() {
    let ctx = second_prof_context(17, 15, 7648, &[(2722, 1)]);
    let names = (|id: i32| format!("item{id}"), |id: i32| format!("npc{id}"));
    let mut rng = || 0.5_f64;
    let outcome = second_prof::on_event(215, &ctx, "handin", &names, &mut rng);
    let step = find_hstep(&outcome.actions);
    assert_eq!(step.status, Some(QuestStatus::Completed));
    assert_eq!((step.exp, step.sp), (77382, 16000));
    assert!(step.gives.contains(&(7562, 8)), "Q215 must award 8 Dimension Diamonds");
    assert!(step.gives.contains(&(2721, 1)));
    // Negative control: an incomplete hand-in must not complete the quest.
    let incomplete = second_prof_context(17, 15, 7648, &[]);
    let outcome = second_prof::on_event(215, &incomplete, "handin", &names, &mut rng);
    assert!(outcome.actions.is_empty());
}

#[test]
fn q216_trial_of_the_guildsman_rewards_match_c4() {
    let names = (|id: i32| format!("item{id}"), |id: i32| format!("npc{id}"));
    let mut rng = || 0.5_f64;
    let items = [(3139, 7), (3122, 1)];
    // First-time/bribe branch: 8 Dimension Diamonds + 80,993 EXP + 12,250 SP.
    let bribes_ctx = second_prof_context(6, 54, 7103, &items);
    let outcome = second_prof::on_event(216, &bribes_ctx, "bribes", &names, &mut rng);
    let step = find_hstep(&outcome.actions);
    assert_eq!(step.status, Some(QuestStatus::Completed));
    assert_eq!((step.exp, step.sp), (80993, 12250));
    assert!(step.gives.contains(&(7562, 8)), "bribe branch must award 8 Dimension Diamonds");
    assert!(step.gives.contains(&(3119, 1)));
    // Normal virtues turn-in: 32,000 EXP + 3,900 SP and no Dimension Diamonds.
    let virtues_ctx = second_prof_context(6, 54, 7103, &items);
    let outcome = second_prof::on_event(216, &virtues_ctx, "virtues", &names, &mut rng);
    let step = find_hstep(&outcome.actions);
    assert_eq!(step.status, Some(QuestStatus::Completed));
    assert_eq!((step.exp, step.sp), (32000, 3900));
    assert!(!step.gives.contains(&(7562, 8)), "virtues branch must not award Diamonds");
    assert!(step.gives.contains(&(3119, 1)));
    // Negative control: missing rings/instructions must not complete the quest.
    let missing_items_ctx = second_prof_context(6, 54, 7103, &[(3139, 6), (3122, 1)]);
    let outcome = second_prof::on_event(216, &missing_items_ctx, "bribes", &names, &mut rng);
    assert!(outcome.actions.is_empty());
}
