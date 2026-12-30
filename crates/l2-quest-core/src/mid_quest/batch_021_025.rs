//! Pure-safe Rust engines for the Chronicle 4 Forest of the Dead (Rune) quest chain:
//! - `Q21`: Hidden Truth (Mysterious Wizard, Lv 63+, one-time)
//! - `Q22`: Tragedy in von Hellmann Forest (Tifaren / Innocentin, Lv 63+, one-time)
//! - `Q23`: Lidia's Heart (Innocentin / Dorian, Lv 64+, one-time)
//! - `Q24`: Inhabitants of the Forest of the Dead (Dorian / Benedict, Lv 66+, one-time)
//! - `Q25`: Hiding Behind the Truth (Benedict, Lv 66+, one-time, EXP/SP + Blessing jewelry)
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[21, 22, 23, 24, 25];

const SPAWN_TTL_MS: i32 = 120_000;

// Shared Rune / Forest of the Dead NPC template IDs
const MYSTERIOUS_WIZARD: i32 = 8522;
const TOMBSTONE_1: i32 = 8523;
const GHOST_VON_HELLMANN: i32 = 8524;
const PAGE_GHOST: i32 = 8525;
const BROKEN_BOOKSHELF_1: i32 = 8526;
const WELL_UMUL: i32 = 8527;
const GHOST_PRIEST: i32 = 8528;
const GHOST_ADVENTURER: i32 = 8529;
const RUST_BOX_1: i32 = 8530;
const TOMBSTONE_2: i32 = 8531;
const MAID_OF_LIDIA: i32 = 8532;
const BROKEN_BOOKSHELF_2: i32 = 8533;
const BROKEN_BOOKSHELF_3: i32 = 8534;
const BROKEN_BOOKSHELF_4: i32 = 8535;
const COFFIN: i32 = 8536;

const INNOCENTIN: i32 = 8328;
const TIFAREN: i32 = 8334;
const AGRIPEL: i32 = 8348;
const BENEDICT: i32 = 8349;
const VIOLET: i32 = 8386;
const DORIAN: i32 = 8389;
const HARDIN: i32 = 7832;

// Dynamic quest monsters
const GHOST_OF_UMUL: i32 = 5217;
const TRIOLS_PAWN: i32 = 5218;

// Forest of the Dead hunting mobs
const Q22_KILL_NPCS: &[i32] = &[1553, 1554, 1555, 1556, 1561, GHOST_OF_UMUL];
const Q24_KILL_NPCS: &[i32] = &[1557, 1558, 1559, 1560, 1563, 1564, 1565, 1566, 1567];
const Q25_KILL_NPCS: &[i32] = &[TRIOLS_PAWN];

// Quest & reward items
const CROSS_OF_EINHASAD_Q21: i32 = 7140;
const CROSS_OF_EINHASAD_Q22: i32 = 7141;
const LOST_SKULL_OF_ELF: i32 = 7142;
const LETTER_OF_INNOCENTIN: i32 = 7143;
const JEWEL_OF_ADVENTURER_GREEN: i32 = 7144;
const JEWEL_OF_ADVENTURER_RED: i32 = 7145;
const SEALED_REPORT_BOX: i32 = 7146;
const REPORT_BOX: i32 = 7147;
const LIDIAS_HAIRPIN: i32 = 7148;
const SILVER_KEY: i32 = 7149;
const SILVER_SPEAR: i32 = 7150;
const SUSPICIOUS_TOTEM_DOLL_DROP: i32 = 7151;
const FLOWER_BOUQUET: i32 = 7152;
const SILVER_CROSS: i32 = 7153;
const BROKEN_SILVER_CROSS: i32 = 7154;
const LIDIAS_DRESS: i32 = 7155;
const SUSPICIOUS_TOTEM_DOLL_Q24_END: i32 = 7156;
const GEMSTONE_KEY: i32 = 7157;
const SUSPICIOUS_TOTEM_DOLL_PAWN: i32 = 7158;

const MAP_FOREST_OF_DEAD: i32 = 7063;
const LIDIAS_DIARY: i32 = 7064;
const LIDIAS_LETTER: i32 = 7065;
const CONTRACT: i32 = 7066;

const EARRING_OF_BLESSING: i32 = 874;
const RING_OF_BLESSING: i32 = 905;
const NECKLACE_OF_BLESSING: i32 = 936;

// Level gates (Chronicle 4)
const Q21_MIN_LEVEL: i32 = 63;
const Q22_MIN_LEVEL: i32 = 63;
const Q23_MIN_LEVEL: i32 = 64;
const Q24_MIN_LEVEL: i32 = 66;
const Q25_MIN_LEVEL: i32 = 66;

// Q23 Adena & Q25 C4 EXP/SP rewards
const Q23_ADENA_REWARD: i64 = 350_000;

// NPC tables
const Q21_START_NPCS: &[i32] = &[MYSTERIOUS_WIZARD];
const Q21_NPCS: &[i32] = &[
    MYSTERIOUS_WIZARD,
    TOMBSTONE_1,
    GHOST_VON_HELLMANN,
    PAGE_GHOST,
    BROKEN_BOOKSHELF_1,
    BENEDICT,
    AGRIPEL,
    INNOCENTIN,
];
const Q21_QUEST_ITEMS: &[i32] = &[CROSS_OF_EINHASAD_Q21];
const Q21_QUEST_SPAWNS: &[i32] = &[GHOST_VON_HELLMANN, PAGE_GHOST];

const Q22_START_NPCS: &[i32] = &[TIFAREN, INNOCENTIN];
const Q22_NPCS: &[i32] = &[
    TIFAREN,
    INNOCENTIN,
    WELL_UMUL,
    GHOST_PRIEST,
    GHOST_ADVENTURER,
    RUST_BOX_1,
    TOMBSTONE_2,
];
// `CROSS_OF_EINHASAD_Q22` (7141) is the Q21 completion token and must survive abort.
const Q22_QUEST_ITEMS: &[i32] = &[
    LOST_SKULL_OF_ELF,
    LETTER_OF_INNOCENTIN,
    JEWEL_OF_ADVENTURER_GREEN,
    JEWEL_OF_ADVENTURER_RED,
    SEALED_REPORT_BOX,
    REPORT_BOX,
];
const Q22_QUEST_SPAWNS: &[i32] = &[GHOST_PRIEST, GHOST_ADVENTURER, GHOST_OF_UMUL];

const Q23_START_NPCS: &[i32] = &[INNOCENTIN, DORIAN];
const Q23_NPCS: &[i32] = &[
    INNOCENTIN,
    BROKEN_BOOKSHELF_1,
    GHOST_VON_HELLMANN,
    TOMBSTONE_2,
    DORIAN,
    VIOLET,
    RUST_BOX_1,
];
const Q23_QUEST_ITEMS: &[i32] = &[
    MAP_FOREST_OF_DEAD,
    LIDIAS_HAIRPIN,
    SILVER_KEY,
    SILVER_SPEAR,
];
const Q23_QUEST_SPAWNS: &[i32] = &[GHOST_VON_HELLMANN];

const Q24_START_NPCS: &[i32] = &[DORIAN, BENEDICT];
const Q24_NPCS: &[i32] = &[
    DORIAN,
    TOMBSTONE_2,
    MAID_OF_LIDIA,
    MYSTERIOUS_WIZARD,
    BENEDICT,
];
const Q24_QUEST_ITEMS: &[i32] = &[
    FLOWER_BOUQUET,
    SILVER_CROSS,
    BROKEN_SILVER_CROSS,
    SUSPICIOUS_TOTEM_DOLL_DROP,
    LIDIAS_LETTER,
];
const Q24_QUEST_SPAWNS: &[i32] = &[MAID_OF_LIDIA];

const Q25_START_NPCS: &[i32] = &[BENEDICT];
const Q25_NPCS: &[i32] = &[
    BENEDICT,
    AGRIPEL,
    MYSTERIOUS_WIZARD,
    BROKEN_BOOKSHELF_2,
    BROKEN_BOOKSHELF_3,
    BROKEN_BOOKSHELF_4,
    COFFIN,
    MAID_OF_LIDIA,
    HARDIN,
];
// `SUSPICIOUS_TOTEM_DOLL_Q24_END` (7156) is the Q24 completion token; keep it across abort.
const Q25_QUEST_ITEMS: &[i32] = &[
    GEMSTONE_KEY,
    SUSPICIOUS_TOTEM_DOLL_PAWN,
    CONTRACT,
    LIDIAS_DRESS,
];
const Q25_QUEST_SPAWNS: &[i32] = &[TRIOLS_PAWN, MAID_OF_LIDIA, COFFIN];

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp,
        sp,
        status,
        variables,
        preserve_live_vars: false,
        pk: None,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

fn with_cond(ctx: &MidQuestContext, cond: i32) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn with_vars(ctx: &MidQuestContext, updates: &[(&str, &str)]) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    for &(k, v) in updates {
        vars.insert(k.to_owned(), v.to_owned());
    }
    vars
}

// =========================================================================
// Q21: Hidden Truth
// =========================================================================

fn q21_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Hidden Truth",
            "You have already uncovered the hidden truth of the Forest of the Dead.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != MYSTERIOUS_WIZARD {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q21_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Mysterious Wizard",
                "Come back when you have reached level 63.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Mysterious Wizard",
            "The moaning coming from the tombstone nearby disturbs my studies. Will you inspect it?",
            &link(21, "start", "Investigate the tombstone"),
        ));
    }

    match (ctx.cond(), npc_id) {
        (1, TOMBSTONE_1) => MidQuestOutcome::html_only(page(
            "Tombstone",
            "A worn grave marker stands before you. Dust clings to the name von Hellmann.",
            &link(21, "inspect_stone", "Call out to the grave"),
        )),
        (2 | 3, TOMBSTONE_1) => MidQuestOutcome::html_only(page(
            "Tombstone",
            "A faint chill lingers near the grave.",
            &link(21, "inspect_stone", "Summon the Ghost of von Hellmann again"),
        )),
        (2, GHOST_VON_HELLMANN) => MidQuestOutcome::html_only(page(
            "Ghost of von Hellmann",
            "My page knows where the record lies. Speak with him.",
            &link(21, "ghost_speak", "Ask about the page"),
        )),
        (3, GHOST_VON_HELLMANN) => MidQuestOutcome::html_only(page(
            "Ghost of von Hellmann",
            "Speak with the Page before he fades.",
            &link(21, "ghost_speak", "Summon the Page again"),
        )),
        (3, PAGE_GHOST) => MidQuestOutcome::html_only(page(
            "Page",
            "Follow my path to the broken bookshelf hidden in the forest.",
            &link(21, "page_speak", "Follow the Page's instructions"),
        )),
        (4, BROKEN_BOOKSHELF_1) => MidQuestOutcome::html_only(page(
            "Broken Bookshelf",
            "A tarnished Cross of Einhasad glints beneath rotted planks.",
            &link(21, "take_cross", "Take the Cross of Einhasad"),
        )),
        (5, BENEDICT) => MidQuestOutcome::html_only(page(
            "Priest Benedict",
            "Only High Priest Innocentin in the library can speak of that cross.",
            &link(21, "benedict_send", "Ask for Innocentin"),
        )),
        (5, AGRIPEL) => MidQuestOutcome::html_only(page(
            "High Priest Agripel",
            "Bring that cross to Innocentin inside the temple library.",
            &link(21, "agripel_send", "Proceed to Innocentin"),
        )),
        (5 | 6, INNOCENTIN) if ctx.has(CROSS_OF_EINHASAD_Q21) => MidQuestOutcome::html_only(page(
            "High Priest Innocentin",
            "Where did you find this Cross of Einhasad? Let me examine it closely.",
            &link(21, "finish", "Hand over the Cross of Einhasad"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Hidden Truth",
            "Follow the clues from the tombstone through the broken bookshelf to Rune Township.",
            "",
        )),
    }
}

fn q21_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q21_MIN_LEVEL && npc == MYSTERIOUS_WIZARD => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Mysterious Wizard", "Inspect the nearby Tombstone.", ""))
        }
        "inspect_stone" if ctx.is_started() && (cond == 1 || cond == 2 || cond == 3) && npc == TOMBSTONE_1 => {
            let mut out = MidQuestOutcome::none();
            if cond == 1 {
                out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 2)))
                    .sound(SOUND_MIDDLE);
            }
            if !ctx.has_owned_spawn(GHOST_VON_HELLMANN) {
                out.spawn_at_npc(GHOST_VON_HELLMANN, SPAWN_TTL_MS);
            }
            out.with_html(page("Tombstone", "The Ghost of von Hellmann rises from the mist.", ""))
        }
        "ghost_speak" if ctx.is_started() && (cond == 2 || cond == 3) && npc == GHOST_VON_HELLMANN => {
            let mut out = MidQuestOutcome::none();
            if cond == 2 {
                out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 3)))
                    .sound(SOUND_MIDDLE);
            }
            if !ctx.has_owned_spawn(PAGE_GHOST) {
                out.spawn_at_npc(PAGE_GHOST, SPAWN_TTL_MS);
            }
            out.with_html(page("Ghost of von Hellmann", "Speak with my Page.", ""))
        }
        "page_speak" if ctx.is_started() && cond == 3 && npc == PAGE_GHOST => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 4)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Page", "Search the Broken Bookshelf in the Forest of the Dead.", ""))
        }
        "take_cross" if ctx.is_started() && cond == 4 && npc == BROKEN_BOOKSHELF_1 => {
            let gives = if ctx.has(CROSS_OF_EINHASAD_Q21) {
                Vec::new()
            } else {
                vec![(CROSS_OF_EINHASAD_Q21, 1)]
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), gives, 0, 0, QuestStatus::Started, with_cond(ctx, 5)))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Broken Bookshelf", "You found a Cross of Einhasad. Bring it to Rune Township.", ""))
        }
        "benedict_send" if ctx.is_started() && cond == 5 && npc == BENEDICT => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 6)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Priest Benedict", "Take that cross to High Priest Innocentin upstairs.", ""))
        }
        "agripel_send" if ctx.is_started() && cond == 5 && npc == AGRIPEL => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 6)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("High Priest Agripel", "Show the cross to High Priest Innocentin.", ""))
        }
        "finish"
            if ctx.is_started()
                && (cond == 5 || cond == 6)
                && npc == INNOCENTIN
                && ctx.has(CROSS_OF_EINHASAD_Q21) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(CROSS_OF_EINHASAD_Q21, 1)],
                vec![(CROSS_OF_EINHASAD_Q22, 1)],
                0,
                0,
                QuestStatus::Completed,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "High Priest Innocentin",
                "Keep this Cross of Einhasad. Speak with Grand Magister Tifaren to learn what happened in von Hellmann Forest.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q22: Tragedy in von Hellmann Forest
// =========================================================================

fn q22_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Tragedy in von Hellmann Forest",
            "You have already completed this investigation.",
            "",
        ));
    }
    if !ctx.is_started() {
        if !Q22_START_NPCS.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q22_MIN_LEVEL || !ctx.has_completed(21) || !ctx.has(CROSS_OF_EINHASAD_Q22) {
            return MidQuestOutcome::html_only(page(
                "Tragedy in von Hellmann Forest",
                "Complete Hidden Truth (level 63+) and bring the Cross of Einhasad first.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Tragedy in von Hellmann Forest",
            "Bring a Lost Skull of Elf from the Forest of the Dead so Tifaren can perform the communion rite.",
            &link(22, "start", "Accept Tragedy in von Hellmann Forest"),
        ));
    }

    match (ctx.cond(), npc_id) {
        (1, TIFAREN) => MidQuestOutcome::html_only(page(
            "Grand Magister Tifaren",
            "Hunt Slaughter Executioners, Trampled Men, Oppressed Ones, and Sacrificed Men for a Lost Skull of Elf.",
            "",
        )),
        (2, TIFAREN) if ctx.has(LOST_SKULL_OF_ELF) => MidQuestOutcome::html_only(page(
            "Grand Magister Tifaren",
            "The skull is ready. Shall I summon the Ghost of Priest?",
            &link(22, "begin_rite", "Begin the necromantic rite"),
        )),
        (3, TIFAREN) => MidQuestOutcome::html_only(page(
            "Grand Magister Tifaren",
            "Speak with the Ghost of Priest.",
            &link(22, "summon_priest", "Summon the Ghost of Priest again"),
        )),
        (3, GHOST_PRIEST) => MidQuestOutcome::html_only(page(
            "Ghost of Priest",
            "Lidia survived the massacre, yet dark sorcery claimed her house. Report back to Innocentin.",
            &link(22, "priest_done", "Record the priest's testimony"),
        )),
        (4, INNOCENTIN) => MidQuestOutcome::html_only(page(
            "High Priest Innocentin",
            "Take this Letter of Innocentin to the Ghost of Adventurer by the well.",
            &link(22, "innocentin_letter", "Receive Letter of Innocentin"),
        )),
        (5, TOMBSTONE_2) => MidQuestOutcome::html_only(page(
            "Tombstone",
            "A faint echo stirs near the grave of the fallen adventurer.",
            &format!(
                "{}<br>{}",
                link(22, "summon_adventurer", "Summon the Ghost of Adventurer"),
                link(22, "take_jewel", "Receive Jewel of Adventurer"),
            ),
        )),
        (5, GHOST_ADVENTURER) => MidQuestOutcome::html_only(page(
            "Ghost of Adventurer",
            "Carry this green Jewel of Adventurer to the well and wake the Ghost of Umul.",
            &link(22, "take_jewel", "Receive Jewel of Adventurer"),
        )),
        (6, WELL_UMUL) if ctx.has(JEWEL_OF_ADVENTURER_GREEN) => MidQuestOutcome::html_only(page(
            "Well",
            "A cold spirit stirs beneath the dark water.",
            &link(22, "wake_umul", "Drop the jewel into the well"),
        )),
        (7, WELL_UMUL) if ctx.has(JEWEL_OF_ADVENTURER_RED) => MidQuestOutcome::html_only(page(
            "Well",
            "The reddened jewel points toward a rusted box buried nearby.",
            &link(22, "well_clue", "Examine the rim of the well"),
        )),
        (7, GHOST_ADVENTURER) if ctx.has(JEWEL_OF_ADVENTURER_RED) => MidQuestOutcome::html_only(page(
            "Ghost of Adventurer",
            "Search the rusted box for the sealed report.",
            &link(22, "well_clue", "Ask where the box is hidden"),
        )),
        (8, RUST_BOX_1) => MidQuestOutcome::html_only(page(
            "Box",
            "A Sealed Report Box lies beneath the moss.",
            &link(22, "take_box", "Take the Sealed Report Box"),
        )),
        (9, INNOCENTIN) if ctx.has(SEALED_REPORT_BOX) => MidQuestOutcome::html_only(page(
            "High Priest Innocentin",
            "Give me the Sealed Report Box so I can read its contents.",
            &link(22, "finish", "Hand over the Sealed Report Box"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Tragedy in von Hellmann Forest",
            "Continue the communion rite and deliver the report box to Innocentin.",
            "",
        )),
    }
}

fn q22_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start"
            if !ctx.is_started()
                && !ctx.is_completed()
                && ctx.level >= Q22_MIN_LEVEL
                && ctx.has_completed(21)
                && ctx.has(CROSS_OF_EINHASAD_Q22)
                && Q22_START_NPCS.contains(&npc) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                "Tragedy in von Hellmann Forest",
                "Bring a Lost Skull of Elf from the undead of the Forest of the Dead to Grand Magister Tifaren.",
                "",
            ))
        }
        "begin_rite" if ctx.is_started() && cond == 2 && npc == TIFAREN && ctx.has(LOST_SKULL_OF_ELF) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(LOST_SKULL_OF_ELF, 1)],
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 3),
            ))
            .sound(SOUND_MIDDLE);
            if !ctx.has_owned_spawn(GHOST_PRIEST) {
                out.spawn_at_npc(GHOST_PRIEST, SPAWN_TTL_MS);
            }
            out.with_html(page("Grand Magister Tifaren", "Speak quickly with the Ghost of Priest.", ""))
        }
        "summon_priest" if ctx.is_started() && cond == 3 && npc == TIFAREN => {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(GHOST_PRIEST) {
                out.spawn_at_npc(GHOST_PRIEST, SPAWN_TTL_MS);
            }
            out.with_html(page("Grand Magister Tifaren", "The Ghost of Priest stands before you.", ""))
        }
        "priest_done" if ctx.is_started() && cond == 3 && npc == GHOST_PRIEST => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 4)))
                .sound(SOUND_MIDDLE);
            out.despawn_owned(GHOST_PRIEST);
            out.with_html(page("Ghost of Priest", "Return to High Priest Innocentin.", ""))
        }
        "innocentin_letter" if ctx.is_started() && cond == 4 && npc == INNOCENTIN => {
            let gives = if ctx.has(LETTER_OF_INNOCENTIN) {
                Vec::new()
            } else {
                vec![(LETTER_OF_INNOCENTIN, 1)]
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), gives, 0, 0, QuestStatus::Started, with_cond(ctx, 5)))
                .sound(SOUND_ITEMGET);
            out.with_html(page("High Priest Innocentin", "Show this letter to the Ghost of Adventurer.", ""))
        }
        "summon_adventurer" if ctx.is_started() && cond == 5 && npc == TOMBSTONE_2 => {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(GHOST_ADVENTURER) {
                out.spawn_at_npc(GHOST_ADVENTURER, SPAWN_TTL_MS);
            }
            out.with_html(page("Tombstone", "The Ghost of Adventurer materializes beside the grave.", ""))
        }
        "take_jewel"
            if ctx.is_started() && cond == 5 && (npc == TOMBSTONE_2 || npc == GHOST_ADVENTURER) =>
        {
            let gives = if ctx.has(JEWEL_OF_ADVENTURER_GREEN) {
                Vec::new()
            } else {
                vec![(JEWEL_OF_ADVENTURER_GREEN, 1)]
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), gives, 0, 0, QuestStatus::Started, with_cond(ctx, 6)))
                .sound(SOUND_ITEMGET);
            if npc == TOMBSTONE_2 && !ctx.has_owned_spawn(GHOST_ADVENTURER) {
                out.spawn_at_npc(GHOST_ADVENTURER, SPAWN_TTL_MS);
            }
            out.with_html(page("Ghost of Adventurer", "Investigate the Well and defeat the Ghost of Umul.", ""))
        }
        "wake_umul" if ctx.is_started() && cond == 6 && npc == WELL_UMUL && ctx.has(JEWEL_OF_ADVENTURER_GREEN) => {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(GHOST_OF_UMUL) {
                out.spawn_at_npc(GHOST_OF_UMUL, SPAWN_TTL_MS);
            }
            out.with_html(page("Well", "The Ghost of Umul emerges from the depths!", ""))
        }
        "well_clue"
            if ctx.is_started()
                && cond == 7
                && (npc == WELL_UMUL || npc == GHOST_ADVENTURER)
                && ctx.has(JEWEL_OF_ADVENTURER_RED) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 8)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Well", "Open the rusted Box beside the well.", ""))
        }
        "take_box" if ctx.is_started() && cond == 8 && npc == RUST_BOX_1 => {
            let mut takes = Vec::new();
            if ctx.has(JEWEL_OF_ADVENTURER_RED) {
                takes.push((JEWEL_OF_ADVENTURER_RED, 1));
            }
            let gives = if ctx.has(SEALED_REPORT_BOX) {
                Vec::new()
            } else {
                vec![(SEALED_REPORT_BOX, 1)]
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(takes, gives, 0, 0, QuestStatus::Started, with_cond(ctx, 9)))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Box", "Deliver the Sealed Report Box to High Priest Innocentin.", ""))
        }
        "finish"
            if ctx.is_started() && cond == 9 && npc == INNOCENTIN && ctx.has(SEALED_REPORT_BOX) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(SEALED_REPORT_BOX, 1)],
                vec![(REPORT_BOX, 1)],
                0,
                0,
                QuestStatus::Completed,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "High Priest Innocentin",
                "The report confirms dark dealings. Rest briefly before we inspect Lidia's diary.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q22_on_kill(ctx: &MidQuestContext, npc_id: i32, rng: &mut impl FnMut() -> f64) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    if cond == 1
        && matches!(npc_id, 1553..=1556 | 1561)
        && !ctx.has(LOST_SKULL_OF_ELF)
        && rng() < 0.25
    {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(LOST_SKULL_OF_ELF, 1)],
            0,
            0,
            QuestStatus::Started,
            with_cond(ctx, 2),
        ))
        .sound(SOUND_ITEMGET);
        return out;
    }
    if cond == 6
        && npc_id == GHOST_OF_UMUL
        && ctx.has(JEWEL_OF_ADVENTURER_GREEN)
        && !ctx.has(JEWEL_OF_ADVENTURER_RED)
    {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(JEWEL_OF_ADVENTURER_GREEN, 1)],
            vec![(JEWEL_OF_ADVENTURER_RED, 1)],
            0,
            0,
            QuestStatus::Started,
            with_cond(ctx, 7),
        ))
        .sound(SOUND_MIDDLE);
        return out;
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Q23: Lidia's Heart
// =========================================================================

fn q23_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Lidia's Heart",
            "You have already learned what rests in Lidia's heart.",
            "",
        ));
    }
    if !ctx.is_started() {
        if !Q23_START_NPCS.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q23_MIN_LEVEL || !ctx.has_completed(22) {
            return MidQuestOutcome::html_only(page(
                "Lidia's Heart",
                "Complete Tragedy in von Hellmann Forest (level 64+) first.",
                "",
            ));
        }
        let starter = if npc_id == DORIAN {
            "Dorian"
        } else {
            "High Priest Innocentin"
        };
        return MidQuestOutcome::html_only(page(
            starter,
            "Take this map and Silver Key to investigate the broken bookshelf for Lidia's diary and hairpin.",
            &link(23, "start", "Accept Lidia's Heart"),
        ));
    }

    match (ctx.cond(), npc_id) {
        (2, BROKEN_BOOKSHELF_1) if ctx.has(SILVER_KEY) => MidQuestOutcome::html_only(page(
            "Broken Bookshelf",
            "A locked compartment clicks open to the Silver Key.",
            &link(23, "open_desk", "Unlock the hidden compartment"),
        )),
        (3, INNOCENTIN) if ctx.has(LIDIAS_DIARY) && ctx.has(LIDIAS_HAIRPIN) => MidQuestOutcome::html_only(page(
            "High Priest Innocentin",
            "Whose diary is this?",
            &format!(
                "{}<br>{}",
                link(23, "quiz1_ok", "Lidia von Hellmann"),
                link(23, "quiz_wrong", "Alfred von Hellmann"),
            ),
        )),
        (4, INNOCENTIN) if ctx.has(LIDIAS_DIARY) && ctx.has(LIDIAS_HAIRPIN) => MidQuestOutcome::html_only(page(
            "High Priest Innocentin",
            "Who arranged the dark pact in her diary?",
            &format!(
                "{}<br>{}",
                link(23, "quiz2_ok", "The dark mage Nidrah"),
                link(23, "quiz_wrong", "Priest Benedict"),
            ),
        )),
        (5, INNOCENTIN | BROKEN_BOOKSHELF_1) => MidQuestOutcome::html_only(page(
            if npc_id == INNOCENTIN { "High Priest Innocentin" } else { "Broken Bookshelf" },
            "The Ghost of von Hellmann awaits your word.",
            &link(23, "summon_ghost", "Call forth the Ghost of von Hellmann"),
        )),
        (5, GHOST_VON_HELLMANN) => MidQuestOutcome::html_only(page(
            "Ghost of von Hellmann",
            "Carry Lidia's memory to the Tombstone and ask Dorian of the Cursed Village.",
            &link(23, "ghost_ack", "Promise to uncover the rest"),
        )),
        (6, TOMBSTONE_2) => MidQuestOutcome::html_only(page(
            "Tombstone",
            "A faded engraving whispers of a silver spear kept for Violet.",
            &link(23, "stone_read", "Note the engraving"),
        )),
        (7, DORIAN) => MidQuestOutcome::html_only(page(
            "Dorian",
            "Speak with Violet in the village about the Silver Spear.",
            &link(23, "dorian_send", "Visit Violet"),
        )),
        (8, VIOLET) => MidQuestOutcome::html_only(page(
            "Violet",
            "Open the rusted box using the Silver Key and recover the Silver Spear.",
            &link(23, "violet_ask", "Agree to fetch the Silver Spear"),
        )),
        (9, RUST_BOX_1) if ctx.has(SILVER_KEY) => MidQuestOutcome::html_only(page(
            "Box",
            "The Silver Key fits the rusted lock.",
            &link(23, "take_spear", "Take the Silver Spear"),
        )),
        (10, VIOLET) if ctx.has(SILVER_SPEAR) => MidQuestOutcome::html_only(page(
            "Violet",
            "You brought back the Silver Spear. Accept this payment for your trouble.",
            &link(23, "finish", "Hand over the Silver Spear"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Lidia's Heart",
            "Follow Innocentin's map from the broken bookshelf to Violet in the Cursed Village.",
            "",
        )),
    }
}

fn q23_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start"
            if !ctx.is_started()
                && !ctx.is_completed()
                && ctx.level >= Q23_MIN_LEVEL
                && ctx.has_completed(22)
                && Q23_START_NPCS.contains(&npc) =>
        {
            let mut takes = Vec::new();
            if ctx.has(LETTER_OF_INNOCENTIN) {
                takes.push((LETTER_OF_INNOCENTIN, 1));
            }
            if ctx.has(REPORT_BOX) {
                takes.push((REPORT_BOX, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                takes,
                vec![(MAP_FOREST_OF_DEAD, 1), (SILVER_KEY, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_ACCEPT);
            out.with_html(page(
                if npc == DORIAN { "Dorian" } else { "High Priest Innocentin" },
                "Search the Broken Bookshelf using the Silver Key.",
                "",
            ))
        }
        "open_desk" if ctx.is_started() && cond == 2 && npc == BROKEN_BOOKSHELF_1 && ctx.has(SILVER_KEY) => {
            let mut gives = Vec::new();
            if !ctx.has(LIDIAS_DIARY) {
                gives.push((LIDIAS_DIARY, 1));
            }
            if !ctx.has(LIDIAS_HAIRPIN) {
                gives.push((LIDIAS_HAIRPIN, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), gives, 0, 0, QuestStatus::Started, with_cond(ctx, 3)))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Broken Bookshelf", "You recovered Lidia's Diary and Lidia's Hairpin.", ""))
        }
        "quiz_wrong" if ctx.is_started() && (cond == 3 || cond == 4) && npc == INNOCENTIN => {
            MidQuestOutcome::html_only(page(
                "High Priest Innocentin",
                "That does not match the pages of the diary. Read again and answer carefully.",
                "",
            ))
        }
        "quiz1_ok"
            if ctx.is_started()
                && cond == 3
                && npc == INNOCENTIN
                && ctx.has(LIDIAS_DIARY)
                && ctx.has(LIDIAS_HAIRPIN) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 4)))
                .sound(SOUND_MIDDLE);
            out.with_html(page(
                "High Priest Innocentin",
                "Correct. Who arranged the dark pact in her diary?",
                &format!(
                    "{}<br>{}",
                    link(23, "quiz2_ok", "The dark mage Nidrah"),
                    link(23, "quiz_wrong", "Priest Benedict"),
                ),
            ))
        }
        "quiz2_ok"
            if ctx.is_started()
                && cond == 4
                && npc == INNOCENTIN
                && ctx.has(LIDIAS_DIARY)
                && ctx.has(LIDIAS_HAIRPIN) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 5)))
                .sound(SOUND_MIDDLE);
            if !ctx.has_owned_spawn(GHOST_VON_HELLMANN) {
                out.spawn_at_npc(GHOST_VON_HELLMANN, SPAWN_TTL_MS);
            }
            out.with_html(page("High Priest Innocentin", "Speak once more with the Ghost of von Hellmann.", ""))
        }
        "summon_ghost" if ctx.is_started() && cond == 5 && (npc == INNOCENTIN || npc == BROKEN_BOOKSHELF_1) => {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(GHOST_VON_HELLMANN) {
                out.spawn_at_npc(GHOST_VON_HELLMANN, SPAWN_TTL_MS);
            }
            out.with_html(page(
                if npc == INNOCENTIN { "High Priest Innocentin" } else { "Broken Bookshelf" },
                "The Ghost of von Hellmann appears before you.",
                "",
            ))
        }
        "ghost_ack" if ctx.is_started() && cond == 5 && npc == GHOST_VON_HELLMANN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 6)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Ghost of von Hellmann", "Read the engraving upon the second Tombstone.", ""))
        }
        "stone_read" if ctx.is_started() && cond == 6 && npc == TOMBSTONE_2 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 7)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Tombstone", "Speak with Dorian in the Cursed Village.", ""))
        }
        "dorian_send" if ctx.is_started() && cond == 7 && npc == DORIAN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 8)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Dorian", "Visit Violet regarding the Silver Spear.", ""))
        }
        "violet_ask" if ctx.is_started() && cond == 8 && npc == VIOLET => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 9)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Violet", "Open the rusted Box with the Silver Key.", ""))
        }
        "take_spear" if ctx.is_started() && cond == 9 && npc == RUST_BOX_1 && ctx.has(SILVER_KEY) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(SILVER_KEY, 1)],
                vec![(SILVER_SPEAR, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 10),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Box", "Deliver the Silver Spear to Violet.", ""))
        }
        "finish" if ctx.is_started() && cond == 10 && npc == VIOLET && ctx.has(SILVER_SPEAR) => {
            let mut takes = vec![(SILVER_SPEAR, 1)];
            // In C4, `Lidia's Diary` (7064) is retained as a readable keepsake after completion.
            for item in [MAP_FOREST_OF_DEAD, LIDIAS_HAIRPIN] {
                if ctx.has(item) {
                    takes.push((item, 1));
                }
            }
            let adena = ctx.scaled_adena(Q23_ADENA_REWARD);
            let gives = if adena > 0 {
                vec![(ADENA_ITEM_ID, adena)]
            } else {
                Vec::new()
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(takes, gives, 0, 0, QuestStatus::Completed, BTreeMap::new()))
                .sound(SOUND_FINISH);
            out.with_html(page("Violet", "Thank you for returning the Silver Spear. Speak with Dorian next.", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q24: Inhabitants of the Forest of the Dead
// =========================================================================

fn q24_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Inhabitants of the Forest of the Dead",
            "You have already completed this investigation.",
            "",
        ));
    }
    if !ctx.is_started() {
        if !Q24_START_NPCS.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q24_MIN_LEVEL || !ctx.has_completed(23) {
            return MidQuestOutcome::html_only(page(
                "Inhabitants of the Forest of the Dead",
                "Complete Lidia's Heart (level 66+) first.",
                "",
            ));
        }
        let starter = if npc_id == BENEDICT {
            "Priest Benedict"
        } else {
            "Dorian"
        };
        return MidQuestOutcome::html_only(page(
            starter,
            "Place this Flower Bouquet upon Rose's Tombstone to honor the fallen.",
            &link(24, "start", "Accept Inhabitants of the Forest of the Dead"),
        ));
    }

    match (ctx.cond(), npc_id) {
        (1, TOMBSTONE_2) if ctx.has(FLOWER_BOUQUET) => MidQuestOutcome::html_only(page(
            "Tombstone",
            "Fresh soil surrounds the quiet grave.",
            &link(24, "lay_flowers", "Lay the Flower Bouquet"),
        )),
        (2, DORIAN) => MidQuestOutcome::html_only(page(
            "Dorian",
            "Carry this Silver Cross of Einhasad through the Cursed Village after nightfall.",
            &link(24, "take_cross", "Receive Silver Cross of Einhasad"),
        )),
        (3, TOMBSTONE_2) if ctx.has(SILVER_CROSS) => {
            if !ctx.is_night {
                MidQuestOutcome::html_only(page(
                    "Tombstone",
                    "The air is still in daylight. Return when night falls over the Forest of the Dead.",
                    "",
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Tombstone",
                    "Under the moonless sky, the Silver Cross shatters in your grasp!",
                    &link(24, "break_cross", "Inspect the Broken Silver Cross"),
                ))
            }
        }
        (4, DORIAN) if ctx.has(BROKEN_SILVER_CROSS) => MidQuestOutcome::html_only(page(
            "Dorian",
            "Seek out the Maid of Lidia in the forest tonight.",
            &link(24, "dorian_cross", "Show the Broken Silver Cross"),
        )),
        (5, MAID_OF_LIDIA) => {
            if !ctx.is_night {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "The maid speaks only after night falls over the Forest of the Dead.",
                    "",
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "Take Lidia's Letter and bring it to the Mysterious Wizard.",
                    &link(24, "maid_letter", "Receive Lidia's Letter"),
                ))
            }
        }
        (6, MYSTERIOUS_WIZARD) => MidQuestOutcome::html_only(page(
            "Mysterious Wizard",
            "Hunt the Bone Snatchers, Bone Makers, Bone Shapers, Bone Collectors, and Bone Animators for a Suspicious Totem Doll.",
            &link(24, "wizard_hunt", "Agree to recover the totem doll"),
        )),
        (8, MYSTERIOUS_WIZARD) if ctx.has(SUSPICIOUS_TOTEM_DOLL_DROP) => MidQuestOutcome::html_only(page(
            "Mysterious Wizard",
            "Take this doll to Priest Benedict in Rune Township.",
            &link(24, "finish", "Present the Suspicious Totem Doll"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Inhabitants of the Forest of the Dead",
            "Follow Dorian's request and uncover who controls the undead.",
            "",
        )),
    }
}

fn q24_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start"
            if !ctx.is_started()
                && !ctx.is_completed()
                && ctx.level >= Q24_MIN_LEVEL
                && ctx.has_completed(23)
                && Q24_START_NPCS.contains(&npc) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(FLOWER_BOUQUET, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_ACCEPT);
            out.with_html(page(
                if npc == BENEDICT { "Priest Benedict" } else { "Dorian" },
                "Lay the Flower Bouquet upon the Tombstone.",
                "",
            ))
        }
        "lay_flowers" if ctx.is_started() && cond == 1 && npc == TOMBSTONE_2 && ctx.has(FLOWER_BOUQUET) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(FLOWER_BOUQUET, 1)],
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Tombstone", "Return to Dorian in the Cursed Village.", ""))
        }
        "take_cross" if ctx.is_started() && cond == 2 && npc == DORIAN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(SILVER_CROSS, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 3),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Dorian", "Return to the Tombstone after nightfall with the Silver Cross.", ""))
        }
        "break_cross"
            if ctx.is_started()
                && cond == 3
                && npc == TOMBSTONE_2
                && ctx.is_night
                && ctx.has(SILVER_CROSS) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(SILVER_CROSS, 1)],
                vec![(BROKEN_SILVER_CROSS, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 4),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Tombstone", "Show the Broken Silver Cross to Dorian.", ""))
        }
        "dorian_cross" if ctx.is_started() && cond == 4 && npc == DORIAN && ctx.has(BROKEN_SILVER_CROSS) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(BROKEN_SILVER_CROSS, 1)],
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 5),
            ))
            .sound(SOUND_MIDDLE);
            if ctx.is_night && !ctx.has_owned_spawn(MAID_OF_LIDIA) {
                out.spawn_at_npc(MAID_OF_LIDIA, SPAWN_TTL_MS);
            }
            out.with_html(page("Dorian", "Seek the Maid of Lidia in the forest after nightfall.", ""))
        }
        "maid_letter" if ctx.is_started() && cond == 5 && npc == MAID_OF_LIDIA && ctx.is_night => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(LIDIAS_LETTER, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 6),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Maid of Lidia", "Bring Lidia's Letter to the Mysterious Wizard.", ""))
        }
        "wizard_hunt" if ctx.is_started() && cond == 6 && npc == MYSTERIOUS_WIZARD => {
            let mut takes = Vec::new();
            if ctx.has(LIDIAS_LETTER) {
                takes.push((LIDIAS_LETTER, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(takes, Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 7)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Mysterious Wizard", "Hunt the Bone and Skull undead until a Suspicious Totem Doll drops.", ""))
        }
        "finish"
            if ctx.is_started()
                && cond == 8
                && npc == MYSTERIOUS_WIZARD
                && ctx.has(SUSPICIOUS_TOTEM_DOLL_DROP) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(SUSPICIOUS_TOTEM_DOLL_DROP, 1)],
                vec![(SUSPICIOUS_TOTEM_DOLL_Q24_END, 1)],
                0,
                0,
                QuestStatus::Completed,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Mysterious Wizard",
                "Bring this Suspicious Totem Doll to Priest Benedict in Rune Township.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q24_on_kill(ctx: &MidQuestContext, npc_id: i32, rng: &mut impl FnMut() -> f64) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 7 || !Q24_KILL_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if ctx.has(SUSPICIOUS_TOTEM_DOLL_DROP) || rng() >= 0.15 {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(SUSPICIOUS_TOTEM_DOLL_DROP, 1)],
        0,
        0,
        QuestStatus::Started,
        with_cond(ctx, 8),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q25: Hiding Behind the Truth
// =========================================================================

fn q25_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Hiding Behind the Truth",
            "You have already reached the end of the von Hellmann saga.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != BENEDICT {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q25_MIN_LEVEL || !ctx.has_completed(24) || !ctx.has(SUSPICIOUS_TOTEM_DOLL_Q24_END) {
            return MidQuestOutcome::html_only(page(
                "Priest Benedict",
                "Complete Inhabitants of the Forest of the Dead (level 66+) and bring the Suspicious Totem Doll first.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Priest Benedict",
            "Show that doll to High Priest Agripel at once.",
            &link(25, "start", "Accept Hiding Behind the Truth"),
        ));
    }

    match (ctx.cond(), npc_id) {
        (1, AGRIPEL) => MidQuestOutcome::html_only(page(
            "High Priest Agripel",
            "Take this Gemstone Key and question the Mysterious Wizard.",
            &link(25, "agripel_key", "Receive Gemstone Key"),
        )),
        (2, MYSTERIOUS_WIZARD) => MidQuestOutcome::html_only(page(
            "Mysterious Wizard",
            "Search the three broken bookshelves hidden deeper in the forest.",
            &link(25, "wizard_desks", "Head to the broken bookshelves"),
        )),
        (3, BROKEN_BOOKSHELF_2 | BROKEN_BOOKSHELF_3) => MidQuestOutcome::html_only(page(
            "Broken Bookshelf",
            "Only moldering ledgers remain here. Try the third bookshelf.",
            "",
        )),
        (3, BROKEN_BOOKSHELF_4) if ctx.has(GEMSTONE_KEY) => MidQuestOutcome::html_only(page(
            "Broken Bookshelf",
            "A gemstone lock glints on the side panel.",
            &link(25, "spawn_pawn", "Turn the Gemstone Key"),
        )),
        (4, BROKEN_BOOKSHELF_4) if ctx.has(SUSPICIOUS_TOTEM_DOLL_PAWN) => MidQuestOutcome::html_only(page(
            "Broken Bookshelf",
            "Inside lies a signed Contract bearing Lidia's name.",
            &link(25, "take_contract", "Take the Contract"),
        )),
        (5, MAID_OF_LIDIA) => {
            if !ctx.is_night {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "Wait until night falls to hear my mistress's last wish.",
                    "",
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "Open Rose's Coffin nearby and bring back Lidia's Dress.",
                    &link(25, "maid_send_coffin", "Locate the Coffin"),
                ))
            }
        }
        (6, COFFIN) => MidQuestOutcome::html_only(page(
            "Coffin",
            "Folded neatly inside is Lidia's Dress.",
            &link(25, "take_dress", "Take Lidia's Dress"),
        )),
        (6, MAID_OF_LIDIA) => {
            if !ctx.is_night {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "Wait until night falls to find Rose's Coffin.",
                    "",
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "Search the Coffin nearby for Lidia's Dress.",
                    &link(25, "maid_send_coffin", "Reveal the Coffin"),
                ))
            }
        }
        (7, MAID_OF_LIDIA) if ctx.has(LIDIAS_DRESS) => {
            if !ctx.is_night {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "Return after nightfall to place Lidia's spirit at rest.",
                    "",
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Maid of Lidia",
                    "Return the dress to keep Lidia's honor, or bring the truth to Hardin.",
                    &link(25, "finish_maid", "Honor Lidia (Earring + 2 Rings of Blessing)"),
                ))
            }
        }
        (7, HARDIN) if ctx.has(CONTRACT) => MidQuestOutcome::html_only(page(
            "Hardin",
            "So you uncovered the Benandanti pact. Decide how this story ends.",
            &link(25, "finish_hardin", "Side with Hardin (Earring + Necklace of Blessing)"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Hiding Behind the Truth",
            "Follow Agripel's Gemstone Key to the broken bookshelf, the Coffin, and finally the Maid of Lidia or Hardin.",
            "",
        )),
    }
}

fn q25_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start"
            if !ctx.is_started()
                && !ctx.is_completed()
                && ctx.level >= Q25_MIN_LEVEL
                && ctx.has_completed(24)
                && ctx.has(SUSPICIOUS_TOTEM_DOLL_Q24_END)
                && npc == BENEDICT =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Priest Benedict", "Take the Suspicious Totem Doll to High Priest Agripel.", ""))
        }
        "agripel_key" if ctx.is_started() && cond == 1 && npc == AGRIPEL => {
            let mut takes = Vec::new();
            if ctx.has(SUSPICIOUS_TOTEM_DOLL_Q24_END) {
                takes.push((SUSPICIOUS_TOTEM_DOLL_Q24_END, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                takes,
                vec![(GEMSTONE_KEY, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("High Priest Agripel", "Show the Gemstone Key to the Mysterious Wizard.", ""))
        }
        "wizard_desks" if ctx.is_started() && cond == 2 && npc == MYSTERIOUS_WIZARD => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 3)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Mysterious Wizard", "Inspect the three broken bookshelves.", ""))
        }
        "spawn_pawn"
            if ctx.is_started()
                && cond == 3
                && npc == BROKEN_BOOKSHELF_4
                && ctx.has(GEMSTONE_KEY) =>
        {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(TRIOLS_PAWN) {
                out.spawn_at_npc(TRIOLS_PAWN, SPAWN_TTL_MS);
            }
            out.with_html(page("Broken Bookshelf", "Triol's Pawn leaps from the shadows!", ""))
        }
        "take_contract"
            if ctx.is_started()
                && cond == 4
                && npc == BROKEN_BOOKSHELF_4
                && ctx.has(SUSPICIOUS_TOTEM_DOLL_PAWN) =>
        {
            let mut takes = vec![(SUSPICIOUS_TOTEM_DOLL_PAWN, 1)];
            if ctx.has(GEMSTONE_KEY) {
                takes.push((GEMSTONE_KEY, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                takes,
                vec![(CONTRACT, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 5),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Broken Bookshelf", "Speak with the Maid of Lidia after nightfall.", ""))
        }
        "maid_send_coffin" if ctx.is_started() && (cond == 5 || cond == 6) && npc == MAID_OF_LIDIA && ctx.is_night => {
            let mut out = MidQuestOutcome::none();
            if cond == 5 {
                out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 6)))
                    .sound(SOUND_MIDDLE);
            }
            if !ctx.has_owned_spawn(COFFIN) {
                out.spawn_at_npc(COFFIN, SPAWN_TTL_MS);
            }
            out.with_html(page("Maid of Lidia", "Retrieve Lidia's Dress from the Coffin.", ""))
        }
        "take_dress" if ctx.is_started() && cond == 6 && npc == COFFIN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(LIDIAS_DRESS, 1)],
                0,
                0,
                QuestStatus::Started,
                with_vars(ctx, &[("cond", "7")]),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Coffin", "Return to the Maid of Lidia or speak with Hardin.", ""))
        }
        "finish_maid"
            if ctx.is_started()
                && cond == 7
                && npc == MAID_OF_LIDIA
                && ctx.is_night
                && ctx.has(LIDIAS_DRESS) =>
        {
            // Retain `Contract` (7066) as a readable keepsake on the Maid path (matches C4).
            let takes = vec![(LIDIAS_DRESS, 1)];
            let mut out = MidQuestOutcome::none();
            out.apply_step(MidStepSpec {
                takes,
                gives: vec![(EARRING_OF_BLESSING, 1), (RING_OF_BLESSING, 2)],
                exp: 1_607_062,
                sp: 0,
                status: QuestStatus::Completed,
                variables: BTreeMap::new(),
                preserve_live_vars: false,
                pk: None,
                promote_class_to: None,
                grant_noblesse: false,
            })
            .sound(SOUND_FINISH);
            out.with_html(page("Maid of Lidia", "Lidia's truth rests in peace. Accept these blessed jewels.", ""))
        }
        "finish_hardin"
            if ctx.is_started() && cond == 7 && npc == HARDIN && ctx.has(CONTRACT) =>
        {
            let mut takes = vec![(CONTRACT, 1)];
            if ctx.has(LIDIAS_DRESS) {
                takes.push((LIDIAS_DRESS, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(MidStepSpec {
                takes,
                gives: vec![(EARRING_OF_BLESSING, 1), (NECKLACE_OF_BLESSING, 1)],
                exp: 1_607_062,
                sp: 0,
                status: QuestStatus::Completed,
                variables: BTreeMap::new(),
                preserve_live_vars: false,
                pk: None,
                promote_class_to: None,
                grant_noblesse: false,
            })
            .sound(SOUND_FINISH);
            out.with_html(page("Hardin", "Wise restraint. Accept these blessed jewels.", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q25_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 3 || npc_id != TRIOLS_PAWN {
        return MidQuestOutcome::none();
    }
    if ctx.has(SUSPICIOUS_TOTEM_DOLL_PAWN) {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(SUSPICIOUS_TOTEM_DOLL_PAWN, 1)],
        0,
        0,
        QuestStatus::Started,
        with_cond(ctx, 4),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Dispatch & Metadata
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        23 => vec![ADENA_ITEM_ID, LIDIAS_DIARY],
        25 => vec![EARRING_OF_BLESSING, RING_OF_BLESSING, NECKLACE_OF_BLESSING, CONTRACT],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        21 => Some(MidQuestMeta {
            id: 21,
            name: "Hidden Truth",
            npcs: Q21_NPCS,
            start_npcs: Q21_START_NPCS,
            kill_npcs: &[],
            quest_items: Q21_QUEST_ITEMS,
            quest_spawns: Q21_QUEST_SPAWNS,
            has_on_kill: false,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        22 => Some(MidQuestMeta {
            id: 22,
            name: "Tragedy in von Hellmann Forest",
            npcs: Q22_NPCS,
            start_npcs: Q22_START_NPCS,
            kill_npcs: Q22_KILL_NPCS,
            quest_items: Q22_QUEST_ITEMS,
            quest_spawns: Q22_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        23 => Some(MidQuestMeta {
            id: 23,
            name: "Lidia's Heart",
            npcs: Q23_NPCS,
            start_npcs: Q23_START_NPCS,
            kill_npcs: &[],
            quest_items: Q23_QUEST_ITEMS,
            quest_spawns: Q23_QUEST_SPAWNS,
            has_on_kill: false,
            has_on_abort: true,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        24 => Some(MidQuestMeta {
            id: 24,
            name: "Inhabitants of the Forest of the Dead",
            npcs: Q24_NPCS,
            start_npcs: Q24_START_NPCS,
            kill_npcs: Q24_KILL_NPCS,
            quest_items: Q24_QUEST_ITEMS,
            quest_spawns: Q24_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        25 => Some(MidQuestMeta {
            id: 25,
            name: "Hiding Behind the Truth",
            npcs: Q25_NPCS,
            start_npcs: Q25_START_NPCS,
            kill_npcs: Q25_KILL_NPCS,
            quest_items: Q25_QUEST_ITEMS,
            quest_spawns: Q25_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match (id, event) {
        (21, "start") => MidEventNpcs::One(MYSTERIOUS_WIZARD),
        (21, "inspect_stone") => MidEventNpcs::One(TOMBSTONE_1),
        (21, "ghost_speak") => MidEventNpcs::One(GHOST_VON_HELLMANN),
        (21, "page_speak") => MidEventNpcs::One(PAGE_GHOST),
        (21, "take_cross") => MidEventNpcs::One(BROKEN_BOOKSHELF_1),
        (21, "benedict_send") => MidEventNpcs::One(BENEDICT),
        (21, "agripel_send") => MidEventNpcs::One(AGRIPEL),
        (21, "finish") => MidEventNpcs::One(INNOCENTIN),

        (22, "start") => MidEventNpcs::Many(Q22_START_NPCS),
        (22, "begin_rite" | "summon_priest") => MidEventNpcs::One(TIFAREN),
        (22, "priest_done") => MidEventNpcs::One(GHOST_PRIEST),
        (22, "innocentin_letter" | "finish") => MidEventNpcs::One(INNOCENTIN),
        (22, "take_jewel" | "summon_adventurer") => MidEventNpcs::Many(&[TOMBSTONE_2, GHOST_ADVENTURER]),
        (22, "wake_umul") => MidEventNpcs::One(WELL_UMUL),
        (22, "well_clue") => MidEventNpcs::Many(&[WELL_UMUL, GHOST_ADVENTURER]),
        (22, "take_box") => MidEventNpcs::One(RUST_BOX_1),

        (23, "start") => MidEventNpcs::Many(Q23_START_NPCS),
        (23, "quiz1_ok" | "quiz2_ok" | "quiz_wrong") => MidEventNpcs::One(INNOCENTIN),
        (23, "summon_ghost") => MidEventNpcs::Many(&[INNOCENTIN, BROKEN_BOOKSHELF_1]),
        (23, "open_desk") => MidEventNpcs::One(BROKEN_BOOKSHELF_1),
        (23, "ghost_ack") => MidEventNpcs::One(GHOST_VON_HELLMANN),
        (23, "stone_read") => MidEventNpcs::One(TOMBSTONE_2),
        (23, "dorian_send") => MidEventNpcs::One(DORIAN),
        (23, "violet_ask" | "finish") => MidEventNpcs::One(VIOLET),
        (23, "take_spear") => MidEventNpcs::One(RUST_BOX_1),

        (24, "start") => MidEventNpcs::Many(Q24_START_NPCS),
        (24, "lay_flowers" | "break_cross") => MidEventNpcs::One(TOMBSTONE_2),
        (24, "take_cross" | "dorian_cross") => MidEventNpcs::One(DORIAN),
        (24, "maid_letter") => MidEventNpcs::One(MAID_OF_LIDIA),
        (24, "wizard_hunt" | "finish") => MidEventNpcs::One(MYSTERIOUS_WIZARD),

        (25, "start") => MidEventNpcs::One(BENEDICT),
        (25, "agripel_key") => MidEventNpcs::One(AGRIPEL),
        (25, "wizard_desks") => MidEventNpcs::One(MYSTERIOUS_WIZARD),
        (25, "spawn_pawn" | "take_contract") => MidEventNpcs::One(BROKEN_BOOKSHELF_4),
        (25, "maid_send_coffin" | "finish_maid") => MidEventNpcs::One(MAID_OF_LIDIA),
        (25, "take_dress") => MidEventNpcs::One(COFFIN),
        (25, "finish_hardin") => MidEventNpcs::One(HARDIN),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if ctx.is_completed() {
        return false;
    }
    if ctx.is_started() {
        return true;
    }
    match id {
        21 => ctx.level >= Q21_MIN_LEVEL,
        22 => ctx.level >= Q22_MIN_LEVEL && ctx.has_completed(21) && ctx.has(CROSS_OF_EINHASAD_Q22),
        23 => ctx.level >= Q23_MIN_LEVEL && ctx.has_completed(22),
        24 => ctx.level >= Q24_MIN_LEVEL && ctx.has_completed(23),
        25 => ctx.level >= Q25_MIN_LEVEL && ctx.has_completed(24) && ctx.has(SUSPICIOUS_TOTEM_DOLL_Q24_END),
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match id {
        21 => q21_on_talk(ctx, npc_id),
        22 => q22_on_talk(ctx, npc_id),
        23 => q23_on_talk(ctx, npc_id),
        24 => q24_on_talk(ctx, npc_id),
        25 => q25_on_talk(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_event(id: i32, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match id {
        21 => q21_on_event(ctx, event),
        22 => q22_on_event(ctx, event),
        23 => q23_on_event(ctx, event),
        24 => q24_on_event(ctx, event),
        25 => q25_on_event(ctx, event),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_kill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        22 => q22_on_kill(ctx, npc_id, rng),
        24 => q24_on_kill(ctx, npc_id, rng),
        25 => q25_on_kill(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let items: &[i32] = match id {
        21 => Q21_QUEST_ITEMS,
        22 => Q22_QUEST_ITEMS,
        23 => Q23_QUEST_ITEMS,
        24 => Q24_QUEST_ITEMS,
        25 => Q25_QUEST_ITEMS,
        _ => return MidQuestOutcome::none(),
    };
    let mut out = MidQuestOutcome::none();
    out.abandon(items);
    out
}
