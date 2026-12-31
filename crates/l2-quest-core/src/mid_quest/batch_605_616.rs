//! Pure-safe Rust table-driven engine for the 12 Ketra Orcs & Varka Silenos quests
//! (`Q605..=Q616`), including the two Divine Stone of Wisdom (`7081`) quests (`Q609`, `Q615`)
//! required by the third-profession Saga quests (`Q70..=Q100`).
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[605, 606, 607, 608, 609, 610, 611, 612, 613, 614, 615, 616];

const KEY_OF_THIEF: i32 = 1661;
const DIVINE_STONE_OF_WISDOM: i32 = 7081;
const UDANS_EYE: i32 = 8684;
const ASEFAS_EYE: i32 = 8685;
const EYE_DESPAWN_MS: i32 = 10_000;

const KETRA_BETRAYAL_BOSSES: &[i32] = &[10299, 10302];
const VARKA_BETRAYAL_BOSSES: &[i32] = &[10309, 10312];

const KETRA_MARKS: &[i32] = &[7211, 7212, 7213, 7214, 7215];
const VARKA_MARKS: &[i32] = &[7221, 7222, 7223, 7224, 7225];

const VARKA_GRUNTS: &[i32] = &[1350, 1351, 1353, 1354, 1355];
const VARKA_CAPTAINS: &[i32] = &[1357, 1358, 1360, 1361, 1362, 1364, 1369, 1370];
const VARKA_OFFICERS: &[i32] = &[1365, 1366, 1368, 1371, 1372, 1373, 1374, 1375];
const VARKA_ALL: &[i32] = &[
    1350, 1351, 1353, 1354, 1355, 1357, 1358, 1360, 1361, 1362, 1364, 1365, 1366, 1368, 1369, 1370,
    1371, 1372, 1373, 1374, 1375,
];
const VARKA_MANE_MOBS: &[i32] = &[
    1350, 1353, 1354, 1355, 1357, 1358, 1360, 1362, 1364, 1365, 1366, 1368, 1369, 1371, 1373,
];

const KETRA_GRUNTS: &[i32] = &[1324, 1325, 1327, 1328, 1329];
const KETRA_CAPTAINS: &[i32] = &[1331, 1332, 1334, 1335, 1336, 1338, 1343, 1344];
const KETRA_OFFICERS: &[i32] = &[1339, 1340, 1342, 1345, 1346, 1347, 1348, 1349];
const KETRA_ALL: &[i32] = &[
    1324, 1325, 1327, 1328, 1329, 1331, 1332, 1334, 1335, 1336, 1338, 1339, 1340, 1342, 1343, 1344,
    1345, 1346, 1347, 1348, 1349,
];
const KETRA_MOLAR_MOBS: &[i32] = &[
    1324, 1327, 1328, 1329, 1331, 1332, 1334, 1336, 1338, 1339, 1340, 1342, 1343, 1345, 1347,
];

const Q605_KILL_WITH_BETRAYAL: &[i32] = &[
    1324, 1325, 1327, 1328, 1329, 1331, 1332, 1334, 1335, 1336, 1338, 1339, 1340, 1342, 1343, 1344,
    1345, 1346, 1347, 1348, 1349, 10299, 10302, 1350, 1351, 1353, 1354, 1355, 1357, 1358, 1360,
    1361, 1362, 1364, 1365, 1366, 1368, 1369, 1370, 1371, 1372, 1373, 1374, 1375,
];
const Q611_KILL_WITH_BETRAYAL: &[i32] = &[
    1324, 1325, 1327, 1328, 1329, 1331, 1332, 1334, 1335, 1336, 1338, 1339, 1340, 1342, 1343, 1344,
    1345, 1346, 1347, 1348, 1349, 1350, 1351, 1353, 1354, 1355, 1357, 1358, 1360, 1361, 1362, 1364,
    1365, 1366, 1368, 1369, 1370, 1371, 1372, 1373, 1374, 1375, 10309, 10312,
];
const Q607_KILL_WITH_BETRAYAL: &[i32] = &[
    1324, 1325, 1327, 1328, 1329, 1331, 1332, 1334, 1335, 1336, 1338, 1339, 1340, 1342, 1343, 1344,
    1345, 1346, 1347, 1348, 1349, 10299, 10302, 10309,
];
const Q608_KILL_WITH_BETRAYAL: &[i32] = &[
    1324, 1325, 1327, 1328, 1329, 1331, 1332, 1334, 1335, 1336, 1338, 1339, 1340, 1342, 1343, 1344,
    1345, 1346, 1347, 1348, 1349, 10299, 10302, 10312,
];
const Q610_KILL_WITH_BETRAYAL: &[i32] = &[
    1324, 1325, 1327, 1328, 1329, 1331, 1332, 1334, 1335, 1336, 1338, 1339, 1340, 1342, 1343, 1344,
    1345, 1346, 1347, 1348, 1349, 10299, 10302, 10316,
];
const Q613_KILL_WITH_BETRAYAL: &[i32] = &[
    1350, 1351, 1353, 1354, 1355, 1357, 1358, 1360, 1361, 1362, 1364, 1365, 1366, 1368, 1369, 1370,
    1371, 1372, 1373, 1374, 1375, 10299, 10309, 10312,
];
const Q614_KILL_WITH_BETRAYAL: &[i32] = &[
    1350, 1351, 1353, 1354, 1355, 1357, 1358, 1360, 1361, 1362, 1364, 1365, 1366, 1368, 1369, 1370,
    1371, 1372, 1373, 1374, 1375, 10302, 10309, 10312,
];
const Q616_KILL_WITH_BETRAYAL: &[i32] = &[
    1350, 1351, 1353, 1354, 1355, 1357, 1358, 1360, 1361, 1362, 1364, 1365, 1366, 1368, 1369, 1370,
    1371, 1372, 1373, 1374, 1375, 10306, 10309, 10312,
];
const VARKA_WAR_WITH_BETRAYAL: &[i32] = &[
    1324, 1325, 1327, 1328, 1329, 1331, 1332, 1334, 1335, 1336, 1338, 1339, 1340, 1342, 1343, 1344,
    1345, 1346, 1347, 1348, 1349, 10299, 10302, 1350, 1353, 1354, 1355, 1357, 1358, 1360, 1362,
    1364, 1365, 1366, 1368, 1369, 1371, 1373,
];
const KETRA_WAR_WITH_BETRAYAL: &[i32] = &[
    1324, 1327, 1328, 1329, 1331, 1332, 1334, 1336, 1338, 1339, 1340, 1342, 1343, 1345, 1347, 1350,
    1351, 1353, 1354, 1355, 1357, 1358, 1360, 1361, 1362, 1364, 1365, 1366, 1368, 1369, 1370, 1371,
    1372, 1373, 1374, 1375, 10309, 10312,
];

const KETRA_ALLIANCE_NPCS: &[i32] = &[8371];
const KETRA_WAR_NPCS: &[i32] = &[8370];
const KETRA_MAGIC1_NPCS: &[i32] = &[8371, 8372, 8561];
const KETRA_MAGIC2_NPCS: &[i32] = &[8372, 8560];
const KETRA_ALLIANCE_ITEMS: &[i32] = &[7211, 7212, 7213, 7214, 7215, 7216, 7217, 7218];

const VARKA_ALLIANCE_NPCS: &[i32] = &[8378];
const VARKA_WAR_NPCS: &[i32] = &[8377];
const VARKA_MAGIC1_NPCS: &[i32] = &[8378, 8379, 8559];
const VARKA_MAGIC2_NPCS: &[i32] = &[8379, 8558];
const VARKA_ALLIANCE_ITEMS: &[i32] = &[7221, 7222, 7223, 7224, 7225, 7226, 7227, 7228];

#[derive(Clone, Copy)]
struct FactionSpec {
    label: &'static str,
    enemy_label: &'static str,
    herald: i32,
    elder: i32,
    shaman: i32,
    enemy_box: i32,
    alliance_qid: i32,
    war_qid: i32,
    courage_qid: i32,
    commander_qid: i32,
    magic1_qid: i32,
    magic2_qid: i32,
    marks: &'static [i32],
    enemy_marks: &'static [i32],
    grunt_badge: i32,
    captain_badge: i32,
    officer_badge: i32,
    grunt_mobs: &'static [i32],
    captain_mobs: &'static [i32],
    officer_mobs: &'static [i32],
    war_item: i32,
    war_mobs: &'static [i32],
    war_reward_item: i32,
    courage_boss: i32,
    courage_head: i32,
    courage_totem: i32,
    commander_boss: i32,
    commander_head: i32,
    commander_totem: i32,
    stolen_totem: i32,
    totem: i32,
    enemy_altar: i32,
    spirit_boss: i32,
    spirit_heart: i32,
}

const KETRA: FactionSpec = FactionSpec {
    label: "Ketra Orcs",
    enemy_label: "Varka Silenos",
    herald: 8371,
    elder: 8370,
    shaman: 8372,
    enemy_box: 8561,
    alliance_qid: 605,
    war_qid: 606,
    courage_qid: 607,
    commander_qid: 608,
    magic1_qid: 609,
    magic2_qid: 610,
    marks: KETRA_MARKS,
    enemy_marks: VARKA_MARKS,
    grunt_badge: 7216,
    captain_badge: 7217,
    officer_badge: 7218,
    grunt_mobs: VARKA_GRUNTS,
    captain_mobs: VARKA_CAPTAINS,
    officer_mobs: VARKA_OFFICERS,
    war_item: 7233,
    war_mobs: VARKA_MANE_MOBS,
    war_reward_item: 7186,
    courage_boss: 10309,
    courage_head: 7235,
    courage_totem: 7219,
    commander_boss: 10312,
    commander_head: 7236,
    commander_totem: 7220,
    stolen_totem: 7237,
    totem: 7238,
    enemy_altar: 8560,
    spirit_boss: 10316,
    spirit_heart: 7239,
};

const VARKA: FactionSpec = FactionSpec {
    label: "Varka Silenos",
    enemy_label: "Ketra Orcs",
    herald: 8378,
    elder: 8377,
    shaman: 8379,
    enemy_box: 8559,
    alliance_qid: 611,
    war_qid: 612,
    courage_qid: 613,
    commander_qid: 614,
    magic1_qid: 615,
    magic2_qid: 616,
    marks: VARKA_MARKS,
    enemy_marks: KETRA_MARKS,
    grunt_badge: 7226,
    captain_badge: 7227,
    officer_badge: 7228,
    grunt_mobs: KETRA_GRUNTS,
    captain_mobs: KETRA_CAPTAINS,
    officer_mobs: KETRA_OFFICERS,
    war_item: 7234,
    war_mobs: KETRA_MOLAR_MOBS,
    war_reward_item: 7187,
    courage_boss: 10299,
    courage_head: 7240,
    courage_totem: 7229,
    commander_boss: 10302,
    commander_head: 7241,
    commander_totem: 7230,
    stolen_totem: 7242,
    totem: 7243,
    enemy_altar: 8558,
    spirit_boss: 10306,
    spirit_heart: 7244,
};

const ALLIANCE_MIN_LEVEL: i32 = 74;
const WAR_MIN_LEVEL: i32 = 74;
const HIGH_MIN_LEVEL: i32 = 75;
const WAR_TURNIN_QTY: i64 = 100;
const WAR_REWARD_QTY: i64 = 20;
const BOSS_REWARD_EXP: i64 = 10_000;

/// `(next_tier_1_based, required_grunts, required_captains, required_officers, required_totem)`
fn tier_requirements(f: &FactionSpec, next_tier: i32) -> Option<(i64, i64, i64, Option<i32>)> {
    match next_tier {
        1 => Some((100, 0, 0, None)),
        2 => Some((200, 100, 0, None)),
        3 => Some((300, 200, 100, None)),
        4 => Some((300, 300, 200, Some(f.courage_totem))),
        5 => Some((400, 400, 200, Some(f.commander_totem))),
        _ => None,
    }
}

fn faction_for(id: i32) -> Option<&'static FactionSpec> {
    match id {
        605..=610 => Some(&KETRA),
        611..=616 => Some(&VARKA),
        _ => None,
    }
}

fn alliance_level(ctx: &MidQuestContext, marks: &[i32]) -> i32 {
    for (idx, &mark) in marks.iter().enumerate().rev() {
        if ctx.has(mark) {
            return (idx + 1) as i32;
        }
    }
    0
}

fn has_any(ctx: &MidQuestContext, items: &[i32]) -> bool {
    items.iter().any(|&id| ctx.has(id))
}

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp,
        sp: 0,
        status,
        variables,
        preserve_live_vars: false,
        pk: None,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

fn with_cond(cond: i32) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn quest_items_for(id: i32) -> &'static [i32] {
    match id {
        605 => KETRA_ALLIANCE_ITEMS,
        606 => &[7233],
        607 => &[7235],
        608 => &[7236],
        // Keep 7081 (Divine Stone of Wisdom) and 1661 (Key of Thief) untouched on abort.
        609 => &[7237],
        610 => &[7239],
        611 => VARKA_ALLIANCE_ITEMS,
        612 => &[7234],
        613 => &[7240],
        614 => &[7241],
        615 => &[7242],
        616 => &[7244],
        _ => &[],
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    let (name, npcs, start_npcs, kill_npcs): (&str, &[i32], &[i32], &[i32]) = match id {
        605 => ("Alliance with Ketra Orcs", KETRA_ALLIANCE_NPCS, KETRA_ALLIANCE_NPCS, Q605_KILL_WITH_BETRAYAL),
        606 => ("War with Varka Silenos", KETRA_WAR_NPCS, KETRA_WAR_NPCS, VARKA_WAR_WITH_BETRAYAL),
        607 => ("Prove Your Courage!", KETRA_WAR_NPCS, KETRA_WAR_NPCS, Q607_KILL_WITH_BETRAYAL),
        608 => ("Slay the Enemy Commander!", KETRA_WAR_NPCS, KETRA_WAR_NPCS, Q608_KILL_WITH_BETRAYAL),
        609 => ("Magical Power of Water - Part 1", KETRA_MAGIC1_NPCS, KETRA_ALLIANCE_NPCS, Q605_KILL_WITH_BETRAYAL),
        610 => ("Magical Power of Water - Part 2", KETRA_MAGIC2_NPCS, KETRA_MAGIC2_NPCS, Q610_KILL_WITH_BETRAYAL),
        611 => ("Alliance with Varka Silenos", VARKA_ALLIANCE_NPCS, VARKA_ALLIANCE_NPCS, Q611_KILL_WITH_BETRAYAL),
        612 => ("War with Ketra Orcs", VARKA_WAR_NPCS, VARKA_WAR_NPCS, KETRA_WAR_WITH_BETRAYAL),
        613 => ("Prove Your Courage!", VARKA_WAR_NPCS, VARKA_WAR_NPCS, Q613_KILL_WITH_BETRAYAL),
        614 => ("Slay the Enemy Commander!", VARKA_WAR_NPCS, VARKA_WAR_NPCS, Q614_KILL_WITH_BETRAYAL),
        615 => ("Magical Power of Fire - Part 1", VARKA_MAGIC1_NPCS, VARKA_ALLIANCE_NPCS, Q611_KILL_WITH_BETRAYAL),
        616 => ("Magical Power of Fire - Part 2", VARKA_MAGIC2_NPCS, VARKA_MAGIC2_NPCS, Q616_KILL_WITH_BETRAYAL),
        _ => return None,
    };
    Some(MidQuestMeta {
        id,
        name,
        npcs,
        start_npcs,
        kill_npcs,
        quest_items: quest_items_for(id),
        quest_spawns: match id {
            609 => &[UDANS_EYE],
            610 => &[10316],
            615 => &[ASEFAS_EYE],
            616 => &[10306],
            _ => &[],
        },
        has_on_kill: !kill_npcs.is_empty(),
        has_on_abort: true,
        needs_adena_rate: false,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: true,
        needs_owned_spawns: matches!(id, 609 | 610 | 615 | 616),
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    })
}

pub fn attack_npcs(id: i32) -> &'static [i32] {
    match id {
        609 => VARKA_ALL,
        615 => KETRA_ALL,
        _ => &[],
    }
}

fn magic1_eye_alert(f: &FactionSpec, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || has_any(ctx, f.enemy_marks) || ctx.cond() != 2 {
        return MidQuestOutcome::none();
    }
    let (enemy_mobs, eye_npc) = if f.magic1_qid == 609 {
        (VARKA_ALL, UDANS_EYE)
    } else {
        (KETRA_ALL, ASEFAS_EYE)
    };
    if !enemy_mobs.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        Vec::new(),
        0,
        QuestStatus::Started,
        with_cond(3),
    ))
    .spawn_at_actor(eye_npc, EYE_DESPAWN_MS);
    out
}

pub fn on_attack(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    let Some(f) = faction_for(id) else {
        return MidQuestOutcome::none();
    };
    if id != f.magic1_qid {
        return MidQuestOutcome::none();
    }
    magic1_eye_alert(f, ctx, npc_id)
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    let Some(f) = faction_for(id) else {
        return MidEventNpcs::None;
    };
    if id == f.alliance_qid {
        return if matches!(event, "start" | "upgrade" | "quit") {
            MidEventNpcs::One(f.herald)
        } else {
            MidEventNpcs::None
        };
    }
    if id == f.war_qid {
        return if matches!(event, "start" | "exchange" | "quit") {
            MidEventNpcs::One(f.elder)
        } else {
            MidEventNpcs::None
        };
    }
    if id == f.courage_qid || id == f.commander_qid {
        return if matches!(event, "start" | "finish" | "quit") {
            MidEventNpcs::One(f.elder)
        } else {
            MidEventNpcs::None
        };
    }
    if id == f.magic1_qid {
        return match event {
            "start" => MidEventNpcs::One(f.herald),
            "brief" | "finish" | "quit" => MidEventNpcs::One(f.shaman),
            "steal" => MidEventNpcs::One(f.enemy_box),
            _ => MidEventNpcs::None,
        };
    }
    if id == f.magic2_qid {
        return match event {
            "start" | "finish" | "quit" => MidEventNpcs::One(f.shaman),
            "summon" => MidEventNpcs::One(f.enemy_altar),
            _ => MidEventNpcs::None,
        };
    }
    MidEventNpcs::None
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    let Some(f) = faction_for(id) else {
        return false;
    };
    if has_any(ctx, f.enemy_marks) {
        return false;
    }
    if ctx.is_started() {
        return true;
    }
    let min_lv = if id == f.alliance_qid || id == f.war_qid {
        ALLIANCE_MIN_LEVEL
    } else {
        HIGH_MIN_LEVEL
    };
    if ctx.level < min_lv {
        return false;
    }
    if id == f.alliance_qid {
        return !has_any(ctx, f.enemy_marks);
    }
    if id == f.war_qid {
        return alliance_level(ctx, f.marks) >= 1;
    }
    if id == f.magic1_qid {
        return alliance_level(ctx, f.marks) >= 2;
    }
    if id == f.magic2_qid {
        return alliance_level(ctx, f.marks) >= 2 && ctx.has(f.totem);
    }
    if id == f.courage_qid {
        return alliance_level(ctx, f.marks) >= 3 && !ctx.has(f.courage_totem);
    }
    if id == f.commander_qid {
        return alliance_level(ctx, f.marks) >= 4 && !ctx.has(f.commander_totem);
    }
    false
}

fn alliance_on_talk(f: &FactionSpec, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != f.herald {
        return MidQuestOutcome::none();
    }
    let qid = f.alliance_qid;
    if !ctx.is_started() {
        if has_any(ctx, f.enemy_marks) {
            return MidQuestOutcome::html_only(page(
                f.label,
                &format!("Break your pact with the {} before seeking our alliance.", f.enemy_label),
                "",
            ));
        }
        if ctx.level < ALLIANCE_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                f.label,
                "Reach level 74 before proving your loyalty.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            f.label,
            &format!("Hunt the {} and bring their badges to earn our mark of alliance.", f.enemy_label),
            &link(qid, "start", "Swear alliance"),
        ));
    }
    if has_any(ctx, f.enemy_marks) {
        return MidQuestOutcome::none();
    }
    let tier = alliance_level(ctx, f.marks);
    if tier >= 5 {
        return MidQuestOutcome::html_only(page(
            f.label,
            "You already hold our highest mark of alliance.",
            &link(qid, "quit", "End alliance"),
        ));
    }
    let next = tier + 1;
    let Some((req_g, req_c, req_o, req_totem)) = tier_requirements(f, next) else {
        return MidQuestOutcome::none();
    };
    let ready = ctx.count(f.grunt_badge) >= req_g
        && ctx.count(f.captain_badge) >= req_c
        && ctx.count(f.officer_badge) >= req_o
        && req_totem.is_none_or(|t| ctx.has(t));
    if ready {
        return MidQuestOutcome::html_only(page(
            f.label,
            &format!("You have proven worthy of Alliance Level {next}."),
            &link(qid, "upgrade", &format!("Receive Mark of Alliance Lv.{next}")),
        ));
    }
    let totem_hint = match req_totem {
        Some(7219) => " and 1 Totem of Valor",
        Some(7220) => " and 1 Totem of Wisdom",
        Some(7229) => " and 1 Feather of Valor",
        Some(7230) => " and 1 Feather of Wisdom",
        _ => "",
    };
    MidQuestOutcome::html_only(page(
        f.label,
        &format!(
            "Next tier ({next}) requires {req_g} grunt, {req_c} captain, and {req_o} officer badges{totem_hint}."
        ),
        &link(qid, "quit", "End alliance"),
    ))
}

fn alliance_on_event(f: &FactionSpec, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if ctx.active_npc_talk_id != f.herald {
        return MidQuestOutcome::none();
    }
    match event {
        "start"
            if !ctx.is_started()
                && ctx.level >= ALLIANCE_MIN_LEVEL
                && !has_any(ctx, f.enemy_marks) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, QuestStatus::Started, with_cond(1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                f.label,
                &format!("Hunt the {} to collect badges for our alliance.", f.enemy_label),
                "",
            ))
        }
        "upgrade" if ctx.is_started() && !has_any(ctx, f.enemy_marks) => {
            let tier = alliance_level(ctx, f.marks);
            let next = tier + 1;
            let Some((req_g, req_c, req_o, req_totem)) = tier_requirements(f, next) else {
                return MidQuestOutcome::none();
            };
            if ctx.count(f.grunt_badge) < req_g
                || ctx.count(f.captain_badge) < req_c
                || ctx.count(f.officer_badge) < req_o
                || req_totem.is_some_and(|t| !ctx.has(t))
            {
                return MidQuestOutcome::none();
            }
            let mut takes = vec![(f.grunt_badge, req_g)];
            if req_c > 0 {
                takes.push((f.captain_badge, req_c));
            }
            if req_o > 0 {
                takes.push((f.officer_badge, req_o));
            }
            if let Some(totem) = req_totem {
                takes.push((totem, 1));
            }
            if tier > 0 {
                let old_mark = f.marks[(tier - 1) as usize];
                takes.push((old_mark, ctx.count(old_mark)));
            }
            let new_mark = f.marks[(next - 1) as usize];
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                takes,
                vec![(new_mark, 1)],
                0,
                QuestStatus::Started,
                with_cond((next + 1).min(6)),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                f.label,
                &format!("You now hold the Mark of Alliance Level {next}."),
                "",
            ))
        }
        "quit" if ctx.is_started() => {
            let mut takes = Vec::new();
            for &id in &[f.grunt_badge, f.captain_badge, f.officer_badge] {
                let c = ctx.count(id);
                if c > 0 {
                    takes.push((id, c));
                }
            }
            for &mark in f.marks {
                let c = ctx.count(mark);
                if c > 0 {
                    takes.push((mark, c));
                }
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(takes, Vec::new(), 0, QuestStatus::Created, BTreeMap::new()))
                .sound(SOUND_FINISH);
            out.with_html(page(f.label, "Your alliance is dissolved.", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn alliance_on_kill(
    f: &FactionSpec,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if has_any(ctx, f.enemy_marks) {
        return MidQuestOutcome::none();
    }
    let tier = alliance_level(ctx, f.marks);
    if tier >= 5 {
        return MidQuestOutcome::none();
    }
    let next = tier + 1;
    let Some((req_g, req_c, req_o, _)) = tier_requirements(f, next) else {
        return MidQuestOutcome::none();
    };
    let drop = if f.grunt_mobs.contains(&npc_id) && ctx.count(f.grunt_badge) < req_g {
        Some(f.grunt_badge)
    } else if req_c > 0 && f.captain_mobs.contains(&npc_id) && ctx.count(f.captain_badge) < req_c {
        Some(f.captain_badge)
    } else if req_o > 0 && f.officer_mobs.contains(&npc_id) && ctx.count(f.officer_badge) < req_o {
        Some(f.officer_badge)
    } else {
        None
    };
    let Some(badge_id) = drop else {
        return MidQuestOutcome::none();
    };
    if rng_int(100, rng()) >= 75 {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(badge_id, 1)],
        0,
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_ITEMGET);
    out
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    let Some(f) = faction_for(id) else {
        return MidQuestOutcome::none();
    };
    if has_any(ctx, f.enemy_marks) {
        return MidQuestOutcome::none();
    }
    if id == f.alliance_qid {
        return alliance_on_talk(f, ctx, npc_id);
    }
    if id == f.war_qid {
        if npc_id != f.elder {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < WAR_MIN_LEVEL || alliance_level(ctx, f.marks) < 1 {
                return MidQuestOutcome::html_only(page(
                    f.label,
                    "Reach level 74 and earn our Alliance Mark first.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                f.label,
                &format!("Bring {WAR_TURNIN_QTY} trophies from the {} for supplies.", f.enemy_label),
                &link(id, "start", "Join the war"),
            ));
        }
        if ctx.count(f.war_item) >= WAR_TURNIN_QTY {
            return MidQuestOutcome::html_only(page(
                f.label,
                "Trade your collected war trophies for clan supplies.",
                &link(id, "exchange", &format!("Exchange {WAR_TURNIN_QTY} trophies")),
            ));
        }
        return MidQuestOutcome::html_only(page(
            f.label,
            &format!("Collected: {}/{WAR_TURNIN_QTY}.", ctx.count(f.war_item)),
            &link(id, "quit", "Withdraw"),
        ));
    }
    if id == f.courage_qid || id == f.commander_qid {
        if npc_id != f.elder {
            return MidQuestOutcome::none();
        }
        let (req_tier, head, totem) = if id == f.courage_qid {
            (3, f.courage_head, f.courage_totem)
        } else {
            (4, f.commander_head, f.commander_totem)
        };
        if !ctx.is_started() {
            if ctx.level < HIGH_MIN_LEVEL || alliance_level(ctx, f.marks) < req_tier {
                return MidQuestOutcome::html_only(page(
                    f.label,
                    &format!("Reach level 75 and Alliance Level {req_tier} first."),
                    "",
                ));
            }
            if ctx.has(totem) {
                return MidQuestOutcome::html_only(page(
                    f.label,
                    "You already carry this proof of honor.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                f.label,
                "Slay the enemy champion and bring back their head.",
                &link(id, "start", "Accept challenge"),
            ));
        }
        if ctx.has(head) {
            return MidQuestOutcome::html_only(page(
                f.label,
                "You defeated our foe! Claim your totem and experience.",
                &link(id, "finish", "Turn in head"),
            ));
        }
        return MidQuestOutcome::html_only(page(
            f.label,
            "The enemy champion still lives.",
            &link(id, "quit", "Abandon"),
        ));
    }
    if id == f.magic1_qid {
        if !ctx.is_started() {
            if npc_id != f.herald {
                return MidQuestOutcome::none();
            }
            if ctx.level < HIGH_MIN_LEVEL || alliance_level(ctx, f.marks) < 2 {
                return MidQuestOutcome::html_only(page(
                    f.label,
                    "Reach level 75 and Alliance Level 2 before taking this task.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                f.label,
                "Our shaman seeks a stolen totem from the enemy camp. In return you will earn a Divine Stone of Wisdom.",
                &link(id, "start", "Accept mission"),
            ));
        }
        let cond = ctx.cond();
        return match (cond, npc_id) {
            (1, npc) if npc == f.shaman => MidQuestOutcome::html_only(page(
                f.label,
                "Use a Key of Thief to open the enemy box quietly and bring back the stolen totem.",
                &link(id, "brief", "Understood"),
            )),
            (2 | 3, npc) if npc == f.enemy_box && ctx.has(KEY_OF_THIEF) && !ctx.has(f.stolen_totem) => {
                MidQuestOutcome::html_only(page(
                    "Locked Box",
                    "Use one Key of Thief to slip open the box and retrieve the totem.",
                    &link(id, "steal", "Open with Key of Thief"),
                ))
            }
            (2 | 3, npc) if npc == f.enemy_box && !ctx.has(f.stolen_totem) => {
                MidQuestOutcome::html_only(page(
                    "Locked Box",
                    "You need a Key of Thief to unlock this box.",
                    "",
                ))
            }
            (3, npc) if npc == f.shaman => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    Vec::new(),
                    Vec::new(),
                    0,
                    QuestStatus::Started,
                    with_cond(2),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    f.label,
                    "You were spotted! Slip back into the enemy camp quietly and try again.",
                    "",
                ))
            }
            (4, npc) if npc == f.shaman && ctx.has(f.stolen_totem) => MidQuestOutcome::html_only(page(
                f.label,
                "Well done! Take this totem and a Divine Stone of Wisdom.",
                &link(id, "finish", "Hand over stolen totem"),
            )),
            (_, npc) if npc == f.shaman => MidQuestOutcome::html_only(page(
                f.label,
                "Retrieve the stolen totem from the enemy camp's box.",
                &link(id, "quit", "Abandon mission"),
            )),
            _ => MidQuestOutcome::none(),
        };
    }
    if id == f.magic2_qid {
        if npc_id == f.enemy_altar {
            if ctx.is_started() && ctx.cond() == 1 && ctx.has(f.totem) {
                return MidQuestOutcome::html_only(page(
                    "Sacred Totem",
                    "Offer the totem to summon the elemental spirit.",
                    &link(id, "summon", "Summon the elemental spirit"),
                ));
            }
            if ctx.is_started() && ctx.cond() == 2 && !ctx.has(f.spirit_heart) && !ctx.has_owned_spawn(f.spirit_boss) {
                return MidQuestOutcome::html_only(page(
                    "Sacred Totem",
                    "The elemental spirit faded before defeat. Summon it again.",
                    &link(id, "summon", "Summon the elemental spirit"),
                ));
            }
            return MidQuestOutcome::none();
        }
        if npc_id != f.shaman {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < HIGH_MIN_LEVEL || alliance_level(ctx, f.marks) < 2 || !ctx.has(f.totem) {
                return MidQuestOutcome::html_only(page(
                    f.label,
                    "Bring the totem from Part 1 at level 75+ with Alliance Level 2 or higher.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                f.label,
                "Take the totem to the enemy altar to summon and defeat the rival elemental spirit.",
                &link(id, "start", "Accept Part 2"),
            ));
        }
        if ctx.has(f.spirit_heart) {
            return MidQuestOutcome::html_only(page(
                f.label,
                "The elemental spirit is vanquished. Receive your reward.",
                &link(id, "finish", "Deliver heart"),
            ));
        }
        return MidQuestOutcome::html_only(page(
            f.label,
            "Summon the elemental spirit at the enemy altar and bring back its heart.",
            &link(id, "quit", "Abandon"),
        ));
    }
    MidQuestOutcome::none()
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    _rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let Some(f) = faction_for(id) else {
        return MidQuestOutcome::none();
    };
    if has_any(ctx, f.enemy_marks) {
        return MidQuestOutcome::none();
    }
    let npc = ctx.active_npc_talk_id;
    if id == f.alliance_qid {
        return alliance_on_event(f, ctx, event);
    }
    if id == f.war_qid && npc == f.elder {
        return match event {
            "start" if !ctx.is_started() && ctx.level >= WAR_MIN_LEVEL && alliance_level(ctx, f.marks) >= 1 => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(Vec::new(), Vec::new(), 0, QuestStatus::Started, with_cond(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page(f.label, "Hunt enemy soldiers and bring back their trophies.", ""))
            }
            "exchange"
                if ctx.is_started()
                    && alliance_level(ctx, f.marks) >= 1
                    && ctx.count(f.war_item) >= WAR_TURNIN_QTY => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    vec![(f.war_item, WAR_TURNIN_QTY)],
                    vec![(f.war_reward_item, WAR_REWARD_QTY)],
                    0,
                    QuestStatus::Started,
                    with_cond(1),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(f.label, "Take these supplies and keep fighting.", ""))
            }
            "quit" if ctx.is_started() => {
                let c = ctx.count(f.war_item);
                let takes = if c > 0 { vec![(f.war_item, c)] } else { Vec::new() };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(takes, Vec::new(), 0, QuestStatus::Created, BTreeMap::new()))
                    .sound(SOUND_FINISH);
                out.with_html(page(f.label, "You have left the war effort.", ""))
            }
            _ => MidQuestOutcome::none(),
        };
    }
    if (id == f.courage_qid || id == f.commander_qid) && npc == f.elder {
        let (req_tier, head, totem) = if id == f.courage_qid {
            (3, f.courage_head, f.courage_totem)
        } else {
            (4, f.commander_head, f.commander_totem)
        };
        return match event {
            "start"
                if !ctx.is_started()
                    && ctx.level >= HIGH_MIN_LEVEL
                    && alliance_level(ctx, f.marks) >= req_tier
                    && !ctx.has(totem) =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(Vec::new(), Vec::new(), 0, QuestStatus::Started, with_cond(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page(f.label, "Bring back the enemy champion's head.", ""))
            }
            "finish" if ctx.is_started() && ctx.has(head) => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    vec![(head, ctx.count(head))],
                    vec![(totem, 1)],
                    BOSS_REWARD_EXP,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page(f.label, "Accept this sacred proof of your valor.", ""))
            }
            "quit" if ctx.is_started() => {
                let c = ctx.count(head);
                let takes = if c > 0 { vec![(head, c)] } else { Vec::new() };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(takes, Vec::new(), 0, QuestStatus::Created, BTreeMap::new()))
                    .sound(SOUND_FINISH);
                out.with_html(page(f.label, "Return when you are ready.", ""))
            }
            _ => MidQuestOutcome::none(),
        };
    }
    if id == f.magic1_qid {
        return match event {
            "start"
                if !ctx.is_started()
                    && npc == f.herald
                    && ctx.level >= HIGH_MIN_LEVEL
                    && alliance_level(ctx, f.marks) >= 2 =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(Vec::new(), Vec::new(), 0, QuestStatus::Started, with_cond(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page(f.label, "Speak with the shaman for your infiltration orders.", ""))
            }
            "brief" if ctx.is_started() && npc == f.shaman && matches!(ctx.cond(), 1 | 3) => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(Vec::new(), Vec::new(), 0, QuestStatus::Started, with_cond(2)))
                    .sound(SOUND_MIDDLE);
                out.with_html(page(
                    f.label,
                    "Unlock the enemy box using a Key of Thief and return with the stolen totem.",
                    "",
                ))
            }
            "steal"
                if ctx.is_started()
                    && npc == f.enemy_box
                    && ctx.cond() == 2
                    && ctx.has(KEY_OF_THIEF)
                    && !ctx.has(f.stolen_totem) =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    vec![(KEY_OF_THIEF, 1)],
                    vec![(f.stolen_totem, 1)],
                    0,
                    QuestStatus::Started,
                    with_cond(4),
                ))
                .sound(SOUND_ITEMGET);
                out.with_html(page(
                    "Locked Box",
                    "You claimed the stolen totem without raising the alarm.",
                    "",
                ))
            }
            "steal"
                if ctx.is_started()
                    && npc == f.enemy_box
                    && ctx.cond() == 3
                    && ctx.has(KEY_OF_THIEF)
                    && !ctx.has(f.stolen_totem) =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    vec![(KEY_OF_THIEF, 1)],
                    Vec::new(),
                    0,
                    QuestStatus::Started,
                    with_cond(3),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Locked Box",
                    "The camp guards noticed you! Return to the shaman before trying again.",
                    "",
                ))
            }
            "finish"
                if ctx.is_started()
                    && npc == f.shaman
                    && ctx.cond() == 4
                    && ctx.has(f.stolen_totem) =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    vec![(f.stolen_totem, ctx.count(f.stolen_totem))],
                    vec![(f.totem, 1), (DIVINE_STONE_OF_WISDOM, 1)],
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page(
                    f.label,
                    "Accept the blessed totem and this Divine Stone of Wisdom.",
                    "",
                ))
            }
            "quit" if ctx.is_started() && npc == f.shaman => {
                let c = ctx.count(f.stolen_totem);
                let takes = if c > 0 { vec![(f.stolen_totem, c)] } else { Vec::new() };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(takes, Vec::new(), 0, QuestStatus::Created, BTreeMap::new()))
                    .sound(SOUND_FINISH);
                out.with_html(page(f.label, "Mission abandoned.", ""))
            }
            _ => MidQuestOutcome::none(),
        };
    }
    if id == f.magic2_qid {
        return match event {
            "start"
                if !ctx.is_started()
                    && npc == f.shaman
                    && !has_any(ctx, f.enemy_marks)
                    && ctx.level >= HIGH_MIN_LEVEL
                    && alliance_level(ctx, f.marks) >= 2
                    && ctx.has(f.totem) =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    Vec::new(),
                    Vec::new(),
                    0,
                    QuestStatus::Started,
                    with_cond(1),
                ))
                .sound(SOUND_ACCEPT);
                out.with_html(page(
                    f.label,
                    "Take the totem to the enemy altar to summon the elemental spirit.",
                    "",
                ))
            }
            "summon"
                if ctx.is_started()
                    && npc == f.enemy_altar
                    && !ctx.has(f.spirit_heart)
                    && !ctx.has_owned_spawn(f.spirit_boss)
                    && ((ctx.cond() == 1 && ctx.has(f.totem)) || ctx.cond() == 2) =>
            {
                let takes = if ctx.cond() == 1 {
                    vec![(f.totem, 1)]
                } else {
                    Vec::new()
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    takes,
                    Vec::new(),
                    0,
                    QuestStatus::Started,
                    with_cond(2),
                ))
                .spawn_at_npc(f.spirit_boss, 600_000)
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Sacred Totem",
                    "The elemental spirit appears!",
                    "",
                ))
            }
            "finish" if ctx.is_started() && npc == f.shaman && ctx.has(f.spirit_heart) => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    vec![(f.spirit_heart, ctx.count(f.spirit_heart))],
                    Vec::new(),
                    BOSS_REWARD_EXP,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page(f.label, "The spirit is defeated. Take your reward.", ""))
            }
            "quit" if ctx.is_started() && npc == f.shaman => {
                let c = ctx.count(f.spirit_heart);
                let takes = if c > 0 { vec![(f.spirit_heart, c)] } else { Vec::new() };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(takes, Vec::new(), 0, QuestStatus::Created, BTreeMap::new()))
                    .sound(SOUND_FINISH);
                out.with_html(page(f.label, "Quest abandoned.", ""))
            }
            _ => MidQuestOutcome::none(),
        };
    }
    MidQuestOutcome::none()
}

pub fn on_kill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let Some(f) = faction_for(id) else {
        return MidQuestOutcome::none();
    };
    // C4 betrayal penalty: slaying an allied faction member or allied raid boss
    // downgrades/strips the alliance mark and terminates the active faction quest.
    let (allied_mobs, allied_bosses) = if f.alliance_qid == 605 {
        (KETRA_ALL, KETRA_BETRAYAL_BOSSES)
    } else {
        (VARKA_ALL, VARKA_BETRAYAL_BOSSES)
    };
    if allied_mobs.contains(&npc_id) || allied_bosses.contains(&npc_id) {
        let mut takes = Vec::new();
        for &iid in quest_items_for(id) {
            let c = ctx.count(iid);
            if c > 0 {
                takes.push((iid, c));
            }
        }
        let mut gives = Vec::new();
        let ally_lv = alliance_level(ctx, f.marks);
        if id == f.alliance_qid && ally_lv >= 1 {
            let cur_mark = f.marks[(ally_lv - 1) as usize];
            if !takes.iter().any(|&(k, _)| k == cur_mark) && ctx.count(cur_mark) > 0 {
                takes.push((cur_mark, ctx.count(cur_mark)));
            }
            if ally_lv >= 2 {
                gives.push((f.marks[(ally_lv - 2) as usize], 1));
            }
        }
        let (next_status, next_vars) = if id == f.alliance_qid && ally_lv >= 2 {
            (QuestStatus::Started, with_cond(ally_lv))
        } else {
            (QuestStatus::Created, BTreeMap::new())
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(takes, gives, 0, next_status, next_vars))
            .sound(SOUND_FINISH);
        return out;
    }
    if has_any(ctx, f.enemy_marks) {
        return MidQuestOutcome::none();
    }
    if id == f.magic1_qid {
        return magic1_eye_alert(f, ctx, npc_id);
    }
    if id == f.alliance_qid {
        return alliance_on_kill(f, ctx, npc_id, rng);
    }
    if id == f.war_qid
        && alliance_level(ctx, f.marks) >= 1
        && f.war_mobs.contains(&npc_id)
        && rng_int(100, rng()) < 70
    {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(f.war_item, 1)],
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ))
        .sound(SOUND_ITEMGET);
        return out;
    }
    let boss_drop = if id == f.courage_qid && npc_id == f.courage_boss && !ctx.has(f.courage_head) {
        Some((f.courage_head, 2))
    } else if id == f.commander_qid && npc_id == f.commander_boss && !ctx.has(f.commander_head) {
        Some((f.commander_head, 2))
    } else if id == f.magic2_qid && ctx.cond() == 2 && npc_id == f.spirit_boss && !ctx.has(f.spirit_heart) {
        Some((f.spirit_heart, 3))
    } else {
        None
    };
    if let Some((item_id, next_cond)) = boss_drop {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(item_id, 1)],
            0,
            QuestStatus::Started,
            with_cond(next_cond),
        ))
        .sound(SOUND_MIDDLE);
        return out;
    }
    MidQuestOutcome::none()
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let items = quest_items_for(id);
    if items.is_empty() {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.abandon(items);
    out
}
