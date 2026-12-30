//! All 36 reviewed C4 declarative low- and mid-level quest definitions
//! (formerly `src/GameServer/Quest/LowLevelDefinitions.js`).

use std::sync::OnceLock;

use crate::declarative::{
    definition_to_json, BonusRule, ChoiceOption, ConditionalReward, ConvertAllDef,
    DeclarativeQuestDef, DropAmount, DropDef, DropOutcome, ExchangeDef, HandInExtra, OwnedBonus,
    RewardChoice, RewardDef, SideDrop, StageDef, StageType, TransformRule,
};
use crate::json::JsonValue;

#[allow(clippy::too_many_arguments)]
fn collect_quest(
    id: i32,
    name: &str,
    min_level: i32,
    start_npc: i32,
    item: i32,
    count: i64,
    drops: Vec<DropDef>,
    reward: RewardDef,
    race: Option<i32>,
) -> DeclarativeQuestDef {
    let mut s0 = StageDef::empty(StageType::KillCollect);
    s0.item = Some(item);
    s0.count = Some(count);
    s0.drops = drops;

    let mut s1 = StageDef::empty(StageType::Complete);
    s1.npc = Some(start_npc);
    s1.takes = vec![(item, count)];

    DeclarativeQuestDef {
        id,
        name: name.to_owned(),
        min_level,
        start_npc,
        quit_npc: None,
        repeatable: true,
        race,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items: Vec::new(),
        beginner_reward: None,
        stages: vec![s0, s1],
        exchanges: Vec::new(),
        reward: Some(reward),
    }
}

fn threshold_outcomes(npc: i32, thresholds: &[(i32, i32)]) -> DropDef {
    let mut prev = 0i32;
    let outcomes = thresholds
        .iter()
        .map(|&(item, pct)| {
            let chance = (pct - prev) as f64 / 100.0;
            prev = pct;
            DropOutcome { item, chance }
        })
        .collect();
    DropDef {
        outcomes,
        ..DropDef::simple(npc, None, 1.0)
    }
}

fn drop_amounts(npc: i32, chance: f64, amounts: &[(i64, f64)]) -> DropDef {
    DropDef {
        amounts: amounts
            .iter()
            .map(|&(amount, ch)| DropAmount { amount, chance: ch })
            .collect(),
        ..DropDef::simple(npc, None, chance)
    }
}

fn choice_item(weight: f64, item: i32) -> RewardChoice {
    RewardChoice {
        weight,
        items: vec![(item, 1)],
        adena: 0,
        per_item_adena: Vec::new(),
        exp: 0,
        sp: 0,
    }
}

fn build_definitions() -> Vec<DeclarativeQuestDef> {
    vec![
        // 1. Q325 Grim Collector
        DeclarativeQuestDef {
            id: 325,
            name: "Grim Collector".to_owned(),
            min_level: 15,
            start_npc: 7336,
            quit_npc: Some(7434),
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: (1349..1359).collect(),
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::Talk);
                    st.npc = Some(7434);
                    st.gives = vec![(1349, 1)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Collect);
                    st.npc = Some(7434);
                    st.cashout_event = Some("sell_parts".to_owned());
                    st.quit_pays = true;
                    st.prices = vec![
                        (1350, 30),
                        (1351, 20),
                        (1352, 20),
                        (1353, 100),
                        (1354, 40),
                        (1355, 14),
                        (1356, 14),
                        (1357, 14),
                        (1358, 341),
                    ];
                    st.bonus_at = Some(11);
                    st.bonus_adena = 1629;
                    st.owned_bonuses = vec![OwnedBonus {
                        item: 1358,
                        adena: 543,
                    }];
                    st.drops = vec![
                        threshold_outcomes(26, &[(1350, 30), (1351, 50), (1352, 75)]),
                        threshold_outcomes(29, &[(1350, 30), (1351, 52), (1352, 75)]),
                        threshold_outcomes(35, &[(1353, 5), (1354, 15), (1355, 29), (1357, 79)]),
                        threshold_outcomes(42, &[(1353, 6), (1354, 19), (1356, 69), (1357, 86)]),
                        threshold_outcomes(45, &[(1353, 9), (1355, 59), (1356, 77), (1357, 97)]),
                        threshold_outcomes(51, &[(1353, 9), (1354, 59), (1355, 79), (1356, 100)]),
                        threshold_outcomes(457, &[(1350, 40), (1351, 60), (1352, 80)]),
                        threshold_outcomes(458, &[(1350, 40), (1351, 70), (1352, 100)]),
                        threshold_outcomes(
                            514,
                            &[(1353, 6), (1354, 21), (1355, 30), (1356, 31), (1357, 64)],
                        ),
                        threshold_outcomes(
                            515,
                            &[(1353, 5), (1354, 20), (1355, 31), (1356, 33), (1357, 69)],
                        ),
                    ];
                    st
                },
            ],
            exchanges: vec![
                ExchangeDef {
                    npc: 7342,
                    event: "assemble".to_owned(),
                    cond: 2,
                    label: "Assemble one skeleton (90% success)".to_owned(),
                    next: None,
                    takes: vec![(1353, 1), (1354, 1), (1355, 1), (1356, 1), (1357, 1)],
                    has_takes_field: true,
                    consume_all: Vec::new(),
                    gives: Vec::new(),
                    convert_all: None,
                    reward: Some(RewardDef {
                        choices: vec![
                            choice_item(9.0, 1358),
                            RewardChoice {
                                weight: 1.0,
                                items: Vec::new(),
                                adena: 0,
                                per_item_adena: Vec::new(),
                                exp: 0,
                                sp: 0,
                            },
                        ],
                        ..RewardDef::default()
                    }),
                },
                ExchangeDef {
                    npc: 7434,
                    event: "sell_skeletons".to_owned(),
                    cond: 2,
                    label: "Sell only complete skeletons".to_owned(),
                    next: None,
                    takes: Vec::new(),
                    has_takes_field: false,
                    consume_all: vec![1358],
                    gives: Vec::new(),
                    convert_all: None,
                    reward: Some(RewardDef {
                        adena: 543,
                        per_item_adena: vec![(1358, 341)],
                        ..RewardDef::default()
                    }),
                },
            ],
            reward: None,
        },
        // 2. Q292 Brigands Sweep
        DeclarativeQuestDef {
            id: 292,
            name: "Brigands Sweep".to_owned(),
            min_level: 5,
            start_npc: 7532,
            quit_npc: None,
            repeatable: true,
            race: Some(4),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![1483, 1484, 1485, 1486, 1487],
            beginner_reward: None,
            stages: [false, true]
                .into_iter()
                .map(|has_contract| {
                    let mut st = StageDef::empty(StageType::Collect);
                    st.npc = Some(7532);
                    st.prices = vec![(1483, 12), (1484, 36), (1485, 33)];
                    st.bonus_at = Some(10);
                    st.bonus_adena = 1000;
                    st.hand_in_extras = vec![HandInExtra {
                        item: 1487,
                        adena: 1120,
                        next: Some(1),
                    }];
                    st.drops = [322, 323, 324, 327, 528]
                        .into_iter()
                        .map(|npc| {
                            let primary = if npc == 323 {
                                1484
                            } else if npc == 528 {
                                1485
                            } else {
                                1483
                            };
                            let mut outcomes = vec![DropOutcome {
                                item: primary,
                                chance: 0.4,
                            }];
                            if !has_contract {
                                outcomes.push(DropOutcome {
                                    item: 1486,
                                    chance: 0.1,
                                });
                            }
                            DropDef {
                                outcomes,
                                ..DropDef::simple(npc, None, 1.0)
                            }
                        })
                        .collect();
                    if !has_contract {
                        st.transforms = vec![TransformRule {
                            from: 1486,
                            count: 3,
                            to: 1487,
                            amount: None,
                            consume_all: true,
                            next: Some(2),
                        }];
                    }
                    st
                })
                .collect(),
            exchanges: vec![ExchangeDef {
                npc: 7533,
                event: "sell_contract".to_owned(),
                cond: 2,
                label: "Sell the suspicious contract for 1500 Adena".to_owned(),
                next: Some(1),
                takes: vec![(1487, 1)],
                has_takes_field: true,
                consume_all: Vec::new(),
                gives: Vec::new(),
                convert_all: None,
                reward: Some(RewardDef {
                    adena: 1500,
                    ..RewardDef::default()
                }),
            }],
            reward: None,
        },
        // 3. Q296 Tarantula's Spider Silk
        DeclarativeQuestDef {
            id: 296,
            name: "Tarantula's Spider Silk".to_owned(),
            min_level: 15,
            start_npc: 7519,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: vec![1508, 1509],
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7519);
                st.prices = vec![(1493, 20)];
                st.bonus_at = Some(10);
                st.bonus_adena = 2000;
                st.drops = [394, 403, 508]
                    .into_iter()
                    .map(|npc| DropDef {
                        outcomes: vec![
                            DropOutcome {
                                item: 1494,
                                chance: 0.04,
                            },
                            DropOutcome {
                                item: 1493,
                                chance: 0.5,
                            },
                        ],
                        ..DropDef::simple(npc, None, 1.0)
                    })
                    .collect();
                st
            }],
            exchanges: vec![ExchangeDef {
                npc: 7548,
                event: "spin_silk".to_owned(),
                cond: 1,
                label: "Extract silk from all spinnerettes".to_owned(),
                next: None,
                takes: Vec::new(),
                has_takes_field: false,
                consume_all: Vec::new(),
                gives: Vec::new(),
                convert_all: Some(ConvertAllDef {
                    from: 1494,
                    to: 1493,
                    min: 15,
                    max: 24,
                }),
                reward: None,
            }],
            reward: None,
        },
        // 4. Q347 Go Get the Calculator
        DeclarativeQuestDef {
            id: 347,
            name: "Go Get the Calculator".to_owned(),
            min_level: 12,
            start_npc: 7526,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![4285],
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::Choice);
                    st.choices = vec![
                        ChoiceOption {
                            npc: 7533,
                            event: "balanki".to_owned(),
                            label: "Pay 100 Adena for information".to_owned(),
                            takes: vec![(57, 100)],
                            next: Some(2),
                            finish: false,
                            reward: None,
                        },
                        ChoiceOption {
                            npc: 7532,
                            event: "spiron".to_owned(),
                            label: "Ask about the calculator".to_owned(),
                            takes: Vec::new(),
                            next: Some(3),
                            finish: false,
                            reward: None,
                        },
                    ];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Choice);
                    st.choices = vec![ChoiceOption {
                        npc: 7532,
                        event: "spiron".to_owned(),
                        label: "Ask about the calculator".to_owned(),
                        takes: Vec::new(),
                        next: Some(4),
                        finish: false,
                        reward: None,
                    }];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Choice);
                    st.choices = vec![ChoiceOption {
                        npc: 7533,
                        event: "balanki".to_owned(),
                        label: "Pay 100 Adena for information".to_owned(),
                        takes: vec![(57, 100)],
                        next: Some(4),
                        finish: false,
                        reward: None,
                    }];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Talk);
                    st.npc = Some(7527);
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.item = Some(4286);
                    st.count = Some(10);
                    st.drops = vec![DropDef::simple(540, None, 0.5)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Deliver);
                    st.npc = Some(7527);
                    st.takes = vec![(4286, 10)];
                    st.gives = vec![(4285, 1)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Choice);
                    st.choices = vec![
                        ChoiceOption {
                            npc: 7526,
                            event: "keep_calculator".to_owned(),
                            label: "Keep the calculator".to_owned(),
                            takes: vec![(4285, 1)],
                            next: None,
                            finish: true,
                            reward: Some(RewardDef {
                                items: vec![(4393, 1)],
                                ..RewardDef::default()
                            }),
                        },
                        ChoiceOption {
                            npc: 7526,
                            event: "sell_calculator".to_owned(),
                            label: "Receive 1000 Adena".to_owned(),
                            takes: vec![(4285, 1)],
                            next: None,
                            finish: true,
                            reward: Some(RewardDef {
                                adena: 1000,
                                ..RewardDef::default()
                            }),
                        },
                    ];
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: None,
        },
        // 5. Q259 Rancher's Plea
        DeclarativeQuestDef {
            id: 259,
            name: "Rancher's Plea".to_owned(),
            min_level: 15,
            start_npc: 7497,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7497);
                st.prices = vec![(1495, 25)];
                st.bonus_at = Some(10);
                st.bonus_adena = 250;
                st.drops = vec![
                    DropDef::simple(103, Some(1495), 1.0),
                    DropDef::simple(106, Some(1495), 1.0),
                    DropDef::simple(108, Some(1495), 1.0),
                ];
                st
            }],
            exchanges: vec![
                ExchangeDef {
                    npc: 7405,
                    event: "potion".to_owned(),
                    cond: 1,
                    label: "Exchange ten skins for two healing potions".to_owned(),
                    next: None,
                    takes: vec![(1495, 10)],
                    has_takes_field: true,
                    consume_all: Vec::new(),
                    gives: vec![(1061, 2)],
                    convert_all: None,
                    reward: None,
                },
                ExchangeDef {
                    npc: 7405,
                    event: "arrows".to_owned(),
                    cond: 1,
                    label: "Exchange ten skins for 250 wooden arrows".to_owned(),
                    next: None,
                    takes: vec![(1495, 10)],
                    has_takes_field: true,
                    consume_all: Vec::new(),
                    gives: vec![(17, 250)],
                    convert_all: None,
                    reward: None,
                },
                ExchangeDef {
                    npc: 7405,
                    event: "soulshots".to_owned(),
                    cond: 1,
                    label: "Exchange ten skins for 60 soulshots (no-grade)".to_owned(),
                    next: None,
                    takes: vec![(1495, 10)],
                    has_takes_field: true,
                    consume_all: Vec::new(),
                    gives: vec![(1835, 60)],
                    convert_all: None,
                    reward: None,
                },
                ExchangeDef {
                    npc: 7405,
                    event: "spiritshots".to_owned(),
                    cond: 1,
                    label: "Exchange ten skins for 30 spiritshots (no-grade)".to_owned(),
                    next: None,
                    takes: vec![(1495, 10)],
                    has_takes_field: true,
                    consume_all: Vec::new(),
                    gives: vec![(2509, 30)],
                    convert_all: None,
                    reward: None,
                },
            ],
            reward: None,
        },
        // 6. Q316 Destroy Plague Carriers
        DeclarativeQuestDef {
            id: 316,
            name: "Destroy Plague Carriers".to_owned(),
            min_level: 18,
            start_npc: 7155,
            quit_npc: None,
            repeatable: true,
            race: Some(1),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7155);
                st.prices = vec![(1042, 30), (1043, 10000)];
                st.bonus_at = Some(10);
                st.bonus_items = vec![1042];
                st.bonus_adena = 5000;
                st.drops = vec![
                    DropDef::simple(40, Some(1042), 0.4),
                    DropDef::simple(47, Some(1042), 0.4),
                    DropDef {
                        cap: Some(1),
                        ..DropDef::simple(5020, Some(1043), 0.2)
                    },
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // 7. Q274 Skirmish with the Werewolves
        DeclarativeQuestDef {
            id: 274,
            name: "Skirmish with the Werewolves".to_owned(),
            min_level: 9,
            start_npc: 7569,
            quit_npc: None,
            repeatable: true,
            race: Some(3),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: vec![1506, 1507],
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.item = Some(1477);
                    st.count = Some(40);
                    st.drops = vec![
                        DropDef::simple(363, None, 1.0),
                        DropDef::simple(364, None, 1.0),
                    ];
                    st.side_drops = vec![SideDrop {
                        item: 1501,
                        chance: 0.06,
                    }];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Complete);
                    st.npc = Some(7569);
                    st.takes = vec![(1477, 40)];
                    st.consume_all = vec![1501];
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: Some(RewardDef {
                adena: 3500,
                per_item_adena: vec![(1501, 600)],
                ..RewardDef::default()
            }),
        },
        // 8. Q379 Fantasy Wine
        DeclarativeQuestDef {
            id: 379,
            name: "Fantasy Wine".to_owned(),
            min_level: 20,
            start_npc: 7074,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.objectives = vec![(5893, 80), (5894, 100)];
                    st.drops = vec![
                        DropDef::simple(291, Some(5893), 1.0),
                        DropDef::simple(292, Some(5894), 1.0),
                    ];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Complete);
                    st.npc = Some(7074);
                    st.takes = vec![(5893, 80), (5894, 100)];
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: Some(RewardDef {
                choices: vec![
                    choice_item(3.0, 5956),
                    choice_item(6.0, 5957),
                    choice_item(1.0, 5958),
                ],
                ..RewardDef::default()
            }),
        },
        // 9. Q362 Bard's Mandolin
        DeclarativeQuestDef {
            id: 362,
            name: "Bard's Mandolin".to_owned(),
            min_level: 15,
            start_npc: 7957,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![4316, 4317],
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::Talk);
                    st.npc = Some(7837);
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Talk);
                    st.npc = Some(7958);
                    st.gives = vec![(4316, 1)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Talk);
                    st.npc = Some(7957);
                    st.gives = vec![(4317, 1)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Talk);
                    st.npc = Some(7956);
                    st.takes = vec![(4316, 1), (4317, 1)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Complete);
                    st.npc = Some(7957);
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: Some(RewardDef {
                adena: 10000,
                items: vec![
                    (4410, 1),
                    (4411, 1),
                    (4412, 1),
                    (4413, 1),
                    (4414, 1),
                    (4415, 1),
                    (4416, 1),
                    (4417, 1),
                ],
                ..RewardDef::default()
            }),
        },
        // 10. Q266 Pleas of Pixies
        DeclarativeQuestDef {
            id: 266,
            name: "Pleas of Pixies".to_owned(),
            min_level: 3,
            start_npc: 12091,
            quit_npc: None,
            repeatable: true,
            race: Some(1),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.item = Some(1334);
                    st.count = Some(100);
                    st.drops = vec![
                        drop_amounts(525, 1.0, &[(2, 0.5), (3, 0.5)]),
                        DropDef {
                            amount: Some(2),
                            ..DropDef::simple(537, None, 1.0)
                        },
                        DropDef {
                            amount: Some(1),
                            ..DropDef::simple(530, None, 0.8)
                        },
                        drop_amounts(534, 0.6, &[(1, 1.0 / 3.0), (2, 2.0 / 3.0)]),
                    ];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Complete);
                    st.npc = Some(12091);
                    st.takes = vec![(1334, 100)];
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: Some(RewardDef {
                choices: vec![
                    RewardChoice {
                        weight: 2.0,
                        items: vec![(1337, 1), (3032, 1)],
                        adena: 0,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                    RewardChoice {
                        weight: 18.0,
                        items: vec![(1338, 1), (2176, 1)],
                        adena: 0,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                    RewardChoice {
                        weight: 25.0,
                        items: vec![(1339, 1), (1061, 1)],
                        adena: 0,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                    RewardChoice {
                        weight: 55.0,
                        items: vec![(1336, 1), (1060, 1)],
                        adena: 0,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                ],
                ..RewardDef::default()
            }),
        },
        // 11. Q263 Orc Subjugation
        DeclarativeQuestDef {
            id: 263,
            name: "Orc Subjugation".to_owned(),
            min_level: 8,
            start_npc: 7346,
            quit_npc: None,
            repeatable: true,
            race: Some(2),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7346);
                st.prices = vec![(1116, 20), (1117, 30)];
                st.bonus_at = Some(10);
                st.bonus_adena = 1000;
                st.drops = [385, 386, 387, 388]
                    .into_iter()
                    .map(|npc| DropDef::simple(npc, Some(if npc == 385 { 1116 } else { 1117 }), 0.5))
                    .collect();
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // 12. Q306 Crystals of Fire and Ice
        DeclarativeQuestDef {
            id: 306,
            name: "Crystals of Fire and Ice".to_owned(),
            min_level: 17,
            start_npc: 7004,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7004);
                st.prices = vec![(1020, 60), (1021, 60)];
                st.bonus_at = Some(10);
                st.bonus_adena = 5000;
                st.drops = vec![
                    DropDef::simple(109, Some(1020), 0.3),
                    DropDef::simple(110, Some(1021), 0.3),
                    DropDef::simple(112, Some(1020), 0.4),
                    DropDef::simple(113, Some(1021), 0.4),
                    DropDef::simple(114, Some(1020), 0.5),
                    DropDef::simple(115, Some(1021), 0.5),
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // 13. Q317 Catch the Wind
        DeclarativeQuestDef {
            id: 317,
            name: "Catch the Wind".to_owned(),
            min_level: 18,
            start_npc: 7361,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: Vec::new(),
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7361);
                st.prices = vec![(1078, 40)];
                st.bonus_at = Some(10);
                st.bonus_adena = 2988;
                st.drops = vec![
                    DropDef::simple(36, Some(1078), 0.5),
                    DropDef::simple(44, Some(1078), 0.5),
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // 14. Q261 Collector's Dream
        collect_quest(
            261,
            "Collector's Dream",
            15,
            7222,
            1087,
            8,
            vec![
                DropDef::simple(308, None, 1.0),
                DropDef::simple(460, None, 1.0),
                DropDef::simple(466, None, 1.0),
            ],
            RewardDef {
                adena: 1000,
                exp: 2000,
                ..RewardDef::default()
            },
            None,
        ),
        // 15. Q262 Trade with the Ivory Tower
        collect_quest(
            262,
            "Trade with the Ivory Tower",
            8,
            7137,
            707,
            10,
            vec![
                DropDef::simple(400, None, 0.4),
                DropDef::simple(7, None, 0.3),
            ],
            RewardDef {
                adena: 3000,
                ..RewardDef::default()
            },
            None,
        ),
        // 16. Q272 Wrath of Ancestors
        collect_quest(
            272,
            "Wrath of Ancestors",
            5,
            7572,
            1474,
            50,
            vec![
                DropDef::simple(319, None, 1.0),
                DropDef::simple(320, None, 1.0),
            ],
            RewardDef {
                adena: 1500,
                ..RewardDef::default()
            },
            Some(3),
        ),
        // 17. Q291 Revenge of the Redbonnet
        collect_quest(
            291,
            "Revenge of the Redbonnet",
            4,
            7553,
            1482,
            40,
            vec![DropDef::simple(317, None, 1.0)],
            RewardDef {
                choices: vec![
                    choice_item(3.0, 1502),
                    choice_item(18.0, 1503),
                    choice_item(25.0, 1504),
                    RewardChoice {
                        weight: 54.0,
                        items: vec![(1505, 1), (736, 1)],
                        adena: 0,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                ],
                ..RewardDef::default()
            },
            None,
        ),
        // 18. Q294 Covert Business
        collect_quest(
            294,
            "Covert Business",
            10,
            7534,
            1491,
            100,
            vec![
                drop_amounts(370, 1.0, &[(2, 0.3), (3, 0.2), (4, 0.2), (1, 0.3)]),
                drop_amounts(480, 1.0, &[(2, 0.3), (3, 0.3), (1, 0.4)]),
            ],
            RewardDef {
                sp: 600,
                if_owned: Some(ConditionalReward {
                    item: 1508,
                    yes: Box::new(RewardDef {
                        adena: 2400,
                        ..RewardDef::default()
                    }),
                    no: Box::new(RewardDef {
                        items: vec![(1508, 1)],
                        ..RewardDef::default()
                    }),
                }),
                ..RewardDef::default()
            },
            Some(4),
        ),
        // 19. Q258 Bring Wolf Pelts
        collect_quest(
            258,
            "Bring Wolf Pelts",
            3,
            7001,
            702,
            40,
            vec![
                DropDef::simple(120, None, 1.0),
                DropDef::simple(442, None, 1.0),
            ],
            RewardDef {
                choices: vec![
                    choice_item(1.0, 390),
                    choice_item(5.0, 29),
                    choice_item(3.0, 22),
                    choice_item(4.0, 1119),
                    choice_item(3.0, 426),
                ],
                ..RewardDef::default()
            },
            None,
        ),
        // 20. Q264 Keen Claws
        collect_quest(
            264,
            "Keen Claws",
            3,
            7136,
            1367,
            50,
            vec![
                drop_amounts(3, 1.0, &[(2, 0.5), (4, 0.5)]),
                drop_amounts(456, 1.0, &[(1, 0.5), (2, 0.5)]),
            ],
            RewardDef {
                choices: vec![
                    choice_item(1.0, 4633),
                    RewardChoice {
                        weight: 1.0,
                        items: Vec::new(),
                        adena: 2000,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                    choice_item(3.0, 5140),
                    RewardChoice {
                        weight: 3.0,
                        items: vec![(735, 1)],
                        adena: 50,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                    choice_item(3.0, 737),
                    choice_item(3.0, 734),
                    RewardChoice {
                        weight: 3.0,
                        items: vec![(35, 1)],
                        adena: 50,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                ],
                ..RewardDef::default()
            },
            None,
        ),
        // 21. Q271 Proof of Valor
        collect_quest(
            271,
            "Proof of Valor",
            4,
            7577,
            1473,
            50,
            vec![drop_amounts(475, 1.0, &[(2, 0.25), (1, 0.75)])],
            RewardDef {
                choices: vec![
                    RewardChoice {
                        weight: 14.0,
                        items: vec![(1507, 1), (1061, 10)],
                        adena: 0,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                    choice_item(86.0, 1506),
                ],
                ..RewardDef::default()
            },
            Some(3),
        ),
        // 22. Q277 Gatekeeper's Offering
        collect_quest(
            277,
            "Gatekeeper's Offering",
            15,
            7576,
            1572,
            20,
            vec![DropDef::simple(333, None, 0.5)],
            RewardDef {
                items: vec![(1658, 2)],
                ..RewardDef::default()
            },
            None,
        ),
        // 23. Q295 Dreaming of the Skies
        collect_quest(
            295,
            "Dreaming of the Skies",
            11,
            7536,
            1492,
            50,
            vec![drop_amounts(153, 1.0, &[(1, 0.74), (2, 0.26)])],
            RewardDef {
                sp: 500,
                if_owned: Some(ConditionalReward {
                    item: 1509,
                    yes: Box::new(RewardDef {
                        adena: 2400,
                        ..RewardDef::default()
                    }),
                    no: Box::new(RewardDef {
                        items: vec![(1509, 1)],
                        ..RewardDef::default()
                    }),
                }),
                ..RewardDef::default()
            },
            None,
        ),
        // 24. Q297 Gatekeeper's Favor
        collect_quest(
            297,
            "Gatekeeper's Favor",
            15,
            7540,
            1573,
            20,
            vec![DropDef::simple(521, None, 0.5)],
            RewardDef {
                items: vec![(1659, 2)],
                ..RewardDef::default()
            },
            None,
        ),
        // 25. Q303 Collect Arrowheads
        collect_quest(
            303,
            "Collect Arrowheads",
            10,
            7029,
            963,
            10,
            vec![DropDef::simple(361, None, 0.4)],
            RewardDef {
                adena: 1000,
                exp: 2000,
                ..RewardDef::default()
            },
            None,
        ),
        // 26. Q313 Collect Spores
        collect_quest(
            313,
            "Collect Spores",
            8,
            7150,
            1118,
            10,
            vec![DropDef::simple(509, None, 0.4)],
            RewardDef {
                adena: 3500,
                ..RewardDef::default()
            },
            None,
        ),
        // 27. Q319 Scent of Death
        collect_quest(
            319,
            "Scent of Death",
            11,
            7138,
            1045,
            5,
            vec![
                DropDef::simple(15, None, 0.2),
                DropDef::simple(20, None, 0.2),
            ],
            RewardDef {
                adena: 3350,
                items: vec![(1060, 1)],
                ..RewardDef::default()
            },
            None,
        ),
        // 28. Q320 Bones Tell the Future
        collect_quest(
            320,
            "Bones Tell the Future",
            10,
            7359,
            809,
            10,
            vec![
                DropDef::simple(517, None, 0.18),
                DropDef::simple(518, None, 0.2),
            ],
            RewardDef {
                adena: 8470,
                ..RewardDef::default()
            },
            Some(2),
        ),
        // 29. Q324 Sweetest Venom
        collect_quest(
            324,
            "Sweetest Venom",
            18,
            7351,
            1077,
            10,
            vec![
                DropDef::simple(34, None, 0.22),
                DropDef::simple(38, None, 0.23),
                DropDef::simple(43, None, 0.25),
            ],
            RewardDef {
                adena: 5810,
                ..RewardDef::default()
            },
            None,
        ),
        // 30. Q341 Hunting for Wild Beasts
        collect_quest(
            341,
            "Hunting for Wild Beasts",
            20,
            7078,
            4259,
            20,
            vec![
                DropDef::simple(21, None, 0.5),
                DropDef::simple(203, None, 0.9),
                DropDef::simple(310, None, 0.5),
                DropDef::simple(335, None, 0.7),
            ],
            RewardDef {
                adena: 3710,
                ..RewardDef::default()
            },
            None,
        ),
        // 31. Q298 Lizardmen's Conspiracy
        DeclarativeQuestDef {
            id: 298,
            name: "Lizardmen's Conspiracy".to_owned(),
            min_level: 25,
            start_npc: 7333,
            quit_npc: None,
            repeatable: false,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: vec![(7182, 1)],
            quest_items: vec![7182, 7183, 7184],
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::Deliver);
                    st.npc = Some(7344);
                    st.takes = vec![(7182, 1)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.objectives = vec![(7183, 50), (7184, 50)];
                    st.drops = vec![
                        DropDef::simple(922, Some(7183), 1.0),
                        DropDef::simple(923, Some(7183), 1.0),
                        DropDef::simple(924, Some(7183), 1.0),
                        DropDef::simple(925, Some(7184), 1.0),
                        DropDef::simple(926, Some(7184), 1.0),
                        DropDef::simple(927, Some(7184), 0.4),
                    ];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Complete);
                    st.npc = Some(7344);
                    st.takes = vec![(7183, 50), (7184, 50)];
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: Some(RewardDef {
                sp: 42000,
                ..RewardDef::default()
            }),
        },
        // 32. Q369 Collector of Jewels
        DeclarativeQuestDef {
            id: 369,
            name: "Collector of Jewels".to_owned(),
            min_level: 25,
            start_npc: 7376,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![5882, 5883],
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.objectives = vec![(5882, 50), (5883, 50)];
                    st.drops = vec![
                        DropDef::simple(747, Some(5883), 0.85),
                        DropDef::simple(619, Some(5883), 0.73),
                        DropDef::simple(616, Some(5883), 0.6),
                        DropDef::simple(749, Some(5882), 0.85),
                        DropDef::simple(612, Some(5882), 0.77),
                        DropDef::simple(609, Some(5882), 0.77),
                    ];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Choice);
                    st.choices = vec![ChoiceOption {
                        npc: 7376,
                        event: "sell_shards".to_owned(),
                        label: "Hand over the full crates".to_owned(),
                        takes: vec![(5882, 50), (5883, 50)],
                        next: Some(3),
                        finish: false,
                        reward: Some(RewardDef {
                            adena: 12500,
                            ..RewardDef::default()
                        }),
                    }];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.objectives = vec![(5882, 200), (5883, 200)];
                    st.drops = vec![
                        DropDef::simple(747, Some(5883), 0.85),
                        DropDef::simple(619, Some(5883), 0.73),
                        DropDef::simple(616, Some(5883), 0.6),
                        DropDef::simple(749, Some(5882), 0.85),
                        DropDef::simple(612, Some(5882), 0.77),
                        DropDef::simple(609, Some(5882), 0.77),
                    ];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Complete);
                    st.npc = Some(7376);
                    st.takes = vec![(5882, 200), (5883, 200)];
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: Some(RewardDef {
                adena: 63500,
                ..RewardDef::default()
            }),
        },
        // 33. Q326 Vanquish Remnants
        DeclarativeQuestDef {
            id: 326,
            name: "Vanquish Remnants".to_owned(),
            min_level: 21,
            start_npc: 7435,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![1359, 1360, 1361],
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7435);
                st.prices = vec![(1359, 60), (1360, 65), (1361, 70)];
                st.drops = vec![
                    DropDef::simple(53, Some(1359), 0.25),
                    DropDef::simple(437, Some(1359), 0.25),
                    DropDef::simple(58, Some(1359), 0.25),
                    DropDef::simple(61, Some(1360), 0.25),
                    DropDef::simple(63, Some(1360), 0.25),
                    DropDef::simple(436, Some(1360), 0.25),
                    DropDef::simple(439, Some(1360), 0.25),
                    DropDef::simple(438, Some(1361), 0.35),
                    DropDef::simple(66, Some(1361), 0.25),
                ];
                st.bonuses = vec![BonusRule {
                    items: vec![1359, 1360, 1361],
                    at: 100,
                    adena: 0,
                    give: vec![(1369, 1)],
                    only_if_missing: true,
                    and: None,
                }];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // 34. Q328 Sense For Business
        DeclarativeQuestDef {
            id: 328,
            name: "Sense For Business".to_owned(),
            min_level: 21,
            start_npc: 7436,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![1347, 1366, 1348],
            beginner_reward: None,
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7436);
                st.prices = vec![(1347, 30), (1366, 2000), (1348, 75)];
                st.drops = vec![
                    DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1347, chance: 0.5 },
                            DropOutcome { item: 1366, chance: 0.01 },
                        ],
                        ..DropDef::simple(55, None, 1.0)
                    },
                    DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1347, chance: 0.54 },
                            DropOutcome { item: 1366, chance: 0.01 },
                        ],
                        ..DropDef::simple(59, None, 1.0)
                    },
                    DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1347, chance: 0.67 },
                            DropOutcome { item: 1366, chance: 0.02 },
                        ],
                        ..DropDef::simple(67, None, 1.0)
                    },
                    DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1347, chance: 0.72 },
                            DropOutcome { item: 1366, chance: 0.02 },
                        ],
                        ..DropDef::simple(68, None, 1.0)
                    },
                    DropDef::simple(70, Some(1348), 0.5),
                    DropDef::simple(72, Some(1348), 0.53),
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // 35. Q370 A Wiseman Sows Seeds
        DeclarativeQuestDef {
            id: 370,
            name: "A Wiseman Sows Seeds".to_owned(),
            min_level: 28,
            start_npc: 7612,
            quit_npc: None,
            repeatable: false,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![5917, 5918, 5919, 5920],
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.objectives = vec![(5917, 1), (5918, 1), (5919, 1), (5920, 1)];
                    st.keep_dropping = true;
                    st.drops = [82, 84, 86, 89, 90]
                        .into_iter()
                        .map(|npc| DropDef {
                            outcomes: vec![
                                DropOutcome { item: 5917, chance: 0.14 },
                                DropOutcome { item: 5918, chance: 0.14 },
                                DropOutcome { item: 5919, chance: 0.14 },
                                DropOutcome { item: 5920, chance: 0.14 },
                            ],
                            ..DropDef::simple(npc, None, 1.0)
                        })
                        .collect();
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Deliver);
                    st.npc = Some(7612);
                    st.takes = vec![(5917, 1), (5918, 1), (5919, 1), (5920, 1)];
                    st.gives = vec![(57, 3600)];
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: None,
        },
        // 36. Q380 Bring Out the Flavour of Ingredients
        DeclarativeQuestDef {
            id: 380,
            name: "Bring Out the Flavour of Ingredients".to_owned(),
            min_level: 24,
            start_npc: 7069,
            quit_npc: None,
            repeatable: false,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![5895, 5896, 5897],
            beginner_reward: None,
            stages: vec![
                {
                    let mut st = StageDef::empty(StageType::KillCollect);
                    st.objectives = vec![(5895, 4), (5896, 20), (5897, 10)];
                    st.drops = vec![
                        DropDef::simple(205, Some(5895), 0.1),
                        DropDef::simple(206, Some(5896), 0.5),
                        DropDef::simple(225, Some(5897), 0.5),
                    ];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Deliver);
                    st.npc = Some(7069);
                    st.takes = vec![(5895, 4), (5896, 20), (5897, 10), (1831, 2)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Deliver);
                    st.npc = Some(7069);
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Deliver);
                    st.npc = Some(7069);
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Deliver);
                    st.npc = Some(7069);
                    st.gives = vec![(5960, 1)];
                    st
                },
                {
                    let mut st = StageDef::empty(StageType::Complete);
                    st.npc = Some(7069);
                    st
                },
            ],
            exchanges: Vec::new(),
            reward: Some(RewardDef {
                choices: vec![
                    choice_item(55.0, 5959),
                    RewardChoice {
                        weight: 45.0,
                        items: Vec::new(),
                        adena: 0,
                        per_item_adena: Vec::new(),
                        exp: 0,
                        sp: 0,
                    },
                ],
                ..RewardDef::default()
            }),
        },
    ]
}

static DEFS: OnceLock<Vec<DeclarativeQuestDef>> = OnceLock::new();

pub fn definitions() -> &'static [DeclarativeQuestDef] {
    DEFS.get_or_init(build_definitions).as_slice()
}

pub fn export_json() -> String {
    JsonValue::Array(definitions().iter().map(definition_to_json).collect()).to_json_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarative::validate;

    fn find(id: i32) -> Option<&'static DeclarativeQuestDef> {
        definitions().iter().find(|d| d.id == id)
    }

    #[test]
    fn all_36_low_level_definitions_validate() {
        let defs = definitions();
        assert_eq!(defs.len(), 36);
        for d in defs {
            validate(d).unwrap_or_else(|e| panic!("Q{} failed validation: {e}", d.id));
        }
    }

    #[test]
    fn q296_spawned_tarantulas_drop_spinnerette_and_silk() {
        let q = find(296).expect("Q296 must exist");
        let drops = &q.stages[0].drops;
        for mob_id in [394, 403, 508] {
            let drop = drops
                .iter()
                .find(|d| d.npc == mob_id)
                .unwrap_or_else(|| panic!("Q296 missing drop entry for mob {mob_id}"));
            assert_eq!(drop.chance, Some(1.0));
            assert_eq!(drop.outcomes.len(), 2);
            assert!(drop
                .outcomes
                .iter()
                .any(|o| o.item == 1494 && (o.chance - 0.04).abs() < f64::EPSILON));
            assert!(drop
                .outcomes
                .iter()
                .any(|o| o.item == 1493 && (o.chance - 0.5).abs() < f64::EPSILON));
        }
    }

    fn turn_in_gives(quest_id: i32, npc_id: i32, turn_in_item: i32, qty: i64, roll: f64) -> Vec<(i32, i64)> {
        use crate::declarative::{on_talk, ActorContext, QuestOutcome, QuestStatus};
        use std::collections::{BTreeMap, HashMap};

        let def = find(quest_id).unwrap_or_else(|| panic!("missing Q{quest_id}"));
        let mut item_counts = HashMap::new();
        item_counts.insert(turn_in_item, qty);
        let mut variables = BTreeMap::new();
        variables.insert("cond".to_owned(), "2".to_owned());
        let ctx = ActorContext {
            status: QuestStatus::Started,
            variables,
            level: 20,
            race: def.race.unwrap_or(0),
            class_id: 0,
            newbie_flag: 0,
            newbie_shots_received: 0,
            newbie_policy: crate::beginner_reward::NewbiePolicy::Strict,
            quest_adena_rate: 1.0,
            item_counts,
            unequipped_item_counts: HashMap::new(),
        };
        let names = (|id: i32| id.to_string(), |id: i32| id.to_string());
        match on_talk(def, &ctx, npc_id, &names, &mut || roll) {
            QuestOutcome::ApplyStep { step, .. } => step.gives,
            other => panic!("Q{quest_id} roll={roll} expected ApplyStep, got {other:?}"),
        }
    }

    #[test]
    fn q264_q266_q271_reward_tiers_match_c4() {
        // Q264: 17 equal buckets across 7 reward tiers.
        let q264_cases = [
            (0.0, vec![(4633, 1)]),
            (1.0, vec![(57, 2000)]),
            (2.0, vec![(5140, 1)]),
            (3.0, vec![(5140, 1)]),
            (4.0, vec![(5140, 1)]),
            (5.0, vec![(735, 1), (57, 50)]),
            (6.0, vec![(735, 1), (57, 50)]),
            (7.0, vec![(735, 1), (57, 50)]),
            (8.0, vec![(737, 1)]),
            (9.0, vec![(737, 1)]),
            (10.0, vec![(737, 1)]),
            (11.0, vec![(734, 1)]),
            (12.0, vec![(734, 1)]),
            (13.0, vec![(734, 1)]),
            (14.0, vec![(35, 1), (57, 50)]),
            (15.0, vec![(35, 1), (57, 50)]),
            (16.0, vec![(35, 1), (57, 50)]),
        ];
        for (bucket, expected) in q264_cases {
            let roll = (bucket + 0.5) / 17.0;
            assert_eq!(turn_in_gives(264, 7136, 1367, 50, roll), expected, "Q264 bucket {bucket}");
        }

        // Q266: <2, <20, <45, >=45 with bonus items on every tier.
        let q266_cases = [
            (0.00, vec![(1337, 1), (3032, 1)]),
            (0.019, vec![(1337, 1), (3032, 1)]),
            (0.02, vec![(1338, 1), (2176, 1)]),
            (0.199, vec![(1338, 1), (2176, 1)]),
            (0.20, vec![(1339, 1), (1061, 1)]),
            (0.449, vec![(1339, 1), (1061, 1)]),
            (0.45, vec![(1336, 1), (1060, 1)]),
            (0.99, vec![(1336, 1), (1060, 1)]),
        ];
        for (roll, expected) in q266_cases {
            assert_eq!(turn_in_gives(266, 12091, 1334, 100, roll), expected, "Q266 roll {roll}");
        }

        // Q271: 0..=13 (14%) grants (1507, 1) + (1061, 10); 14..=99 (86%) grants (1506, 1).
        for (roll, expected) in [
            (0.0, vec![(1507, 1), (1061, 10)]),
            (0.13, vec![(1507, 1), (1061, 10)]),
            (0.139, vec![(1507, 1), (1061, 10)]),
            (0.14, vec![(1506, 1)]),
            (0.141, vec![(1506, 1)]),
            (0.99, vec![(1506, 1)]),
        ] {
            assert_eq!(turn_in_gives(271, 7577, 1473, 50, roll), expected, "Q271 roll {roll}");
        }
    }
}
