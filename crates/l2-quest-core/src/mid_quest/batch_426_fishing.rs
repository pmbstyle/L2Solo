//! Pure-safe Rust repeatable quest engine for `Q426` ("Quest for Fishing Shot").
//!
//! Any Fishing Guild Member (`8562..=8579`, `8696`, `8697`) offers the quest at any level.
//! Hunting monsters drop Sweet Fluid (`7586`), which exchanges for grade-specific Fishing Shots:
//! - Non-grade (`6535`): 66 per Sweet Fluid
//! - D-grade (`6536`): 40 per Sweet Fluid
//! - C-grade (`6537`): 28 per Sweet Fluid
//! - B-grade (`6538`): 8 per Sweet Fluid
//! - A-grade (`6539`): 5 per Sweet Fluid
//! - S-grade (`6540`): 4 per Sweet Fluid
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET,
};

pub const IDS: &[i32] = &[426];

const Q426_SWEET_FLUID: i32 = 7586;
/// Conservative base drop probability for Sweet Fluid (`7586`) on eligible hunting monsters.
const Q426_DROP_CHANCE: f64 = 0.25;
const Q426_QUEST_ITEMS: &[i32] = &[Q426_SWEET_FLUID];
const Q426_START_NPCS: &[i32] = &[
    8562, 8563, 8564, 8565, 8566, 8567, 8568, 8569, 8570, 8571, 8572, 8573, 8574, 8575, 8576,
    8577, 8578, 8579, 8696, 8697,
];

/// Exchange table: `(event_suffix, item_id, label, shots_per_fluid)`.
const Q426_EXCHANGES: &[(&str, i32, &str, i64)] = &[
    ("none", 6535, "Fishing Shot: non-grade (x66)", 66),
    ("d", 6536, "Fishing Shot: D-grade (x40)", 40),
    ("c", 6537, "Fishing Shot: C-grade (x28)", 28),
    ("b", 6538, "Fishing Shot: B-grade (x8)", 8),
    ("a", 6539, "Fishing Shot: A-grade (x5)", 5),
    ("s", 6540, "Fishing Shot: S-grade (x4)", 4),
];

/// Spawned C4 outdoor hunting monsters dropping Sweet Fluid for fishing shots.
const Q426_KILL_NPCS: &[i32] = &[
    3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 19,
    20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35,
    36, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52,
    53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 66, 67, 68, 70,
    72, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88,
    89, 90, 92, 93, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106,
    107, 108, 109, 110, 112, 113, 114, 115, 117, 118, 120, 121, 130, 131, 132, 134,
    135, 136, 137, 143, 144, 145, 146, 147, 153, 154, 155, 156, 157, 158, 160, 161,
    162, 168, 171, 176, 190, 191, 192, 193, 197, 198, 199, 200, 201, 202, 203, 204,
    205, 206, 207, 208, 209, 210, 211, 213, 214, 215, 216, 217, 218, 219, 220, 221,
    222, 223, 224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 237,
    238, 239, 240, 241, 242, 243, 244, 245, 246, 248, 249, 250, 251, 252, 253, 254,
    265, 266, 267, 268, 269, 270, 271, 286, 291, 292, 307, 308, 310, 311, 312, 313,
    314, 316, 317, 318, 319, 320, 321, 322, 323, 324, 325, 326, 327, 328, 329, 330,
    331, 333, 335, 336, 338, 340, 341, 342, 343, 345, 346, 348, 349, 350, 351, 353,
    356, 357, 358, 359, 360, 361, 362, 363, 364, 365, 368, 369, 370, 371, 372, 373,
    374, 375, 378, 379, 380, 381, 382, 385, 386, 387, 388, 389, 390, 392, 393, 400,
    401, 402, 403, 404, 410, 411, 415, 416, 418, 420, 421, 422, 423, 424, 425, 426,
    427, 428, 429, 432, 433, 435, 436, 437, 438, 439, 442, 446, 447, 448, 449, 450,
    455, 456, 457, 458, 460, 461, 462, 463, 464, 466, 468, 469, 470, 471, 472, 473,
    474, 475, 476, 477, 478, 479, 480, 481, 483, 487, 488, 489, 491, 494, 495, 496,
    497, 498, 499, 500, 501, 502, 504, 505, 506, 507, 508, 509, 510, 511, 514, 515,
    517, 518, 521, 525, 526, 528, 529, 530, 531, 532, 533, 534, 535, 536, 537, 538,
    539, 540, 541, 542, 543, 544, 545, 546, 547, 548, 549, 550, 551, 552, 553, 554,
    555, 556, 557, 558, 559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570,
    571, 572, 573, 574, 575, 576, 577, 578, 579, 580, 581, 582, 583, 584, 585, 586,
    587, 588, 589, 590, 591, 592, 593, 594, 595, 596, 597, 598, 599, 600, 601, 602,
    603, 604, 605, 606, 607, 608, 609, 610, 611, 612, 613, 614, 615, 616, 617, 618,
    619, 620, 621, 622, 623, 624, 625, 626, 627, 628, 629, 630, 631, 632, 633, 634,
    635, 636, 637, 638, 639, 640, 641, 642, 643, 644, 645, 646, 647, 648, 649, 650,
    651, 652, 654, 655, 656, 657, 658, 659, 660, 661, 662, 663, 664, 665, 666, 667,
    668, 669, 670, 671, 672, 673, 674, 675, 676, 677, 678, 679, 680, 681, 682, 683,
    684, 685, 686, 745, 747, 749, 751, 753, 755, 756, 757, 758, 761, 763, 767, 771,
    772, 773, 775, 776, 777, 778, 779, 780, 781, 782, 783, 784, 786, 788, 790, 792,
    794, 796, 798, 800, 802, 804, 806, 808, 809, 810, 811, 812, 814, 815, 816, 819,
    822, 824, 825, 828, 829, 833, 834, 836, 837, 839, 841, 843, 845, 847, 849, 859,
    936, 937, 939, 940, 941, 943, 944, 978, 979, 983, 985, 991, 994, 1023, 1024, 1025,
    1026, 1034, 1058, 1060, 1061, 1066, 1068, 1071, 1072, 1075, 1078, 1081, 1100, 1101, 1102, 1103,
    1104, 1105, 1106, 1107, 1117, 1125, 1261, 1262, 1263, 1264, 1269, 1270, 1271, 1272, 1273, 1314,
    1316, 1318, 1320, 1322, 1376, 1378, 1380, 1382, 1384, 1387, 1390, 1393, 1395, 1508, 1510, 1511,
    1512, 1514, 1516, 1517, 1518, 1520, 1523, 1526, 1527, 1528, 1530, 1533, 1534, 1536, 1539, 1540,
    1542, 1543, 1544, 1605, 1606, 1611, 1612, 1617, 1618, 1623, 1624, 1629, 1630, 1635, 1636, 1638,
    1639, 1641, 1644, 1652, 1654, 1655, 1656, 1657,
];

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp: 0,
        sp: 0,
        status,
        variables,
        preserve_live_vars: false,
        pk: None,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    if id != 426 {
        return None;
    }
    Some(MidQuestMeta {
        id: 426,
        name: "Quest for Fishing Shot",
        npcs: Q426_START_NPCS,
        start_npcs: Q426_START_NPCS,
        kill_npcs: Q426_KILL_NPCS,
        quest_items: Q426_QUEST_ITEMS,
        quest_spawns: &[],
        has_on_kill: true,
        has_on_abort: true,
        needs_adena_rate: false,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: true,
        needs_owned_spawns: false,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    })
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    if id != 426 {
        return MidEventNpcs::None;
    }
    if event == "start"
        || event == "quit"
        || event.starts_with("exchange_")
        || event.starts_with("exchange_all_")
    {
        MidEventNpcs::Many(Q426_START_NPCS)
    } else {
        MidEventNpcs::None
    }
}

pub fn can_talk(id: i32, _ctx: &MidQuestContext) -> bool {
    id == 426
}

fn exchange_links(fluid: i64) -> String {
    let mut lines = Vec::new();
    for &(suffix, _, label, rate) in Q426_EXCHANGES {
        lines.push(link(426, &format!("exchange_{suffix}"), &format!("Trade 1 for {label}")));
        if fluid > 1 {
            lines.push(link(
                426,
                &format!("exchange_all_{suffix}"),
                &format!("Trade all {fluid} (x{})", fluid.saturating_mul(rate)),
            ));
        }
    }
    lines.push(link(426, "quit", "Stop collecting Sweet Fluid"));
    lines.join("<br>")
}

fn q426_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q426_START_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        return MidQuestOutcome::html_only(page(
            "Quest for Fishing Shot",
            "Hunt monsters to gather Sweet Fluid, then bring it to any Fishing Guild Member to exchange for Fishing Shots.",
            &link(426, "start", "Accept Quest for Fishing Shot"),
        ));
    }
    let fluid = ctx.count(Q426_SWEET_FLUID);
    if fluid <= 0 {
        return MidQuestOutcome::html_only(page(
            "Quest for Fishing Shot",
            "You do not have any Sweet Fluid yet. Keep hunting monsters and return when you have some.",
            &link(426, "quit", "Stop this quest"),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Quest for Fishing Shot",
        &format!("You carry {fluid} Sweet Fluid. Choose a Fishing Shot grade:"),
        &exchange_links(fluid),
    ))
}

fn q426_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if !Q426_START_NPCS.contains(&ctx.active_npc_talk_id) {
        return MidQuestOutcome::none();
    }
    if event == "start" {
        if ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let mut vars = BTreeMap::new();
        vars.insert("cond".to_owned(), "1".to_owned());
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), Vec::new(), QuestStatus::Started, vars))
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Quest for Fishing Shot",
            "Sweet Fluid will now drop from monsters you hunt. Return to exchange it for Fishing Shots.",
            "",
        ));
    }
    if event == "quit" && ctx.is_started() {
        let mut out = MidQuestOutcome::none();
        out.abandon(Q426_QUEST_ITEMS);
        out.sound(SOUND_FINISH);
        return out.with_html(page(
            "Quest for Fishing Shot",
            "You stopped collecting Sweet Fluid.",
            "",
        ));
    }
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let (suffix, trade_all) = if let Some(s) = event.strip_prefix("exchange_all_") {
        (s, true)
    } else if let Some(s) = event.strip_prefix("exchange_") {
        (s, false)
    } else {
        return MidQuestOutcome::none();
    };
    let Some(&(_, shot_id, label, rate)) = Q426_EXCHANGES.iter().find(|&&(k, _, _, _)| k == suffix)
    else {
        return MidQuestOutcome::none();
    };
    let have = ctx.count(Q426_SWEET_FLUID);
    if have <= 0 {
        return MidQuestOutcome::html_only(page(
            "Quest for Fishing Shot",
            "You need at least 1 Sweet Fluid to exchange for Fishing Shots.",
            "",
        ));
    }
    let used = if trade_all { have } else { 1 };
    let shots = used.saturating_mul(rate);
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        vec![(Q426_SWEET_FLUID, used)],
        vec![(shot_id, shots)],
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_FINISH);
    out.with_html(page(
        "Quest for Fishing Shot",
        &format!("Exchanged {used} Sweet Fluid for {shots} {label}."),
        "",
    ))
}

fn q426_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || !Q426_KILL_NPCS.contains(&npc_id) || rng() >= Q426_DROP_CHANCE {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q426_SWEET_FLUID, 1)],
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_ITEMGET);
    out
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if id == 426 {
        q426_on_talk(ctx, npc_id)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_event(id: i32, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if id == 426 {
        q426_on_event(ctx, event)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_kill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if id == 426 {
        q426_on_kill(ctx, npc_id, rng)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    if id != 426 {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.abandon(Q426_QUEST_ITEMS);
    out
}
