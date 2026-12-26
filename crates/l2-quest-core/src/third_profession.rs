//! Third Profession Field Trial (`Q1001` & `ThirdProfessionTrial`).
//!
//! Pure-safe Rust state machine replacing `src/GameServer/Quest/ThirdProfessionTrial.js`
//! and `src/GameServer/Quest/quests/Q1001_ThirdProfessionTrial.js` logic.

use std::collections::BTreeMap;

use crate::declarative::{NameLookup, QuestOutcome, QuestStatus, QuestStepSpec};

pub const QUEST_ID: i32 = 1001;
pub const QUEST_NAME: &str = "Third Profession Field Trial";
pub const MIN_LEVEL: i32 = 76;

pub struct TrialStage {
    pub area: &'static str,
    pub targets: &'static [i32],
    pub count: i32,
}

pub struct TrialAssignment {
    pub index: usize,
    pub name: &'static str,
    pub classes: &'static [i32],
    pub stages: &'static [TrialStage],
}

pub struct ThirdClassRoute {
    pub parent_class_id: i32,
    pub class_id: i32,
    pub class_name: &'static str,
    pub assignment_index: usize,
}

pub const ASSIGNMENTS: &[TrialAssignment] = &[
    TrialAssignment {
        index: 0,
        name: "Hold the Road",
        classes: &[88, 89, 90, 91, 99, 100, 106, 107, 113, 114],
        stages: &[
            TrialStage {
                area: "Blazing Swamp",
                targets: &[1109, 1112],
                count: 6,
            },
            TrialStage {
                area: "Wall of Argos",
                targets: &[1301, 1302],
                count: 6,
            },
        ],
    },
    TrialAssignment {
        index: 1,
        name: "Clear the Scout Route",
        classes: &[92, 93, 101, 102, 108, 109],
        stages: &[
            TrialStage {
                area: "Wall of Argos",
                targets: &[1296, 1297],
                count: 6,
            },
            TrialStage {
                area: "Wall of Argos",
                targets: &[1304, 1305],
                count: 6,
            },
        ],
    },
    TrialAssignment {
        index: 2,
        name: "Contain the Disturbance",
        classes: &[94, 95, 96, 103, 104, 110, 111, 115],
        stages: &[
            TrialStage {
                area: "Valley of Saints",
                targets: &[1535, 1537],
                count: 6,
            },
            TrialStage {
                area: "Blazing Swamp",
                targets: &[1114, 1115],
                count: 6,
            },
        ],
    },
    TrialAssignment {
        index: 3,
        name: "Protect the Relief Patrol",
        classes: &[97, 98, 105, 112, 116],
        stages: &[
            TrialStage {
                area: "Forest of the Dead",
                targets: &[1551, 1552, 1557, 1561, 1562],
                count: 6,
            },
            TrialStage {
                area: "Forest of the Dead",
                targets: &[1574, 1576, 1577, 1578, 1579],
                count: 6,
            },
        ],
    },
    TrialAssignment {
        index: 4,
        name: "Reopen the Supply Line",
        classes: &[117, 118],
        stages: &[
            TrialStage {
                area: "Garden of Beasts",
                targets: &[1282, 1283, 1284, 1285, 1286, 1287, 1288, 1289],
                count: 6,
            },
            TrialStage {
                area: "Hot Springs",
                targets: &[1315, 1320],
                count: 6,
            },
        ],
    },
];

pub const ROUTES: &[ThirdClassRoute] = &[
    ThirdClassRoute { parent_class_id: 2, class_id: 88, class_name: "Duelist", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 3, class_id: 89, class_name: "Dreadnought", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 5, class_id: 90, class_name: "Phoenix Knight", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 6, class_id: 91, class_name: "Hell Knight", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 9, class_id: 92, class_name: "Sagittarius", assignment_index: 1 },
    ThirdClassRoute { parent_class_id: 8, class_id: 93, class_name: "Adventurer", assignment_index: 1 },
    ThirdClassRoute { parent_class_id: 12, class_id: 94, class_name: "Archmage", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 13, class_id: 95, class_name: "Soultaker", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 14, class_id: 96, class_name: "Arcana Lord", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 16, class_id: 97, class_name: "Cardinal", assignment_index: 3 },
    ThirdClassRoute { parent_class_id: 17, class_id: 98, class_name: "Hierophant", assignment_index: 3 },
    ThirdClassRoute { parent_class_id: 20, class_id: 99, class_name: "Eva's Templar", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 21, class_id: 100, class_name: "Sword Muse", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 23, class_id: 101, class_name: "Wind Rider", assignment_index: 1 },
    ThirdClassRoute { parent_class_id: 24, class_id: 102, class_name: "Moonlight Sentinel", assignment_index: 1 },
    ThirdClassRoute { parent_class_id: 27, class_id: 103, class_name: "Mystic Muse", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 28, class_id: 104, class_name: "Elemental Master", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 30, class_id: 105, class_name: "Eva's Saint", assignment_index: 3 },
    ThirdClassRoute { parent_class_id: 33, class_id: 106, class_name: "Shillien Templar", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 34, class_id: 107, class_name: "Spectral Dancer", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 36, class_id: 108, class_name: "Ghost Hunter", assignment_index: 1 },
    ThirdClassRoute { parent_class_id: 37, class_id: 109, class_name: "Ghost Sentinel", assignment_index: 1 },
    ThirdClassRoute { parent_class_id: 40, class_id: 110, class_name: "Storm Screamer", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 41, class_id: 111, class_name: "Spectral Master", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 43, class_id: 112, class_name: "Shillien Saint", assignment_index: 3 },
    ThirdClassRoute { parent_class_id: 46, class_id: 113, class_name: "Titan", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 48, class_id: 114, class_name: "Grand Khavatari", assignment_index: 0 },
    ThirdClassRoute { parent_class_id: 51, class_id: 115, class_name: "Dominator", assignment_index: 2 },
    ThirdClassRoute { parent_class_id: 52, class_id: 116, class_name: "Doomcryer", assignment_index: 3 },
    ThirdClassRoute { parent_class_id: 55, class_id: 117, class_name: "Fortune Seeker", assignment_index: 4 },
    ThirdClassRoute { parent_class_id: 57, class_id: 118, class_name: "Maestro", assignment_index: 4 },
];

pub fn for_parent_class(parent_class_id: i32) -> Option<&'static ThirdClassRoute> {
    ROUTES.iter().find(|r| r.parent_class_id == parent_class_id)
}

pub fn by_third_class(third_class_id: i32) -> Option<&'static ThirdClassRoute> {
    ROUTES.iter().find(|r| r.class_id == third_class_id)
}

pub fn kill_npcs() -> Vec<i32> {
    let mut out = Vec::new();
    for a in ASSIGNMENTS {
        for s in a.stages {
            for &t in s.targets {
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
    }
    out
}

pub fn ready_to_finish(parent_class_id: i32, target_class_id: i32, cond: i32, kills: i32) -> bool {
    let Some(route) = for_parent_class(parent_class_id) else {
        return false;
    };
    ready_to_finish_for_target(route.class_id, target_class_id, cond, kills)
}

/// Pure stage-completion predicate shared by `ready_to_finish_for_target` and conformance tests.
pub fn ready_to_finish_for_stage(
    expected_target_class_id: i32,
    var_target_class_id: i32,
    cond: i32,
    kills: i32,
    final_stage: i32,
    final_stage_count: i32,
) -> bool {
    var_target_class_id == expected_target_class_id
        && cond == final_stage
        && kills == final_stage_count
}

pub fn ready_to_finish_for_target(
    route_class_id: i32,
    var_target_class_id: i32,
    cond: i32,
    kills: i32,
) -> bool {
    let Some(route) = by_third_class(route_class_id) else {
        return false;
    };
    let stages = ASSIGNMENTS[route.assignment_index].stages;
    let final_stage = stages.len() as i32;
    ready_to_finish_for_stage(
        route.class_id,
        var_target_class_id,
        cond,
        kills,
        final_stage,
        stages[stages.len() - 1].count,
    )
}

pub struct TrialContext {
    pub status: QuestStatus,
    pub class_id: i32,
    pub level: i32,
    pub cond: i32,
    pub kills: i32,
    pub target_class_id: i32,
    pub variables: BTreeMap<String, String>,
}

fn active_route(ctx: &TrialContext) -> Option<&'static ThirdClassRoute> {
    let route = for_parent_class(ctx.class_id)?;
    (route.class_id == ctx.target_class_id).then_some(route)
}

fn link(event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {QUEST_ID} {event}">{label}</a>"#)
}

fn page(text: &str, actions: &[String]) -> String {
    format!(
        "<html><body>{QUEST_NAME}<br><br>{text}<br><br>{}</body></html>",
        actions.join("<br>")
    )
}

pub fn is_valid_event(event: &str) -> bool {
    matches!(
        event,
        "offer" | "start" | "report" | "finish" | "confirm_abandon" | "abandon" | "refresh"
    )
}

pub fn can_talk(ctx: &TrialContext) -> bool {
    ctx.status == QuestStatus::Started
        || ctx.status == QuestStatus::Completed
        || (ctx.level >= MIN_LEVEL && for_parent_class(ctx.class_id).is_some())
}

pub fn on_talk(ctx: &TrialContext, names: &impl NameLookup) -> String {
    let refresh_link = link("refresh", "Refresh profession skills");
    if ctx.status == QuestStatus::Completed {
        let target = by_third_class(ctx.target_class_id);
        let text = match target {
            Some(t) => format!("You passed the field trial and earned the rank of {}.", t.class_name),
            None => "You passed the field trial.".to_owned(),
        };
        let actions = if target.is_some() && ctx.class_id == ctx.target_class_id {
            vec![refresh_link]
        } else {
            Vec::new()
        };
        return page(&text, &actions);
    }

    if ctx.status != QuestStatus::Started {
        let Some(route) = for_parent_class(ctx.class_id) else {
            return page(
                "This field trial is open to characters who are ready to advance from their second profession.",
                &[],
            );
        };
        if ctx.level < MIN_LEVEL {
            return page(
                &format!(
                    "Return at level {MIN_LEVEL} to begin the field trial for {}.",
                    route.class_name
                ),
                &[],
            );
        }
        let assignment = &ASSIGNMENTS[route.assignment_index];
        return page(
            &format!(
                r#"Your assignment is <font color="LEVEL">{}</font>. Complete both patrols to earn your promotion to {}. Any temple priest with a class transfer menu can review your progress."#,
                assignment.name, route.class_name
            ),
            &[link("start", "Accept the assignment")],
        );
    }

    let abandon = link("confirm_abandon", "Abandon the assignment");
    let Some(route) = active_route(ctx) else {
        return page("Your current profession no longer matches this assignment.", &[abandon]);
    };
    let assignment = &ASSIGNMENTS[route.assignment_index];
    let stage = if ctx.cond >= 1 {
        assignment.stages.get((ctx.cond - 1) as usize)
    } else {
        None
    };
    let Some(stage) = stage else {
        return page(
            "This assignment cannot continue. You can abandon it and start again.",
            &[abandon],
        );
    };

    let mut actions = Vec::new();
    let under_level = ctx.level < MIN_LEVEL;
    let is_final = ctx.cond as usize == assignment.stages.len();
    if ctx.kills >= stage.count && !under_level {
        actions.push(if is_final {
            link("finish", &format!("Advance to {}", route.class_name))
        } else {
            link("report", "Report in and start the next patrol")
        });
    }
    actions.push(abandon);

    let level_note = if ctx.kills >= stage.count && under_level {
        if is_final {
            format!("<br>Return at level {MIN_LEVEL} to advance to {}.", route.class_name)
        } else {
            format!("<br>Return at level {MIN_LEVEL} to continue to the next patrol.")
        }
    } else {
        String::new()
    };

    let mut target_names = Vec::new();
    for &t in stage.targets {
        let n = names.npc_name(t);
        if !target_names.contains(&n) {
            target_names.push(n);
        }
    }
    page(
        &format!(
            r#"{}<br>Patrol {} of {} in <font color="LEVEL">{}</font>.<br>Defeat any of these targets: {}.<br>Defeated: {}/{}.{}"#,
            assignment.name,
            ctx.cond,
            assignment.stages.len(),
            stage.area,
            target_names.join(", "),
            ctx.kills,
            stage.count,
            level_note
        ),
        &actions,
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrialEventOutcome {
    None,
    HtmlOnly(String),
    ApplyStep {
        step: QuestStepSpec,
        sound: Option<&'static str>,
        html: String,
    },
    Abort {
        step: QuestStepSpec,
        html: String,
    },
    TriggerFinish,
    TriggerRefresh,
}

pub fn on_event(ctx: &TrialContext, event: &str, names: &impl NameLookup) -> TrialEventOutcome {
    if event == "offer" {
        return TrialEventOutcome::HtmlOnly(on_talk(ctx, names));
    }
    if event == "refresh"
        && ctx.status == QuestStatus::Completed
        && by_third_class(ctx.target_class_id).is_some()
        && ctx.class_id == ctx.target_class_id
    {
        return TrialEventOutcome::TriggerRefresh;
    }
    if event == "start" {
        let Some(route) = for_parent_class(ctx.class_id) else {
            return TrialEventOutcome::None;
        };
        if ctx.status == QuestStatus::Started
            || ctx.status == QuestStatus::Completed
            || ctx.level < MIN_LEVEL
        {
            return TrialEventOutcome::None;
        }
        let mut variables = BTreeMap::new();
        variables.insert("cond".to_owned(), "1".to_owned());
        variables.insert("kills".to_owned(), "0".to_owned());
        variables.insert("targetClassId".to_owned(), route.class_id.to_string());
        let next_ctx = TrialContext {
            status: QuestStatus::Started,
            class_id: ctx.class_id,
            level: ctx.level,
            cond: 1,
            kills: 0,
            target_class_id: route.class_id,
            variables: variables.clone(),
        };
        return TrialEventOutcome::ApplyStep {
            step: QuestStepSpec {
                takes: Vec::new(),
                gives: Vec::new(),
                exp: 0,
                sp: 0,
                status: QuestStatus::Started,
                variables,
                beginner_received: None,
            },
            sound: Some("ItemSound.quest_accept"),
            html: on_talk(&next_ctx, names),
        };
    }
    if ctx.status != QuestStatus::Started {
        return TrialEventOutcome::None;
    }
    if event == "confirm_abandon" {
        return TrialEventOutcome::HtmlOnly(page(
            "Abandon this assignment and clear your progress?",
            &[
                link("abandon", "Abandon assignment"),
                link("offer", "Continue assignment"),
            ],
        ));
    }
    if event == "abandon" {
        let next_ctx = TrialContext {
            status: QuestStatus::Created,
            class_id: ctx.class_id,
            level: ctx.level,
            cond: 0,
            kills: 0,
            target_class_id: 0,
            variables: BTreeMap::new(),
        };
        return TrialEventOutcome::Abort {
            step: QuestStepSpec {
                takes: Vec::new(),
                gives: Vec::new(),
                exp: 0,
                sp: 0,
                status: QuestStatus::Created,
                variables: BTreeMap::new(),
                beginner_received: None,
            },
            html: on_talk(&next_ctx, names),
        };
    }
    let Some(route) = active_route(ctx) else {
        return TrialEventOutcome::None;
    };
    if ctx.level < MIN_LEVEL {
        return TrialEventOutcome::None;
    }
    if event == "finish" && ready_to_finish(ctx.class_id, ctx.target_class_id, ctx.cond, ctx.kills) {
        return TrialEventOutcome::TriggerFinish;
    }
    let stages = ASSIGNMENTS[route.assignment_index].stages;
    if event != "report"
        || ctx.cond < 1
        || (ctx.cond as usize) >= stages.len()
        || ctx.kills != stages[(ctx.cond - 1) as usize].count
    {
        return TrialEventOutcome::None;
    }
    let mut variables = ctx.variables.clone();
    let next_cond = ctx.cond + 1;
    variables.insert("cond".to_owned(), next_cond.to_string());
    variables.insert("kills".to_owned(), "0".to_owned());
    let next_ctx = TrialContext {
        status: QuestStatus::Started,
        class_id: ctx.class_id,
        level: ctx.level,
        cond: next_cond,
        kills: 0,
        target_class_id: ctx.target_class_id,
        variables: variables.clone(),
    };
    TrialEventOutcome::ApplyStep {
        step: QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 0,
            sp: 0,
            status: QuestStatus::Started,
            variables,
            beginner_received: None,
        },
        sound: Some("ItemSound.quest_middle"),
        html: on_talk(&next_ctx, names),
    }
}

pub fn on_kill(ctx: &TrialContext, target_npc_id: i32) -> QuestOutcome {
    let Some(route) = active_route(ctx) else {
        return QuestOutcome::None;
    };
    if ctx.cond < 1 {
        return QuestOutcome::None;
    }
    let Some(stage) = ASSIGNMENTS[route.assignment_index]
        .stages
        .get((ctx.cond - 1) as usize)
    else {
        return QuestOutcome::None;
    };
    if !stage.targets.contains(&target_npc_id) || ctx.kills >= stage.count {
        return QuestOutcome::None;
    }
    let next_kills = ctx.kills + 1;
    let mut variables = ctx.variables.clone();
    variables.insert("kills".to_owned(), next_kills.to_string());
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 0,
            sp: 0,
            status: QuestStatus::Started,
            variables,
            beginner_received: None,
        },
        sound: if next_kills == stage.count {
            Some("ItemSound.quest_middle")
        } else {
            None
        },
        html: None,
        retalk: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_31_third_classes_have_valid_assignments() {
        assert_eq!(ROUTES.len(), 31);
        for r in ROUTES {
            assert!(ASSIGNMENTS[r.assignment_index].classes.contains(&r.class_id));
            assert_eq!(for_parent_class(r.parent_class_id).unwrap().class_id, r.class_id);
        }
        assert!(ready_to_finish(2, 88, 2, 6));
        assert!(!ready_to_finish(2, 88, 1, 6));
        assert!(!ready_to_finish(2, 89, 2, 6));
        assert!(ready_to_finish_for_target(88, 88, 2, 6));
        assert!(!ready_to_finish_for_target(88, 89, 2, 6));
        assert!(!ready_to_finish_for_target(88, 88, 1, 6));
        assert!(!ready_to_finish_for_target(999, 999, 2, 6));
    }
}
