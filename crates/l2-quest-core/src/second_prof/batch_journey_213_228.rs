//! Second-profession trial and testimony quests `Q213`, `Q214`, `Q215`,
//! `Q221`, `Q222`, `Q223`, and `Q228`.

use crate::declarative::NameLookup;
use crate::mid_quest::MidEventNpcs;
use crate::second_prof::{
    h_page, held_quest_takes, journey_can_talk, journey_event_npcs, journey_on_event,
    journey_on_kill, journey_on_talk, link, quest_drop_amount, rng_int, HStepSpec, JourneyDrop,
    JourneyRow, JourneySpec, SecondProfContext, SecondProfMeta, SecondProfOutcome, ADENA_ITEM_ID,
};

pub const IDS: &[i32] = &[213, 214, 215, 221, 222, 223, 228];

const DIMENSIONAL_DIAMOND: i32 = 7562;

fn empty_meta(id: i32, name: &'static str) -> SecondProfMeta {
    SecondProfMeta {
        id,
        name,
        npcs: &[],
        start_npcs: &[],
        kill_npcs: &[],
        quest_items: &[],
        quest_spawns: &[],
        personal_npcs: &[],
        exclusive_spawns: &[],
        equipped_quest_items: &[],
        quest_recipes: &[],
        attack_npcs: &[],
        skill_npcs: &[],
        radar_points: &[],
        extra_name_item_ids: &[],
        extra_name_npc_ids: &[],
        has_client_condition: false,
        has_on_kill: true,
        has_on_attack: false,
        has_on_summon_death: false,
        has_on_skill_see: false,
        is_pet_quest: false,
        needs_names: true,
        needs_adena_rate: false,
        needs_active_summon: false,
        needs_equipped_weapon: false,
        needs_hatchling: false,
        living_spawn_check_npc: 0,
    }
}

// =========================================================================
// Q213 — Trial of the Seeker
// =========================================================================

const Q213_START_NPC: i32 = 7106;
const Q213_NPCS: &[i32] = &[7106, 7064, 7684, 7715, 7526];
const Q213_KILL_NPCS: &[i32] = &[198, 211, 495, 80, 249, 158, 234, 270, 88, 580];
const Q213_QUEST_ITEMS: &[i32] = &[
    2647, 2648, 2649, 2650, 2651, 2652, 2653, 2654, 2655, 2656, 2657, 2658, 2659, 2660, 2661, 2662,
    2663, 2664, 2665, 2666, 2667, 2668, 2669, 2670, 2671, 2672,
];

const Q213_STATIC_ROWS: &[JourneyRow] = &[
    JourneyRow {
        cond: 1,
        npc: 7064,
        next_cond: 2,
        takes: &[(2647, 1)],
        gives: &[(2648, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 2,
        npc: 7064,
        next_cond: 3,
        takes: &[(2648, 1), (2653, 1)],
        gives: &[(2649, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 3,
        npc: 7064,
        next_cond: 4,
        takes: &[(2649, 1), (2654, 1), (2655, 1), (2656, 1), (2657, 1)],
        gives: &[(2650, 1), (2658, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 4,
        npc: 7684,
        next_cond: 5,
        takes: &[(2650, 1)],
        gives: &[(2651, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 5,
        npc: 7064,
        next_cond: 6,
        takes: &[(2651, 1)],
        gives: &[(2652, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 6,
        npc: 7684,
        next_cond: 7,
        takes: &[(2652, 1), (2658, 1)],
        gives: &[(2659, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 7,
        npc: 7684,
        next_cond: 8,
        takes: &[(2659, 1), (2660, 10)],
        gives: &[(2661, 1), (2662, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 8,
        npc: 7715,
        next_cond: 9,
        takes: &[(2661, 1), (2662, 1)],
        gives: &[(2663, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 9,
        npc: 7526,
        next_cond: 10,
        takes: &[(2663, 1)],
        gives: &[(2664, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 10,
        npc: 7715,
        next_cond: 11,
        takes: &[(2664, 1)],
        gives: &[(2665, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 12,
        npc: 7064,
        next_cond: 13,
        takes: &[(2666, 1)],
        gives: &[(2667, 1)],
        min_level: Some(36),
    },
    JourneyRow {
        cond: 13,
        npc: 7064,
        next_cond: 14,
        takes: &[(2667, 1), (2668, 1), (2669, 1), (2670, 1), (2671, 1)],
        gives: &[(2672, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 14,
        npc: 7106,
        next_cond: 0,
        takes: &[(2672, 1)],
        gives: &[(2673, 1), (DIMENSIONAL_DIAMOND, 8)],
        min_level: None,
    },
];

const Q213_ROW_11_LOW: JourneyRow = JourneyRow {
    cond: 11,
    npc: 7064,
    next_cond: 12,
    takes: &[(2665, 1)],
    gives: &[(2666, 1)],
    min_level: None,
};

const Q213_ROW_11_HIGH: JourneyRow = JourneyRow {
    cond: 11,
    npc: 7064,
    next_cond: 13,
    takes: &[(2665, 1)],
    gives: &[(2667, 1)],
    min_level: None,
};

const Q213_DROPS: &[JourneyDrop] = &[
    JourneyDrop {
        cond: 2,
        npc: 198,
        item: 2653,
        limit: 1,
        chance: 10,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 3,
        npc: 211,
        item: 2654,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 3,
        npc: 495,
        item: 2655,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 3,
        npc: 80,
        item: 2656,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 3,
        npc: 249,
        item: 2657,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 7,
        npc: 158,
        item: 2660,
        limit: 10,
        chance: 30,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 13,
        npc: 234,
        item: 2668,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 13,
        npc: 270,
        item: 2669,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 13,
        npc: 88,
        item: 2670,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 13,
        npc: 580,
        item: 2671,
        limit: 1,
        chance: 25,
        req_items: &[],
        forbid_item: None,
    },
];

const Q213_SPEC: JourneySpec = JourneySpec {
    id: 213,
    name: "Trial of the Seeker",
    start_npc: Q213_START_NPC,
    npcs: Q213_NPCS,
    quest_items: Q213_QUEST_ITEMS,
    start_items: &[(2647, 1)],
    intro: "Dufner in Giran sends you to Terry in Dion to investigate dark bezoars and their hosts.",
    exp: 72126,
    sp: 11000,
    drops: Q213_DROPS,
};

fn q213_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 35 && matches!(ctx.class_id, 7 | 22 | 35)
}

fn q213_rows(ctx: &SecondProfContext) -> Vec<JourneyRow> {
    let mut out = Vec::with_capacity(Q213_STATIC_ROWS.len() + 1);
    out.extend_from_slice(Q213_STATIC_ROWS);
    out.push(if ctx.level < 36 {
        Q213_ROW_11_LOW
    } else {
        Q213_ROW_11_HIGH
    });
    out
}

fn q213_note(ctx: &SecondProfContext) -> &'static str {
    if matches!(ctx.cond(), 11 | 12) {
        "<br>Terry requires level 36 to identify the hosts."
    } else {
        ""
    }
}

// =========================================================================
// Q214 — Trial of the Scholar
// =========================================================================

const Q214_START_NPC: i32 = 7461;
const Q214_NPCS: &[i32] = &[
    7070, 7071, 7103, 7111, 7115, 7230, 7316, 7458, 7461, 7608, 7609, 7610, 7611, 7612,
];
const Q214_KILL_NPCS: &[i32] = &[580, 68, 269, 235, 279, 554, 201, 158, 552, 567];
const Q214_QUEST_ITEMS: &[i32] = &[
    2675, 2676, 2677, 2678, 2679, 2680, 2681, 2682, 2683, 2684, 2685, 2686, 2687, 2688, 2689, 2690,
    2691, 2692, 2693, 2694, 2695, 2696, 2697, 2698, 2699, 2700, 2701, 2702, 2703, 2704, 2705, 2706,
    2707, 2708, 2709, 2710, 2711, 2712, 2713, 2714, 2715, 2716, 2717, 2718, 2719, 2720,
];

const Q214_STATIC_ROWS: &[JourneyRow] = &[
    JourneyRow {
        cond: 1,
        npc: 7070,
        next_cond: 2,
        takes: &[],
        gives: &[(2689, 1), (2692, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 2,
        npc: 7608,
        next_cond: 3,
        takes: &[(2692, 1)],
        gives: &[(2679, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 3,
        npc: 7071,
        next_cond: 4,
        takes: &[(2679, 1)],
        gives: &[(2681, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 4,
        npc: 7608,
        next_cond: 5,
        takes: &[(2681, 1)],
        gives: &[(2680, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 5,
        npc: 7609,
        next_cond: 6,
        takes: &[(2680, 1)],
        gives: &[(2683, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 6,
        npc: 7608,
        next_cond: 7,
        takes: &[(2683, 1)],
        gives: &[(2682, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 7,
        npc: 7609,
        next_cond: 8,
        takes: &[(2682, 1)],
        gives: &[(2684, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 8,
        npc: 7608,
        next_cond: 9,
        takes: &[(2684, 1)],
        gives: &[(2685, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 9,
        npc: 7071,
        next_cond: 10,
        takes: &[(2685, 1)],
        gives: &[(2686, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 10,
        npc: 7608,
        next_cond: 11,
        takes: &[(2686, 1), (2687, 5)],
        gives: &[(2688, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 11,
        npc: 7070,
        next_cond: 12,
        takes: &[(2688, 1), (2689, 1)],
        gives: &[(2693, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 12,
        npc: 7461,
        next_cond: 13,
        takes: &[(2693, 1), (2675, 1)],
        gives: &[(2676, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 13,
        npc: 7115,
        next_cond: 14,
        takes: &[],
        gives: &[(2694, 1), (2690, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 14,
        npc: 7115,
        next_cond: 15,
        takes: &[(2694, 1), (2690, 1), (2695, 5), (2696, 5), (2697, 2)],
        gives: &[(2698, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 16,
        npc: 7461,
        next_cond: 17,
        takes: &[(2678, 1)],
        gives: &[(2677, 1)],
        min_level: Some(36),
    },
    JourneyRow {
        cond: 17,
        npc: 7610,
        next_cond: 18,
        takes: &[],
        gives: &[(2691, 1), (2699, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 18,
        npc: 7111,
        next_cond: 19,
        takes: &[(2699, 1)],
        gives: &[(2700, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 19,
        npc: 7609,
        next_cond: 20,
        takes: &[(2700, 1)],
        gives: &[(2701, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 20,
        npc: 7111,
        next_cond: 21,
        takes: &[(2701, 1)],
        gives: &[(2702, 1), (2703, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 21,
        npc: 7230,
        next_cond: 22,
        takes: &[(2702, 1)],
        gives: &[(2704, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 22,
        npc: 7316,
        next_cond: 23,
        takes: &[(2704, 1)],
        gives: &[(2706, 1), (2713, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 23,
        npc: 7611,
        next_cond: 24,
        takes: &[(2713, 1)],
        gives: &[(2705, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 24,
        npc: 7610,
        next_cond: 25,
        takes: &[
            (2706, 1),
            (2707, 1),
            (2708, 1),
            (2709, 1),
            (2691, 1),
            (2705, 1),
            (2703, 1),
        ],
        gives: &[(2720, 1)],
        min_level: None,
    },
    JourneyRow {
        cond: 25,
        npc: 7461,
        next_cond: 0,
        takes: &[(2677, 1), (2720, 1)],
        gives: &[(2674, 1), (DIMENSIONAL_DIAMOND, 8)],
        min_level: None,
    },
];

const Q214_ROW_15_LOW: JourneyRow = JourneyRow {
    cond: 15,
    npc: 7461,
    next_cond: 16,
    takes: &[(2698, 1), (2676, 1)],
    gives: &[(2678, 1)],
    min_level: None,
};

const Q214_ROW_15_HIGH: JourneyRow = JourneyRow {
    cond: 15,
    npc: 7461,
    next_cond: 17,
    takes: &[(2698, 1), (2676, 1)],
    gives: &[(2677, 1)],
    min_level: None,
};

const Q214_DROPS: &[JourneyDrop] = &[
    JourneyDrop {
        cond: 10,
        npc: 580,
        item: 2687,
        limit: 5,
        chance: 50,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 14,
        npc: 68,
        item: 2695,
        limit: 5,
        chance: 50,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 14,
        npc: 269,
        item: 2696,
        limit: 5,
        chance: 50,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 14,
        npc: 235,
        item: 2697,
        limit: 2,
        chance: 100,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 14,
        npc: 279,
        item: 2697,
        limit: 2,
        chance: 50,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 24,
        npc: 554,
        item: 2708,
        limit: 1,
        chance: 30,
        req_items: &[],
        forbid_item: None,
    },
    JourneyDrop {
        cond: 24,
        npc: 201,
        item: 2716,
        limit: 10,
        chance: 100,
        req_items: &[(2711, 1), (2715, 1)],
        forbid_item: Some(2709),
    },
    JourneyDrop {
        cond: 24,
        npc: 158,
        item: 2717,
        limit: 12,
        chance: 100,
        req_items: &[(2711, 1), (2715, 1)],
        forbid_item: Some(2709),
    },
    JourneyDrop {
        cond: 24,
        npc: 552,
        item: 2718,
        limit: 5,
        chance: 100,
        req_items: &[(2711, 1), (2715, 1)],
        forbid_item: Some(2709),
    },
    JourneyDrop {
        cond: 24,
        npc: 567,
        item: 2719,
        limit: 5,
        chance: 100,
        req_items: &[(2711, 1), (2715, 1)],
        forbid_item: Some(2709),
    },
];

const Q214_SPEC: JourneySpec = JourneySpec {
    id: 214,
    name: "Trial of the Scholar",
    start_npc: Q214_START_NPC,
    npcs: Q214_NPCS,
    quest_items: Q214_QUEST_ITEMS,
    start_items: &[(2675, 1)],
    intro: "Mirien in Dion asks you to study under Sylvain, Jurek and Cronos. Begin with High Priest Sylvain.",
    exp: 80265,
    sp: 30000,
    drops: Q214_DROPS,
};

fn q214_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 35 && matches!(ctx.class_id, 11 | 26 | 39)
}

fn q214_rows(ctx: &SecondProfContext) -> Vec<JourneyRow> {
    let mut out = Vec::with_capacity(Q214_STATIC_ROWS.len() + 5);
    out.extend_from_slice(Q214_STATIC_ROWS);
    out.push(if ctx.level < 36 {
        Q214_ROW_15_LOW
    } else {
        Q214_ROW_15_HIGH
    });
    if ctx.cond() != 24 {
        return out;
    }
    if !ctx.has_one(2707) {
        if !ctx.has_one(2710) && !ctx.has_one(2714) {
            out.push(JourneyRow {
                cond: 24,
                npc: 7103,
                next_cond: 24,
                takes: &[],
                gives: &[(2710, 1)],
                min_level: None,
            });
        }
        if ctx.has_one(2710) {
            out.push(JourneyRow {
                cond: 24,
                npc: 7608,
                next_cond: 24,
                takes: &[(2710, 1)],
                gives: &[(2714, 1)],
                min_level: None,
            });
        }
        if ctx.has_one(2714) {
            out.push(JourneyRow {
                cond: 24,
                npc: 7103,
                next_cond: 24,
                takes: &[(2714, 1)],
                gives: &[(2707, 1)],
                min_level: None,
            });
        }
    }
    if !ctx.has_one(2709) {
        if !ctx.has_one(2711) {
            out.push(JourneyRow {
                cond: 24,
                npc: 7458,
                next_cond: 24,
                takes: &[],
                gives: &[(2711, 1)],
                min_level: None,
            });
        } else if !ctx.has_one(2715) {
            out.push(JourneyRow {
                cond: 24,
                npc: 7612,
                next_cond: 24,
                takes: &[],
                gives: &[(2715, 1)],
                min_level: None,
            });
        } else {
            out.push(JourneyRow {
                cond: 24,
                npc: 7612,
                next_cond: 24,
                takes: &[
                    (2711, 1),
                    (2715, 1),
                    (2716, 10),
                    (2717, 12),
                    (2718, 5),
                    (2719, 5),
                ],
                gives: &[(2709, 1)],
                min_level: None,
            });
        }
    }
    out
}

fn q214_note(ctx: &SecondProfContext) -> &'static str {
    if matches!(ctx.cond(), 15 | 16) {
        "<br>Mirien requires level 36 before the test of Cronos."
    } else {
        ""
    }
}

// =========================================================================
// Q215 — Trial of the Pilgrim
// =========================================================================

const Q215_NAME: &str = "Trial of the Pilgrim";
const Q215_START_NPCS: &[i32] = &[7648];
const Q215_NPCS: &[i32] = &[
    7648, 7571, 7649, 7550, 7650, 7651, 7117, 7036, 7362, 7652, 7612,
];
const Q215_KILL_NPCS: &[i32] = &[5116, 5117, 5118];
const Q215_QUEST_ITEMS: &[i32] = &[
    2722, 2723, 2724, 2725, 2726, 2727, 2728, 2729, 2730, 2731, 2732, 2733,
];
const Q215_GERALD_FEE: i64 = 100_000;

struct Q215Step {
    cond: i32,
    npc: i32,
    next_cond: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

const Q215_STEPS: &[Q215Step] = &[
    Q215Step {
        cond: 1,
        npc: 7571,
        next_cond: 2,
        takes: &[(2723, 1)],
        gives: &[],
    },
    Q215Step {
        cond: 2,
        npc: 7649,
        next_cond: 3,
        takes: &[],
        gives: &[],
    },
    Q215Step {
        cond: 4,
        npc: 7649,
        next_cond: 5,
        takes: &[(2725, 1)],
        gives: &[(2724, 1)],
    },
    Q215Step {
        cond: 5,
        npc: 7550,
        next_cond: 6,
        takes: &[],
        gives: &[(2733, 1)],
    },
    Q215Step {
        cond: 6,
        npc: 7651,
        next_cond: 8,
        takes: &[(2733, 1)],
        gives: &[(2727, 1)],
    },
    Q215Step {
        cond: 7,
        npc: 7651,
        next_cond: 8,
        takes: &[(2733, 1)],
        gives: &[(2727, 1)],
    },
    Q215Step {
        cond: 8,
        npc: 7117,
        next_cond: 9,
        takes: &[],
        gives: &[],
    },
    Q215Step {
        cond: 9,
        npc: 7036,
        next_cond: 10,
        takes: &[],
        gives: &[(2728, 1)],
    },
    Q215Step {
        cond: 11,
        npc: 7036,
        next_cond: 12,
        takes: &[(2728, 1), (2729, 1)],
        gives: &[(2730, 1)],
    },
    Q215Step {
        cond: 12,
        npc: 7362,
        next_cond: 13,
        takes: &[],
        gives: &[],
    },
    Q215Step {
        cond: 14,
        npc: 7652,
        next_cond: 15,
        takes: &[(2732, 1)],
        gives: &[(2731, 1)],
    },
    Q215Step {
        cond: 16,
        npc: 7612,
        next_cond: 17,
        takes: &[(2727, 1), (2724, 1), (2730, 1)],
        gives: &[(2722, 1)],
    },
    Q215Step {
        cond: 17,
        npc: 7648,
        next_cond: 0,
        takes: &[(2722, 1)],
        gives: &[(2721, 1), (DIMENSIONAL_DIAMOND, 8)],
    },
];

struct Q215Drop {
    npc: i32,
    cond: i32,
    item: i32,
    next_cond: i32,
    chance_check: bool,
}

const Q215_DROPS: &[Q215Drop] = &[
    Q215Drop {
        npc: 5116,
        cond: 3,
        item: 2725,
        next_cond: 4,
        chance_check: true,
    },
    Q215Drop {
        npc: 5117,
        cond: 10,
        item: 2729,
        next_cond: 11,
        chance_check: false,
    },
    Q215Drop {
        npc: 5118,
        cond: 13,
        item: 2732,
        next_cond: 14,
        chance_check: true,
    },
];

fn q215_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 35 && matches!(ctx.class_id, 15 | 29 | 42 | 50)
}

fn q215_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7648),
        "handin" => MidEventNpcs::Many(Q215_NPCS),
        "buy" | "refund" => MidEventNpcs::One(7650),
        "burn" | "keep" => MidEventNpcs::One(7362),
        _ => MidEventNpcs::None,
    }
}

fn q215_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q215_NAME,
            "You have earned the Mark of Pilgrim.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q215_NAME,
            "Hermit Santiago sends you to Tanapi and Martankus in the Orc Village.",
            &link(215, "start", "Begin the pilgrimage"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let row = Q215_STEPS.iter().find(|r| r.cond == cond);
    let mut actions = Vec::new();
    let mut text = if let Some(r) = row {
        let items = r
            .takes
            .iter()
            .map(|&(item_id, n)| format!("{}: {}/{}", names.item_name(item_id), ctx.count(item_id), n))
            .collect::<Vec<_>>()
            .join("<br>");
        format!("Visit {}.<br>{items}", names.npc_name(r.npc))
    } else {
        match cond {
            3 => "Hunt Lava Salamanders in the Forgotten Temple for the Essence of Flame.",
            6 => "Speak to Dorf in the Dwarven Village. Gerald also offers a book for 100000 Adena.",
            7 => "Take Gerald's book to Dorf in the Dwarven Village.",
            10 => "Defeat Nahir in the Forgotten Temple and return to Priest Potter in Gludin.",
            13 => "Hunt the Black Willow near the Swampland, then visit Uruha.",
            15 => "Return to Andellia in the Elven Village. You may burn or keep the Book of Darkness.",
            _ => "",
        }
        .to_owned()
    };
    if row.is_some_and(|r| id == r.npc && ctx.has_all(r.takes)) {
        actions.push(link(215, "handin", "Speak and continue"));
    }
    if cond == 6 {
        text.push_str("<br>Gerald also offers a book for 100000 Adena. Buying it is optional; Dorf will explain what to do.");
    }
    if id == 7650 && cond == 6 && ctx.has_one(2733) {
        actions.push(link(215, "buy", "Buy Gerald's book for 100000 Adena"));
    }
    if id == 7650 && cond >= 8 && ctx.has_all(&[(2727, 1), (2726, 1)]) {
        actions.push(link(
            215,
            "refund",
            "Return Gerald's book and recover 100000 Adena",
        ));
    }
    if id == 7362 && cond == 15 && ctx.has_one(2731) {
        actions.push(link(215, "burn", "Burn the Book of Darkness"));
        actions.push(link(215, "keep", "Keep the Book of Darkness"));
    }
    SecondProfOutcome::html_only(h_page(Q215_NAME, &text, &actions.join("<br>")))
}

fn q215_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q215_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(2723, 1)]));
        return out.with_retalk(npc);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    if event == "buy"
        && cond == 6
        && ctx.has_all(&[(2733, 1), (ADENA_ITEM_ID, Q215_GERALD_FEE)])
        && !ctx.has_one(2726)
    {
        out.h_step(
            HStepSpec::new(7)
                .takes(vec![(ADENA_ITEM_ID, Q215_GERALD_FEE)])
                .gives(vec![(2726, 1)])
                .var("geraldPaid", "100000"),
        );
    } else if event == "refund"
        && cond >= 8
        && ctx.has_all(&[(2727, 1), (2726, 1)])
        && ctx.get_int("geraldPaid") == 100_000
    {
        out.h_step(
            HStepSpec::new(cond)
                .takes(vec![(2726, 1)])
                .gives(vec![(ADENA_ITEM_ID, Q215_GERALD_FEE)])
                .var("geraldPaid", "0"),
        );
    } else if matches!(event, "burn" | "keep") && cond == 15 && ctx.has_one(2731) {
        let takes = if event == "burn" {
            vec![(2731, 1)]
        } else {
            Vec::new()
        };
        out.h_step(HStepSpec::new(16).takes(takes));
    } else if event == "handin" {
        let Some(row) = Q215_STEPS.iter().find(|r| r.cond == cond && r.npc == npc) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) {
            return SecondProfOutcome::none();
        }
        let finish = row.next_cond == 0;
        let takes = if finish {
            held_quest_takes(ctx, Q215_QUEST_ITEMS)
        } else {
            let mut t = row.takes.to_vec();
            if cond == 16 && ctx.has_one(2731) {
                t.push((2731, 1));
            }
            t
        };
        let mut st = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if finish {
            st = st.completed(77382, 16000);
        }
        out.h_step(st);
    } else {
        return SecondProfOutcome::none();
    }
    out.with_retalk(npc)
}

fn q215_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let Some(row) = Q215_DROPS
        .iter()
        .find(|r| r.npc == ctx.target_npc_id && r.cond == cond)
    else {
        return SecondProfOutcome::none();
    };
    if ctx.has_one(row.item) || (row.chance_check && rng_int(5, rng()) != 1) {
        return SecondProfOutcome::none();
    }
    let mut out = SecondProfOutcome::none();
    out.h_step(HStepSpec::new(row.next_cond).gives(vec![(row.item, 1)]));
    out
}

// =========================================================================
// Q221 — Testimony of Prosperity
// =========================================================================

const Q221_NAME: &str = "Testimony of Prosperity";
const Q221_START_NPCS: &[i32] = &[7104];
const Q221_NPCS: &[i32] = &[
    7104, 7531, 7532, 7533, 7534, 7535, 7536, 7517, 7519, 7553, 7554, 7555, 7556, 7597, 7005, 7368,
    7466, 7620, 7621, 7622,
];
const Q221_KILL_NPCS: &[i32] = &[223, 154, 155, 156, 228, 157, 230, 232, 234, 231, 233];
const Q221_QUEST_RECIPES: &[i32] = &[314];
const Q221_QUEST_ITEMS: &[i32] = &[
    3023, 3030, 3428, 3239, 3240, 3241, 3242, 3243, 3244, 3245, 3246, 3247, 3248, 3249, 3250, 3251,
    3252, 3253, 3254, 3255, 3256, 3257, 3258, 3259, 3260, 3261, 3262, 3263, 3264, 3265, 3266, 3267,
    3268, 3269, 3270, 3271, 3272, 3273, 3274, 3275,
];
const Q221_EXTRA_NAME_ITEMS: &[i32] = &[ADENA_ITEM_ID, 1867];
const Q221_RECEIPTS: [i32; 5] = [3258, 3259, 3260, 3261, 3262];
const Q221_NOTICES: [i32; 5] = [3247, 3248, 3249, 3250, 3251];
const Q221_ELDERS: [i32; 5] = [7532, 7533, 7534, 7535, 7536];

struct Q221Drop {
    ring: i32,
    npc: i32,
    item: i32,
    limit: i64,
    chance: f64,
}

const Q221_DROPS: &[Q221Drop] = &[
    Q221Drop {
        ring: 1,
        npc: 223,
        item: 3265,
        limit: 20,
        chance: 0.3,
    },
    Q221Drop {
        ring: 1,
        npc: 154,
        item: 3265,
        limit: 20,
        chance: 0.6,
    },
    Q221Drop {
        ring: 1,
        npc: 155,
        item: 3265,
        limit: 20,
        chance: 0.8,
    },
    Q221Drop {
        ring: 1,
        npc: 156,
        item: 3265,
        limit: 20,
        chance: 1.0,
    },
    Q221Drop {
        ring: 1,
        npc: 228,
        item: 3266,
        limit: 10,
        chance: 1.0,
    },
    Q221Drop {
        ring: 5,
        npc: 157,
        item: 3273,
        limit: 20,
        chance: 0.2,
    },
    Q221Drop {
        ring: 5,
        npc: 230,
        item: 3273,
        limit: 20,
        chance: 0.3,
    },
    Q221Drop {
        ring: 5,
        npc: 232,
        item: 3273,
        limit: 20,
        chance: 0.5,
    },
    Q221Drop {
        ring: 5,
        npc: 234,
        item: 3273,
        limit: 20,
        chance: 0.6,
    },
    Q221Drop {
        ring: 5,
        npc: 231,
        item: 3274,
        limit: 20,
        chance: 0.5,
    },
    Q221Drop {
        ring: 5,
        npc: 233,
        item: 3275,
        limit: 20,
        chance: 0.5,
    },
];

struct Q221Handin {
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    next: i32,
    remove_recipes: Vec<i32>,
}

impl Q221Handin {
    fn new(takes: Vec<(i32, i64)>, gives: Vec<(i32, i64)>, next: i32) -> Self {
        Self {
            takes,
            gives,
            next,
            remove_recipes: Vec::new(),
        }
    }
}

fn q221_eligible(ctx: &SecondProfContext) -> bool {
    ctx.race == 4 && ctx.level >= 37
}

fn q221_handin(ctx: &SecondProfContext, npc: i32) -> Option<Q221Handin> {
    let cond = ctx.cond();
    let has = |id: i32| ctx.has_one(id);
    if cond == 1 && has(3239) {
        if npc == 7104 {
            return Some(Q221Handin::new(
                vec![(3239, 1), (3241, 1), (3242, 1), (3243, 1), (3244, 1)],
                vec![(3240, 1), (3269, 1)],
                3,
            ));
        }
        if npc == 7531 && !has(3241) {
            return if has(3246) {
                let mut takes = Vec::with_capacity(6);
                takes.push((3246, 1));
                for id in Q221_RECEIPTS {
                    takes.push((id, 1));
                }
                Some(Q221Handin::new(takes, vec![(3241, 1)], cond))
            } else {
                let mut gives = Vec::with_capacity(6);
                gives.push((3246, 1));
                for id in Q221_NOTICES {
                    gives.push((id, 1));
                }
                Some(Q221Handin::new(Vec::new(), gives, cond))
            };
        }
        if has(3246) {
            if let Some(elder) = Q221_ELDERS.iter().position(|&id| id == npc) {
                let receipt = Q221_RECEIPTS.get(elder).copied().unwrap_or(0);
                let notice = Q221_NOTICES.get(elder).copied().unwrap_or(0);
                if receipt != 0 && !has(receipt) {
                    if notice != 0 && has(notice) {
                        return Some(Q221Handin::new(vec![(notice, 1)], Vec::new(), cond));
                    }
                    let contribution: Vec<(i32, i64)> = match elder {
                        0 => vec![(3252, 1)],
                        1 => vec![(3253, 1), (3254, 1)],
                        2 => vec![(3263, 1), (ADENA_ITEM_ID, 5000)],
                        3 => vec![(3257, 1)],
                        4 => vec![(3256, 1)],
                        _ => Vec::new(),
                    };
                    return Some(Q221Handin::new(contribution, vec![(receipt, 1)], cond));
                }
            }
            let ready = |index: usize| {
                let n = Q221_NOTICES.get(index).copied().unwrap_or(0);
                let r = Q221_RECEIPTS.get(index).copied().unwrap_or(0);
                !has(n) && !has(r)
            };
            if npc == 7517 && ready(0) && !has(3252) {
                return Some(Q221Handin::new(Vec::new(), vec![(3252, 1)], cond));
            }
            if npc == 7519 && ready(1) && !has(3253) {
                return Some(Q221Handin::new(Vec::new(), vec![(3253, 1)], cond));
            }
            if npc == 7553 && ready(1) && !has(3254) {
                return if has(3255) {
                    Some(Q221Handin::new(
                        vec![(3255, 1), (1867, 100)],
                        vec![(3254, 1)],
                        cond,
                    ))
                } else {
                    Some(Q221Handin::new(Vec::new(), vec![(3255, 1)], cond))
                };
            }
            if npc == 7555 && ready(2) && !has(3263) {
                return Some(Q221Handin::new(Vec::new(), vec![(3263, 1)], cond));
            }
            if npc == 7554 && ready(3) && !has(3257) {
                return Some(Q221Handin::new(Vec::new(), vec![(3257, 1)], cond));
            }
            if npc == 7556 && ready(4) && !has(3256) {
                return Some(Q221Handin::new(Vec::new(), vec![(3256, 1)], cond));
            }
        }
        if npc == 7597 && !has(3242) {
            return Some(Q221Handin::new(Vec::new(), vec![(3242, 1)], cond));
        }
        if npc == 7005 && !has(3244) && !has(3428) {
            return Some(Q221Handin::new(Vec::new(), vec![(3428, 1)], cond));
        }
        if npc == 7368 && !has(3244) {
            return Some(Q221Handin::new(vec![(3428, 1)], vec![(3244, 1)], cond));
        }
        if npc == 7466 && !has(3243) && !has(3267) {
            return if has(3264) {
                Some(Q221Handin::new(
                    vec![(3264, 1), (3265, 20), (3266, 10)],
                    vec![(3267, 1)],
                    cond,
                ))
            } else {
                Some(Q221Handin::new(Vec::new(), vec![(3264, 1)], cond))
            };
        }
        if npc == 7620 && !has(3243) {
            return Some(Q221Handin::new(vec![(3267, 1)], vec![(3243, 1)], cond));
        }
    }
    if cond == 2 && npc == 7104 {
        return Some(Q221Handin::new(
            vec![(3268, 1)],
            vec![(3240, 1), (3269, 1)],
            3,
        ));
    }
    if cond == 3 && npc == 7621 {
        return Some(Q221Handin::new(Vec::new(), vec![(3270, 1)], 4));
    }
    if cond == 4 && npc == 7622 && has(3270) {
        return Some(Q221Handin::new(vec![(3270, 1)], vec![(3271, 1)], cond));
    }
    if cond == 4 && npc == 7621 {
        return Some(Q221Handin::new(
            vec![(3271, 1), (3269, 1)],
            vec![(3272, 1), (3023, 1)],
            5,
        ));
    }
    if cond == 5 && npc == 7622 {
        return Some(Q221Handin {
            takes: vec![(3030, 1), (3272, 1)],
            gives: vec![(3245, 1)],
            next: 6,
            remove_recipes: vec![314],
        });
    }
    if cond == 6 && npc == 7104 {
        return Some(Q221Handin::new(
            vec![(3240, 1), (3245, 1)],
            vec![(3238, 1), (DIMENSIONAL_DIAMOND, 16)],
            0,
        ));
    }
    None
}

fn q221_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q221_NAME,
            "You have earned the Mark of Prosperity.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q221_NAME,
            "Parman asks for proof of wealth, fertility, abundance and health.",
            &link(221, "start", "Accept the testimony"),
        ));
    }
    let row = q221_handin(ctx, ctx.target_npc_id);
    let cond = ctx.cond();
    let mut text = match cond {
        1 => format!(
            "Gather the Old Account Book from Lockirin, Blessed Seed from Piotur, Recipe of Emilly through Bright, and Elven Wafer through Guard Alvah and Lilith.<br>\
            Collect guild contributions from Chali, Mion, Maryse (100 Animal Skins), Torocco (5000 adena), Bolter and Toma. Visit the five elders with Lockirin's notices first.<br>\
            Mandragora Petals: {}/20; Crimson Moss from Giant Crimson Ants: {}/10.",
            ctx.count(3265),
            ctx.count(3266)
        ),
        2 => "Return to Parman at level 38.".to_owned(),
        3 => "Visit Nikola near Cruma Tower.".to_owned(),
        4 => "Use Nikola's Clay Dough on the Box of Titan, then return the keyhole pattern to Nikola.".to_owned(),
        5 => "Craft the Titan Key and open the Box of Titan. It requires 20 Stakato Shells, 10 Toad Lord Sacs, 10 Spider Thorns and 10 D-grade Crystals.".to_owned(),
        _ => "Return the Maphr Tablet Fragment to Parman.".to_owned(),
    };
    if let Some(ref r) = row {
        if !r.takes.is_empty() {
            text.push_str("<br>");
            let parts = r
                .takes
                .iter()
                .map(|&(id, n)| format!("{}: {}/{}", names.item_name(id), ctx.count(id), n))
                .collect::<Vec<_>>();
            text.push_str(&parts.join("<br>"));
        }
    }
    let action = match row {
        Some(ref r) if ctx.has_all(&r.takes) => {
            link(221, "handin", "Speak and continue the testimony")
        }
        _ => String::new(),
    };
    SecondProfOutcome::html_only(h_page(Q221_NAME, &text, &action))
}

fn q221_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q221_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(3239, 1)]));
        return out.with_retalk(talk_id);
    }
    if event == "handin" && ctx.is_started() {
        let Some(mut row) = q221_handin(ctx, talk_id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(&row.takes) {
            return SecondProfOutcome::none();
        }
        let cond = ctx.cond();
        if cond == 2 && ctx.level < 38 {
            return SecondProfOutcome::html_only(h_page(
                Q221_NAME,
                "Return to Parman at level 38.",
                "",
            ));
        }
        if cond == 1 && talk_id == 7104 && ctx.level < 38 {
            row.next = 2;
            row.gives = vec![(3268, 1)];
        }
        let finish = cond == 6;
        let mut takes = if finish {
            held_quest_takes(ctx, Q221_QUEST_ITEMS)
        } else {
            row.takes
        };
        if cond == 5 {
            for id in [3023, 3273, 3274, 3275] {
                takes.push((id, ctx.count(id)));
            }
        }
        let mut st = HStepSpec::new(row.next).takes(takes).gives(row.gives);
        if finish {
            st = st.completed(12969, 1000).remove_recipes(vec![314]);
        } else if !row.remove_recipes.is_empty() {
            st = st.remove_recipes(row.remove_recipes);
        }
        out.h_step(st);
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

fn q221_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let ring = if ctx.has_one(3239) {
        1
    } else if ctx.has_one(3240) {
        5
    } else {
        0
    };
    let Some(row) = Q221_DROPS
        .iter()
        .find(|r| r.ring == ring && r.npc == ctx.target_npc_id)
    else {
        return SecondProfOutcome::none();
    };
    if rng() >= row.chance {
        return SecondProfOutcome::none();
    }
    let amount = quest_drop_amount(1, row.limit, ctx.count(row.item));
    if amount > 0 {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(cond).gives(vec![(row.item, amount)]));
        return out;
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q222 — Test of the Duelist
// =========================================================================

const Q222_NAME: &str = "Test of the Duelist";
const Q222_NPCS: &[i32] = &[7623];
const Q222_FIRST: &[(i32, i32)] = &[
    (85, 2768),
    (90, 2769),
    (234, 2770),
    (202, 2771),
    (270, 2772),
    (552, 2773),
    (582, 2774),
    (564, 2775),
    (601, 2776),
    (602, 2777),
];
const Q222_FINAL: &[(i32, i32)] = &[
    (214, 2779),
    (217, 2780),
    (554, 2781),
    (588, 2782),
    (604, 2783),
];
const Q222_ORDERS: &[i32] = &[2763, 2764, 2765, 2766, 2767];
const Q222_KILL_NPCS: &[i32] = &[
    85, 90, 234, 202, 270, 552, 582, 564, 601, 602, 214, 217, 554, 588, 604,
];
const Q222_QUEST_ITEMS: &[i32] = &[
    2763, 2764, 2765, 2766, 2767, 2768, 2769, 2770, 2771, 2772, 2773, 2774, 2775, 2776, 2777, 2778,
    2779, 2780, 2781, 2782, 2783,
];

fn q222_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 39 && matches!(ctx.class_id, 1 | 47 | 19 | 32)
}

fn q222_requirements(ctx: &SecondProfContext) -> Vec<(i32, i64)> {
    if ctx.get_int("step") == 1 {
        let mut req = Vec::with_capacity(Q222_ORDERS.len() + Q222_FIRST.len());
        for &id in Q222_ORDERS {
            req.push((id, 1));
        }
        for &(_, id) in Q222_FIRST {
            req.push((id, 10));
        }
        req
    } else {
        let mut req = Vec::with_capacity(1 + Q222_FINAL.len());
        req.push((2778, 1));
        for &(_, id) in Q222_FINAL {
            req.push((id, 3));
        }
        req
    }
}

fn q222_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q222_NAME,
            "You have earned the Mark of Duelist.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q222_NAME,
            "Kaien asks you to defeat opponents across Gludio, Dion, Giran, Oren and Aden. Collect ten trophies from each first-round opponent.",
            &link(222, "start", "Accept the test"),
        ));
    }
    let first = ctx.get_int("step") == 1;
    let rows = if first { Q222_FIRST } else { Q222_FINAL };
    let needed = if first { 10 } else { 3 };
    let header = if first {
        "First round: ten of each trophy."
    } else {
        "Final round: three of each trophy."
    };
    let list = rows
        .iter()
        .map(|&(npc, item)| {
            format!(
                "{}: {} {}/{}",
                names.npc_name(npc),
                names.item_name(item),
                ctx.count(item),
                needed
            )
        })
        .collect::<Vec<_>>()
        .join("<br>");
    let req = q222_requirements(ctx);
    let action = if ctx.has_all(&req) {
        link(
            222,
            "handin",
            if first {
                "Begin the final round"
            } else {
                "Claim the Mark of Duelist"
            },
        )
    } else if first && Q222_ORDERS.iter().any(|&id| !ctx.has_one(id)) {
        link(222, "reissue", "Replace missing orders")
    } else {
        String::new()
    };
    SecondProfOutcome::html_only(h_page(Q222_NAME, &format!("{header}<br>{list}"), &action))
}

fn q222_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q222_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(
            HStepSpec::new(1)
                .var("step", "1")
                .gives(Q222_ORDERS.iter().map(|&id| (id, 1)).collect()),
        );
        return out.with_retalk(talk_id);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    if event == "reissue" && ctx.get_int("step") == 1 {
        let missing: Vec<(i32, i64)> = Q222_ORDERS
            .iter()
            .copied()
            .filter(|&id| !ctx.has_one(id))
            .map(|id| (id, 1))
            .collect();
        if missing.is_empty() {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(missing));
        return out.with_retalk(talk_id);
    }
    let req = q222_requirements(ctx);
    if event == "handin" && ctx.has_all(&req) {
        match ctx.get_int("step") {
            1 => {
                out.h_step(
                    HStepSpec::new(1)
                        .takes(req)
                        .gives(vec![(2778, 1)])
                        .var("step", "2"),
                );
                return out.with_retalk(talk_id);
            }
            2 => {
                out.h_step(
                    HStepSpec::new(0)
                        .takes(held_quest_takes(ctx, Q222_QUEST_ITEMS))
                        .gives(vec![(2762, 1)])
                        .completed(47015, 20000),
                );
                return out.with_retalk(talk_id);
            }
            _ => return SecondProfOutcome::none(),
        }
    }
    SecondProfOutcome::none()
}

fn q222_on_kill(ctx: &SecondProfContext) -> SecondProfOutcome {
    let step = ctx.get_int("step");
    let first = step == 1;
    if !first && step != 2 {
        return SecondProfOutcome::none();
    }
    let rows = if first { Q222_FIRST } else { Q222_FINAL };
    let Some(&(_, item)) = rows.iter().find(|&&(id, _)| id == ctx.target_npc_id) else {
        return SecondProfOutcome::none();
    };
    let limit = if first { 10 } else { 3 };
    let amount = quest_drop_amount(1, limit, ctx.count(item));
    if amount > 0 {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(1).gives(vec![(item, amount)]));
        return out;
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q223 — Test of the Champion
// =========================================================================

const Q223_NAME: &str = "Test of the Champion";
const Q223_START_NPCS: &[i32] = &[7624];
const Q223_NPCS: &[i32] = &[7624, 7625, 7093, 7196];
const Q223_KILL_NPCS: &[i32] = &[780, 145, 5088, 158, 553, 551, 5089, 577, 578, 579, 580, 581, 582];
const Q223_QUEST_ITEMS: &[i32] = &[
    3277, 3278, 3279, 3280, 3281, 3282, 3283, 3284, 3285, 3286, 3287, 3288, 3289, 3290, 3291, 3292,
];

struct Q223Handin {
    step: i32,
    npc: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
    next_step: i32,
}

const Q223_HANDINS: &[Q223Handin] = &[
    Q223Handin {
        step: 1,
        npc: 7625,
        takes: &[(3277, 1)],
        gives: &[(3279, 1)],
        next_step: 2,
    },
    Q223Handin {
        step: 2,
        npc: 7625,
        takes: &[(3279, 1), (3290, 100)],
        gives: &[(3278, 1)],
        next_step: 2,
    },
    Q223Handin {
        step: 2,
        npc: 7624,
        takes: &[(3278, 1)],
        gives: &[(3280, 1)],
        next_step: 2,
    },
    Q223Handin {
        step: 2,
        npc: 7093,
        takes: &[(3280, 1)],
        gives: &[(3281, 1)],
        next_step: 3,
    },
    Q223Handin {
        step: 3,
        npc: 7093,
        takes: &[(3281, 1), (3287, 30), (3288, 30), (3289, 30)],
        gives: &[(3282, 1)],
        next_step: 3,
    },
    Q223Handin {
        step: 3,
        npc: 7624,
        takes: &[(3282, 1)],
        gives: &[(3283, 1)],
        next_step: 3,
    },
    Q223Handin {
        step: 3,
        npc: 7196,
        takes: &[(3283, 1)],
        gives: &[(3284, 1)],
        next_step: 4,
    },
    Q223Handin {
        step: 4,
        npc: 7196,
        takes: &[(3284, 1), (3291, 100)],
        gives: &[(3285, 1)],
        next_step: 5,
    },
    Q223Handin {
        step: 5,
        npc: 7196,
        takes: &[(3285, 1), (3292, 100)],
        gives: &[(3286, 1)],
        next_step: 5,
    },
    Q223Handin {
        step: 5,
        npc: 7624,
        takes: &[(3286, 1)],
        gives: &[(3276, 1)],
        next_step: 0,
    },
];

struct Q223Drop {
    npc: i32,
    step: i32,
    auth_item: i32,
    item: i32,
    limit: i64,
    percent: i32,
}

const Q223_DROPS: &[Q223Drop] = &[
    Q223Drop {
        npc: 780,
        step: 2,
        auth_item: 3279,
        item: 3290,
        limit: 100,
        percent: 100,
    },
    Q223Drop {
        npc: 145,
        step: 3,
        auth_item: 3281,
        item: 3287,
        limit: 30,
        percent: 50,
    },
    Q223Drop {
        npc: 5088,
        step: 3,
        auth_item: 3281,
        item: 3287,
        limit: 30,
        percent: 100,
    },
    Q223Drop {
        npc: 158,
        step: 3,
        auth_item: 3281,
        item: 3288,
        limit: 30,
        percent: 50,
    },
    Q223Drop {
        npc: 553,
        step: 3,
        auth_item: 3281,
        item: 3289,
        limit: 30,
        percent: 50,
    },
    Q223Drop {
        npc: 551,
        step: 4,
        auth_item: 3284,
        item: 3291,
        limit: 100,
        percent: 100,
    },
    Q223Drop {
        npc: 5089,
        step: 4,
        auth_item: 3284,
        item: 3291,
        limit: 100,
        percent: 100,
    },
    Q223Drop {
        npc: 577,
        step: 5,
        auth_item: 3285,
        item: 3292,
        limit: 100,
        percent: 50,
    },
    Q223Drop {
        npc: 578,
        step: 5,
        auth_item: 3285,
        item: 3292,
        limit: 100,
        percent: 60,
    },
    Q223Drop {
        npc: 579,
        step: 5,
        auth_item: 3285,
        item: 3292,
        limit: 100,
        percent: 70,
    },
    Q223Drop {
        npc: 580,
        step: 5,
        auth_item: 3285,
        item: 3292,
        limit: 100,
        percent: 80,
    },
    Q223Drop {
        npc: 581,
        step: 5,
        auth_item: 3285,
        item: 3292,
        limit: 100,
        percent: 90,
    },
    Q223Drop {
        npc: 582,
        step: 5,
        auth_item: 3285,
        item: 3292,
        limit: 100,
        percent: 95,
    },
];

fn q223_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 39 && matches!(ctx.class_id, 1 | 45)
}

fn q223_current(ctx: &SecondProfContext) -> Option<&'static Q223Handin> {
    let step = ctx.get_int("step");
    Q223_HANDINS.iter().find(|row| {
        row.step == step
            && row
                .takes
                .first()
                .is_some_and(|&(auth_id, _)| ctx.has_one(auth_id))
    })
}

fn q223_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q223_NAME,
            "You have earned the Mark of Champion.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q223_NAME,
            "Ascalon in Giran sends you to Mason in Dion, then Groot in Giran and Mouen in Oren.",
            &link(223, "start", "Accept the test"),
        ));
    }
    let Some(row) = q223_current(ctx) else {
        return SecondProfOutcome::none();
    };
    let auth_id = row.takes.first().map_or(0, |&(id, _)| id);
    let hunt = match auth_id {
        3279 => "Hunt Bloody Axe Elite north of the Death Pass, near the Town of Oren.",
        3281 => "Hunt Harpies and Medusas near Giran, and Windsus near the Town of Oren.",
        3284 => "Hunt Road Scavengers along the Death Pass.",
        3285 => "Hunt Leto Lizardmen near the Town of Oren.",
        _ => "",
    };
    let items = row
        .takes
        .iter()
        .map(|&(id, amount)| format!("{}: {}/{}", names.item_name(id), ctx.count(id), amount))
        .collect::<Vec<_>>()
        .join("<br>");
    let text = format!("{hunt}<br>Visit {}.<br>{items}", names.npc_name(row.npc));
    let action = if ctx.target_npc_id == row.npc && ctx.has_all(row.takes) {
        link(223, "handin", "Report and continue")
    } else {
        String::new()
    };
    SecondProfOutcome::html_only(h_page(Q223_NAME, &text, &action))
}

fn q223_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q223_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(
            HStepSpec::new(1)
                .var("step", "1")
                .gives(vec![(3277, 1)]),
        );
        return out.with_retalk(talk_id);
    }
    if event == "handin" && ctx.is_started() {
        let Some(row) = q223_current(ctx) else {
            return SecondProfOutcome::none();
        };
        if row.npc != talk_id || !ctx.has_all(row.takes) {
            return SecondProfOutcome::none();
        }
        let finish = row.next_step == 0;
        let takes = if finish {
            held_quest_takes(ctx, Q223_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut st = HStepSpec::new(if finish { 0 } else { 1 })
            .var("step", row.next_step.to_string())
            .takes(takes)
            .gives(row.gives.to_vec());
        if finish {
            st = st.completed(117454, 25000);
        }
        out.h_step(st);
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

fn q223_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let step = ctx.get_int("step");
    let Some(row) = Q223_DROPS
        .iter()
        .find(|r| r.npc == ctx.target_npc_id && r.step == step)
    else {
        return SecondProfOutcome::none();
    };
    if !ctx.has_one(row.auth_item)
        || ctx.count(row.item) >= row.limit
        || rng() * 100.0 >= f64::from(row.percent)
    {
        return SecondProfOutcome::none();
    }
    let amount = quest_drop_amount(1, row.limit, ctx.count(row.item));
    if amount > 0 {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(1).gives(vec![(row.item, amount)]));
        return out;
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q228 — Test of the Magus
// =========================================================================

const Q228_NAME: &str = "Test of the Magus";
const Q228_START_NPC: i32 = 7629;
const Q228_START_NPCS: &[i32] = &[Q228_START_NPC];
const Q228_NPCS: &[i32] = &[7629, 7391, 7612, 7409, 7411, 7412, 7413];
const Q228_KILL_NPCS: &[i32] = &[
    5095, 5096, 5097, 230, 231, 157, 232, 234, 5098, 145, 176, 553, 564, 565, 566,
];
const Q228_QUEST_ITEMS: &[i32] = &[
    2841, 2842, 2843, 2844, 2845, 2846, 2847, 2848, 2849, 2850, 2851, 2852, 2853, 2854, 2855, 2856,
    2857, 2858, 2859, 2860, 2861, 2862, 2863,
];

struct Q228Branch {
    npc: i32,
    letter: i32,
    tone: i32,
    reagents: &'static [(i32, i64)],
}

const Q228_BRANCHES: &[Q228Branch] = &[
    Q228Branch {
        npc: 7413,
        letter: 2862,
        tone: 2856,
        reagents: &[(2848, 20)],
    },
    Q228Branch {
        npc: 7411,
        letter: 2860,
        tone: 2857,
        reagents: &[(2849, 5)],
    },
    Q228Branch {
        npc: 7412,
        letter: 2861,
        tone: 2858,
        reagents: &[(2850, 20), (2851, 10), (2852, 10)],
    },
    Q228Branch {
        npc: 7409,
        letter: 2863,
        tone: 2859,
        reagents: &[(2853, 10), (2854, 10), (2855, 10)],
    },
];

struct Q228Drop {
    npc: i32,
    item: i32,
    limit: i64,
    chance: i32,
}

const Q228_DROPS: &[Q228Drop] = &[
    Q228Drop {
        npc: 230,
        item: 2848,
        limit: 20,
        chance: 30,
    },
    Q228Drop {
        npc: 231,
        item: 2848,
        limit: 20,
        chance: 30,
    },
    Q228Drop {
        npc: 157,
        item: 2848,
        limit: 20,
        chance: 30,
    },
    Q228Drop {
        npc: 232,
        item: 2848,
        limit: 20,
        chance: 40,
    },
    Q228Drop {
        npc: 234,
        item: 2848,
        limit: 20,
        chance: 50,
    },
    Q228Drop {
        npc: 5098,
        item: 2849,
        limit: 5,
        chance: 50,
    },
    Q228Drop {
        npc: 145,
        item: 2850,
        limit: 20,
        chance: 50,
    },
    Q228Drop {
        npc: 176,
        item: 2851,
        limit: 10,
        chance: 50,
    },
    Q228Drop {
        npc: 553,
        item: 2852,
        limit: 10,
        chance: 50,
    },
    Q228Drop {
        npc: 564,
        item: 2853,
        limit: 10,
        chance: 100,
    },
    Q228Drop {
        npc: 565,
        item: 2854,
        limit: 10,
        chance: 100,
    },
    Q228Drop {
        npc: 566,
        item: 2855,
        limit: 10,
        chance: 100,
    },
];

struct Q228Row {
    cond: i32,
    npc: i32,
    next_cond: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

const Q228_ROWS: &[Q228Row] = &[
    Q228Row {
        cond: 1,
        npc: 7391,
        next_cond: 2,
        takes: &[(2841, 1)],
        gives: &[(2842, 1)],
    },
    Q228Row {
        cond: 2,
        npc: 7612,
        next_cond: 3,
        takes: &[(2842, 1)],
        gives: &[(2843, 1)],
    },
    Q228Row {
        cond: 3,
        npc: 7629,
        next_cond: 4,
        takes: &[(2843, 1), (2844, 1), (2845, 1), (2846, 1)],
        gives: &[(2847, 1)],
    },
    Q228Row {
        cond: 4,
        npc: 7629,
        next_cond: 0,
        takes: &[(2847, 1), (2856, 1), (2857, 1), (2858, 1), (2859, 1)],
        gives: &[(2840, 1)],
    },
];

fn q228_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 39 && matches!(ctx.class_id, 11 | 26 | 39)
}

fn q228_client_condition(ctx: &SecondProfContext) -> i32 {
    let cond = ctx.cond();
    match cond {
        1 => 1,
        2 => 2,
        3 => {
            if ctx.has_all(&[(2844, 1), (2845, 1), (2846, 1)]) {
                4
            } else {
                3
            }
        }
        4 => {
            if ctx.has_all(&[(2856, 1), (2857, 1), (2858, 1), (2859, 1)]) {
                6
            } else {
                5
            }
        }
        _ => 1,
    }
}

fn q228_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q228_NAME,
            "You have earned the Mark of Magus.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q228_NAME,
            "Rukal in Dion asks you to investigate an elemental song. Speak to Parina in Gludin.",
            &link(228, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let row = Q228_ROWS.iter().find(|r| r.cond == cond);
    let branch = if cond == 4 {
        Q228_BRANCHES
            .iter()
            .find(|b| b.npc == ctx.target_npc_id && !ctx.has_one(b.tone))
    } else {
        None
    };
    let ready = branch.is_some_and(|b| !ctx.has_one(b.letter) || ctx.has_all(b.reagents));
    let text = if cond == 3 {
        "Collect one seed each from the Singing Flowers of Phantasm, Nightmare and Horror. Search the watersides of Fellmere Lake, the waterfalls near the Ivory Tower and the southern Giran area, then return to Rukal.".to_owned()
    } else if cond == 4 {
        Q228_BRANCHES
            .iter()
            .map(|b| {
                if ctx.has_one(b.tone) {
                    format!("{}: tone complete", names.npc_name(b.npc))
                } else {
                    let parts = b
                        .reagents
                        .iter()
                        .map(|&(id, n)| format!("{} {}/{}", names.item_name(id), ctx.count(id), n))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{}: {}", names.npc_name(b.npc), parts)
                }
            })
            .collect::<Vec<_>>()
            .join("<br>")
    } else if let Some(r) = row {
        format!("Visit {}.", names.npc_name(r.npc))
    } else {
        return SecondProfOutcome::none();
    };
    let hunts = if cond == 4 && ctx.get_int("elements") != 0 {
        Q228_DROPS
            .iter()
            .map(|r| format!("{}: {}", names.npc_name(r.npc), names.item_name(r.item)))
            .collect::<Vec<_>>()
            .join("<br>")
    } else {
        String::new()
    };
    let action = if ready
        || row.is_some_and(|r| r.npc == ctx.target_npc_id && ctx.has_all(r.takes))
    {
        link(228, "handin", "Speak and continue the test")
    } else {
        String::new()
    };
    SecondProfOutcome::html_only(h_page(Q228_NAME, &format!("{text}<br>{hunts}"), &action))
}

fn q228_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let id = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q228_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(2841, 1)]));
        return out.with_retalk(id);
    }
    if event == "handin" && ctx.is_started() {
        let branch = if cond == 4 {
            Q228_BRANCHES
                .iter()
                .find(|b| b.npc == id && !ctx.has_one(b.tone))
        } else {
            None
        };
        if let Some(b) = branch {
            if !ctx.has_one(b.letter) {
                out.h_step(
                    HStepSpec::new(cond)
                        .gives(vec![(b.letter, 1)])
                        .var("elements", "1"),
                );
                return out.with_retalk(id);
            }
            if ctx.has_all(b.reagents) {
                let mut takes = Vec::with_capacity(1 + b.reagents.len());
                takes.push((b.letter, 1));
                takes.extend_from_slice(b.reagents);
                out.h_step(HStepSpec::new(cond).takes(takes).gives(vec![(b.tone, 1)]));
                return out.with_retalk(id);
            }
            return SecondProfOutcome::none();
        }
        let Some(row) = Q228_ROWS.iter().find(|r| r.cond == cond && r.npc == id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) {
            return SecondProfOutcome::none();
        }
        let finish = row.next_cond == 0;
        let takes = if finish {
            held_quest_takes(ctx, Q228_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut st = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if finish {
            st = st.completed(139039, 40000);
        }
        out.h_step(st);
        return out.with_retalk(id);
    }
    SecondProfOutcome::none()
}

fn q228_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let id = ctx.target_npc_id;
    let cond = ctx.cond();
    if cond == 3 && (5095..=5097).contains(&id) && !ctx.has_one(id - 2251) {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(cond).gives(vec![(id - 2251, 1)]));
        return out;
    }
    if cond == 4 {
        let Some(r) = Q228_DROPS.iter().find(|r| {
            r.npc == id && ctx.get_int("elements") != 0 && ctx.count(r.item) < r.limit
        }) else {
            return SecondProfOutcome::none();
        };
        if rng_int(100, rng()) < r.chance {
            let mut out = SecondProfOutcome::none();
            out.h_step(HStepSpec::new(cond).gives(vec![(r.item, 1)]));
            return out;
        }
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Public Batch API
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        221 => vec![3023, DIMENSIONAL_DIAMOND],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<SecondProfMeta> {
    match id {
        213 => Some(SecondProfMeta {
            npcs: Q213_NPCS,
            start_npcs: &[Q213_START_NPC],
            kill_npcs: Q213_KILL_NPCS,
            quest_items: Q213_QUEST_ITEMS,
            has_client_condition: true,
            ..empty_meta(213, Q213_SPEC.name)
        }),
        214 => Some(SecondProfMeta {
            npcs: Q214_NPCS,
            start_npcs: &[Q214_START_NPC],
            kill_npcs: Q214_KILL_NPCS,
            quest_items: Q214_QUEST_ITEMS,
            has_client_condition: true,
            ..empty_meta(214, Q214_SPEC.name)
        }),
        215 => Some(SecondProfMeta {
            npcs: Q215_NPCS,
            start_npcs: Q215_START_NPCS,
            kill_npcs: Q215_KILL_NPCS,
            quest_items: Q215_QUEST_ITEMS,
            ..empty_meta(215, Q215_NAME)
        }),
        221 => Some(SecondProfMeta {
            npcs: Q221_NPCS,
            start_npcs: Q221_START_NPCS,
            kill_npcs: Q221_KILL_NPCS,
            quest_items: Q221_QUEST_ITEMS,
            quest_recipes: Q221_QUEST_RECIPES,
            extra_name_item_ids: Q221_EXTRA_NAME_ITEMS,
            has_client_condition: true,
            ..empty_meta(221, Q221_NAME)
        }),
        222 => Some(SecondProfMeta {
            npcs: Q222_NPCS,
            start_npcs: Q222_NPCS,
            kill_npcs: Q222_KILL_NPCS,
            quest_items: Q222_QUEST_ITEMS,
            ..empty_meta(222, Q222_NAME)
        }),
        223 => Some(SecondProfMeta {
            npcs: Q223_NPCS,
            start_npcs: Q223_START_NPCS,
            kill_npcs: Q223_KILL_NPCS,
            quest_items: Q223_QUEST_ITEMS,
            ..empty_meta(223, Q223_NAME)
        }),
        228 => Some(SecondProfMeta {
            npcs: Q228_NPCS,
            start_npcs: Q228_START_NPCS,
            kill_npcs: Q228_KILL_NPCS,
            quest_items: Q228_QUEST_ITEMS,
            has_client_condition: true,
            ..empty_meta(228, Q228_NAME)
        }),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        213 => journey_event_npcs(&Q213_SPEC, event),
        214 => journey_event_npcs(&Q214_SPEC, event),
        215 => q215_event_npcs(event),
        221 => match event {
            "start" => MidEventNpcs::One(7104),
            "handin" => MidEventNpcs::Many(Q221_NPCS),
            _ => MidEventNpcs::None,
        },
        222 => match event {
            "start" | "handin" | "reissue" => MidEventNpcs::One(7623),
            _ => MidEventNpcs::None,
        },
        223 => match event {
            "start" => MidEventNpcs::One(7624),
            "handin" => MidEventNpcs::Many(Q223_NPCS),
            _ => MidEventNpcs::None,
        },
        228 => match event {
            "start" => MidEventNpcs::One(Q228_START_NPC),
            "handin" => MidEventNpcs::Many(Q228_NPCS),
            _ => MidEventNpcs::None,
        },
        _ => MidEventNpcs::None,
    }
}

pub fn client_condition(id: i32, ctx: &SecondProfContext) -> i32 {
    match id {
        213 | 214 | 221 => 1,
        228 => q228_client_condition(ctx),
        _ => 0,
    }
}

pub fn can_talk(id: i32, ctx: &SecondProfContext) -> bool {
    match id {
        213 => journey_can_talk(&Q213_SPEC, ctx, q213_eligible(ctx)),
        214 => journey_can_talk(&Q214_SPEC, ctx, q214_eligible(ctx)),
        215 => ctx.is_started() || ctx.is_completed() || q215_eligible(ctx),
        221 => ctx.is_started() || ctx.is_completed() || q221_eligible(ctx),
        222 => ctx.is_started() || ctx.is_completed() || q222_eligible(ctx),
        223 => ctx.is_started() || ctx.is_completed() || q223_eligible(ctx),
        228 => {
            ctx.is_started()
                || ctx.is_completed()
                || (ctx.target_npc_id == Q228_START_NPC && q228_eligible(ctx))
        }
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    match id {
        213 => journey_on_talk(&Q213_SPEC, ctx, &q213_rows(ctx), q213_note(ctx), names),
        214 => journey_on_talk(&Q214_SPEC, ctx, &q214_rows(ctx), q214_note(ctx), names),
        215 => q215_on_talk(ctx, names),
        221 => q221_on_talk(ctx, names),
        222 => q222_on_talk(ctx, names),
        223 => q223_on_talk(ctx, names),
        228 => q228_on_talk(ctx, names),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_event(
    id: i32,
    ctx: &SecondProfContext,
    event: &str,
    _names: &dyn NameLookup,
    _rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    match id {
        213 => journey_on_event(&Q213_SPEC, ctx, event, q213_eligible(ctx), &q213_rows(ctx)),
        214 => journey_on_event(&Q214_SPEC, ctx, event, q214_eligible(ctx), &q214_rows(ctx)),
        215 => q215_on_event(ctx, event),
        221 => q221_on_event(ctx, event),
        222 => q222_on_event(ctx, event),
        223 => q223_on_event(ctx, event),
        228 => q228_on_event(ctx, event),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_kill(
    id: i32,
    ctx: &SecondProfContext,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    match id {
        213 => journey_on_kill(&Q213_SPEC, ctx, rng),
        214 => journey_on_kill(&Q214_SPEC, ctx, rng),
        215 => q215_on_kill(ctx, rng),
        221 => q221_on_kill(ctx, rng),
        222 => q222_on_kill(ctx),
        223 => q223_on_kill(ctx, rng),
        228 => q228_on_kill(ctx, rng),
        _ => SecondProfOutcome::none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarative::QuestStatus;
    use std::collections::BTreeSet;

    fn q228_ctx(cond: i32, elements: i32, items: &[(i32, i64)]) -> SecondProfContext {
        let mut ctx = SecondProfContext {
            status: QuestStatus::Started,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), cond.to_string());
        ctx.variables
            .insert("elements".to_owned(), elements.to_string());
        for &(id, qty) in items {
            ctx.item_counts.insert(id, qty);
        }
        ctx
    }

    #[test]
    fn q228_client_condition_maps_strictly_to_valid_na_progress_ids() {
        let seeds = [(2844, 1), (2845, 1), (2846, 1)];
        let tones = [(2856, 1), (2857, 1), (2858, 1), (2859, 1)];
        let cases = [
            (q228_ctx(1, 0, &[]), 1),
            (q228_ctx(2, 0, &[]), 2),
            (q228_ctx(3, 0, &[]), 3),
            (q228_ctx(3, 0, &seeds), 4),
            (q228_ctx(4, 0, &[]), 5),
            (q228_ctx(4, 1, &[]), 5),
            (q228_ctx(4, 1, &tones), 6),
            (q228_ctx(9, 1, &[]), 1),
        ];
        let mut seen = BTreeSet::new();
        for (ctx, expected) in cases {
            let got = client_condition(228, &ctx);
            assert_eq!(got, expected);
            assert!((1..=6).contains(&got));
            seen.insert(got);
        }
        assert_eq!(seen, (1..=6).collect::<BTreeSet<_>>());
    }
}
