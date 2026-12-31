//! Pure-safe Rust handlers for Chronicle 4 repeatable and coin quests:
//! `Q359`, `Q360`, `Q365`, `Q366`, `Q367`, `Q368`, `Q371`, `Q374`,
//! `Q381`, `Q382`, `Q383`, `Q384`, and `Q386`.
//!
//! Reference: public Chronicle 4 quest catalogs (`https://l2hub.info/c4/quests/<id>`).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_index, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome,
    MidStepSpec, ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[
    359, 360, 365, 366, 367, 368, 371, 374, 381, 382, 383, 384, 386,
];

// =========================================================================
// Shared helpers
// =========================================================================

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

fn with_cond(ctx: &MidQuestContext, cond: i32) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn cond_only(cond: i32) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn start_outcome(who: &str, text: &str, extra_gives: Vec<(i32, i64)>) -> MidQuestOutcome {
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        extra_gives,
        QuestStatus::Started,
        cond_only(1),
    ))
    .sound(SOUND_ACCEPT);
    out.with_html(page(who, text, ""))
}

fn quit_outcome(who: &str, text: &str, quest_items: &[i32]) -> MidQuestOutcome {
    let mut out = MidQuestOutcome::none();
    out.abandon(quest_items);
    out.with_html(page(who, text, ""))
}

fn parse_csv_digits(raw: Option<&str>) -> Vec<u8> {
    let Some(s) = raw else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for tok in s.split(',') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(d) = t.parse::<u8>()
            && (1..=9).contains(&d)
            && !out.contains(&d)
        {
            out.push(d);
        }
    }
    out
}

fn format_csv_digits(digits: &[u8]) -> String {
    digits
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn shuffle_bingo_board(rng: &mut impl FnMut() -> f64) -> [u8; 9] {
    let mut board = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
    for i in (1..9).rev() {
        let j = rng_index(i + 1, rng());
        board.swap(i, j);
    }
    board
}

fn count_bingo_lines(board: &[u8; 9], picked: &[u8]) -> usize {
    const LINES: [[usize; 3]; 8] = [
        [0, 1, 2],
        [3, 4, 5],
        [6, 7, 8],
        [0, 3, 6],
        [1, 4, 7],
        [2, 5, 8],
        [0, 4, 8],
        [2, 4, 6],
    ];
    LINES
        .iter()
        .filter(|line| line.iter().all(|&idx| picked.contains(&board[idx])))
        .count()
}

fn render_bingo_grid(board: &[u8; 9], picked: &[u8], reveal: bool) -> String {
    let mut s = String::new();
    for row in 0..3 {
        if row > 0 {
            s.push_str("<br>");
        }
        for col in 0..3 {
            if col > 0 {
                s.push_str(" | ");
            }
            let val = board[row * 3 + col];
            if reveal || picked.contains(&val) {
                s.push_str(&val.to_string());
            } else {
                s.push('?');
            }
        }
    }
    s
}

fn bingo_pick_links(qid: i32, picked: &[u8]) -> String {
    let mut links = Vec::new();
    for d in 1u8..=9 {
        if !picked.contains(&d) {
            links.push(link(qid, &format!("pick_{d}"), &d.to_string()));
        }
    }
    links.join(" ")
}

fn parse_bingo_board(raw: Option<&str>) -> Option<[u8; 9]> {
    let digits = parse_csv_digits(raw);
    if digits.len() != 9 {
        return None;
    }
    let mut board = [0u8; 9];
    board.copy_from_slice(&digits);
    Some(board)
}

fn parse_pick_digit(event: &str) -> Option<u8> {
    let bytes = event.strip_prefix("pick_")?.as_bytes();
    (bytes.len() == 1 && (b'1'..=b'9').contains(&bytes[0])).then(|| bytes[0] - b'0')
}

// =========================================================================
// Q359: For Sleepless Deadmen (Lv60+, repeatable)
// https://l2hub.info/c4/quests/359
// =========================================================================

const Q359_ORVEN: i32 = 7857;
const Q359_MIN_LEVEL: i32 = 60;
const Q359_REMAINS: i32 = 5869;
const Q359_REMAINS_CAP: i64 = 60;
const Q359_NPCS: &[i32] = &[Q359_ORVEN];
const Q359_KILL_NPCS: &[i32] = &[1006, 1007, 1008];
const Q359_QUEST_ITEMS: &[i32] = &[Q359_REMAINS];
const Q359_REWARDS: &[i32] = &[6341, 6342, 6343, 6344, 6345, 6346, 5494, 5495];

fn q359_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q359_ORVEN {
        return MidQuestOutcome::none();
    }
    let who = "High Priest Orven";
    if !ctx.is_started() {
        if ctx.level < Q359_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "Only adventurers of level 60 or higher may undertake this sacred duty.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "The dead heroes of Aden are trapped in torment. Recover 60 Remains of Aden Residents from Doom Servants, Doom Guards, and Doom Archers.",
            &link(359, "start", "Accept the quest."),
        ));
    }
    let cond = ctx.cond();
    let have = ctx.count(Q359_REMAINS);
    if cond == 3 {
        return MidQuestOutcome::html_only(page(
            who,
            "The purification prayer is complete. Accept this relic of gratitude.",
            &link(359, "reward", "Receive reward."),
        ));
    }
    if have >= Q359_REMAINS_CAP {
        return MidQuestOutcome::html_only(page(
            who,
            "You have recovered all 60 Remains of Aden Residents. Let us begin the purification prayer.",
            &link(359, "purify", "Begin purification."),
        ));
    }
    MidQuestOutcome::html_only(page(
        who,
        &format!(
            "Bring me 60 Remains of Aden Residents ({have}/{Q359_REMAINS_CAP})."
        ),
        &link(359, "quit", "Quit quest."),
    ))
}

fn q359_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let who = "High Priest Orven";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q359_MIN_LEVEL => start_outcome(
            who,
            "Hunt Doom Servants, Doom Guards, and Doom Archers for 60 Remains of Aden Residents.",
            Vec::new(),
        ),
        "purify"
            if ctx.is_started()
                && matches!(ctx.cond(), 1 | 2)
                && ctx.count(Q359_REMAINS) >= Q359_REMAINS_CAP =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q359_REMAINS, Q359_REMAINS_CAP)],
                Vec::new(),
                QuestStatus::Started,
                with_cond(ctx, 3),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                who,
                "I will now pray for the fallen souls. Speak with me again to receive your reward.",
                &link(359, "reward", "Receive reward."),
            ))
        }
        "reward" if ctx.is_started() && ctx.cond() == 3 => {
            let item_id = Q359_REWARDS[rng_index(Q359_REWARDS.len(), rng())];
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(item_id, 4)],
                QuestStatus::Created,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                who,
                "May the souls of Aden rest in peace. Take these four relics for your service.",
                "",
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "You have abandoned the purification of the dead.",
            Q359_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q359_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        1006 => 365,
        1007 => 410,
        1008 => 450,
        _ => return MidQuestOutcome::none(),
    };
    let have = ctx.count(Q359_REMAINS);
    if have >= Q359_REMAINS_CAP || rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let done = have + 1 >= Q359_REMAINS_CAP;
    let next_cond = if done { 2 } else { 1 };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q359_REMAINS, 1)],
        QuestStatus::Started,
        with_cond(ctx, next_cond),
    ))
    .sound(if done { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

// =========================================================================
// Q360: Plunder Their Supplies (Lv52+, repeatable)
// https://l2hub.info/c4/quests/360
// =========================================================================

const Q360_COLEMAN: i32 = 7873;
const Q360_MIN_LEVEL: i32 = 52;
const Q360_RECEIPT: i32 = 5870;
const Q360_DOC_PIECE: i32 = 5871;
const Q360_SUPPLY: i32 = 5872;
const Q360_NPCS: &[i32] = &[Q360_COLEMAN];
const Q360_KILL_NPCS: &[i32] = &[666, 669];
const Q360_QUEST_ITEMS: &[i32] = &[Q360_RECEIPT, Q360_DOC_PIECE, Q360_SUPPLY];

fn q360_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q360_COLEMAN {
        return MidQuestOutcome::none();
    }
    let who = "Guard Coleman";
    if !ctx.is_started() {
        if ctx.level < Q360_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "Come back once you have reached level 52.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Hunt Taik Orc Seekers and Taik Orc Supply Leaders in the Cemetery to seize their Supply Items and Suspicious Document Pieces.",
            &link(360, "start", "Accept the quest."),
        ));
    }
    let supplies = ctx.count(Q360_SUPPLY);
    let receipts = ctx.count(Q360_RECEIPT);
    let docs = ctx.count(Q360_DOC_PIECE);
    let mut actions = Vec::new();
    if supplies > 0 || receipts > 0 {
        actions.push(link(360, "turnin", "Hand over supplies and receipts."));
    }
    actions.push(link(360, "quit", "Quit quest."));
    MidQuestOutcome::html_only(page(
        who,
        &format!(
            "Current haul: {supplies} Supply Items, {receipts} Receipts of Supply, {docs}/5 Suspicious Document Pieces."
        ),
        &actions.join("<br>"),
    ))
}

fn q360_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let who = "Guard Coleman";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q360_MIN_LEVEL => start_outcome(
            who,
            "Bring back Supply Items and Suspicious Document Pieces. Five pieces form a Receipt of Supply.",
            Vec::new(),
        ),
        "turnin" if ctx.is_started() => {
            let supplies = ctx.count(Q360_SUPPLY);
            let receipts = ctx.count(Q360_RECEIPT);
            if supplies == 0 && receipts == 0 {
                return MidQuestOutcome::none();
            }
            let mut takes = Vec::new();
            if supplies > 0 {
                takes.push((Q360_SUPPLY, supplies));
            }
            if receipts > 0 {
                takes.push((Q360_RECEIPT, receipts));
            }
            let base = 6_000i64
                .saturating_add(supplies.saturating_mul(100))
                .saturating_add(receipts.saturating_mul(6_000));
            let adena = ctx.scaled_adena(base);
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                takes,
                vec![(ADENA_ITEM_ID, adena)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                who,
                &format!("Well done! Here is {adena} Adena. Keep disrupting their supply line."),
                &link(360, "quit", "Quit quest."),
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "Understood. You are relieved of supply-raiding duty.",
            Q360_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q360_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let supply_chance = match npc_id {
        666 => 500,
        669 => 750,
        _ => return MidQuestOutcome::none(),
    };
    let mut takes = Vec::new();
    let mut gives = Vec::new();
    let mut combined = false;
    if rng_int(1000, rng()) < supply_chance {
        gives.push((Q360_SUPPLY, 1));
    }
    if rng_int(1000, rng()) < 100 {
        let have_docs = ctx.count(Q360_DOC_PIECE);
        if have_docs >= 4 {
            takes.push((Q360_DOC_PIECE, 4));
            gives.push((Q360_RECEIPT, 1));
            combined = true;
        } else {
            gives.push((Q360_DOC_PIECE, 1));
        }
    }
    if gives.is_empty() {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        takes,
        gives,
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(if combined {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    });
    out
}

// =========================================================================
// Q365: Devil's Legacy (Lv39+, repeatable)
// https://l2hub.info/c4/quests/365
// Note: only spawned templates 836 and 845 are registered (12544/12545 are
// unspawned in data/Npcs/Spawns and Minions).
// =========================================================================

const Q365_RANDOLF: i32 = 7095;
const Q365_COLLOB: i32 = 7092;
const Q365_MIN_LEVEL: i32 = 39;
const Q365_CHEST: i32 = 5873;
const Q365_OPEN_FEE: i64 = 600;
const Q365_NPCS: &[i32] = &[Q365_RANDOLF, Q365_COLLOB];
const Q365_START_NPCS: &[i32] = &[Q365_RANDOLF];
const Q365_KILL_NPCS: &[i32] = &[836, 845, 1629, 1630];
const Q365_QUEST_ITEMS: &[i32] = &[Q365_CHEST];

/// `(upper_bound_out_of_1000, item_id, qty)` — sums to 1000.
const Q365_COLLOB_TABLE: &[(i32, i32, i64)] = &[
    (10, 951, 1),   // Scroll: Enchant Weapon (Grade C)
    (30, 952, 1),   // Scroll: Enchant Armor (Grade C)
    (50, 955, 1),   // Scroll: Enchant Weapon (Grade D)
    (100, 956, 1),  // Scroll: Enchant Armor (Grade D)
    (300, 1868, 2), // Thread
    (500, 1884, 2), // Cord
    (650, 1872, 2), // Animal Bone
    (750, 1879, 1), // Cokes
    (850, 1880, 1), // Steel
    (950, 1882, 1), // Leather
    (1000, 1881, 1), // Coarse Bone Powder
];

fn q365_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q365_RANDOLF => {
            let who = "Warehouse Keeper Randolf";
            if !ctx.is_started() {
                if ctx.level < Q365_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        who,
                        "Return once you reach level 39.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    who,
                    "Pirate Zombies and Pirate's Zombie Captains on Devil's Isle guard stolen treasure. Bring me Pirate's Treasure Chests.",
                    &link(365, "start", "Accept the quest."),
                ));
            }
            let have = ctx.count(Q365_CHEST);
            let mut actions = Vec::new();
            if have > 0 {
                actions.push(link(365, "randolf_turnin", "Deliver treasure chests."));
            }
            actions.push(link(365, "quit", "Quit quest."));
            MidQuestOutcome::html_only(page(
                who,
                &format!(
                    "You carry {have} Pirate's Treasure Chest(s). I pay 5000 Adena plus 400 per chest, or speak with Collob to pry one open for 600 Adena."
                ),
                &actions.join("<br>"),
            ))
        }
        Q365_COLLOB => {
            let who = "Warehouse Keeper Collob";
            if !ctx.is_started() {
                return MidQuestOutcome::html_only(page(
                    who,
                    "Speak with Warehouse Keeper Randolf first if you want to hunt for treasure chests.",
                    "",
                ));
            }
            let have = ctx.count(Q365_CHEST);
            if have > 0 && ctx.count(ADENA_ITEM_ID) >= Q365_OPEN_FEE {
                return MidQuestOutcome::html_only(page(
                    who,
                    "For 600 Adena I will open one Pirate's Treasure Chest and let you keep what is inside.",
                    &link(365, "open_chest", "Open one chest (600 Adena)."),
                ));
            }
            MidQuestOutcome::html_only(page(
                who,
                "Bring a Pirate's Treasure Chest and 600 Adena and I will crack it open for you.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q365_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q365_MIN_LEVEL => start_outcome(
            "Warehouse Keeper Randolf",
            "Recover Pirate's Treasure Chests from Devil's Isle and return them to me—or ask Collob to open one.",
            Vec::new(),
        ),
        "randolf_turnin" if ctx.is_started() => {
            let have = ctx.count(Q365_CHEST);
            if have == 0 {
                return MidQuestOutcome::none();
            }
            let adena = ctx.scaled_adena(5_000i64.saturating_add(have.saturating_mul(400)));
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q365_CHEST, have)],
                vec![(ADENA_ITEM_ID, adena)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Warehouse Keeper Randolf",
                &format!("Here is {adena} Adena for {have} chest(s). Bring more if you find them."),
                &link(365, "quit", "Quit quest."),
            ))
        }
        "open_chest"
            if ctx.is_started()
                && ctx.count(Q365_CHEST) >= 1
                && ctx.count(ADENA_ITEM_ID) >= Q365_OPEN_FEE =>
        {
            let roll = rng_int(1000, rng());
            let (_, reward_id, qty) = Q365_COLLOB_TABLE
                .iter()
                .copied()
                .find(|&(bound, _, _)| roll < bound)
                .unwrap_or((1000, 1881, 1));
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q365_CHEST, 1), (ADENA_ITEM_ID, Q365_OPEN_FEE)],
                vec![(reward_id, qty)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_ITEMGET);
            let next = if ctx.count(Q365_CHEST) > 1 && ctx.count(ADENA_ITEM_ID) >= Q365_OPEN_FEE * 2
            {
                link(365, "open_chest", "Open another chest (600 Adena).")
            } else {
                String::new()
            };
            out.with_html(page(
                "Warehouse Keeper Collob",
                "Here is what I found inside the chest!",
                &next,
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            "Warehouse Keeper Randolf",
            "Come back whenever you want to salvage more treasure.",
            Q365_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q365_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        836 => 400,
        845 | 1629 | 1630 => 500,
        _ => return MidQuestOutcome::none(),
    };
    if rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q365_CHEST, 1)],
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q366: Silver Haired Shaman (Lv48+, repeatable)
// https://l2hub.info/c4/quests/366
// =========================================================================

const Q366_DIETER: i32 = 7111;
const Q366_MIN_LEVEL: i32 = 48;
const Q366_HAIR: i32 = 5874;
const Q366_NPCS: &[i32] = &[Q366_DIETER];
const Q366_KILL_NPCS: &[i32] = &[986, 987, 988];
const Q366_QUEST_ITEMS: &[i32] = &[Q366_HAIR];

fn q366_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q366_DIETER {
        return MidQuestOutcome::none();
    }
    let who = "Magister Dieter";
    if !ctx.is_started() {
        if ctx.level < Q366_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "Come back once you have reached level 48.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Hunt Sairon, Sairon's Doll, and Sairon's Puppet on Devil's Isle and bring me Sairon's Silver Hair.",
            &link(366, "start", "Accept the quest."),
        ));
    }
    let have = ctx.count(Q366_HAIR);
    let mut actions = Vec::new();
    if have > 0 {
        actions.push(link(366, "turnin", "Hand over Sairon's Silver Hair."));
    }
    actions.push(link(366, "quit", "Quit quest."));
    MidQuestOutcome::html_only(page(
        who,
        &format!("You have collected {have} strand(s) of Sairon's Silver Hair."),
        &actions.join("<br>"),
    ))
}

fn q366_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let who = "Magister Dieter";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q366_MIN_LEVEL => start_outcome(
            who,
            "Slay Sairon and her minions on Devil's Isle to collect Sairon's Silver Hair.",
            Vec::new(),
        ),
        "turnin" if ctx.is_started() => {
            let have = ctx.count(Q366_HAIR);
            if have == 0 {
                return MidQuestOutcome::none();
            }
            let adena = ctx.scaled_adena(12_070i64.saturating_add(have.saturating_mul(500)));
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q366_HAIR, have)],
                vec![(ADENA_ITEM_ID, adena)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                who,
                &format!("Fascinating specimens! Here is {adena} Adena."),
                &link(366, "quit", "Quit quest."),
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "Very well, I shall ask another scholar's assistant.",
            Q366_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q366_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        986 => 560,
        987 | 988 => 530,
        _ => return MidQuestOutcome::none(),
    };
    if rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q366_HAIR, 1)],
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q367: Electrifying Recharge! (Lv37+, repeatable)
// https://l2hub.info/c4/quests/367
// =========================================================================

const Q367_LORAIN: i32 = 7673;
const Q367_CATHEROK: i32 = 1035;
const Q367_MIN_LEVEL: i32 = 37;
const Q367_LAMP_1: i32 = 5875;
const Q367_LAMP_2: i32 = 5876;
const Q367_LAMP_3: i32 = 5877;
const Q367_LAMP_4: i32 = 5878;
const Q367_LAMP_5: i32 = 5879;
const Q367_LAMP_BROKEN: i32 = 5880;
const Q367_NPCS: &[i32] = &[Q367_LORAIN];
const Q367_QUEST_ITEMS: &[i32] = &[
    Q367_LAMP_1,
    Q367_LAMP_2,
    Q367_LAMP_3,
    Q367_LAMP_4,
    Q367_LAMP_5,
    Q367_LAMP_BROKEN,
];
const Q367_REWARDS: &[i32] = &[
    4553, 4554, 4555, 4556, 4557, 4558, 4559, 4560, 4561, 4562, 4563, 4564, 4445,
];

fn q367_has_any_lamp(ctx: &MidQuestContext) -> bool {
    Q367_QUEST_ITEMS.iter().any(|&id| ctx.has(id))
}

fn q367_highest_chargeable_lamp(ctx: &MidQuestContext) -> Option<(i32, i32)> {
    for (cur, next) in [
        (Q367_LAMP_4, Q367_LAMP_5),
        (Q367_LAMP_3, Q367_LAMP_4),
        (Q367_LAMP_2, Q367_LAMP_3),
        (Q367_LAMP_1, Q367_LAMP_2),
    ] {
        if ctx.has(cur) {
            return Some((cur, next));
        }
    }
    None
}

fn q367_charge_step(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || npc_id != Q367_CATHEROK || ctx.has(Q367_LAMP_5) {
        return MidQuestOutcome::none();
    }
    let Some((cur, next)) = q367_highest_chargeable_lamp(ctx) else {
        return MidQuestOutcome::none();
    };
    let roll = rng_int(100, rng());
    if roll < 10 {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(cur, 1)],
            vec![(Q367_LAMP_BROKEN, 1)],
            QuestStatus::Started,
            with_cond(ctx, 1),
        ))
        .sound(SOUND_MIDDLE);
        out
    } else if roll < 40 {
        let full = next == Q367_LAMP_5;
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(cur, 1)],
            vec![(next, 1)],
            QuestStatus::Started,
            with_cond(ctx, if full { 2 } else { 1 }),
        ))
        .sound(if full { SOUND_MIDDLE } else { SOUND_ITEMGET });
        out
    } else {
        MidQuestOutcome::none()
    }
}

fn q367_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q367_LORAIN {
        return MidQuestOutcome::none();
    }
    let who = "Researcher Lorain";
    if !ctx.is_started() {
        if ctx.level < Q367_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "This experiment is too dangerous below level 37.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Take this Titan Lamp into Cruma Tower and expose it to Catherok's electrical attacks until it is fully charged.",
            &link(367, "start", "Accept the quest."),
        ));
    }
    if ctx.has(Q367_LAMP_5) {
        return MidQuestOutcome::html_only(page(
            who,
            "It glows brilliantly! Let me reward you with a random dye.",
            &link(367, "reward", "Exchange the charged lamp."),
        ));
    }
    if ctx.has(Q367_LAMP_BROKEN) && q367_highest_chargeable_lamp(ctx).is_none() {
        return MidQuestOutcome::html_only(page(
            who,
            "Your Titan Lamp shattered. Give me the broken casing and I will issue a fresh lamp.",
            &format!(
                "{}<br>{}",
                link(367, "replace_broken", "Replace broken lamp."),
                link(367, "quit", "Quit quest.")
            ),
        ));
    }
    if !q367_has_any_lamp(ctx) {
        return MidQuestOutcome::html_only(page(
            who,
            "You seem to have misplaced your Titan Lamp. I can issue another.",
            &format!(
                "{}<br>{}",
                link(367, "reissue", "Request a Titan Lamp."),
                link(367, "quit", "Quit quest.")
            ),
        ));
    }
    MidQuestOutcome::html_only(page(
        who,
        "Keep fighting Catherok in Cruma Tower until the Titan Lamp reaches full charge.",
        &link(367, "quit", "Quit quest."),
    ))
}

fn q367_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let who = "Researcher Lorain";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q367_MIN_LEVEL => {
            let gives = if q367_has_any_lamp(ctx) {
                Vec::new()
            } else {
                vec![(Q367_LAMP_1, 1)]
            };
            start_outcome(
                who,
                "Expose this Titan Lamp to Catherok in Cruma Tower until it shines brightly.",
                gives,
            )
        }
        "reward" if ctx.is_started() && ctx.has(Q367_LAMP_5) => {
            let dye_id = Q367_REWARDS[rng_index(Q367_REWARDS.len(), rng())];
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q367_LAMP_5, 1)],
                vec![(dye_id, 1)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                who,
                "Thank you! Here is your dye. Request a new Titan Lamp anytime to charge another.",
                &format!(
                    "{}<br>{}",
                    link(367, "reissue", "Request a new Titan Lamp."),
                    link(367, "quit", "Quit quest.")
                ),
            ))
        }
        "replace_broken"
            if ctx.is_started()
                && ctx.has(Q367_LAMP_BROKEN)
                && !ctx.has(Q367_LAMP_5)
                && q367_highest_chargeable_lamp(ctx).is_none() =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q367_LAMP_BROKEN, 1)],
                vec![(Q367_LAMP_1, 1)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page(who, "Here is a replacement Titan Lamp.", ""))
        }
        "reissue" if ctx.is_started() && !q367_has_any_lamp(ctx) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(Q367_LAMP_1, 1)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page(who, "Here is a fresh Titan Lamp. Be careful!", ""))
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "I will reclaim the Titan Lamp. Return anytime.",
            Q367_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q368: Trespassing into the Sacred Area (Lv36+, repeatable)
// https://l2hub.info/c4/quests/368
// =========================================================================

const Q368_RESTINA: i32 = 7926;
const Q368_MIN_LEVEL: i32 = 36;
const Q368_FANG: i32 = 5881;
const Q368_NPCS: &[i32] = &[Q368_RESTINA];
const Q368_KILL_NPCS: &[i32] = &[794, 795, 796, 797];
const Q368_QUEST_ITEMS: &[i32] = &[Q368_FANG];

fn q368_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q368_RESTINA {
        return MidQuestOutcome::none();
    }
    let who = "Priestess Restina";
    if !ctx.is_started() {
        if ctx.level < Q368_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "Please train until level 36 before entering the Garden of Eva.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Blade Stakatos have invaded the Garden of Eva. Bring me their fangs to protect the sanctuary.",
            &link(368, "start", "Accept the quest."),
        ));
    }
    let have = ctx.count(Q368_FANG);
    let mut actions = Vec::new();
    if have > 0 {
        actions.push(link(368, "turnin", "Deliver Blade Stakato Fangs."));
    }
    actions.push(link(368, "quit", "Quit quest."));
    MidQuestOutcome::html_only(page(
        who,
        &format!("You carry {have} Blade Stakato Fang(s). Bring more than 10 at once for a bonus."),
        &actions.join("<br>"),
    ))
}

fn q368_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let who = "Priestess Restina";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q368_MIN_LEVEL => start_outcome(
            who,
            "Hunt Blade Stakatos, Workers, Warriors, and Drones in the Garden of Eva.",
            Vec::new(),
        ),
        "turnin" if ctx.is_started() => {
            let have = ctx.count(Q368_FANG);
            if have == 0 {
                return MidQuestOutcome::none();
            }
            let bonus = if have > 10 { 3_730 } else { 0 };
            let adena = ctx.scaled_adena(
                2_000i64
                    .saturating_add(have.saturating_mul(250))
                    .saturating_add(bonus),
            );
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q368_FANG, have)],
                vec![(ADENA_ITEM_ID, adena)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                who,
                &format!("Eva blesses you. Here is {adena} Adena for {have} fang(s)."),
                &link(368, "quit", "Quit quest."),
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "Thank you for what you have done for the Garden of Eva.",
            Q368_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q368_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        794 => 600,
        795 => 570,
        796 => 610,
        797 => 930,
        _ => return MidQuestOutcome::none(),
    };
    if rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q368_FANG, 1)],
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q371: Shriek of Ghosts (Lv59+, repeatable)
// https://l2hub.info/c4/quests/371
// Porcelain items (6002..=6006) are tradeable treasures kept on abort.
// =========================================================================

const Q371_REVA: i32 = 7867;
const Q371_PATRIN: i32 = 7929;
const Q371_MIN_LEVEL: i32 = 59;
const Q371_ASH_URN: i32 = 5903;
const Q371_PORCELAIN: i32 = 6002;
const Q371_PORCELAIN_EXCELLENT: i32 = 6003;
const Q371_PORCELAIN_HIGH: i32 = 6004;
const Q371_PORCELAIN_LOW: i32 = 6005;
const Q371_PORCELAIN_LOWEST: i32 = 6006;
const Q371_NPCS: &[i32] = &[Q371_REVA, Q371_PATRIN];
const Q371_START_NPCS: &[i32] = &[Q371_REVA];
const Q371_KILL_NPCS: &[i32] = &[818, 820, 824];
const Q371_QUEST_ITEMS: &[i32] = &[Q371_ASH_URN];

fn q371_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q371_REVA => {
            let who = "Seer Reva";
            if !ctx.is_started() {
                if ctx.level < Q371_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        who,
                        "Only warriors of level 59 or higher should face Hallate's followers.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    who,
                    "Hunt Hallate's Warriors, Knights, and Commanders in the Tower of Insolence to recover Ancient Ash Urns.",
                    &link(371, "start", "Accept the quest."),
                ));
            }
            let urns = ctx.count(Q371_ASH_URN);
            let mut actions = Vec::new();
            if urns > 0 {
                actions.push(link(371, "turnin_urns", "Deliver Ancient Ash Urns."));
            }
            actions.push(link(371, "quit", "Quit quest."));
            MidQuestOutcome::html_only(page(
                who,
                &format!("You carry {urns} Ancient Ash Urn(s). Bring 100 or more at once for a larger bonus."),
                &actions.join("<br>"),
            ))
        }
        Q371_PATRIN => {
            let who = "Antique Dealer Patrin";
            if ctx.has(Q371_PORCELAIN) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "I can appraise one piece of Ancient Porcelain for you. It might be worth a fortune—or very little.",
                    &link(371, "appraise", "Appraise Ancient Porcelain."),
                ));
            }
            MidQuestOutcome::html_only(page(
                who,
                "Bring me unappraised Ancient Porcelain from the Tower of Insolence if you want to know its true worth.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q371_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q371_MIN_LEVEL => start_outcome(
            "Seer Reva",
            "Recover Ancient Ash Urns from Hallate's Warriors, Knights, and Commanders. If you find Ancient Porcelain, show it to Patrin in Oren.",
            Vec::new(),
        ),
        "turnin_urns" if ctx.is_started() => {
            let urns = ctx.count(Q371_ASH_URN);
            if urns == 0 {
                return MidQuestOutcome::none();
            }
            let bonus = if urns >= 100 { 13_000 } else { 7_000 };
            let adena = ctx.scaled_adena(urns.saturating_mul(1_000).saturating_add(bonus));
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q371_ASH_URN, urns)],
                vec![(ADENA_ITEM_ID, adena)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Seer Reva",
                &format!("Here is {adena} Adena for {urns} Ancient Ash Urn(s)."),
                &link(371, "quit", "Quit quest."),
            ))
        }
        "appraise" if ctx.has(Q371_PORCELAIN) => {
            let roll = rng_int(100, rng());
            let (item_id, label) = if roll < 10 {
                (
                    Q371_PORCELAIN_EXCELLENT,
                    "Ancient Porcelain: Excellent (shop value 40,000 Adena)",
                )
            } else if roll < 35 {
                (
                    Q371_PORCELAIN_HIGH,
                    "Ancient Porcelain: High Quality (shop value 8,000 Adena)",
                )
            } else if roll < 70 {
                (
                    Q371_PORCELAIN_LOW,
                    "Ancient Porcelain: Low Quality (shop value 2,000 Adena)",
                )
            } else {
                (
                    Q371_PORCELAIN_LOWEST,
                    "Ancient Porcelain: Lowest Quality (shop value 1,320 Adena)",
                )
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q371_PORCELAIN, 1)],
                vec![(item_id, 1)],
                ctx.status,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            let again = if ctx.count(Q371_PORCELAIN) > 1 {
                link(371, "appraise", "Appraise another piece.")
            } else {
                String::new()
            };
            out.with_html(page(
                "Antique Dealer Patrin",
                &format!("Appraisal complete: {label}."),
                &again,
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            "Seer Reva",
            "The spirits of the tower will remain restless until you return.",
            Q371_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q371_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let (urn_chance, porcelain_chance) = match npc_id {
        818 => (350, 100),
        820 => (580, 150),
        824 => (650, 190),
        _ => return MidQuestOutcome::none(),
    };
    let mut gives = Vec::new();
    if rng_int(1000, rng()) < urn_chance {
        gives.push((Q371_ASH_URN, 1));
    }
    if rng_int(1000, rng()) < porcelain_chance {
        gives.push((Q371_PORCELAIN, 1));
    }
    if gives.is_empty() {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        gives,
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q374: Whisper of Dreams, Part 1 (Lv56+, repeatable)
// https://l2hub.info/c4/quests/374
// Mysterious Stone (5887) is preserved on abort so Part 2 stays unlocked.
// =========================================================================

const Q374_MANAKIA: i32 = 7515;
const Q374_TORAI: i32 = 7557;
const Q374_MIN_LEVEL: i32 = 56;
const Q374_TOOTH: i32 = 5884;
const Q374_LIGHT: i32 = 5885;
const Q374_SEALED_STONE: i32 = 5886;
const Q374_STONE: i32 = 5887;
const Q374_CAP: i64 = 65;
const Q374_NPCS: &[i32] = &[Q374_MANAKIA, Q374_TORAI];
const Q374_START_NPCS: &[i32] = &[Q374_MANAKIA];
const Q374_KILL_NPCS: &[i32] = &[620, 621];
const Q374_QUEST_ITEMS: &[i32] = &[Q374_TOOTH, Q374_LIGHT, Q374_SEALED_STONE];

const Q374_REWARDS: &[(&str, &str, i32, i64, i64)] = &[
    (
        "rew_dc_robe",
        "3x Sealed Dark Crystal Robe Fabric + 2,950 Adena",
        5486,
        3,
        2_950,
    ),
    (
        "rew_nm_robe",
        "2x Sealed Robe of Nightmare Fabric + 18,050 Adena",
        5487,
        2,
        18_050,
    ),
    (
        "rew_mj_robe",
        "2x Sealed Majestic Robe Fabric + 18,050 Adena",
        5488,
        2,
        18_050,
    ),
    (
        "rew_tallum_tunic",
        "4x Sealed Tallum Tunic Texture + 10,450 Adena",
        5485,
        4,
        10_450,
    ),
    (
        "rew_tallum_stock",
        "6x Sealed Tallum Stockings Fabric + 15,550 Adena",
        5489,
        6,
        15_550,
    ),
];

fn q374_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q374_MANAKIA => {
            let who = "Seer Manakia";
            if !ctx.is_started() {
                if ctx.level < Q374_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        who,
                        "Return when you have reached level 56.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    who,
                    "Hunt Cave Beasts and Death Waves in Antharas' Lair for 65 Cave Beast Teeth and 65 Death Wave Lights.",
                    &link(374, "start", "Accept the quest."),
                ));
            }
            let teeth = ctx.count(Q374_TOOTH);
            let lights = ctx.count(Q374_LIGHT);
            let mut actions = Vec::new();
            if teeth >= Q374_CAP && lights >= Q374_CAP {
                for &(ev, label, _, _, _) in Q374_REWARDS {
                    actions.push(link(374, ev, label));
                }
            }
            actions.push(link(374, "quit", "Quit quest."));
            let stone_note = if ctx.has(Q374_SEALED_STONE) {
                " Take the Sealed Mysterious Stone to Torai in Death Pass."
            } else if ctx.has(Q374_STONE) {
                " I see Torai unsealed your Mysterious Stone."
            } else {
                ""
            };
            MidQuestOutcome::html_only(page(
                who,
                &format!(
                    "Progress: {teeth}/{Q374_CAP} Cave Beast Tooth, {lights}/{Q374_CAP} Death Wave Light.{stone_note}"
                ),
                &actions.join("<br>"),
            ))
        }
        Q374_TORAI => {
            let who = "Torai";
            if ctx.is_started() && ctx.has(Q374_SEALED_STONE) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "That Sealed Mysterious Stone is rare. I can unseal it for you right away.",
                    &link(374, "unseal_stone", "Unseal Mysterious Stone."),
                ));
            }
            MidQuestOutcome::html_only(page(
                who,
                "Bring me a Sealed Mysterious Stone from Antharas' Lair if you find one.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q374_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q374_MIN_LEVEL => start_outcome(
            "Seer Manakia",
            "Collect 65 Cave Beast Teeth and 65 Death Wave Lights in Antharas' Lair.",
            Vec::new(),
        ),
        "unseal_stone" if ctx.is_started() && ctx.has(Q374_SEALED_STONE) => {
            let ready = ctx.count(Q374_TOOTH) >= Q374_CAP && ctx.count(Q374_LIGHT) >= Q374_CAP;
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q374_SEALED_STONE, 1)],
                vec![(Q374_STONE, 1)],
                QuestStatus::Started,
                with_cond(ctx, if ready { 3 } else { 1 }),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Torai",
                "Here is the unsealed Mysterious Stone. Show it to Seer Manakia.",
                "",
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            "Seer Manakia",
            "You have halted the dream ritual preparations.",
            Q374_QUEST_ITEMS,
        ),
        _ => {
            if !ctx.is_started()
                || ctx.count(Q374_TOOTH) < Q374_CAP
                || ctx.count(Q374_LIGHT) < Q374_CAP
            {
                return MidQuestOutcome::none();
            }
            let Some(&(_, _, item_id, qty, adena_base)) =
                Q374_REWARDS.iter().find(|&&(ev, _, _, _, _)| ev == event)
            else {
                return MidQuestOutcome::none();
            };
            let adena = ctx.scaled_adena(adena_base);
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q374_TOOTH, Q374_CAP), (Q374_LIGHT, Q374_CAP)],
                vec![(item_id, qty), (ADENA_ITEM_ID, adena)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Seer Manakia",
                "The ritual succeeds! You may gather more reagents whenever you wish.",
                &link(374, "quit", "Quit quest."),
            ))
        }
    }
}

fn q374_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || !matches!(npc_id, 620 | 621) {
        return MidQuestOutcome::none();
    }
    let mut gives = Vec::new();
    let mut next_tooth = ctx.count(Q374_TOOTH);
    let mut next_light = ctx.count(Q374_LIGHT);
    if npc_id == 620 && next_tooth < Q374_CAP && rng_int(1000, rng()) < 500 {
        gives.push((Q374_TOOTH, 1));
        next_tooth += 1;
    } else if npc_id == 621 && next_light < Q374_CAP && rng_int(1000, rng()) < 500 {
        gives.push((Q374_LIGHT, 1));
        next_light += 1;
    }
    let got_stone = !ctx.has(Q374_SEALED_STONE)
        && !ctx.has(Q374_STONE)
        && rng_int(1000, rng()) < 4;
    if got_stone {
        gives.push((Q374_SEALED_STONE, 1));
    }
    if gives.is_empty() {
        return MidQuestOutcome::none();
    }
    let ready = next_tooth >= Q374_CAP && next_light >= Q374_CAP;
    let next_cond = if got_stone || ctx.has(Q374_SEALED_STONE) {
        2
    } else if ready {
        3
    } else {
        1
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        gives,
        QuestStatus::Started,
        with_cond(ctx, next_cond),
    ))
    .sound(if got_stone || ready {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    });
    out
}

// =========================================================================
// Q381: Let's Become a Royal Member! (Lv55+, one-time)
// https://l2hub.info/c4/quests/381
// Requires Coin Collector Membership 1 (3813); preserves 3813 and 5898.
// =========================================================================

const Q381_SORINT: i32 = 7232;
const Q381_SANDRA: i32 = 7090;
const Q381_MIN_LEVEL: i32 = 55;
const Q381_MEMBERSHIP_1: i32 = 3813;
const Q381_ROYAL_MEMBERSHIP: i32 = 5898;
const Q381_KAILS_COIN: i32 = 5899;
const Q381_ALBUM: i32 = 5900;
const Q381_ALBUM_PRICE: i64 = 5_000;
const Q381_NPCS: &[i32] = &[Q381_SORINT, Q381_SANDRA];
const Q381_START_NPCS: &[i32] = &[Q381_SORINT];
const Q381_KILL_NPCS: &[i32] = &[1018, 5316];
const Q381_QUEST_ITEMS: &[i32] = &[Q381_KAILS_COIN];

fn q381_can_start(ctx: &MidQuestContext) -> bool {
    !ctx.is_started()
        && !ctx.is_completed()
        && ctx.level >= Q381_MIN_LEVEL
        && ctx.has(Q381_MEMBERSHIP_1)
        && !ctx.has(Q381_ROYAL_MEMBERSHIP)
}

fn q381_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q381_SORINT => {
            let who = "Warehouse Keeper Sorint";
            if ctx.is_completed() || ctx.has(Q381_ROYAL_MEMBERSHIP) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "You are already a Royal Member of the Coin Collectors Club.",
                    "",
                ));
            }
            if !ctx.is_started() {
                if !q381_can_start(ctx) {
                    return MidQuestOutcome::html_only(page(
                        who,
                        "Only level 55+ club members holding Coin Collector Membership 1 may take this test.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    who,
                    "To earn Royal Membership, recover Kail's Coin from Ancient Gargoyles in the Forsaken Plains and purchase a Coin Collecting Album from Sandra in Giran.",
                    &link(381, "start", "Accept the test."),
                ));
            }
            if ctx.has(Q381_KAILS_COIN) && ctx.has(Q381_ALBUM) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "You brought both Kail's Coin and the Coin Collecting Album. Ready to claim Royal Membership?",
                    &link(381, "finish", "Claim Royal Membership."),
                ));
            }
            MidQuestOutcome::html_only(page(
                who,
                &format!(
                    "Progress: Kail's Coin ({}/1), Coin Collecting Album ({}/1).",
                    if ctx.has(Q381_KAILS_COIN) { 1 } else { 0 },
                    if ctx.has(Q381_ALBUM) { 1 } else { 0 }
                ),
                &link(381, "quit", "Quit quest."),
            ))
        }
        Q381_SANDRA => {
            let who = "Jeweler Sandra";
            if ctx.is_started() && !ctx.has(Q381_ALBUM) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "I sell the Coin Collecting Album for 5,000 Adena.",
                    &link(381, "buy_album", "Buy Coin Collecting Album (5,000 Adena)."),
                ));
            }
            MidQuestOutcome::html_only(page(
                who,
                "Sorint's Royal Membership test requires my Coin Collecting Album.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q381_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" if q381_can_start(ctx) => start_outcome(
            "Warehouse Keeper Sorint",
            "Hunt Ancient Gargoyles in the Forsaken Plains for Kail's Coin, and buy a Coin Collecting Album from Jeweler Sandra in Giran.",
            Vec::new(),
        ),
        "buy_album"
            if ctx.is_started()
                && !ctx.has(Q381_ALBUM)
                && ctx.count(ADENA_ITEM_ID) >= Q381_ALBUM_PRICE =>
        {
            let ready = ctx.has(Q381_KAILS_COIN);
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(ADENA_ITEM_ID, Q381_ALBUM_PRICE)],
                vec![(Q381_ALBUM, 1)],
                QuestStatus::Started,
                with_cond(ctx, if ready { 2 } else { 1 }),
            ))
            .sound(if ready { SOUND_MIDDLE } else { SOUND_ITEMGET });
            out.with_html(page(
                "Jeweler Sandra",
                "Here is your Coin Collecting Album.",
                "",
            ))
        }
        "finish" if ctx.is_started() && ctx.has(Q381_KAILS_COIN) && ctx.has(Q381_ALBUM) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q381_KAILS_COIN, 1), (Q381_ALBUM, 1)],
                vec![(Q381_ROYAL_MEMBERSHIP, 1)],
                QuestStatus::Completed,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Warehouse Keeper Sorint",
                "Congratulations! You are now a Royal Member of the Coin Collectors Club.",
                "",
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            "Warehouse Keeper Sorint",
            "Return when you are ready to attempt the Royal Membership test again.",
            Q381_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q381_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || !Q381_KILL_NPCS.contains(&npc_id) || ctx.has(Q381_KAILS_COIN) {
        return MidQuestOutcome::none();
    }
    if rng_int(100, rng()) >= 5 {
        return MidQuestOutcome::none();
    }
    let ready = ctx.has(Q381_ALBUM);
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q381_KAILS_COIN, 1)],
        QuestStatus::Started,
        with_cond(ctx, if ready { 2 } else { 1 }),
    ))
    .sound(if ready { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

// =========================================================================
// Q382: Kail's Magic Coin (requires Royal Membership 5898, repeatable)
// https://l2hub.info/c4/quests/382
// =========================================================================

const Q382_VERGARA: i32 = 7687;
const Q382_ROYAL_MEMBERSHIP: i32 = 5898;
const Q382_SILVER_BASILISK: i32 = 5961;
const Q382_GOLD_GOLEM: i32 = 5962;
const Q382_BLOOD_DRAGON: i32 = 5963;
const Q382_BLOOD_BASILISK: i32 = 3474;
const Q382_GOLD_GIANT: i32 = 3484;
const Q382_SILVER_DRYAD: i32 = 3492;
const Q382_NPCS: &[i32] = &[Q382_VERGARA];
const Q382_KILL_NPCS: &[i32] = &[1017, 1019, 1020, 1022];
// Coins and membership are kept on abort.
const Q382_QUEST_ITEMS: &[i32] = &[];

/// `(recipe_id, label, extra_coin_id, extra_coin_qty)`
const Q382_RECIPES: &[(i32, &str, i32, i64)] = &[
    (5434, "Recipe: Dragon Slayer(60%)", Q382_BLOOD_BASILISK, 3),
    (5438, "Recipe: Meteor Shower(60%)", Q382_SILVER_DRYAD, 2),
    (5440, "Recipe: Elysian(60%)", Q382_BLOOD_BASILISK, 3),
    (5442, "Recipe: Soul Bow(60%)", Q382_BLOOD_BASILISK, 3),
    (5444, "Recipe: Carnage Bow(60%)", Q382_SILVER_DRYAD, 2),
    (5446, "Recipe: Bloody Orchid(60%)", Q382_SILVER_DRYAD, 2),
    (5448, "Recipe: Soul Separator(60%)", Q382_BLOOD_BASILISK, 3),
    (5450, "Recipe: Dragon Grinder(60%)", Q382_BLOOD_BASILISK, 3),
    (5452, "Recipe: Blood Tornado(60%)", Q382_SILVER_DRYAD, 2),
    (5456, "Recipe: Tallum Glaive(60%)", Q382_SILVER_DRYAD, 2),
    (5458, "Recipe: Halberd(60%)", Q382_SILVER_DRYAD, 2),
    (5460, "Recipe: Dasparion's Staff(60%)", Q382_SILVER_DRYAD, 2),
    (5462, "Recipe: Branch of The Mother Tree(60%)", Q382_GOLD_GIANT, 3),
    (5464, "Recipe: Dark Legion's Edge(60%)", Q382_BLOOD_BASILISK, 3),
    (5466, "Recipe: Sword of Miracles(60%)", Q382_GOLD_GIANT, 3),
    (5468, "Recipe: Elemental Sword(60%)", Q382_SILVER_DRYAD, 2),
    (5470, "Recipe: Tallum Blade(60%)", Q382_SILVER_DRYAD, 2),
];

fn q382_coin_name(id: i32) -> &'static str {
    match id {
        Q382_BLOOD_BASILISK => "Blood Basilisk",
        Q382_GOLD_GIANT => "Gold Giant",
        Q382_SILVER_DRYAD => "Silver Dryad",
        _ => "Coin",
    }
}

fn q382_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q382_VERGARA {
        return MidQuestOutcome::none();
    }
    let who = "Head Blacksmith Vergara";
    if !ctx.has(Q382_ROYAL_MEMBERSHIP) {
        return MidQuestOutcome::html_only(page(
            who,
            "Only holders of a Royal Membership may trade for Kail's magic coins.",
            "",
        ));
    }
    if !ctx.is_started() {
        return MidQuestOutcome::html_only(page(
            who,
            "Hunt Fallen Orcs, Archers, Shamans, and Captains in the Forsaken Plains to collect Kail's Silver Basilisk, Gold Golem, and Blood Dragon coins.",
            &link(382, "start", "Accept the quest."),
        ));
    }
    let mut links: Vec<String> = Q382_RECIPES
        .iter()
        .map(|&(rid, name, cid, qty)| {
            link(
                382,
                &format!("rec_{rid}"),
                &format!("{name} (10 each Kail + {qty} {})", q382_coin_name(cid)),
            )
        })
        .collect();
    links.push(link(382, "quit", "Quit quest."));
    MidQuestOutcome::html_only(page(
        who,
        &format!(
            "Coins held: Silver Basilisk {}, Gold Golem {}, Blood Dragon {}.",
            ctx.count(Q382_SILVER_BASILISK),
            ctx.count(Q382_GOLD_GOLEM),
            ctx.count(Q382_BLOOD_DRAGON),
        ),
        &links.join("<br>"),
    ))
}

fn q382_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let who = "Head Blacksmith Vergara";
    if event == "start" && !ctx.is_started() && ctx.has(Q382_ROYAL_MEMBERSHIP) {
        return start_outcome(
            who,
            "Gather Kail's Silver Basilisk, Gold Golem, and Blood Dragon coins from the Fallen Orcs of the Forsaken Plains.",
            Vec::new(),
        );
    }
    if event == "quit" && ctx.is_started() {
        return quit_outcome(
            who,
            "Your coins are yours to keep. Return whenever you want to trade.",
            Q382_QUEST_ITEMS,
        );
    }
    let Some(rid_str) = event.strip_prefix("rec_") else {
        return MidQuestOutcome::none();
    };
    let Ok(rid) = rid_str.parse::<i32>() else {
        return MidQuestOutcome::none();
    };
    if !ctx.is_started() || !ctx.has(Q382_ROYAL_MEMBERSHIP) {
        return MidQuestOutcome::none();
    }
    let Some(&(recipe_id, name, extra_coin, extra_qty)) =
        Q382_RECIPES.iter().find(|&&(id, _, _, _)| id == rid)
    else {
        return MidQuestOutcome::none();
    };
    if ctx.count(Q382_SILVER_BASILISK) < 10
        || ctx.count(Q382_GOLD_GOLEM) < 10
        || ctx.count(Q382_BLOOD_DRAGON) < 10
        || ctx.count(extra_coin) < extra_qty
    {
        return MidQuestOutcome::html_only(page(
            who,
            &format!(
                "You need 10 of each Kail coin plus {extra_qty} {} to trade for {name}.",
                q382_coin_name(extra_coin)
            ),
            "",
        ));
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        vec![
            (Q382_SILVER_BASILISK, 10),
            (Q382_GOLD_GOLEM, 10),
            (Q382_BLOOD_DRAGON, 10),
            (extra_coin, extra_qty),
        ],
        vec![(recipe_id, 1)],
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(SOUND_MIDDLE);
    out.with_html(page(who, &format!("Here is your {name}."), ""))
}

fn q382_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || !ctx.has(Q382_ROYAL_MEMBERSHIP) {
        return MidQuestOutcome::none();
    }
    let coin_id = match npc_id {
        1017 if rng_int(1000, rng()) < 250 => Q382_SILVER_BASILISK,
        1019 if rng_int(1000, rng()) < 230 => Q382_GOLD_GOLEM,
        1020 if rng_int(1000, rng()) < 310 => Q382_BLOOD_DRAGON,
        1022 if rng_int(1000, rng()) < 690 => {
            [Q382_SILVER_BASILISK, Q382_GOLD_GOLEM, Q382_BLOOD_DRAGON][rng_index(3, rng())]
        }
        _ => return MidQuestOutcome::none(),
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(coin_id, 1)],
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q383: Searching for Treasure (Lv42+, repeatable, requires map 5915)
// https://l2hub.info/c4/quests/383
// Map (5915) and Thief Key (1661) are preserved on abort.
// =========================================================================

const Q383_ESPEN: i32 = 7890;
const Q383_CHEST: i32 = 8148;
const Q383_MIN_LEVEL: i32 = 42;
const Q383_MAP: i32 = 5915;
const Q383_THIEF_KEY: i32 = 1661;
const Q383_NPCS: &[i32] = &[Q383_ESPEN, Q383_CHEST];
const Q383_START_NPCS: &[i32] = &[Q383_ESPEN];
const Q383_QUEST_ITEMS: &[i32] = &[];

/// All 27 non-Adena chest rewards matching public C4 catalogs.
const Q383_CHEST_REWARDS: &[i32] = &[
    2450, 2451, 952, 956, 1337, 1338, 1339, 3447, 3450, 3453, 3456, 4408, 4409, 4418, 4419, 4481,
    4482, 4483, 4484, 4485, 4486, 4487, 4488, 4489, 4490, 4491, 4492,
];

fn q383_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q383_ESPEN => {
            let who = "Trader Espen";
            if !ctx.is_started() {
                if ctx.level < Q383_MIN_LEVEL || !ctx.has(Q383_MAP) {
                    return MidQuestOutcome::html_only(page(
                        who,
                        "Bring me a Pirate's Treasure Map once you reach level 42.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    who,
                    "That looks like a genuine Pirate's Treasure Map! Shall I examine it?",
                    &link(383, "start", "Show the treasure map."),
                ));
            }
            if ctx.cond() == 1 && ctx.has(Q383_MAP) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "I can buy that Pirate's Treasure Map for 1,000 Adena, or decipher it so you can hunt for the sunken chest yourself (bring a Thief Key).",
                    &format!(
                        "{}<br>{}<br>{}",
                        link(383, "decipher", "Decipher the map."),
                        link(383, "sell_map", "Sell the map (1,000 Adena)."),
                        link(383, "quit", "Quit quest.")
                    ),
                ));
            }
            MidQuestOutcome::html_only(page(
                who,
                "Search the underwater reef near Alligator Island for the Pirate's Chest. Remember a Thief Key!",
                &link(383, "quit", "Quit quest."),
            ))
        }
        Q383_CHEST => {
            let who = "Pirates T Chest";
            if ctx.is_started() && ctx.cond() == 2 && ctx.has(Q383_MAP) && ctx.has(Q383_THIEF_KEY) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "A barnacle-crusted treasure chest locked tight. Open it with a Thief Key?",
                    &link(383, "open_chest", "Unlock the chest (1 Thief Key + Map)."),
                ));
            }
            MidQuestOutcome::html_only(page(
                who,
                "The chest is sealed. You need a deciphered Pirate's Treasure Map and a Thief Key.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q383_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q383_MIN_LEVEL && ctx.has(Q383_MAP) => {
            start_outcome(
                "Trader Espen",
                "Would you like to sell me the Pirate's Treasure Map for 1,000 Adena, or have me decipher it?",
                Vec::new(),
            )
        }
        "sell_map" if ctx.is_started() && ctx.cond() == 1 && ctx.has(Q383_MAP) => {
            let adena = ctx.scaled_adena(1_000);
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q383_MAP, 1)],
                vec![(ADENA_ITEM_ID, adena)],
                QuestStatus::Created,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Trader Espen",
                &format!("A pleasure doing business. Here is {adena} Adena."),
                "",
            ))
        }
        "decipher" if ctx.is_started() && ctx.cond() == 1 && ctx.has(Q383_MAP) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Trader Espen",
                "The treasure lies underwater near Alligator Island. Take a Thief Key to open the chest!",
                "",
            ))
        }
        "open_chest"
            if ctx.is_started()
                && ctx.cond() == 2
                && ctx.has(Q383_MAP)
                && ctx.has(Q383_THIEF_KEY) =>
        {
            let adena = ctx.scaled_adena(500 + i64::from(rng_int(1301, rng())));
            let reward_id = Q383_CHEST_REWARDS[rng_index(Q383_CHEST_REWARDS.len(), rng())];
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q383_MAP, 1), (Q383_THIEF_KEY, 1)],
                vec![(ADENA_ITEM_ID, adena), (reward_id, 1)],
                QuestStatus::Created,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Pirates T Chest",
                &format!("The lock springs open! Inside you find {adena} Adena and a hidden treasure."),
                "",
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            "Trader Espen",
            "Keep your map safe until you decide to search again.",
            Q383_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q384: Warehouse Keeper's Pastime (Lv40+, repeatable bingo)
// https://l2hub.info/c4/quests/384
// Note: only spawned mob templates are registered (unspawned duplicates
// 281, 282, 286 are omitted).
// =========================================================================

const Q384_CLIFF: i32 = 7182;
const Q384_BAXT: i32 = 7685;
const Q384_MIN_LEVEL: i32 = 40;
const Q384_MEDAL: i32 = 5964;
const Q384_NPCS: &[i32] = &[Q384_CLIFF, Q384_BAXT];
const Q384_START_NPCS: &[i32] = &[Q384_CLIFF];
const Q384_KILL_NPCS: &[i32] = &[
    241, 242, 243, 281, 282, 286, 556, 559, 605, 635, 668, 677, 758, 759, 760, 773, 774, 942, 943,
    944, 945, 946, 947, 948, 949, 950,
];
// Warehouse Keeper's Medal (5964) is tradeable and kept on abort, matching Q386 ore (6363).
const Q384_QUEST_ITEMS: &[i32] = &[];

const Q384_REWARD_10_3LINES: &[i32] = &[1888, 1887, 1894, 952, 1890, 1893, 951];
const Q384_REWARD_10_0LINES: &[i32] = &[4041, 952, 1892, 917];
const Q384_REWARD_100_3LINES: &[i32] = &[883, 951, 852, 401];
const Q384_REWARD_100_0LINES: &[&[(i32, i64)]] = &[
    &[(951, 1)],
    &[(500, 1)],
    &[(2437, 1), (2463, 1)],
    &[(135, 1)],
];

fn q384_drop_chance(npc_id: i32) -> Option<i32> {
    Some(match npc_id {
        556 => 150,
        559 | 605 | 635 => 180,
        942 => 200,
        943 => 220,
        944 => 260,
        759 | 760 => 220,
        758 => 280,
        241 | 281 => 250,
        242 | 243 | 282 | 286 => 300,
        668 => 280,
        945 | 946 => 250,
        947 => 320,
        948 | 949 => 340,
        950 => 400,
        677 => 360,
        774 => 380,
        773 => 450,
        _ => return None,
    })
}

fn q384_bingo_status_html(ctx: &MidQuestContext, who: &str) -> String {
    let board = parse_bingo_board(ctx.get("bingo_board"));
    let picked = parse_csv_digits(ctx.get("bingo_picked"));
    let stake = ctx.get_int("bingo_stake");
    if let Some(b) = board {
        return page(
            who,
            &format!(
                "Bingo in progress (stake: {stake} medals, {}/6 chosen).<br>{}",
                picked.len(),
                render_bingo_grid(&b, &picked, false)
            ),
            &bingo_pick_links(384, &picked),
        );
    }
    page(who, "Choose a number.", &bingo_pick_links(384, &picked))
}

fn q384_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    let who = match npc_id {
        Q384_CLIFF => "Warehouse Freightman Cliff",
        Q384_BAXT => "Warehouse Chief Baxt",
        _ => return MidQuestOutcome::none(),
    };
    if !ctx.is_started() {
        if npc_id == Q384_BAXT {
            return MidQuestOutcome::html_only(page(
                who,
                "Speak with Warehouse Freightman Cliff in Oren to join the medal hunt.",
                "",
            ));
        }
        if ctx.level < Q384_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "Come back once you reach level 40.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Recover stolen Warehouse Keeper's Medals and wager 10 or 100 in our bingo game!",
            &link(384, "start", "Accept the quest."),
        ));
    }
    if ctx.get("bingo_active") == Some("1") {
        return MidQuestOutcome::html_only(q384_bingo_status_html(ctx, who));
    }
    let medals = ctx.count(Q384_MEDAL);
    let mut actions = Vec::new();
    if medals >= 10 {
        actions.push(link(384, "play_10", "Play bingo (10 medals)."));
    }
    if medals >= 100 {
        actions.push(link(384, "play_100", "Play bingo (100 medals)."));
    }
    if npc_id == Q384_CLIFF {
        actions.push(link(384, "quit", "Quit quest."));
    }
    MidQuestOutcome::html_only(page(
        who,
        &format!("You hold {medals} Warehouse Keeper's Medal(s)."),
        &actions.join("<br>"),
    ))
}

fn clear_bingo(ctx: &MidQuestContext) -> BTreeMap<String, String> {
    let mut vars = with_cond(ctx, 1);
    vars.remove("bingo_active");
    vars.remove("bingo_stake");
    vars.remove("bingo_board");
    vars.remove("bingo_picked");
    vars
}

fn q384_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let who = "Warehouse Keeper";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q384_MIN_LEVEL => start_outcome(
            "Warehouse Freightman Cliff",
            "Collect Warehouse Keeper's Medals and return to me or Baxt in Hunters Village to play bingo.",
            Vec::new(),
        ),
        "quit" if ctx.is_started() => quit_outcome(
            "Warehouse Freightman Cliff",
            "The medals stay with you. Come back anytime to play.",
            Q384_QUEST_ITEMS,
        ),
        "play_10" | "play_100" if ctx.is_started() => {
            if ctx.get("bingo_active") == Some("1") {
                return MidQuestOutcome::html_only(q384_bingo_status_html(ctx, who));
            }
            let stake: i64 = if event == "play_100" { 100 } else { 10 };
            if ctx.count(Q384_MEDAL) < stake {
                return MidQuestOutcome::none();
            }
            let board = shuffle_bingo_board(rng);
            let mut vars = with_cond(ctx, 1);
            vars.insert("bingo_active".to_owned(), "1".to_owned());
            vars.insert("bingo_stake".to_owned(), stake.to_string());
            vars.insert("bingo_board".to_owned(), format_csv_digits(&board));
            vars.insert("bingo_picked".to_owned(), String::new());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q384_MEDAL, stake)],
                Vec::new(),
                QuestStatus::Started,
                vars,
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                who,
                &format!(
                    "Pick 6 numbers from 1 to 9! (stake: {stake} medals)<br>{}",
                    render_bingo_grid(&board, &[], false)
                ),
                &bingo_pick_links(384, &[]),
            ))
        }
        _ => {
            let Some(digit) = parse_pick_digit(event) else {
                return MidQuestOutcome::none();
            };
            if !ctx.is_started() || ctx.get("bingo_active") != Some("1") {
                return MidQuestOutcome::none();
            }
            let Some(board) = parse_bingo_board(ctx.get("bingo_board")) else {
                return MidQuestOutcome::none();
            };
            let mut picked = parse_csv_digits(ctx.get("bingo_picked"));
            if picked.len() >= 6 || picked.contains(&digit) {
                return MidQuestOutcome::none();
            }
            picked.push(digit);
            if picked.len() < 6 {
                let mut vars = with_cond(ctx, 1);
                vars.insert("bingo_picked".to_owned(), format_csv_digits(&picked));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    Vec::new(),
                    Vec::new(),
                    QuestStatus::Started,
                    vars,
                ));
                return out.with_html(page(
                    who,
                    &format!(
                        "Picked {}/6 numbers.<br>{}",
                        picked.len(),
                        render_bingo_grid(&board, &picked, false)
                    ),
                    &bingo_pick_links(384, &picked),
                ));
            }
            let lines = count_bingo_lines(&board, &picked);
            let stake = ctx.get_int("bingo_stake");
            let gives: Vec<(i32, i64)> = match (stake, lines) {
                (10, 3) => vec![(
                    Q384_REWARD_10_3LINES[rng_index(Q384_REWARD_10_3LINES.len(), rng())],
                    1,
                )],
                (10, 0) => vec![(
                    Q384_REWARD_10_0LINES[rng_index(Q384_REWARD_10_0LINES.len(), rng())],
                    1,
                )],
                (100, 3) => vec![(
                    Q384_REWARD_100_3LINES[rng_index(Q384_REWARD_100_3LINES.len(), rng())],
                    1,
                )],
                (100, 0) => {
                    Q384_REWARD_100_0LINES[rng_index(Q384_REWARD_100_0LINES.len(), rng())].to_vec()
                }
                _ => Vec::new(),
            };
            let msg = if !gives.is_empty() {
                format!(
                    "Result: {lines} completed line(s)! You win a prize!<br>{}",
                    render_bingo_grid(&board, &picked, true)
                )
            } else {
                format!(
                    "Result: {lines} completed line(s). Only 3 lines or 0 lines win a prize.<br>{}",
                    render_bingo_grid(&board, &picked, true)
                )
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                gives.clone(),
                QuestStatus::Started,
                clear_bingo(ctx),
            ))
            .sound(if gives.is_empty() {
                SOUND_MIDDLE
            } else {
                SOUND_FINISH
            });
            out.with_html(page(who, &msg, ""))
        }
    }
}

fn q384_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let Some(chance) = q384_drop_chance(npc_id) else {
        return MidQuestOutcome::none();
    };
    if rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q384_MEDAL, 1)],
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q386: Stolen Dignity (Lv58+, repeatable bingo)
// https://l2hub.info/c4/quests/386
// Stolen Infernium Ore (6363) is tradeable and kept on abort.
// =========================================================================

const Q386_ROMP: i32 = 7843;
const Q386_MIN_LEVEL: i32 = 58;
const Q386_ORE: i32 = 6363;
const Q386_STAKE: i64 = 100;
const Q386_NPCS: &[i32] = &[Q386_ROMP];
const Q386_KILL_NPCS: &[i32] = &[
    670, 671, 954, 956, 958, 959, 960, 963, 964, 967, 969, 970, 971, 972, 973, 974, 975, 1001,
    1003, 1005, 1020, 1021, 1108, 1110, 1113, 1114, 1116, 1258, 1259,
];
const Q386_QUEST_ITEMS: &[i32] = &[];
const Q386_REWARDS: &[i32] = &[
    5529, 5532, 5533, 5534, 5535, 5536, 5537, 5538, 5539, 5541, 5542, 5543, 5544, 5545, 5546, 5547,
    5548,
];

fn q386_drop_chance(npc_id: i32) -> Option<i32> {
    Some(match npc_id {
        1001 => 150,
        1003 | 1020 => 180,
        1005 | 1021 => 200,
        670 | 671 => 220,
        954 | 960 | 975 => 200,
        956 | 958 | 974 => 240,
        959 | 963 => 280,
        1108 | 1110 => 260,
        1113 | 1114 => 310,
        1116 => 350,
        1258 => 220,
        1259 => 260,
        964 | 970 => 260,
        967 | 971 | 972 => 300,
        973 | 969 => 360,
        _ => return None,
    })
}

fn q386_bingo_status_html(ctx: &MidQuestContext) -> String {
    let who = "Warehouse Freightman Romp";
    let picked = parse_csv_digits(ctx.get("bingo_picked"));
    if let Some(board) = parse_bingo_board(ctx.get("bingo_board")) {
        return page(
            who,
            &format!(
                "Bingo in progress ({}/6 chosen).<br>{}",
                picked.len(),
                render_bingo_grid(&board, &picked, false)
            ),
            &bingo_pick_links(386, &picked),
        );
    }
    page(who, "Choose a number.", &bingo_pick_links(386, &picked))
}

fn q386_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q386_ROMP {
        return MidQuestOutcome::none();
    }
    let who = "Warehouse Freightman Romp";
    if !ctx.is_started() {
        if ctx.level < Q386_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "Come back once you have reached level 58.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Recover Stolen Infernium Ore for the Iron Gate Guild. For every 100 ore you can play a round of bingo for A-grade weapon parts!",
            &link(386, "start", "Accept the quest."),
        ));
    }
    if ctx.get("bingo_active") == Some("1") {
        return MidQuestOutcome::html_only(q386_bingo_status_html(ctx));
    }
    let ore = ctx.count(Q386_ORE);
    let mut actions = Vec::new();
    if ore >= Q386_STAKE {
        actions.push(link(386, "play_100", "Play bingo (100 Stolen Infernium Ore)."));
    }
    actions.push(link(386, "quit", "Quit quest."));
    MidQuestOutcome::html_only(page(
        who,
        &format!("You hold {ore} Stolen Infernium Ore."),
        &actions.join("<br>"),
    ))
}

fn q386_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let who = "Warehouse Freightman Romp";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q386_MIN_LEVEL => start_outcome(
            who,
            "Bring back 100 Stolen Infernium Ore per round to play bingo for A-grade weapon materials.",
            Vec::new(),
        ),
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "The ore stays with you. Come back anytime to play.",
            Q386_QUEST_ITEMS,
        ),
        "play_100" if ctx.is_started() => {
            if ctx.get("bingo_active") == Some("1") {
                return MidQuestOutcome::html_only(q386_bingo_status_html(ctx));
            }
            if ctx.count(Q386_ORE) < Q386_STAKE {
                return MidQuestOutcome::none();
            }
            let board = shuffle_bingo_board(rng);
            let mut vars = with_cond(ctx, 1);
            vars.insert("bingo_active".to_owned(), "1".to_owned());
            vars.insert("bingo_board".to_owned(), format_csv_digits(&board));
            vars.insert("bingo_picked".to_owned(), String::new());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q386_ORE, Q386_STAKE)],
                Vec::new(),
                QuestStatus::Started,
                vars,
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                who,
                &format!(
                    "Pick 6 numbers from 1 to 9!<br>{}",
                    render_bingo_grid(&board, &[], false)
                ),
                &bingo_pick_links(386, &[]),
            ))
        }
        _ => {
            let Some(digit) = parse_pick_digit(event) else {
                return MidQuestOutcome::none();
            };
            if !ctx.is_started() || ctx.get("bingo_active") != Some("1") {
                return MidQuestOutcome::none();
            }
            let Some(board) = parse_bingo_board(ctx.get("bingo_board")) else {
                return MidQuestOutcome::none();
            };
            let mut picked = parse_csv_digits(ctx.get("bingo_picked"));
            if picked.len() >= 6 || picked.contains(&digit) {
                return MidQuestOutcome::none();
            }
            picked.push(digit);
            if picked.len() < 6 {
                let mut vars = with_cond(ctx, 1);
                vars.insert("bingo_picked".to_owned(), format_csv_digits(&picked));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    Vec::new(),
                    Vec::new(),
                    QuestStatus::Started,
                    vars,
                ));
                return out.with_html(page(
                    who,
                    &format!(
                        "Picked {}/6 numbers.<br>{}",
                        picked.len(),
                        render_bingo_grid(&board, &picked, false)
                    ),
                    &bingo_pick_links(386, &picked),
                ));
            }
            let lines = count_bingo_lines(&board, &picked);
            let qty = match lines {
                3 => 4,
                0 => 10,
                _ => 0,
            };
            let gives = if qty > 0 {
                let reward_id = Q386_REWARDS[rng_index(Q386_REWARDS.len(), rng())];
                vec![(reward_id, qty)]
            } else {
                Vec::new()
            };
            let msg = if qty > 0 {
                format!(
                    "Result: {lines} completed line(s)! You win {qty} weapon part(s)!<br>{}",
                    render_bingo_grid(&board, &picked, true)
                )
            } else {
                format!(
                    "Result: {lines} completed line(s). Only 3 lines (4 parts) or 0 lines (10 parts) win.<br>{}",
                    render_bingo_grid(&board, &picked, true)
                )
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                gives,
                QuestStatus::Started,
                clear_bingo(ctx),
            ))
            .sound(if qty > 0 { SOUND_FINISH } else { SOUND_MIDDLE });
            out.with_html(page(who, &msg, ""))
        }
    }
}

fn q386_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let Some(chance) = q386_drop_chance(npc_id) else {
        return MidQuestOutcome::none();
    };
    if rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q386_ORE, 1)],
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Dispatch & Metadata
// =========================================================================

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    let (name, npcs, start_npcs, kill_npcs, quest_items, has_on_kill, needs_adena_rate, needs_active_npc_talk) =
        match id {
            359 => ("For Sleepless Deadmen", Q359_NPCS, Q359_NPCS, Q359_KILL_NPCS, Q359_QUEST_ITEMS, true, false, false),
            360 => ("Plunder Their Supplies", Q360_NPCS, Q360_NPCS, Q360_KILL_NPCS, Q360_QUEST_ITEMS, true, true, false),
            365 => ("Devil's Legacy", Q365_NPCS, Q365_START_NPCS, Q365_KILL_NPCS, Q365_QUEST_ITEMS, true, true, true),
            366 => ("Silver Haired Shaman", Q366_NPCS, Q366_NPCS, Q366_KILL_NPCS, Q366_QUEST_ITEMS, true, true, false),
            367 => ("Electrifying Recharge!", Q367_NPCS, Q367_NPCS, &[][..], Q367_QUEST_ITEMS, false, false, false),
            368 => ("Trespassing into the Sacred Area", Q368_NPCS, Q368_NPCS, Q368_KILL_NPCS, Q368_QUEST_ITEMS, true, true, false),
            371 => ("Shriek of Ghosts", Q371_NPCS, Q371_START_NPCS, Q371_KILL_NPCS, Q371_QUEST_ITEMS, true, true, true),
            374 => ("Whisper of Dreams, Part 1", Q374_NPCS, Q374_START_NPCS, Q374_KILL_NPCS, Q374_QUEST_ITEMS, true, true, true),
            381 => ("Let's Become a Royal Member!", Q381_NPCS, Q381_START_NPCS, Q381_KILL_NPCS, Q381_QUEST_ITEMS, true, false, true),
            382 => ("Kail's Magic Coin", Q382_NPCS, Q382_NPCS, Q382_KILL_NPCS, Q382_QUEST_ITEMS, true, false, false),
            383 => ("Searching for Treasure", Q383_NPCS, Q383_START_NPCS, &[][..], Q383_QUEST_ITEMS, false, true, true),
            384 => ("Warehouse Keeper's Pastime", Q384_NPCS, Q384_START_NPCS, Q384_KILL_NPCS, Q384_QUEST_ITEMS, true, false, true),
            386 => ("Stolen Dignity", Q386_NPCS, Q386_NPCS, Q386_KILL_NPCS, Q386_QUEST_ITEMS, true, false, false),
            _ => return None,
        };
    Some(MidQuestMeta {
        id,
        name,
        npcs,
        start_npcs,
        kill_npcs,
        quest_items,
        quest_spawns: &[],
        has_on_kill,
        has_on_abort: true,
        needs_adena_rate,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk,
        needs_owned_spawns: false,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    })
}

/// Catherok (`1035`) electrical splash skill (`s_npc_thunder_storm4`) that charges Q367 lamps.
pub const Q367_SHOCK_SKILL_ID: i32 = 4072;

pub fn attack_npcs(_id: i32) -> &'static [i32] {
    &[]
}

pub fn incoming_skill_npcs(id: i32) -> &'static [i32] {
    match id {
        367 => &[Q367_CATHEROK],
        _ => &[],
    }
}

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        365 => {
            let mut items = Vec::with_capacity(1 + Q365_COLLOB_TABLE.len());
            items.push(ADENA_ITEM_ID);
            items.extend(Q365_COLLOB_TABLE.iter().map(|&(_, item_id, _)| item_id));
            items
        }
        371 => vec![
            ADENA_ITEM_ID,
            Q371_PORCELAIN_EXCELLENT,
            Q371_PORCELAIN_HIGH,
            Q371_PORCELAIN_LOW,
            Q371_PORCELAIN_LOWEST,
        ],
        374 => {
            let mut items = Vec::with_capacity(1 + Q374_REWARDS.len());
            items.push(ADENA_ITEM_ID);
            items.extend(Q374_REWARDS.iter().map(|&(_, _, item_id, _, _)| item_id));
            items
        }
        381 => vec![Q381_ALBUM],
        383 => {
            let mut items = Vec::with_capacity(1 + Q383_CHEST_REWARDS.len());
            items.push(ADENA_ITEM_ID);
            items.extend_from_slice(Q383_CHEST_REWARDS);
            items
        }
        _ => Vec::new(),
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match (id, event) {
        (359, "start" | "purify" | "reward" | "quit") => MidEventNpcs::One(Q359_ORVEN),
        (360, "start" | "turnin" | "quit") => MidEventNpcs::One(Q360_COLEMAN),
        (365, "start" | "randolf_turnin" | "quit") => MidEventNpcs::One(Q365_RANDOLF),
        (365, "open_chest") => MidEventNpcs::One(Q365_COLLOB),
        (366, "start" | "turnin" | "quit") => MidEventNpcs::One(Q366_DIETER),
        (367, "start" | "reward" | "replace_broken" | "reissue" | "quit") => {
            MidEventNpcs::One(Q367_LORAIN)
        }
        (368, "start" | "turnin" | "quit") => MidEventNpcs::One(Q368_RESTINA),
        (371, "start" | "turnin_urns" | "quit") => MidEventNpcs::One(Q371_REVA),
        (371, "appraise") => MidEventNpcs::One(Q371_PATRIN),
        (374, "start" | "quit") => MidEventNpcs::One(Q374_MANAKIA),
        (374, "unseal_stone") => MidEventNpcs::One(Q374_TORAI),
        (374, ev) if Q374_REWARDS.iter().any(|&(k, _, _, _, _)| k == ev) => {
            MidEventNpcs::One(Q374_MANAKIA)
        }
        (381, "start" | "finish" | "quit") => MidEventNpcs::One(Q381_SORINT),
        (381, "buy_album") => MidEventNpcs::One(Q381_SANDRA),
        (382, "start" | "quit") => MidEventNpcs::One(Q382_VERGARA),
        (382, ev) if ev.starts_with("rec_") => MidEventNpcs::One(Q382_VERGARA),
        (383, "start" | "decipher" | "sell_map" | "quit") => MidEventNpcs::One(Q383_ESPEN),
        (383, "open_chest") => MidEventNpcs::One(Q383_CHEST),
        (384, "start" | "quit") => MidEventNpcs::One(Q384_CLIFF),
        (384, "play_10" | "play_100") => MidEventNpcs::Many(Q384_NPCS),
        (384, ev) if parse_pick_digit(ev).is_some() => MidEventNpcs::Many(Q384_NPCS),
        (386, "start" | "quit" | "play_100") => MidEventNpcs::One(Q386_ROMP),
        (386, ev) if parse_pick_digit(ev).is_some() => MidEventNpcs::One(Q386_ROMP),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        359 => ctx.is_started() || ctx.level >= Q359_MIN_LEVEL,
        360 => ctx.is_started() || ctx.level >= Q360_MIN_LEVEL,
        365 => ctx.is_started() || ctx.level >= Q365_MIN_LEVEL,
        366 => ctx.is_started() || ctx.level >= Q366_MIN_LEVEL,
        367 => ctx.is_started() || ctx.level >= Q367_MIN_LEVEL,
        368 => ctx.is_started() || ctx.level >= Q368_MIN_LEVEL,
        371 => ctx.is_started() || ctx.level >= Q371_MIN_LEVEL || ctx.has(Q371_PORCELAIN),
        374 => ctx.is_started() || ctx.level >= Q374_MIN_LEVEL,
        381 => ctx.is_started() || q381_can_start(ctx),
        382 => ctx.is_started() || ctx.has(Q382_ROYAL_MEMBERSHIP),
        383 => ctx.is_started() || (ctx.level >= Q383_MIN_LEVEL && ctx.has(Q383_MAP)),
        384 => ctx.is_started() || ctx.level >= Q384_MIN_LEVEL,
        386 => ctx.is_started() || ctx.level >= Q386_MIN_LEVEL,
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match id {
        359 => q359_on_talk(ctx, npc_id),
        360 => q360_on_talk(ctx, npc_id),
        365 => q365_on_talk(ctx, npc_id),
        366 => q366_on_talk(ctx, npc_id),
        367 => q367_on_talk(ctx, npc_id),
        368 => q368_on_talk(ctx, npc_id),
        371 => q371_on_talk(ctx, npc_id),
        374 => q374_on_talk(ctx, npc_id),
        381 => q381_on_talk(ctx, npc_id),
        382 => q382_on_talk(ctx, npc_id),
        383 => q383_on_talk(ctx, npc_id),
        384 => q384_on_talk(ctx, npc_id),
        386 => q386_on_talk(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        359 => q359_on_event(ctx, event, rng),
        360 => q360_on_event(ctx, event),
        365 => q365_on_event(ctx, event, rng),
        366 => q366_on_event(ctx, event),
        367 => q367_on_event(ctx, event, rng),
        368 => q368_on_event(ctx, event),
        371 => q371_on_event(ctx, event, rng),
        374 => q374_on_event(ctx, event),
        381 => q381_on_event(ctx, event),
        382 => q382_on_event(ctx, event),
        383 => q383_on_event(ctx, event, rng),
        384 => q384_on_event(ctx, event, rng),
        386 => q386_on_event(ctx, event, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_attack(
    _id: i32,
    _ctx: &MidQuestContext,
    _npc_id: i32,
    _damage: i32,
    _rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    // Outgoing player hits never charge Q367 Titan Lamps; Catherok's incoming shock skill does.
    MidQuestOutcome::none()
}

pub fn on_incoming_npc_skill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    skill_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if id == 367 && npc_id == Q367_CATHEROK && skill_id == Q367_SHOCK_SKILL_ID {
        q367_charge_step(ctx, npc_id, rng)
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
    match id {
        359 => q359_on_kill(ctx, npc_id, rng),
        360 => q360_on_kill(ctx, npc_id, rng),
        365 => q365_on_kill(ctx, npc_id, rng),
        366 => q366_on_kill(ctx, npc_id, rng),
        368 => q368_on_kill(ctx, npc_id, rng),
        371 => q371_on_kill(ctx, npc_id, rng),
        374 => q374_on_kill(ctx, npc_id, rng),
        381 => q381_on_kill(ctx, npc_id, rng),
        382 => q382_on_kill(ctx, npc_id, rng),
        384 => q384_on_kill(ctx, npc_id, rng),
        386 => q386_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let items: &[i32] = match id {
        359 => Q359_QUEST_ITEMS,
        360 => Q360_QUEST_ITEMS,
        365 => Q365_QUEST_ITEMS,
        366 => Q366_QUEST_ITEMS,
        367 => Q367_QUEST_ITEMS,
        368 => Q368_QUEST_ITEMS,
        371 => Q371_QUEST_ITEMS,
        374 => Q374_QUEST_ITEMS,
        381 => Q381_QUEST_ITEMS,
        382 => Q382_QUEST_ITEMS,
        383 => Q383_QUEST_ITEMS,
        384 => Q384_QUEST_ITEMS,
        386 => Q386_QUEST_ITEMS,
        _ => return MidQuestOutcome::none(),
    };
    let mut out = MidQuestOutcome::none();
    out.abandon(items);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mid_quest::MidQuestAction;

    fn fixed_rng(val: f64) -> impl FnMut() -> f64 {
        move || val
    }

    fn started(cond: i32) -> MidQuestContext {
        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 65,
            quest_adena_rate: 1.0,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), cond.to_string());
        ctx
    }

    fn step_of(out: &MidQuestOutcome) -> MidStepSpec {
        out.actions
            .iter()
            .find_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s.clone()),
                _ => None,
            })
            .expect("expected ApplyStep")
    }

    fn assert_event_owned(qid: i32, event: &str, npc_id: i32) {
        match event_npcs(qid, event) {
            MidEventNpcs::One(n) => assert_eq!(n, npc_id, "Q{qid} {event} wrong owner"),
            MidEventNpcs::Many(ns) => assert!(ns.contains(&npc_id), "Q{qid} {event} missing {npc_id}"),
            MidEventNpcs::None => panic!("Q{qid} event {event} not registered in event_npcs"),
        }
    }

    #[test]
    fn all_13_quests_metadata_links_and_event_npcs_consistent() {
        assert_eq!(IDS.len(), 13);
        for &qid in IDS {
            let m = meta(qid).expect("meta must exist");
            assert_eq!(m.id, qid);
            assert!(!m.start_npcs.is_empty());
            assert_event_owned(qid, "start", m.start_npcs[0]);
            assert_event_owned(qid, "quit", m.start_npcs[0]);
            let abort = on_abort(qid, &started(1));
            assert!(matches!(abort.actions.first(), Some(MidQuestAction::Abandon { .. })));
        }
        // Check secondary NPC links are all accepted by event_npcs.
        assert_event_owned(365, "open_chest", Q365_COLLOB);
        assert_event_owned(371, "appraise", Q371_PATRIN);
        assert_event_owned(374, "unseal_stone", Q374_TORAI);
        assert_event_owned(381, "buy_album", Q381_SANDRA);
        assert_event_owned(383, "open_chest", Q383_CHEST);
        assert_event_owned(384, "play_10", Q384_CLIFF);
        assert_event_owned(384, "play_10", Q384_BAXT);
        assert_event_owned(384, "play_100", Q384_BAXT);
        assert_event_owned(384, "pick_5", Q384_BAXT);
        assert_event_owned(386, "play_100", Q386_ROMP);
        assert_event_owned(386, "pick_9", Q386_ROMP);
        for &(rid, _, _, _) in Q382_RECIPES {
            assert_event_owned(382, &format!("rec_{rid}"), Q382_VERGARA);
        }
        for &(ev, _, _, _, _) in Q374_REWARDS {
            assert_event_owned(374, ev, Q374_MANAKIA);
        }
        // Negative controls for unknown IDs.
        assert!(meta(999_999).is_none());
        assert_eq!(event_npcs(999_999, "start"), MidEventNpcs::None);
        assert!(!can_talk(999_999, &MidQuestContext::default()));
        // Q384/Q386 mob counts match full C4 roster (incl. hold/trans variants).
        assert_eq!(Q384_KILL_NPCS.len(), 26);
        assert_eq!(Q386_KILL_NPCS.len(), 29);
    }

    #[test]
    fn q359_level_gate_purify_and_reward_bounds() {
        let low = MidQuestContext { level: 59, ..Default::default() };
        assert!(!can_talk(359, &low));
        assert!(on_event(359, &low, "start", &mut fixed_rng(0.0)).actions.is_empty());
        assert!(!on_talk(359, &low, Q359_ORVEN).html.unwrap().contains("quest 359 start"));

        let ok = MidQuestContext { level: 60, ..Default::default() };
        assert!(on_talk(359, &ok, Q359_ORVEN).html.unwrap().contains("quest 359 start"));
        assert_eq!(step_of(&on_event(359, &ok, "start", &mut fixed_rng(0.0))).status, QuestStatus::Started);

        let mut farm = started(1);
        for mob in Q359_KILL_NPCS {
            assert_eq!(step_of(&on_kill(359, &farm, *mob, &mut fixed_rng(0.0))).gives, vec![(Q359_REMAINS, 1)]);
            assert!(on_kill(359, &farm, *mob, &mut fixed_rng(0.99)).actions.is_empty());
        }
        farm.item_counts.insert(Q359_REMAINS, 59);
        let final_drop = step_of(&on_kill(359, &farm, 1006, &mut fixed_rng(0.0)));
        assert_eq!(final_drop.variables.get("cond").map(String::as_str), Some("2"));

        farm.item_counts.insert(Q359_REMAINS, 60);
        assert!(on_kill(359, &farm, 1006, &mut fixed_rng(0.0)).actions.is_empty());
        let pur = step_of(&on_event(359, &farm, "purify", &mut fixed_rng(0.0)));
        assert_eq!(pur.takes, vec![(Q359_REMAINS, 60)]);
        assert_eq!(pur.variables.get("cond").map(String::as_str), Some("3"));

        let mut pray = started(3);
        let r0 = step_of(&on_event(359, &pray, "reward", &mut fixed_rng(0.0)));
        let r1 = step_of(&on_event(359, &pray, "reward", &mut fixed_rng(0.9999)));
        assert_eq!(r0.gives, vec![(Q359_REWARDS[0], 4)]);
        assert_eq!(r1.gives, vec![(*Q359_REWARDS.last().unwrap(), 4)]);
        assert_eq!(r0.status, QuestStatus::Created);
        pray.variables.insert("cond".to_owned(), "2".to_owned());
        assert!(on_event(359, &pray, "reward", &mut fixed_rng(0.0)).actions.is_empty());
    }

    #[test]
    fn q360_doc_combine_and_adena_payout() {
        let low = MidQuestContext { level: 51, ..Default::default() };
        assert!(!can_talk(360, &low));
        assert!(on_event(360, &low, "start", &mut fixed_rng(0.0)).actions.is_empty());

        let mut ctx = started(1);
        ctx.item_counts.insert(Q360_DOC_PIECE, 4);
        let drop = step_of(&on_kill(360, &ctx, 669, &mut fixed_rng(0.05)));
        assert_eq!(drop.takes, vec![(Q360_DOC_PIECE, 4)]);
        assert!(drop.gives.contains(&(Q360_SUPPLY, 1)));
        assert!(drop.gives.contains(&(Q360_RECEIPT, 1)));

        // Pre-existing 5 pieces still leaves 1 piece instead of wiping stack.
        ctx.item_counts.insert(Q360_DOC_PIECE, 5);
        let extra = step_of(&on_kill(360, &ctx, 666, &mut fixed_rng(0.05)));
        assert_eq!(extra.takes, vec![(Q360_DOC_PIECE, 4)]);

        ctx.item_counts.insert(Q360_SUPPLY, 3);
        ctx.item_counts.insert(Q360_RECEIPT, 2);
        let pay = step_of(&on_event(360, &ctx, "turnin", &mut fixed_rng(0.0)));
        assert_eq!(pay.gives, vec![(ADENA_ITEM_ID, 6_000 + 300 + 12_000)]);
        assert_eq!(pay.status, QuestStatus::Started);

        let empty = started(1);
        assert!(on_event(360, &empty, "turnin", &mut fixed_rng(0.0)).actions.is_empty());
    }

    #[test]
    fn q365_randolf_payout_and_collob_take_one_guard() {
        let low = MidQuestContext { level: 38, ..Default::default() };
        assert!(!can_talk(365, &low));
        let mut ctx = started(1);
        for mob in Q365_KILL_NPCS {
            assert_eq!(step_of(&on_kill(365, &ctx, *mob, &mut fixed_rng(0.0))).gives, vec![(Q365_CHEST, 1)]);
        }
        // Unspawned templates 12544/12545 must not drop.
        assert!(on_kill(365, &ctx, 12544, &mut fixed_rng(0.0)).actions.is_empty());
        assert!(on_kill(365, &ctx, 12545, &mut fixed_rng(0.0)).actions.is_empty());

        ctx.item_counts.insert(Q365_CHEST, 4);
        assert_eq!(step_of(&on_event(365, &ctx, "randolf_turnin", &mut fixed_rng(0.0))).gives, vec![(ADENA_ITEM_ID, 5_000 + 1_600)]);
        // Collob refuses without 600 Adena.
        ctx.item_counts.insert(ADENA_ITEM_ID, 599);
        assert!(on_event(365, &ctx, "open_chest", &mut fixed_rng(0.0)).actions.is_empty());
        // With 600 Adena, Collob consumes strictly 1 chest + 600 Adena.
        ctx.item_counts.insert(ADENA_ITEM_ID, 1_000);
        let lo = step_of(&on_event(365, &ctx, "open_chest", &mut fixed_rng(0.0)));
        assert_eq!(lo.takes, vec![(Q365_CHEST, 1), (ADENA_ITEM_ID, 600)]);
        assert_eq!(lo.gives, vec![(951, 1)]);
        let hi = step_of(&on_event(365, &ctx, "open_chest", &mut fixed_rng(0.9999)));
        assert_eq!(hi.gives, vec![(1881, 1)]);
    }

    #[test]
    fn q366_sairon_and_minions_drop_and_adena_formula() {
        let low = MidQuestContext { level: 47, ..Default::default() };
        assert!(!can_talk(366, &low));
        let mut ctx = started(1);
        for mob in Q366_KILL_NPCS {
            assert_eq!(step_of(&on_kill(366, &ctx, *mob, &mut fixed_rng(0.0))).gives, vec![(Q366_HAIR, 1)]);
        }
        ctx.item_counts.insert(Q366_HAIR, 5);
        assert_eq!(step_of(&on_event(366, &ctx, "turnin", &mut fixed_rng(0.0))).gives, vec![(ADENA_ITEM_ID, 12_070 + 2_500)]);
    }

    #[test]
    fn q367_lamp_charging_break_take_one_and_anti_mint() {
        let ok = MidQuestContext { level: 37, ..Default::default() };
        assert_eq!(step_of(&on_event(367, &ok, "start", &mut fixed_rng(0.0))).gives, vec![(Q367_LAMP_1, 1)]);
        assert!(attack_npcs(367).is_empty());
        assert!(meta(367).unwrap().kill_npcs.is_empty());
        assert!(!meta(367).unwrap().has_on_kill);

        // Duplicate-stack guard: highest lamp tier chosen and only 1 taken.
        let mut ctx = started(1);
        ctx.item_counts.insert(Q367_LAMP_1, 2);
        ctx.item_counts.insert(Q367_LAMP_4, 1);
        // Outgoing player hits must NOT charge or break Q367 lamps.
        assert!(attack_npcs(367).is_empty());
        assert!(on_attack(367, &ctx, Q367_CATHEROK, 10, &mut fixed_rng(0.25)).actions.is_empty());
        // Wrong NPC or wrong skill must NOT charge Q367 lamps.
        assert!(on_incoming_npc_skill(367, &ctx, Q367_CATHEROK, 4001, &mut fixed_rng(0.25)).actions.is_empty());
        assert!(on_incoming_npc_skill(367, &ctx, 1034, Q367_SHOCK_SKILL_ID, &mut fixed_rng(0.25)).actions.is_empty());
        // Roll 0.25 -> rng_int(100)=25 -> charges 5878 -> 5879 (cond=2) on incoming Catherok shock.
        let charged = step_of(&on_incoming_npc_skill(367, &ctx, Q367_CATHEROK, Q367_SHOCK_SKILL_ID, &mut fixed_rng(0.25)));
        assert_eq!(charged.takes, vec![(Q367_LAMP_4, 1)]);
        assert_eq!(charged.gives, vec![(Q367_LAMP_5, 1)]);
        assert_eq!(charged.variables.get("cond").map(String::as_str), Some("2"));
        // Roll 0.05 -> rng_int(100)=5 -> breaks lamp -> 5880 on incoming shock.
        let broke = step_of(&on_incoming_npc_skill(367, &ctx, Q367_CATHEROK, Q367_SHOCK_SKILL_ID, &mut fixed_rng(0.05)));
        assert_eq!(broke.gives, vec![(Q367_LAMP_BROKEN, 1)]);
        // on_kill must NOT double-roll on lethal blows.
        assert!(on_kill(367, &ctx, Q367_CATHEROK, &mut fixed_rng(0.25)).actions.is_empty());
        assert!(on_kill(367, &ctx, Q367_CATHEROK, &mut fixed_rng(0.05)).actions.is_empty());
        // Roll 0.50 -> no change.
        assert!(on_incoming_npc_skill(367, &ctx, Q367_CATHEROK, Q367_SHOCK_SKILL_ID, &mut fixed_rng(0.50)).actions.is_empty());

        // Anti-mint: cannot reissue while holding a lamp.
        assert!(on_event(367, &ctx, "reissue", &mut fixed_rng(0.0)).actions.is_empty());
        // Reward consumes 1x 5879, picks from 13 dyes (incl. 4445), and offers reissue + quit links.
        ctx.item_counts.insert(Q367_LAMP_5, 1);
        let rew_out = on_event(367, &ctx, "reward", &mut fixed_rng(0.0));
        assert!(rew_out.html.as_deref().unwrap().contains("quest 367 reissue"));
        assert!(rew_out.html.as_deref().unwrap().contains("quest 367 quit"));
        let r_lo = step_of(&rew_out);
        let r_hi = step_of(&on_event(367, &ctx, "reward", &mut fixed_rng(0.9999)));
        assert_eq!(r_lo.gives, vec![(4553, 1)]);
        assert_eq!(r_hi.gives, vec![(4445, 1)]);
        // Replace broken only when no intact lamp held.
        let mut brk = started(1);
        brk.item_counts.insert(Q367_LAMP_BROKEN, 1);
        assert_eq!(step_of(&on_event(367, &brk, "replace_broken", &mut fixed_rng(0.0))).gives, vec![(Q367_LAMP_1, 1)]);
        brk.item_counts.insert(Q367_LAMP_2, 1);
        assert!(on_event(367, &brk, "replace_broken", &mut fixed_rng(0.0)).actions.is_empty());
    }

    #[test]
    fn q368_bonus_threshold_and_all_four_mobs() {
        let low = MidQuestContext { level: 35, ..Default::default() };
        assert!(!can_talk(368, &low));
        let mut ctx = started(1);
        for mob in Q368_KILL_NPCS {
            assert_eq!(step_of(&on_kill(368, &ctx, *mob, &mut fixed_rng(0.0))).gives, vec![(Q368_FANG, 1)]);
        }
        ctx.item_counts.insert(Q368_FANG, 10);
        assert_eq!(step_of(&on_event(368, &ctx, "turnin", &mut fixed_rng(0.0))).gives, vec![(ADENA_ITEM_ID, 2_000 + 2_500)]);
        ctx.item_counts.insert(Q368_FANG, 11);
        assert_eq!(step_of(&on_event(368, &ctx, "turnin", &mut fixed_rng(0.0))).gives, vec![(ADENA_ITEM_ID, 2_000 + 2_750 + 3_730)]);
    }

    #[test]
    fn q371_urn_bonus_and_porcelain_appraisal_keeps_treasure_on_abort() {
        let low = MidQuestContext { level: 58, ..Default::default() };
        assert!(!can_talk(371, &low));
        let mut ctx = started(1);
        ctx.item_counts.insert(Q371_ASH_URN, 99);
        assert_eq!(step_of(&on_event(371, &ctx, "turnin_urns", &mut fixed_rng(0.0))).gives, vec![(ADENA_ITEM_ID, 99_000 + 7_000)]);
        ctx.item_counts.insert(Q371_ASH_URN, 100);
        assert_eq!(step_of(&on_event(371, &ctx, "turnin_urns", &mut fixed_rng(0.0))).gives, vec![(ADENA_ITEM_ID, 100_000 + 13_000)]);

        let mut pctx = MidQuestContext { status: QuestStatus::Created, level: 40, ..Default::default() };
        pctx.item_counts.insert(Q371_PORCELAIN, 2);
        assert!(can_talk(371, &pctx));
        assert_eq!(step_of(&on_event(371, &pctx, "appraise", &mut fixed_rng(0.05))).gives, vec![(Q371_PORCELAIN_EXCELLENT, 1)]);
        assert_eq!(step_of(&on_event(371, &pctx, "appraise", &mut fixed_rng(0.20))).gives, vec![(Q371_PORCELAIN_HIGH, 1)]);
        assert_eq!(step_of(&on_event(371, &pctx, "appraise", &mut fixed_rng(0.50))).gives, vec![(Q371_PORCELAIN_LOW, 1)]);
        assert_eq!(step_of(&on_event(371, &pctx, "appraise", &mut fixed_rng(0.90))).gives, vec![(Q371_PORCELAIN_LOWEST, 1)]);
        assert_eq!(step_of(&on_event(371, &pctx, "appraise", &mut fixed_rng(0.05))).takes, vec![(Q371_PORCELAIN, 1)]);

        // Abort must NOT wipe appraised porcelain.
        let abort = on_abort(371, &ctx);
        assert!(abort.actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if quest_items == &vec![Q371_ASH_URN])));
    }

    #[test]
    fn q374_caps_rare_stone_torai_and_all_five_rewards() {
        let low = MidQuestContext { level: 55, ..Default::default() };
        assert!(!can_talk(374, &low));
        let mut ctx = started(1);
        assert!(step_of(&on_kill(374, &ctx, 620, &mut fixed_rng(0.0))).gives.contains(&(Q374_SEALED_STONE, 1)));
        ctx.item_counts.insert(Q374_SEALED_STONE, 1);
        assert_eq!(step_of(&on_event(374, &ctx, "unseal_stone", &mut fixed_rng(0.0))).gives, vec![(Q374_STONE, 1)]);
        // Abort keeps Mysterious Stone (5887).
        assert!(on_abort(374, &ctx).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&Q374_STONE))));

        ctx.item_counts.insert(Q374_TOOTH, 64);
        ctx.item_counts.insert(Q374_LIGHT, 65);
        assert!(on_event(374, &ctx, "rew_dc_robe", &mut fixed_rng(0.0)).actions.is_empty());
        ctx.item_counts.insert(Q374_TOOTH, 65);
        for &(ev, _, item_id, qty, adena) in Q374_REWARDS {
            let st = step_of(&on_event(374, &ctx, ev, &mut fixed_rng(0.0)));
            assert_eq!(st.takes, vec![(Q374_TOOTH, 65), (Q374_LIGHT, 65)]);
            assert_eq!(st.gives, vec![(item_id, qty), (ADENA_ITEM_ID, adena)]);
        }
    }

    #[test]
    fn q381_membership_gate_sandra_album_and_one_time_finish() {
        let no_mem = MidQuestContext { level: 55, ..Default::default() };
        assert!(!can_talk(381, &no_mem));
        let mut ok = MidQuestContext { level: 55, ..Default::default() };
        ok.item_counts.insert(Q381_MEMBERSHIP_1, 1);
        assert!(can_talk(381, &ok));
        assert!(on_talk(381, &ok, Q381_SORINT).html.unwrap().contains("quest 381 start"));

        let mut ctx = started(1);
        ctx.item_counts.insert(ADENA_ITEM_ID, 5_000);
        assert_eq!(step_of(&on_event(381, &ctx, "buy_album", &mut fixed_rng(0.0))).gives, vec![(Q381_ALBUM, 1)]);
        ctx.item_counts.insert(Q381_ALBUM, 1);
        // Anti-mint: cannot buy duplicate album.
        assert!(on_event(381, &ctx, "buy_album", &mut fixed_rng(0.0)).actions.is_empty());
        assert_eq!(step_of(&on_kill(381, &ctx, 1018, &mut fixed_rng(0.01))).gives, vec![(Q381_KAILS_COIN, 1)]);
        ctx.item_counts.insert(Q381_KAILS_COIN, 1);
        let fin = step_of(&on_event(381, &ctx, "finish", &mut fixed_rng(0.0)));
        assert_eq!(fin.status, QuestStatus::Completed);
        assert_eq!(fin.gives, vec![(Q381_ROYAL_MEMBERSHIP, 1)]);
        // One-time guard.
        ok.status = QuestStatus::Completed;
        assert!(!can_talk(381, &ok));
    }

    #[test]
    fn q382_royal_gate_all_mobs_and_all_17_recipes() {
        let no_royal = MidQuestContext { level: 60, ..Default::default() };
        assert!(!can_talk(382, &no_royal));
        assert!(on_event(382, &no_royal, "start", &mut fixed_rng(0.0)).actions.is_empty());

        let mut ctx = started(1);
        assert!(on_kill(382, &ctx, 1017, &mut fixed_rng(0.0)).actions.is_empty());
        ctx.item_counts.insert(Q382_ROYAL_MEMBERSHIP, 1);
        assert_eq!(step_of(&on_kill(382, &ctx, 1017, &mut fixed_rng(0.0))).gives, vec![(Q382_SILVER_BASILISK, 1)]);
        assert_eq!(step_of(&on_kill(382, &ctx, 1019, &mut fixed_rng(0.0))).gives, vec![(Q382_GOLD_GOLEM, 1)]);
        assert_eq!(step_of(&on_kill(382, &ctx, 1020, &mut fixed_rng(0.0))).gives, vec![(Q382_BLOOD_DRAGON, 1)]);
        assert_eq!(step_of(&on_kill(382, &ctx, 1022, &mut fixed_rng(0.0))).gives, vec![(Q382_SILVER_BASILISK, 1)]);

        ctx.item_counts.insert(Q382_SILVER_BASILISK, 10);
        ctx.item_counts.insert(Q382_GOLD_GOLEM, 10);
        ctx.item_counts.insert(Q382_BLOOD_DRAGON, 10);
        ctx.item_counts.insert(Q382_BLOOD_BASILISK, 3);
        ctx.item_counts.insert(Q382_GOLD_GIANT, 3);
        ctx.item_counts.insert(Q382_SILVER_DRYAD, 2);
        assert_eq!(Q382_RECIPES.len(), 17);
        for &(rid, _, extra_coin, extra_qty) in Q382_RECIPES {
            let st = step_of(&on_event(382, &ctx, &format!("rec_{rid}"), &mut fixed_rng(0.0)));
            assert_eq!(st.gives, vec![(rid, 1)]);
            assert!(st.takes.contains(&(extra_coin, extra_qty)));
        }
        // Abort keeps Royal Membership and tradeable coins.
        assert!(on_abort(382, &ctx).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if quest_items.is_empty())));
    }

    #[test]
    fn q383_map_sale_decipher_and_chest_loot() {
        let no_map = MidQuestContext { level: 42, ..Default::default() };
        assert!(!can_talk(383, &no_map));
        let mut ctx = started(1);
        ctx.item_counts.insert(Q383_MAP, 1);
        let sold = step_of(&on_event(383, &ctx, "sell_map", &mut fixed_rng(0.0)));
        assert_eq!(sold.status, QuestStatus::Created);
        assert_eq!(sold.gives, vec![(ADENA_ITEM_ID, 1_000)]);

        let dec = step_of(&on_event(383, &ctx, "decipher", &mut fixed_rng(0.0)));
        assert_eq!(dec.variables.get("cond").map(String::as_str), Some("2"));
        ctx.variables.insert("cond".to_owned(), "2".to_owned());
        // Refused without Thief Key.
        assert!(on_event(383, &ctx, "open_chest", &mut fixed_rng(0.0)).actions.is_empty());
        ctx.item_counts.insert(Q383_THIEF_KEY, 1);
        let lo = step_of(&on_event(383, &ctx, "open_chest", &mut fixed_rng(0.0)));
        let hi = step_of(&on_event(383, &ctx, "open_chest", &mut fixed_rng(0.9999)));
        assert_eq!(lo.gives, vec![(ADENA_ITEM_ID, 500), (Q383_CHEST_REWARDS[0], 1)]);
        assert_eq!(hi.gives, vec![(ADENA_ITEM_ID, 1800), (*Q383_CHEST_REWARDS.last().unwrap(), 1)]);
        assert_eq!(Q383_CHEST_REWARDS.len(), 27);
    }

    #[test]
    fn q384_and_q386_bingo_guards_and_exact_line_payouts() {
        // Verify helper line counts for 3 lines, 1 line, and 0 lines.
        let board = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
        // Row 0 (1,2,3) + Col 0 (1,4,7) + Anti-diag (3,5,7) = 3 lines!
        assert_eq!(count_bingo_lines(&board, &[1, 2, 3, 4, 5, 7]), 3);
        // Missing center (5) and corners (1, 9) => 0 lines!
        assert_eq!(count_bingo_lines(&board, &[2, 3, 4, 6, 7, 8]), 0);
        // Two rows = 2 lines!
        assert_eq!(count_bingo_lines(&board, &[1, 2, 3, 4, 5, 6]), 2);

        // Q384 start + active-round overwrite guard + 3-line & 0-line payout.
        let mut q384 = started(1);
        q384.item_counts.insert(Q384_MEDAL, 200);
        let p384_10 = step_of(&on_event(384, &q384, "play_10", &mut fixed_rng(0.0)));
        assert_eq!(p384_10.takes, vec![(Q384_MEDAL, 10)]);
        assert_eq!(p384_10.variables.get("bingo_picked").map(String::as_str), Some(""));
        assert_eq!(p384_10.variables.get("bingo_stake").map(String::as_str), Some("10"));
        let p384_100 = step_of(&on_event(384, &q384, "play_100", &mut fixed_rng(0.0)));
        assert_eq!(p384_100.takes, vec![(Q384_MEDAL, 100)]);
        assert_eq!(p384_100.variables.get("bingo_picked").map(String::as_str), Some(""));
        assert_eq!(p384_100.variables.get("bingo_stake").map(String::as_str), Some("100"));
        q384.variables.insert("bingo_active".to_owned(), "1".to_owned());
        q384.variables.insert("bingo_stake".to_owned(), "100".to_owned());
        q384.variables.insert("bingo_board".to_owned(), "1,2,3,4,5,6,7,8,9".to_owned());
        q384.variables.insert("bingo_picked".to_owned(), "1,2,3,4,5".to_owned());
        // Cannot overwrite active round with play_10 or play_100.
        assert!(on_event(384, &q384, "play_10", &mut fixed_rng(0.0)).actions.is_empty());
        assert!(on_event(384, &q384, "play_100", &mut fixed_rng(0.0)).actions.is_empty());
        // Reject malformed pick_ events (leading +, leading 0, out of range) and duplicates.
        for bad in ["pick_1", "pick_+7", "pick_07", "pick_0", "pick_10"] {
            assert!(on_event(384, &q384, bad, &mut fixed_rng(0.0)).actions.is_empty(), "Q384 must reject {bad}");
        }
        assert_eq!(event_npcs(384, "pick_+7"), MidEventNpcs::None);
        assert_eq!(event_npcs(384, "pick_07"), MidEventNpcs::None);
        let win3 = step_of(&on_event(384, &q384, "pick_7", &mut fixed_rng(0.0)));
        assert_eq!(win3.gives, vec![(883, 1)]);
        assert!(!win3.variables.contains_key("bingo_active"));

        q384.variables.insert("bingo_picked".to_owned(), "2,3,4,6,7".to_owned());
        let win0 = step_of(&on_event(384, &q384, "pick_8", &mut fixed_rng(0.6)));
        assert_eq!(win0.gives, vec![(2437, 1), (2463, 1)]);

        // Q386 start + active-round overwrite guard + 3-line (4 parts) & 0-line (10 parts) & 2-line (0 parts).
        let mut q386 = started(1);
        q386.item_counts.insert(Q386_ORE, 200);
        let p386_100 = step_of(&on_event(386, &q386, "play_100", &mut fixed_rng(0.0)));
        assert_eq!(p386_100.takes, vec![(Q386_ORE, 100)]);
        assert_eq!(p386_100.variables.get("bingo_picked").map(String::as_str), Some(""));
        q386.variables.insert("bingo_active".to_owned(), "1".to_owned());
        q386.variables.insert("bingo_board".to_owned(), "1,2,3,4,5,6,7,8,9".to_owned());
        q386.variables.insert("bingo_picked".to_owned(), "1,2,3,4,5".to_owned());
        assert!(on_event(386, &q386, "play_100", &mut fixed_rng(0.0)).actions.is_empty());
        for bad in ["pick_+7", "pick_07", "pick_0", "pick_10"] {
            assert!(on_event(386, &q386, bad, &mut fixed_rng(0.0)).actions.is_empty(), "Q386 must reject {bad}");
        }
        assert_eq!(event_npcs(386, "pick_+7"), MidEventNpcs::None);
        assert_eq!(event_npcs(386, "pick_07"), MidEventNpcs::None);
        let r3 = step_of(&on_event(386, &q386, "pick_7", &mut fixed_rng(0.0)));
        assert_eq!(r3.gives, vec![(5529, 4)]);
        let r2 = step_of(&on_event(386, &q386, "pick_6", &mut fixed_rng(0.0)));
        assert!(r2.gives.is_empty());
        q386.variables.insert("bingo_picked".to_owned(), "2,3,4,6,7".to_owned());
        let r0 = step_of(&on_event(386, &q386, "pick_8", &mut fixed_rng(0.9999)));
        assert_eq!(r0.gives, vec![(5548, 10)]);
        assert_eq!(Q386_REWARDS.len(), 17);
    }
}
