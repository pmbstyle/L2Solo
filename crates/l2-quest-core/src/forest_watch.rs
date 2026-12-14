//! Forest Watch quest chain (`Q1002`–`Q1006`).
//!
//! Pure-safe Rust state machine replacing `src/GameServer/Quest/ForestWatchQuests.js`
//! and its 5 stub modules (`Q1002`..`Q1006`).

use std::collections::{BTreeMap, HashMap};

use crate::declarative::{NameLookup, QuestOutcome, QuestStatus, QuestStepSpec, ADENA_ITEM_ID};
use crate::json::{encode_u32_array, parse_u32_array};

pub const MATHIAS: i32 = 8340;
pub const SIRIUS: i32 = 8346;
pub const TELSON: i32 = 8592;
pub const ILYANA: i32 = 8320;
pub const MIN_LEVEL: i32 = 65;

pub struct ForestHunt {
    pub name: &'static str,
    pub targets: &'static [i32],
    pub count: u32,
}

pub struct ForestStage {
    pub npc: i32,
    pub text: &'static str,
    pub label: &'static str,
    pub hunts: &'static [ForestHunt],
    pub takes: &'static [(i32, i64)],
}

pub struct ForestReward {
    pub adena: i64,
    pub exp: i64,
    pub sp: i64,
}

pub struct ForestChapter {
    pub id: i32,
    pub name: &'static str,
    pub brief: &'static str,
    pub start_npc: i32,
    pub stages: &'static [ForestStage],
    pub closing: &'static str,
    pub reward: ForestReward,
}

pub const CHAPTERS: &[ForestChapter] = &[
    ForestChapter {
        id: 1002,
        name: "A Lamp Gone Dark",
        brief: "The road watch has stopped answering the lamps outside Rune. Before I send anyone down the road, I need to know where our patrol was last seen.",
        start_npc: MATHIAS,
        stages: &[
            ForestStage {
                npc: ILYANA,
                text: "Ask Gatekeeper Ilyana, at the Rune town square, when the patrol left.",
                label: "Ask about the patrol",
                hunts: &[],
                takes: &[],
            },
            ForestStage {
                npc: SIRIUS,
                text: "Ilyana saw a runner leave ahead of the patrol. Tell Guard Sirius at the town gate, where the runner was due back.",
                label: "Report the sighting",
                hunts: &[],
                takes: &[],
            },
        ],
        closing: "That was our courier. The watch can hold the gate while you search the forest entrance.",
        reward: ForestReward {
            adena: 10000,
            exp: 100000,
            sp: 4000,
        },
    },
    ForestChapter {
        id: 1003,
        name: "The Missing Dispatch",
        brief: "The courier carried our last road survey. Search the approach to the Forest of the Dead where the raiders scattered his dispatches.",
        start_npc: SIRIUS,
        stages: &[ForestStage {
            npc: MATHIAS,
            text: "Search the approach to the Forest of the Dead. Ilyana can send you to the entrance. Bring your field report to Captain Mathias in Rune.",
            label: "Hand over the recovered report",
            hunts: &[ForestHunt {
                name: "Forest approach",
                targets: &[1551, 1552, 1557, 1561],
                count: 6,
            }],
            takes: &[],
        }],
        closing: "The new survey explains the missing signals. Two lamp housings were smashed. Have our crafters make replacements.",
        reward: ForestReward {
            adena: 24000,
            exp: 240000,
            sp: 9000,
        },
    },
    ForestChapter {
        id: 1004,
        name: "Iron for the Lanterns",
        brief: "Telson can replace the lamps. The watch will pay for the iron and coal if you bring the supplies to his workshop.",
        start_npc: MATHIAS,
        stages: &[ForestStage {
            npc: TELSON,
            text: "Deliver the materials to Chief Golem Crafter Telson at Rune's smithy.",
            label: "Deliver the lantern materials",
            hunts: &[],
            takes: &[(1869, 6), (1870, 12)],
        }],
        closing: "I will have the housings fitted before the next patrol. Check both approaches while my crew is still in town.",
        reward: ForestReward {
            adena: 26000,
            exp: 180000,
            sp: 7000,
        },
    },
    ForestChapter {
        id: 1005,
        name: "Two Sides of the Road",
        brief: "The crew will light the new lamps once both approaches are clear. Ask Ilyana where the patrol should leave the main road.",
        start_npc: TELSON,
        stages: &[
            ForestStage {
                npc: ILYANA,
                text: "Check the route with Gatekeeper Ilyana in Rune before leaving for the forest.",
                label: "Review the two approaches",
                hunts: &[],
                takes: &[],
            },
            ForestStage {
                npc: SIRIUS,
                text: "Clear both approaches in the Forest of the Dead. The two patrols can be completed in either order. Report to Guard Sirius in Rune.",
                label: "Report both patrols",
                hunts: &[
                    ForestHunt {
                        name: "Lower approach",
                        targets: &[1563, 1564],
                        count: 4,
                    },
                    ForestHunt {
                        name: "Upper approach",
                        targets: &[1567, 1570, 1571],
                        count: 4,
                    },
                ],
                takes: &[],
            },
        ],
        closing: "Both lamps are burning. We can reopen the road as soon as the deeper forest is safe for the first convoy.",
        reward: ForestReward {
            adena: 34000,
            exp: 350000,
            sp: 13000,
        },
    },
    ForestChapter {
        id: 1006,
        name: "The First Convoy",
        brief: "The first convoy is waiting at the gate. Clear the road ahead of it and let the captain know when it is time to leave.",
        start_npc: SIRIUS,
        stages: &[ForestStage {
            npc: MATHIAS,
            text: "Clear the undead ahead of the convoy in the deeper Forest of the Dead. Give the all-clear to Captain Mathias in Rune.",
            label: "Give the convoy the all-clear",
            hunts: &[
                ForestHunt {
                    name: "Deep road",
                    targets: &[1574, 1576, 1577, 1578, 1579],
                    count: 4,
                },
                ForestHunt {
                    name: "Vampire patrol",
                    targets: &[1582, 1585, 1587, 1588, 1589],
                    count: 6,
                },
            ],
            takes: &[],
        }],
        closing: "The first wagons are through. The watch will keep the lamps lit and the road open.",
        reward: ForestReward {
            adena: 50000,
            exp: 500000,
            sp: 19000,
        },
    },
];

pub struct ForestContext {
    pub status: QuestStatus,
    pub cond: i32,
    pub kills: Vec<u32>,
    pub variables: BTreeMap<String, String>,
    pub level: i32,
    pub quest_adena_rate: f64,
    pub unequipped_counts: HashMap<i32, i64>,
    pub prev_completed: bool,
    pub next_started_or_completed: bool,
}

pub struct ForestMeta {
    pub id: i32,
    pub name: &'static str,
    pub npcs: Vec<i32>,
    pub start_npcs: Vec<i32>,
    pub kill_npcs: Vec<i32>,
    pub prev_id: Option<i32>,
    pub next_id: Option<i32>,
    pub item_ids: Vec<i32>,
}

fn find_chapter(id: i32) -> Option<(usize, &'static ForestChapter)> {
    CHAPTERS.iter().enumerate().find(|(_, ch)| ch.id == id)
}

pub fn meta(id: i32) -> Option<ForestMeta> {
    let (idx, ch) = find_chapter(id)?;
    let mut npcs = vec![ch.start_npc];
    for st in ch.stages {
        if !npcs.contains(&st.npc) {
            npcs.push(st.npc);
        }
    }
    let mut kill_npcs = Vec::new();
    let mut item_ids = Vec::new();
    for st in ch.stages {
        for h in st.hunts {
            for &t in h.targets {
                if !kill_npcs.contains(&t) {
                    kill_npcs.push(t);
                }
            }
        }
        for &(item, _) in st.takes {
            if !item_ids.contains(&item) {
                item_ids.push(item);
            }
        }
    }
    Some(ForestMeta {
        id: ch.id,
        name: ch.name,
        npcs,
        start_npcs: vec![ch.start_npc],
        kill_npcs,
        prev_id: idx.checked_sub(1).map(|i| CHAPTERS[i].id),
        next_id: CHAPTERS.get(idx + 1).map(|c| c.id),
        item_ids,
    })
}

pub fn event_npcs(id: i32, event: &str) -> Vec<i32> {
    let Some(m) = meta(id) else {
        return Vec::new();
    };
    if event == "start" {
        return m.start_npcs;
    }
    if matches!(event, "advance" | "confirm_abandon" | "abandon") {
        return m.npcs;
    }
    Vec::new()
}

fn allowed(idx: usize, ctx: &ForestContext) -> bool {
    ctx.level >= MIN_LEVEL && (idx == 0 || ctx.prev_completed)
}

pub fn can_talk(id: i32, ctx: &ForestContext, npc_id: i32) -> bool {
    let Some((idx, ch)) = find_chapter(id) else {
        return false;
    };
    let last_stage = ch.stages.last();
    if ctx.status == QuestStatus::Completed {
        if last_stage.is_none_or(|s| s.npc != npc_id) {
            return false;
        }
        if CHAPTERS.get(idx + 1).is_none() {
            return true;
        }
        return !ctx.next_started_or_completed;
    }
    ctx.status == QuestStatus::Started || allowed(idx, ctx)
}

fn link(id: i32, event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {id} {event}">{label}</a>"#)
}

fn page(name: &str, text: &str, actions: &[String]) -> String {
    format!(
        "<html><body>{name}<br><br>{text}<br><br>{}</body></html>",
        actions.join("<br>")
    )
}

fn progress(
    stage: &ForestStage,
    ctx: &ForestContext,
    names: &impl NameLookup,
) -> (Vec<(String, i64, i64)>, bool) {
    let mut rows = Vec::new();
    for (i, hunt) in stage.hunts.iter().enumerate() {
        let mut target_names = Vec::new();
        for &t in hunt.targets {
            let n = names.npc_name(t);
            if !target_names.contains(&n) {
                target_names.push(n);
            }
        }
        let have = i64::from(ctx.kills.get(i).copied().unwrap_or(0));
        rows.push((
            format!("{} ({})", hunt.name, target_names.join(", ")),
            have,
            i64::from(hunt.count),
        ));
    }
    for &(item, need) in stage.takes {
        let held = ctx.unequipped_counts.get(&item).copied().unwrap_or(0);
        rows.push((names.item_name(item), held.min(need), need));
    }
    let ready = rows.iter().all(|&(_, have, need)| have >= need);
    (rows, ready)
}

fn completed_page(idx: usize, ch: &ForestChapter, ctx: &ForestContext, npc_id: i32) -> String {
    let next = CHAPTERS.get(idx + 1);
    let can_continue = next.is_some_and(|n| {
        n.start_npc == npc_id && ctx.level >= MIN_LEVEL && !ctx.next_started_or_completed
    });
    let actions = if can_continue {
        if let Some(n) = next {
            vec![link(n.id, "show_quest", &format!("Continue with {}", n.name))]
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    page(ch.name, ch.closing, &actions)
}

pub fn on_talk(id: i32, ctx: &ForestContext, npc_id: i32, names: &impl NameLookup) -> Option<String> {
    let (idx, ch) = find_chapter(id)?;
    if ctx.status == QuestStatus::Completed {
        return Some(completed_page(idx, ch, ctx, npc_id));
    }
    if ctx.status != QuestStatus::Started {
        return Some(page(
            ch.name,
            ch.brief,
            &[link(id, "start", "Accept the assignment")],
        ));
    }
    let stage = if ctx.cond >= 1 {
        ch.stages.get((ctx.cond - 1) as usize)
    } else {
        None
    };
    let Some(stage) = stage else {
        return Some(page(
            ch.name,
            "This assignment cannot continue. You can abandon it and start again.",
            &[link(id, "confirm_abandon", "Abandon the assignment")],
        ));
    };
    let (objs, ready) = progress(stage, ctx, names);
    let mut actions = Vec::new();
    if ready && npc_id == stage.npc {
        actions.push(link(id, "advance", stage.label));
    }
    actions.push(link(id, "confirm_abandon", "Abandon the assignment"));
    let mut lines = vec![stage.text.to_owned()];
    for (label, have, need) in objs {
        lines.push(format!("{label}: {have}/{need}"));
    }
    Some(page(ch.name, &lines.join("<br>"), &actions))
}

pub fn on_event(
    id: i32,
    ctx: &ForestContext,
    npc_id: i32,
    event: &str,
    names: &impl NameLookup,
) -> QuestOutcome {
    let Some((idx, ch)) = find_chapter(id) else {
        return QuestOutcome::None;
    };
    if event == "start" {
        if ctx.status == QuestStatus::Started
            || ctx.status == QuestStatus::Completed
            || !allowed(idx, ctx)
        {
            return QuestOutcome::None;
        }
        let mut variables = BTreeMap::new();
        variables.insert("cond".to_owned(), "1".to_owned());
        let next_ctx = ForestContext {
            status: QuestStatus::Started,
            cond: 1,
            kills: Vec::new(),
            variables: variables.clone(),
            level: ctx.level,
            quest_adena_rate: ctx.quest_adena_rate,
            unequipped_counts: ctx.unequipped_counts.clone(),
            prev_completed: ctx.prev_completed,
            next_started_or_completed: ctx.next_started_or_completed,
        };
        let html = on_talk(id, &next_ctx, npc_id, names);
        return QuestOutcome::ApplyStep {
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
            html,
            retalk: false,
        };
    }
    if ctx.status != QuestStatus::Started {
        return QuestOutcome::None;
    }
    if event == "confirm_abandon" {
        return QuestOutcome::HtmlOnly {
            html: page(
                ch.name,
                "Abandon this chapter and clear its progress?",
                &[
                    link(id, "abandon", "Abandon this chapter"),
                    link(id, "show_quest", "Continue this chapter"),
                ],
            ),
        };
    }
    if event == "abandon" {
        return QuestOutcome::Abort {
            step: QuestStepSpec {
                takes: Vec::new(),
                gives: Vec::new(),
                exp: 0,
                sp: 0,
                status: QuestStatus::Created,
                variables: BTreeMap::new(),
                beginner_received: None,
            },
            html: Some(page(
                ch.name,
                "You abandoned this chapter. You may accept it again from the original quest giver.",
                &[],
            )),
        };
    }
    let stage_idx = if ctx.cond >= 1 {
        (ctx.cond - 1) as usize
    } else {
        return QuestOutcome::None;
    };
    let Some(stage) = ch.stages.get(stage_idx) else {
        return QuestOutcome::None;
    };
    if stage.npc != npc_id || !progress(stage, ctx, names).1 {
        return QuestOutcome::None;
    }
    let complete = stage_idx + 1 == ch.stages.len();
    let adena = if complete {
        ((ch.reward.adena as f64) * ctx.quest_adena_rate).floor() as i64
    } else {
        0
    };
    let mut variables = BTreeMap::new();
    let next_cond = ctx.cond + 1;
    if !complete {
        variables.insert("cond".to_owned(), next_cond.to_string());
    }
    let next_ctx = ForestContext {
        status: if complete {
            QuestStatus::Completed
        } else {
            QuestStatus::Started
        },
        cond: if complete { 0 } else { next_cond },
        kills: Vec::new(),
        variables: variables.clone(),
        level: ctx.level,
        quest_adena_rate: ctx.quest_adena_rate,
        unequipped_counts: ctx.unequipped_counts.clone(),
        prev_completed: ctx.prev_completed,
        next_started_or_completed: ctx.next_started_or_completed,
    };
    let html = if complete {
        Some(completed_page(idx, ch, &next_ctx, npc_id))
    } else {
        on_talk(id, &next_ctx, npc_id, names)
    };
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes: stage.takes.to_vec(),
            gives: if adena > 0 {
                vec![(ADENA_ITEM_ID, adena)]
            } else {
                Vec::new()
            },
            exp: if complete { ch.reward.exp } else { 0 },
            sp: if complete { ch.reward.sp } else { 0 },
            status: next_ctx.status,
            variables,
            beginner_received: None,
        },
        sound: Some(if complete {
            "ItemSound.quest_finish"
        } else {
            "ItemSound.quest_middle"
        }),
        html,
        retalk: false,
    }
}

pub fn on_kill(id: i32, ctx: &ForestContext, target_npc_id: i32) -> QuestOutcome {
    let Some((_, ch)) = find_chapter(id) else {
        return QuestOutcome::None;
    };
    if ctx.cond < 1 {
        return QuestOutcome::None;
    }
    let Some(stage) = ch.stages.get((ctx.cond - 1) as usize) else {
        return QuestOutcome::None;
    };
    if stage.hunts.is_empty() {
        return QuestOutcome::None;
    }
    let Some(h_idx) = stage
        .hunts
        .iter()
        .position(|h| h.targets.contains(&target_npc_id))
    else {
        return QuestOutcome::None;
    };
    let mut kills = ctx.kills.clone();
    if kills.len() <= h_idx {
        kills.resize(h_idx + 1, 0);
    }
    if kills[h_idx] >= stage.hunts[h_idx].count {
        return QuestOutcome::None;
    }
    kills[h_idx] += 1;
    let all_done = stage
        .hunts
        .iter()
        .enumerate()
        .all(|(i, h)| kills.get(i).copied().unwrap_or(0) >= h.count);

    let mut variables = ctx.variables.clone();
    // Encoded as JSON array string so the JS facade stores the native JS array `kills`.
    variables.insert("kills_json".to_owned(), encode_u32_array(&kills));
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
        sound: if all_done {
            Some("ItemSound.quest_middle")
        } else {
            None
        },
        html: None,
        retalk: false,
    }
}

pub fn decode_kills_var(raw: Option<&str>) -> Vec<u32> {
    raw.map(parse_u32_array).unwrap_or_default()
}
