//! Reviewed C4 beginner hunting quests (Q257, Q260, Q265, Q273, Q293).

use std::sync::OnceLock;

use crate::beginner_reward::BeginnerRewardSpec;
use crate::declarative::{
    definition_to_json, BonusAnd, BonusRule, DeclarativeQuestDef, DropDef, DropOutcome,
    ExchangeDef, StageDef, StageType,
};
use crate::json::JsonValue;

fn beginner_bounty(receipt_key: &str) -> BeginnerRewardSpec {
    BeginnerRewardSpec {
        threshold: 1,
        soulshots: 6000,
        spiritshots: 3000,
        orc_uses_soulshots: true,
        receipt_key: Some(receipt_key.to_owned()),
    }
}

fn beginner_soulshots_only(receipt_key: &str) -> BeginnerRewardSpec {
    BeginnerRewardSpec {
        threshold: 1,
        soulshots: 6000,
        spiritshots: 0,
        orc_uses_soulshots: false,
        receipt_key: Some(receipt_key.to_owned()),
    }
}

fn build_definitions() -> Vec<DeclarativeQuestDef> {
    vec![
        // Q257: The Guard is Busy
        DeclarativeQuestDef {
            id: 257,
            name: "The Guard is Busy".to_owned(),
            min_level: 6,
            start_npc: 7039,
            quit_npc: None,
            repeatable: true,
            race: None,
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: vec![(1084, 1)],
            quest_items: vec![1084, 752, 1085, 1086],
            beginner_reward: Some(beginner_bounty("newbie_shots")),
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7039);
                st.prices = vec![(752, 10), (1085, 20), (1086, 20)];
                st.bonuses = vec![BonusRule {
                    items: vec![752, 1085, 1086],
                    at: 10,
                    adena: 1000,
                    give: Vec::new(),
                    only_if_missing: false,
                    and: None,
                }];
                st.drops = vec![
                    DropDef::simple(6, Some(752), 0.5),
                    DropDef::simple(130, Some(752), 0.5),
                    DropDef::simple(131, Some(752), 0.5),
                    DropDef::simple(93, Some(1085), 0.5),
                    DropDef::simple(96, Some(1085), 0.5),
                    DropDef::simple(98, Some(1085), 0.5),
                    DropDef::simple(132, Some(1086), 0.5),
                    DropDef::simple(342, Some(1086), 0.2),
                    DropDef::simple(343, Some(1086), 0.4),
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // Q260: Orc Hunting
        DeclarativeQuestDef {
            id: 260,
            name: "Orc Hunting".to_owned(),
            min_level: 6,
            start_npc: 7221,
            quit_npc: None,
            repeatable: true,
            race: Some(1),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![1114, 1115],
            beginner_reward: Some(beginner_bounty("newbie_shots")),
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7221);
                st.prices = vec![(1114, 12), (1115, 30)];
                st.bonuses = vec![BonusRule {
                    items: vec![1114, 1115],
                    at: 10,
                    adena: 1000,
                    give: Vec::new(),
                    only_if_missing: false,
                    and: None,
                }];
                st.drops = vec![
                    DropDef::simple(468, Some(1114), 0.5),
                    DropDef::simple(469, Some(1114), 0.5),
                    DropDef::simple(470, Some(1114), 0.5),
                    DropDef::simple(471, Some(1115), 0.5),
                    DropDef::simple(472, Some(1115), 0.5),
                    DropDef::simple(473, Some(1115), 0.5),
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // Q265: Bonds of Slavery
        DeclarativeQuestDef {
            id: 265,
            name: "Bonds of Slavery".to_owned(),
            min_level: 6,
            start_npc: 7357,
            quit_npc: None,
            repeatable: true,
            race: Some(2),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![1368],
            beginner_reward: Some(beginner_bounty("newbie_shots")),
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7357);
                st.prices = vec![(1368, 12)];
                st.bonuses = vec![BonusRule {
                    items: vec![1368],
                    at: 10,
                    adena: 500,
                    give: Vec::new(),
                    only_if_missing: false,
                    and: None,
                }];
                st.drops = vec![
                    DropDef::simple(4, Some(1368), 0.5),
                    DropDef::simple(5, Some(1368), 0.6),
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // Q273: Invaders of the Holy Land
        DeclarativeQuestDef {
            id: 273,
            name: "Invaders of the Holy Land".to_owned(),
            min_level: 6,
            start_npc: 7566,
            quit_npc: None,
            repeatable: true,
            race: Some(3),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![1475, 1476],
            beginner_reward: Some(beginner_soulshots_only("newbie_shots")),
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7566);
                st.prices = vec![(1475, 3), (1476, 10)];
                st.bonuses = vec![
                    BonusRule {
                        items: vec![1475],
                        at: 10,
                        adena: 1500,
                        give: Vec::new(),
                        only_if_missing: false,
                        and: None,
                    },
                    BonusRule {
                        items: vec![1475],
                        at: 10,
                        adena: 300,
                        give: Vec::new(),
                        only_if_missing: false,
                        and: Some(BonusAnd {
                            items: vec![1476],
                            at: 1,
                        }),
                    },
                ];
                st.drops = vec![
                    DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1475, chance: 0.91 },
                            DropOutcome { item: 1476, chance: 0.09 },
                        ],
                        ..DropDef::simple(311, None, 1.0)
                    },
                    DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1475, chance: 0.88 },
                            DropOutcome { item: 1476, chance: 0.12 },
                        ],
                        ..DropDef::simple(312, None, 1.0)
                    },
                    DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1475, chance: 0.78 },
                            DropOutcome { item: 1476, chance: 0.22 },
                        ],
                        ..DropDef::simple(313, None, 1.0)
                    },
                ];
                st
            }],
            exchanges: Vec::new(),
            reward: None,
        },
        // Q293: The Hidden Veins
        DeclarativeQuestDef {
            id: 293,
            name: "The Hidden Veins".to_owned(),
            min_level: 6,
            start_npc: 7535,
            quit_npc: None,
            repeatable: true,
            race: Some(4),
            races: Vec::new(),
            classes: Vec::new(),
            required_any: Vec::new(),
            start_items: Vec::new(),
            quest_items: vec![1488, 1489, 1490],
            beginner_reward: Some(beginner_soulshots_only("newbie_shots")),
            exchanges: vec![ExchangeDef {
                npc: 7539,
                event: "map".to_owned(),
                cond: 1,
                label: "Assemble the torn map fragments.".to_owned(),
                next: None,
                takes: vec![(1489, 4)],
                has_takes_field: true,
                consume_all: Vec::new(),
                gives: vec![(1490, 1)],
                convert_all: None,
                reward: None,
            }],
            stages: vec![{
                let mut st = StageDef::empty(StageType::Collect);
                st.npc = Some(7535);
                st.prices = vec![(1488, 5), (1490, 500)];
                st.bonuses = vec![
                    BonusRule {
                        items: vec![1488],
                        at: 10,
                        adena: 2000,
                        give: Vec::new(),
                        only_if_missing: false,
                        and: None,
                    },
                    BonusRule {
                        items: vec![1490],
                        at: 10,
                        adena: 2000,
                        give: Vec::new(),
                        only_if_missing: false,
                        and: None,
                    },
                ];
                st.drops = [446, 447, 448]
                    .into_iter()
                    .map(|npc| DropDef {
                        outcomes: vec![
                            DropOutcome { item: 1488, chance: 0.49 },
                            DropOutcome { item: 1489, chance: 0.05 },
                        ],
                        ..DropDef::simple(npc, None, 1.0)
                    })
                    .collect();
                st
            }],
            reward: None,
        },
    ]
}

static DEFS: OnceLock<Vec<DeclarativeQuestDef>> = OnceLock::new();

pub fn definitions() -> &'static [DeclarativeQuestDef] {
    DEFS.get_or_init(build_definitions).as_slice()
}

pub fn find(id: i32) -> Option<&'static DeclarativeQuestDef> {
    definitions().iter().find(|d| d.id == id)
}

pub fn export_json() -> String {
    JsonValue::Array(definitions().iter().map(definition_to_json).collect()).to_json_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarative::validate;

    #[test]
    fn all_five_beginner_definitions_validate() {
        let defs = definitions();
        assert_eq!(defs.len(), 5);
        for d in defs {
            validate(d).unwrap_or_else(|e| panic!("Q{} failed validation: {e}", d.id));
        }
    }
}
