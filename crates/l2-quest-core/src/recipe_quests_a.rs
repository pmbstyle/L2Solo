//! Pure-safe Rust state machines for the five Chronicle 4 A-grade recipe quests:
//! - `Q358`: Illegitimate Child of A Goddess (Grand Master Oltlin `7862`, Lv63+, repeatable)
//! - `Q372`: Legacy of Insolence (Warehouse Keeper Walderal `7844`, Lv59+, repeatable)
//! - `Q375`: Whisper of Dreams, Part 2 (Seer Manakia `7515`, Lv60+, requires `5887`, repeatable)
//! - `Q376`: Exploration of Giants Cave, Part 1 (Head Researcher Sobling `8147`, Lv51+, repeatable)
//! - `Q377`: Exploration of Giants Cave, Part 2 (Head Researcher Sobling `8147`, Lv57+, requires `5892`, repeatable)
//!
//! Every `cond` value emitted into `QuestList (0x80)` matches the NA/EN C4 656 client journal:
//! - `Q358`: `{1, 2}`
//! - `Q372`: `{1, 2}`
//! - `Q375`: `{1}`
//! - `Q376`: `{1, 2, 3}`
//! - `Q377`: `{1}`
//!
//! Reference: public Chronicle 4 quest catalogs (`https://l2hub.info/c4/quests`).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec, ADENA_ITEM_ID,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[358, 372, 375, 376, 377];

// --- Shared helpers ---------------------------------------------------------

fn rng_int(max: i32, roll: f64) -> i32 {
    if max <= 0 {
        return 0;
    }
    let clamped = if roll.is_finite() {
        roll.clamp(0.0, 0.999_999_999_999_999_9)
    } else {
        0.0
    };
    (clamped * f64::from(max)).floor() as i32
}

fn page(speaker: &str, body: &str, actions: &str) -> String {
    if actions.is_empty() {
        format!("<html><body>{speaker}:<br>{body}</body></html>")
    } else {
        format!("<html><body>{speaker}:<br>{body}<br><br>{actions}</body></html>")
    }
}

fn link(quest_id: i32, event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {quest_id} {event}">{label}</a>"#)
}

fn with_cond(ctx: &MidQuestContext, cond: i32) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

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

fn start_outcome(speaker: &str, body: &str, gives: Vec<(i32, i64)>) -> MidQuestOutcome {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), "1".to_owned());
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), gives, QuestStatus::Started, vars))
        .sound(SOUND_ACCEPT);
    out.with_html(page(speaker, body, ""))
}

fn quit_outcome(speaker: &str, body: &str, quest_items: &[i32]) -> MidQuestOutcome {
    let mut out = MidQuestOutcome::none();
    out.abandon(quest_items);
    out.with_html(page(speaker, body, ""))
}

fn has_all_items(ctx: &MidQuestContext, items: &[i32]) -> bool {
    items.iter().all(|&id| ctx.count(id) >= 1)
}

fn take_all_once(items: &[i32]) -> Vec<(i32, i64)> {
    items.iter().map(|&id| (id, 1)).collect()
}

fn pick_equal(items: &[i32], roll: f64) -> i32 {
    let idx = rng_int(items.len() as i32, roll) as usize;
    items[idx.min(items.len() - 1)]
}

// =========================================================================
// Q358: Illegitimate Child of A Goddess (Lv63+, repeatable)
// https://l2hub.info/c4/quests/358
// =========================================================================

const Q358_OLTLIN: i32 = 7862;
const Q358_MIN_LEVEL: i32 = 63;
const Q358_TRIVES: i32 = 672;
const Q358_FALIBATI: i32 = 673;
const Q358_SNAKE_SCALE: i32 = 5868;
const Q358_SCALE_CAP: i64 = 108;
const Q358_NPCS: &[i32] = &[Q358_OLTLIN];
const Q358_KILL_NPCS: &[i32] = &[Q358_TRIVES, Q358_FALIBATI];
const Q358_QUEST_ITEMS: &[i32] = &[Q358_SNAKE_SCALE];

/// 8 equal-weight A-grade shield (60%) and jewelry (70%) recipes.
pub const Q358_REWARDS: &[i32] = &[
    5364, // Recipe: Sealed Dark Crystal Shield(60%)
    5366, // Recipe: Sealed Shield of Nightmare(60%)
    6329, // Recipe: Sealed Phoenix Necklace(70%)
    6331, // Recipe: Sealed Phoenix Earring(70%)
    6333, // Recipe: Sealed Phoenix Ring(70%)
    6335, // Recipe: Sealed Majestic Necklace(70%)
    6337, // Recipe: Sealed Majestic Earring(70%)
    6339, // Recipe: Sealed Majestic Ring(70%)
];

fn q358_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q358_OLTLIN {
        return MidQuestOutcome::none();
    }
    let who = "Grand Master Oltlin";
    if !ctx.is_started() {
        if ctx.level < Q358_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "This task is far too dangerous. Return once you have reached level 63.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Destroy the Trives and Falibati near the Forbidden Gateway and bring me 108 Snake Scales.",
            &link(358, "start", "Accept the quest."),
        ));
    }
    let scales = ctx.count(Q358_SNAKE_SCALE);
    let mut actions = Vec::new();
    if scales >= Q358_SCALE_CAP {
        actions.push(link(358, "finish", "Deliver 108 Snake Scales."));
    }
    actions.push(link(358, "quit", "Quit quest."));
    let body = if scales >= Q358_SCALE_CAP {
        format!(
            "You have gathered {scales}/{Q358_SCALE_CAP} Snake Scales. Hand them over to receive a recipe."
        )
    } else {
        format!(
            "Progress: {scales}/{Q358_SCALE_CAP} Snake Scales. Hunt Trives and Falibati at the Seal of Shilen."
        )
    };
    MidQuestOutcome::html_only(page(who, &body, &actions.join("<br>")))
}

fn q358_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let who = "Grand Master Oltlin";
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q358_MIN_LEVEL => start_outcome(
            who,
            "Hunt Trives and Falibati before the Forbidden Gateway and gather 108 Snake Scales.",
            Vec::new(),
        ),
        "finish"
            if ctx.is_started()
                && ctx.active_npc_talk_id == Q358_OLTLIN
                && ctx.count(Q358_SNAKE_SCALE) >= Q358_SCALE_CAP =>
        {
            let recipe_id = pick_equal(Q358_REWARDS, rng());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q358_SNAKE_SCALE, Q358_SCALE_CAP)],
                vec![(recipe_id, 1)],
                QuestStatus::Created,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                who,
                "Shilen's honor is restored. Take this recipe as your reward.",
                &link(358, "start", "Accept the quest again."),
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "You have abandoned the hunt for Snake Scales.",
            Q358_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q358_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        Q358_TRIVES => 710,
        Q358_FALIBATI => 740,
        _ => return MidQuestOutcome::none(),
    };
    let current = ctx.count(Q358_SNAKE_SCALE);
    if current >= Q358_SCALE_CAP || rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let reached = current + 1 >= Q358_SCALE_CAP;
    let next_cond = if reached { 2 } else { 1 };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q358_SNAKE_SCALE, 1)],
        QuestStatus::Started,
        with_cond(ctx, next_cond),
    ))
    .sound(if reached { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

// =========================================================================
// Q372: Legacy of Insolence (Lv59+, repeatable)
// https://l2hub.info/c4/quests/372
// Papyri (5966..=5969) open via data/ExtractableItems/extractable_items.csv.
// =========================================================================

const Q372_WALDERAL: i32 = 7844;
const Q372_HOLLY: i32 = 7839;
const Q372_DESMOND: i32 = 7855;
const Q372_PATRIN: i32 = 7929;
const Q372_CLAUDIA: i32 = 8001;
const Q372_MIN_LEVEL: i32 = 59;

const Q372_RED_PAPYRUS: i32 = 5966;
const Q372_BLUE_PAPYRUS: i32 = 5967;
const Q372_BLACK_PAPYRUS: i32 = 5968;
const Q372_WHITE_PAPYRUS: i32 = 5969;

const Q372_NPCS: &[i32] = &[
    Q372_WALDERAL,
    Q372_CLAUDIA,
    Q372_DESMOND,
    Q372_HOLLY,
    Q372_PATRIN,
];
const Q372_START_NPCS: &[i32] = &[Q372_WALDERAL];
const Q372_KILL_NPCS: &[i32] = &[817, 821, 825, 829, 1062, 1063, 1069];
const Q372_REVELATION_NPCS: &[i32] = &[Q372_CLAUDIA, Q372_DESMOND];

const Q372_BLUEPRINTS: &[i32] = &[
    5989, 5990, 5991, 5992, 5993, 5994, 5995, 5996, 5997, 5998, 5999, 6000, 6001,
];
const Q372_REVELATION: &[i32] = &[5972, 5973, 5974, 5975, 5976, 5977, 5978];
const Q372_ANCIENT_EPIC: &[i32] = &[5979, 5980, 5981, 5982, 5983];
const Q372_GENEALOGY: &[i32] = &[5984, 5985, 5986, 5987, 5988];

const Q372_BOOK_ADENA: i64 = 4_000;

/// `(event, label, boots_part, gloves_part, helm_part, boots_rec, gloves_rec, helm_rec)`.
const Q372_BLUEPRINT_SETS: &[(&str, &str, i32, i32, i32, i32, i32, i32)] = &[
    ("bp_dc", "Dark Crystal Set", 5496, 5508, 5525, 5368, 5392, 5426),
    ("bp_tallum", "Tallum Set", 5497, 5509, 5526, 5370, 5394, 5428),
    ("bp_nm", "Nightmare Set", 5502, 5514, 5527, 5380, 5404, 5430),
    ("bp_mj", "Majestic Set", 5503, 5515, 5528, 5382, 5406, 5432),
];

const Q372_CLAUDIA_PARTS: &[i32] = &[5502, 5514, 5527];
const Q372_DESMOND_PARTS: &[i32] = &[5503, 5515, 5528];
const Q372_HOLLY_PARTS: &[i32] = &[5496, 5508, 5525];
const Q372_PATRIN_PARTS: &[i32] = &[5497, 5509, 5526];

fn q372_has_any_document(ctx: &MidQuestContext) -> bool {
    (Q372_RED_PAPYRUS..=Q372_WHITE_PAPYRUS).any(|id| ctx.has(id))
        || Q372_BLUEPRINTS.iter().any(|&id| ctx.has(id))
        || Q372_REVELATION.iter().any(|&id| ctx.has(id))
        || Q372_ANCIENT_EPIC.iter().any(|&id| ctx.has(id))
        || Q372_GENEALOGY.iter().any(|&id| ctx.has(id))
}

fn q372_count_present(ctx: &MidQuestContext, items: &[i32]) -> usize {
    items.iter().filter(|&&id| ctx.has(id)).count()
}

fn q372_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q372_WALDERAL => {
            let who = "Warehouse Keeper Walderal";
            if !ctx.is_started() {
                if ctx.level < Q372_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        who,
                        "The Tower of Insolence is far too perilous for you now. Return at level 59.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    who,
                    "Hunt Corrupt Sages, Erin Ediunces, Hallate's Inspectors, Platinum Tribe Overlords, Platinum Guardian Prefects, and Messenger Angels inside the Tower of Insolence. Recover the Ancient Papyri and double-click them to uncover blueprints and ancient books.",
                    &link(372, "start", "Accept the quest."),
                ));
            }
            let bp_have = q372_count_present(ctx, Q372_BLUEPRINTS);
            let mut actions = Vec::new();
            if has_all_items(ctx, Q372_BLUEPRINTS) {
                for &(ev, label, _, _, _, _, _, _) in Q372_BLUEPRINT_SETS {
                    actions.push(link(372, ev, &format!("Trade 13 Blueprints for {label}.")));
                }
            }
            actions.push(link(372, "quit", "Quit quest."));
            MidQuestOutcome::html_only(page(
                who,
                &format!(
                    "Blueprints gathered: {bp_have}/13. Bring me all 13 floors for a reward, or take complete books to Claudia Athebalt, Magister Desmond, Trader Holly, or Antique Dealer Patrin."
                ),
                &actions.join("<br>"),
            ))
        }
        Q372_CLAUDIA | Q372_DESMOND => {
            let who = if npc_id == Q372_CLAUDIA {
                "Claudia Athebalt"
            } else {
                "Magister Desmond"
            };
            if !ctx.is_started() {
                return MidQuestOutcome::none();
            }
            let have = q372_count_present(ctx, Q372_REVELATION);
            let actions = if has_all_items(ctx, Q372_REVELATION) {
                link(372, "rev_seals", "Deliver The Revelation of the Seals (7 chapters).")
            } else {
                String::new()
            };
            MidQuestOutcome::html_only(page(
                who,
                &format!("Revelation of the Seals chapters gathered: {have}/7."),
                &actions,
            ))
        }
        Q372_HOLLY => {
            let who = "Trader Holly";
            if !ctx.is_started() {
                return MidQuestOutcome::none();
            }
            let have = q372_count_present(ctx, Q372_GENEALOGY);
            let actions = if has_all_items(ctx, Q372_GENEALOGY) {
                link(372, "genealogy", "Deliver The Imperial Genealogy (5 chapters).")
            } else {
                String::new()
            };
            MidQuestOutcome::html_only(page(
                who,
                &format!("Imperial Genealogy chapters gathered: {have}/5."),
                &actions,
            ))
        }
        Q372_PATRIN => {
            let who = "Antique Dealer Patrin";
            if !ctx.is_started() {
                return MidQuestOutcome::none();
            }
            let have = q372_count_present(ctx, Q372_ANCIENT_EPIC);
            let actions = if has_all_items(ctx, Q372_ANCIENT_EPIC) {
                link(372, "ancient_epic", "Deliver The Ancient Epic (5 chapters).")
            } else {
                String::new()
            };
            MidQuestOutcome::html_only(page(
                who,
                &format!("Ancient Epic chapters gathered: {have}/5."),
                &actions,
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q372_roll_blueprint_reward(
    boots_part: i32,
    gloves_part: i32,
    helm_part: i32,
    boots_rec: i32,
    gloves_rec: i32,
    helm_rec: i32,
    roll: f64,
) -> Vec<(i32, i64)> {
    let bucket = rng_int(100, roll);
    if bucket < 10 {
        vec![(boots_part, 1)]
    } else if bucket < 20 {
        vec![(gloves_part, 1)]
    } else if bucket < 30 {
        vec![(helm_part, 1)]
    } else if bucket < 40 {
        vec![(boots_part, 1), (gloves_part, 1), (helm_part, 1)]
    } else if bucket < 60 {
        vec![(boots_rec, 1)]
    } else if bucket < 80 {
        vec![(gloves_rec, 1)]
    } else {
        vec![(helm_rec, 1)]
    }
}

fn q372_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q372_MIN_LEVEL => start_outcome(
            "Warehouse Keeper Walderal",
            "Recover Ancient Papyri from the Tower of Insolence and bring complete blueprints to me or ancient books to their collectors.",
            Vec::new(),
        ),
        "quit" if ctx.is_started() => quit_outcome(
            "Warehouse Keeper Walderal",
            "You have stopped collecting Tower of Insolence documents. Any recovered papyri and pages remain yours.",
            &[],
        ),
        "rev_seals"
            if ctx.is_started()
                && Q372_REVELATION_NPCS.contains(&ctx.active_npc_talk_id)
                && has_all_items(ctx, Q372_REVELATION) =>
        {
            let (who, pool) = if ctx.active_npc_talk_id == Q372_CLAUDIA {
                ("Claudia Athebalt", Q372_CLAUDIA_PARTS)
            } else {
                ("Magister Desmond", Q372_DESMOND_PARTS)
            };
            let part = pick_equal(pool, rng());
            let mut gives = vec![(part, 1)];
            let adena = ctx.scaled_adena(Q372_BOOK_ADENA);
            if adena > 0 {
                gives.push((ADENA_ITEM_ID, adena));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                take_all_once(Q372_REVELATION),
                gives,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                who,
                "Thank you for bringing The Revelation of the Seals. Take this reward.",
                "",
            ))
        }
        "genealogy"
            if ctx.is_started()
                && ctx.active_npc_talk_id == Q372_HOLLY
                && has_all_items(ctx, Q372_GENEALOGY) =>
        {
            let part = pick_equal(Q372_HOLLY_PARTS, rng());
            let mut gives = vec![(part, 1)];
            let adena = ctx.scaled_adena(Q372_BOOK_ADENA);
            if adena > 0 {
                gives.push((ADENA_ITEM_ID, adena));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                take_all_once(Q372_GENEALOGY),
                gives,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Trader Holly",
                "The Imperial Genealogy is complete! Please accept this in return.",
                "",
            ))
        }
        "ancient_epic"
            if ctx.is_started()
                && ctx.active_npc_talk_id == Q372_PATRIN
                && has_all_items(ctx, Q372_ANCIENT_EPIC) =>
        {
            let part = pick_equal(Q372_PATRIN_PARTS, rng());
            let mut gives = vec![(part, 1)];
            let adena = ctx.scaled_adena(Q372_BOOK_ADENA);
            if adena > 0 {
                gives.push((ADENA_ITEM_ID, adena));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                take_all_once(Q372_ANCIENT_EPIC),
                gives,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Antique Dealer Patrin",
                "A pristine copy of The Ancient Epic! Here is your compensation.",
                "",
            ))
        }
        _ => {
            if !ctx.is_started()
                || ctx.active_npc_talk_id != Q372_WALDERAL
                || !has_all_items(ctx, Q372_BLUEPRINTS)
            {
                return MidQuestOutcome::none();
            }
            let Some(&(_, label, bp, gp, hp, br, gr, hr)) =
                Q372_BLUEPRINT_SETS.iter().find(|&&(ev, ..)| ev == event)
            else {
                return MidQuestOutcome::none();
            };
            let gives = q372_roll_blueprint_reward(bp, gp, hp, br, gr, hr, rng());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                take_all_once(Q372_BLUEPRINTS),
                gives,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Warehouse Keeper Walderal",
                &format!(
                    "All thirteen blueprints of the Tower of Insolence! Here is your {label} reward."
                ),
                &link(372, "quit", "Quit quest."),
            ))
        }
    }
}

fn q372_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let (item_id, chance) = match npc_id {
        817 => (Q372_RED_PAPYRUS, 350),
        821 => (Q372_RED_PAPYRUS, 400),
        825 => (Q372_RED_PAPYRUS, 460),
        829 => (Q372_BLUE_PAPYRUS, 400),
        1069 => (Q372_BLACK_PAPYRUS, 250),
        1062 | 1063 => (Q372_WHITE_PAPYRUS, 250),
        _ => return MidQuestOutcome::none(),
    };
    if rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let already_collecting = ctx.cond() == 2 || q372_has_any_document(ctx);
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(item_id, 1)],
        QuestStatus::Started,
        with_cond(ctx, 2),
    ))
    .sound(if already_collecting {
        SOUND_ITEMGET
    } else {
        SOUND_MIDDLE
    });
    out
}

// =========================================================================
// Q375: Whisper of Dreams, Part 2 (Lv60+, requires Mysterious Stone 5887)
// https://l2hub.info/c4/quests/375
// NA questname-e.dat defines progress = [1] only.
// =========================================================================

const Q375_MANAKIA: i32 = 7515;
const Q375_MIN_LEVEL: i32 = 60;
const Q375_CAVE_HOWLER: i32 = 624;
const Q375_KARIK: i32 = 629;
const Q375_MYSTERIOUS_STONE: i32 = 5887;
const Q375_KARIK_HORN: i32 = 5888;
const Q375_HOWLER_SKULL: i32 = 5889;
const Q375_CAP: i64 = 100;
const Q375_NPCS: &[i32] = &[Q375_MANAKIA];
const Q375_KILL_NPCS: &[i32] = &[Q375_CAVE_HOWLER, Q375_KARIK];
const Q375_QUEST_ITEMS: &[i32] = &[Q375_KARIK_HORN, Q375_HOWLER_SKULL];

/// Equal-weight 60% A-grade robe recipes.
pub const Q375_REWARDS: &[i32] = &[
    5348, // Recipe: Sealed Dark Crystal Robe(60%)
    5350, // Recipe: Sealed Robe of Nightmare(60%)
    5352, // Recipe: Sealed Majestic Robe(60%)
];

fn q375_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q375_MANAKIA {
        return MidQuestOutcome::none();
    }
    let who = "Seer Manakia";
    if !ctx.is_started() {
        if ctx.level < Q375_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "Come back once you have reached level 60.",
                "",
            ));
        }
        if !ctx.has(Q375_MYSTERIOUS_STONE) {
            return MidQuestOutcome::html_only(page(
                who,
                "You must first obtain the Mysterious Stone through Whisper of Dreams, Part 1.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "With the Mysterious Stone, bring me 100 Cave Howler Skulls and 100 Karik Horns from the depths of the Lair of Antharas.",
            &link(375, "start", "Accept the quest."),
        ));
    }
    let horns = ctx.count(Q375_KARIK_HORN);
    let skulls = ctx.count(Q375_HOWLER_SKULL);
    let mut actions = Vec::new();
    if horns >= Q375_CAP && skulls >= Q375_CAP {
        actions.push(link(375, "finish", "Deliver 100 horns and 100 skulls."));
    }
    actions.push(link(375, "quit", "Quit quest."));
    MidQuestOutcome::html_only(page(
        who,
        &format!(
            "Progress: {horns}/{Q375_CAP} Karik Horns, {skulls}/{Q375_CAP} Cave Howler Skulls."
        ),
        &actions.join("<br>"),
    ))
}

fn q375_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let who = "Seer Manakia";
    match event {
        "start"
            if !ctx.is_started()
                && ctx.level >= Q375_MIN_LEVEL
                && ctx.has(Q375_MYSTERIOUS_STONE) =>
        {
            start_outcome(
                who,
                "Gather 100 Karik Horns and 100 Cave Howler Skulls in the Lair of Antharas.",
                Vec::new(),
            )
        }
        "finish"
            if ctx.is_started()
                && ctx.active_npc_talk_id == Q375_MANAKIA
                && ctx.count(Q375_KARIK_HORN) >= Q375_CAP
                && ctx.count(Q375_HOWLER_SKULL) >= Q375_CAP =>
        {
            let recipe_id = pick_equal(Q375_REWARDS, rng());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![
                    (Q375_KARIK_HORN, Q375_CAP),
                    (Q375_HOWLER_SKULL, Q375_CAP),
                ],
                vec![(recipe_id, 1)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                who,
                "Your offering strengthens the ritual. Take this robe recipe; bring more whenever you wish.",
                &link(375, "quit", "Quit quest."),
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "You have halted the dream ritual. Your Mysterious Stone remains safe.",
            Q375_QUEST_ITEMS,
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q375_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let mut horns = ctx.count(Q375_KARIK_HORN);
    let mut skulls = ctx.count(Q375_HOWLER_SKULL);
    let give_item = match npc_id {
        Q375_KARIK if horns < Q375_CAP => {
            horns += 1;
            Q375_KARIK_HORN
        }
        Q375_CAVE_HOWLER if skulls < Q375_CAP && rng_int(1000, rng()) < 900 => {
            skulls += 1;
            Q375_HOWLER_SKULL
        }
        _ => return MidQuestOutcome::none(),
    };
    let ready = horns >= Q375_CAP && skulls >= Q375_CAP;
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(give_item, 1)],
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(if ready { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

// =========================================================================
// Q376: Exploration of Giants Cave, Part 1 (Lv51+, repeatable)
// https://l2hub.info/c4/quests/376
// Ancient Parchment (5944) opens via data/ExtractableItems/extractable_items.csv.
// =========================================================================

const Q376_SOBLING: i32 = 8147;
const Q376_CLIFF: i32 = 7182;
const Q376_MIN_LEVEL: i32 = 51;
const Q376_MYSTERIOUS_BOOK: i32 = 5890;
const Q376_DICT_BASIC: i32 = 5891;
const Q376_DICT_INTERMEDIATE: i32 = 5892;
const Q376_ANCIENT_PARCHMENT: i32 = 5944;

const Q376_NPCS: &[i32] = &[Q376_SOBLING, Q376_CLIFF];
const Q376_START_NPCS: &[i32] = &[Q376_SOBLING];
const Q376_KILL_NPCS: &[i32] = &[647, 648, 649, 650];
const Q376_QUEST_ITEMS: &[i32] = &[Q376_MYSTERIOUS_BOOK];

/// `(event, label, chapters, reward_recipes)`.
const Q376_BOOKS: &[(&str, &str, &[i32], &[i32])] = &[
    (
        "book_med",
        "Book: Giants Medical Science (Ch. 1-5)",
        &[5937, 5938, 5939, 5940, 5941],
        &[5346, 5354], // Tallum Tunic / Tallum Stockings (60%)
    ),
    (
        "book_arch",
        "Handbook: Giants Architecture (Ch. 1-5)",
        &[5932, 5933, 5934, 5935, 5936],
        &[5332, 5334], // Dark Crystal Leather / Tallum Leather (60%)
    ),
    (
        "book_golem",
        "Blueprint: Giants Golem (1-5)",
        &[5922, 5923, 5924, 5925, 5926],
        &[5416, 5418], // Dark Crystal Breastplate / Tallum Plate Armor (60%)
    ),
    (
        "book_magic",
        "Book: Basics of Giants Magic (Ch. 1-5)",
        &[5927, 5928, 5929, 5930, 5931],
        &[5424, 5340], // Dark Crystal Gaiters / Dark Crystalline Leggings (60%)
    ),
];

fn q376_steady_cond(ctx: &MidQuestContext) -> i32 {
    if ctx.has(Q376_DICT_INTERMEDIATE) {
        3
    } else if ctx.has(Q376_MYSTERIOUS_BOOK) {
        2
    } else {
        1
    }
}

fn q376_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q376_SOBLING => {
            let who = "Head Researcher Sobling";
            if !ctx.is_started() {
                if ctx.level < Q376_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        who,
                        "Return when you have reached level 51 and can survive inside Giants' Cave.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    who,
                    "Hunt Yintzus, Paliotes, Hamruts, and Kranrots in Giants' Cave for Ancient Parchments. Double-click them to uncover chapters of the Giants' books.",
                    &link(376, "start", "Accept the quest."),
                ));
            }
            let mut actions = Vec::new();
            for &(ev, label, chapters, _) in Q376_BOOKS {
                if has_all_items(ctx, chapters) {
                    actions.push(link(376, ev, &format!("Trade {label}.")));
                }
            }
            actions.push(link(376, "quit", "Quit quest."));
            let note = if ctx.has(Q376_MYSTERIOUS_BOOK) {
                " Take the Mysterious Book to Warehouse Freightman Cliff in Oren Castle Town."
            } else if ctx.has(Q376_DICT_INTERMEDIATE) {
                " You hold the Ancient Language Dictionary: Intermediate Level."
            } else {
                ""
            };
            MidQuestOutcome::html_only(page(
                who,
                &format!(
                    "Bring me any complete five-chapter set of Giants' books for an A-grade armor recipe.{note}"
                ),
                &actions.join("<br>"),
            ))
        }
        Q376_CLIFF => {
            let who = "Warehouse Freightman Cliff";
            if ctx.is_started() && ctx.has(Q376_MYSTERIOUS_BOOK) {
                return MidQuestOutcome::html_only(page(
                    who,
                    "That Mysterious Book contains the key to deeper Giant writings. Let me translate it into an Intermediate Dictionary.",
                    &link(376, "translate_book", "Hand over the Mysterious Book."),
                ));
            }
            MidQuestOutcome::none()
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q376_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q376_MIN_LEVEL => {
            let gives = if !ctx.has(Q376_DICT_BASIC) && !ctx.has(Q376_DICT_INTERMEDIATE) {
                vec![(Q376_DICT_BASIC, 1)]
            } else {
                Vec::new()
            };
            let initial_cond = if ctx.has(Q376_DICT_INTERMEDIATE) {
                3
            } else {
                1
            };
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_owned(), initial_cond.to_string());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), gives, QuestStatus::Started, vars))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                "Head Researcher Sobling",
                "Search the upper passages of Giants' Cave for Ancient Parchments and bring complete five-chapter sets back to me.",
                "",
            ))
        }
        "translate_book"
            if ctx.is_started()
                && ctx.active_npc_talk_id == Q376_CLIFF
                && ctx.has(Q376_MYSTERIOUS_BOOK) =>
        {
            let mut takes = vec![(Q376_MYSTERIOUS_BOOK, 1)];
            if ctx.has(Q376_DICT_BASIC) {
                takes.push((Q376_DICT_BASIC, 1));
            }
            let gives = if ctx.has(Q376_DICT_INTERMEDIATE) {
                Vec::new()
            } else {
                vec![(Q376_DICT_INTERMEDIATE, 1)]
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                takes,
                gives,
                QuestStatus::Started,
                with_cond(ctx, 3),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Warehouse Freightman Cliff",
                "Here is the Ancient Language Dictionary: Intermediate Level. Show it to Head Researcher Sobling.",
                "",
            ))
        }
        "quit" if ctx.is_started() => quit_outcome(
            "Head Researcher Sobling",
            "You have paused your Giants' Cave exploration. Your dictionaries and recovered chapters remain safe.",
            Q376_QUEST_ITEMS,
        ),
        _ => {
            if !ctx.is_started() || ctx.active_npc_talk_id != Q376_SOBLING {
                return MidQuestOutcome::none();
            }
            let Some(&(_, label, chapters, rewards)) =
                Q376_BOOKS.iter().find(|&&(ev, ..)| ev == event)
            else {
                return MidQuestOutcome::none();
            };
            if !has_all_items(ctx, chapters) {
                return MidQuestOutcome::none();
            }
            let recipe_id = pick_equal(rewards, rng());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                take_all_once(chapters),
                vec![(recipe_id, 1)],
                QuestStatus::Started,
                with_cond(ctx, q376_steady_cond(ctx)),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Head Researcher Sobling",
                &format!("Splendid work assembling {label}! Take this recipe."),
                &link(376, "quit", "Quit quest."),
            ))
        }
    }
}

fn q376_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let parchment_chance = match npc_id {
        647 => 60,
        648 => 70,
        649 => 80,
        650 => 90,
        _ => return MidQuestOutcome::none(),
    };
    let mut gives = Vec::new();
    if rng_int(1000, rng()) < parchment_chance {
        gives.push((Q376_ANCIENT_PARCHMENT, 1));
    }
    let got_book = !ctx.has(Q376_MYSTERIOUS_BOOK)
        && !ctx.has(Q376_DICT_INTERMEDIATE)
        && rng_int(1000, rng()) < 2;
    if got_book {
        gives.push((Q376_MYSTERIOUS_BOOK, 1));
    }
    if gives.is_empty() {
        return MidQuestOutcome::none();
    }
    let next_cond = if got_book || ctx.has(Q376_MYSTERIOUS_BOOK) {
        2
    } else if ctx.has(Q376_DICT_INTERMEDIATE) {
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
    .sound(if got_book {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    });
    out
}

// =========================================================================
// Q377: Exploration of Giants Cave, Part 2 (Lv57+, requires Dict 5892)
// https://l2hub.info/c4/quests/377
// NA questname-e.dat defines progress = [1] only.
// Ancient Titan Book (5955) opens via data/ExtractableItems/extractable_items.csv.
// =========================================================================

const Q377_SOBLING: i32 = 8147;
const Q377_MIN_LEVEL: i32 = 57;
const Q377_DICT_INTERMEDIATE: i32 = 5892;
const Q377_ANCIENT_TITAN_BOOK: i32 = 5955;

const Q377_NPCS: &[i32] = &[Q377_SOBLING];
const Q377_KILL_NPCS: &[i32] = &[654, 656, 657, 658];

/// `(event, label, chapters, reward_recipes)`.
const Q377_BOOKS: &[(&str, &str, &[i32], &[i32])] = &[
    (
        "book_sci",
        "Book: Giants Science & Technology (Ch. 1-5)",
        &[5945, 5946, 5947, 5948, 5949],
        &[5336, 5338], // Leather Armor of Nightmare / Majestic Leather Armor (60%)
    ),
    (
        "book_culture",
        "Almanac: Titan Culture (Ch. 1-5)",
        &[5950, 5951, 5952, 5953, 5954],
        &[5420, 5422], // Armor of Nightmare / Majestic Plate Armor (60%)
    ),
];

fn q377_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q377_SOBLING {
        return MidQuestOutcome::none();
    }
    let who = "Head Researcher Sobling";
    if !ctx.is_started() {
        if ctx.level < Q377_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                who,
                "The deeper ruins require level 57 or higher.",
                "",
            ));
        }
        if !ctx.has(Q377_DICT_INTERMEDIATE) {
            return MidQuestOutcome::html_only(page(
                who,
                "Bring me the Ancient Language Dictionary: Intermediate Level from Exploration of Giants Cave, Part 1.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            who,
            "Hunt Lesser Giant Soldiers, Scouts, Mages, and Elders in the deepest halls of Giants' Cave for Ancient Titan Books.",
            &link(377, "start", "Accept the quest."),
        ));
    }
    let mut actions = Vec::new();
    for &(ev, label, chapters, _) in Q377_BOOKS {
        if has_all_items(ctx, chapters) {
            actions.push(link(377, ev, &format!("Trade {label}.")));
        }
    }
    actions.push(link(377, "quit", "Quit quest."));
    MidQuestOutcome::html_only(page(
        who,
        "Double-click Ancient Titan Books to recover chapters of Giants Science & Technology or Titan Culture.",
        &actions.join("<br>"),
    ))
}

fn q377_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let who = "Head Researcher Sobling";
    match event {
        "start"
            if !ctx.is_started()
                && ctx.level >= Q377_MIN_LEVEL
                && ctx.has(Q377_DICT_INTERMEDIATE) =>
        {
            start_outcome(
                who,
                "Explore the lower recesses of Giants' Cave and recover Ancient Titan Books.",
                Vec::new(),
            )
        }
        "quit" if ctx.is_started() => quit_outcome(
            who,
            "You have stopped exploring the deeper ruins. Your dictionary and chapters remain safe.",
            &[],
        ),
        _ => {
            if !ctx.is_started() || ctx.active_npc_talk_id != Q377_SOBLING {
                return MidQuestOutcome::none();
            }
            let Some(&(_, label, chapters, rewards)) =
                Q377_BOOKS.iter().find(|&&(ev, ..)| ev == event)
            else {
                return MidQuestOutcome::none();
            };
            if !has_all_items(ctx, chapters) {
                return MidQuestOutcome::none();
            }
            let recipe_id = pick_equal(rewards, rng());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                take_all_once(chapters),
                vec![(recipe_id, 1)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                who,
                &format!("Remarkable findings in {label}! Accept this recipe."),
                &link(377, "quit", "Quit quest."),
            ))
        }
    }
}

fn q377_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        654 | 656 => 80,
        657 => 100,
        658 => 120,
        _ => return MidQuestOutcome::none(),
    };
    if rng_int(1000, rng()) >= chance {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q377_ANCIENT_TITAN_BOOK, 1)],
        QuestStatus::Started,
        with_cond(ctx, 1),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Public Dispatch Interface
// =========================================================================

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        358 => Some(MidQuestMeta {
            id: 358,
            name: "Illegitimate Child of A Goddess",
            npcs: Q358_NPCS,
            start_npcs: Q358_NPCS,
            kill_npcs: Q358_KILL_NPCS,
            quest_items: Q358_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        372 => Some(MidQuestMeta {
            id: 372,
            name: "Legacy of Insolence",
            npcs: Q372_NPCS,
            start_npcs: Q372_START_NPCS,
            kill_npcs: Q372_KILL_NPCS,
            quest_items: &[],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        375 => Some(MidQuestMeta {
            id: 375,
            name: "Whisper of Dreams, Part 2",
            npcs: Q375_NPCS,
            start_npcs: Q375_NPCS,
            kill_npcs: Q375_KILL_NPCS,
            quest_items: Q375_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        376 => Some(MidQuestMeta {
            id: 376,
            name: "Exploration of Giants Cave, Part 1",
            npcs: Q376_NPCS,
            start_npcs: Q376_START_NPCS,
            kill_npcs: Q376_KILL_NPCS,
            quest_items: Q376_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        377 => Some(MidQuestMeta {
            id: 377,
            name: "Exploration of Giants Cave, Part 2",
            npcs: Q377_NPCS,
            start_npcs: Q377_NPCS,
            kill_npcs: Q377_KILL_NPCS,
            quest_items: &[],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match (id, event) {
        (358, "start" | "finish" | "quit") => MidEventNpcs::One(Q358_OLTLIN),
        (372, "start" | "quit" | "bp_dc" | "bp_tallum" | "bp_nm" | "bp_mj") => {
            MidEventNpcs::One(Q372_WALDERAL)
        }
        (372, "rev_seals") => MidEventNpcs::Many(Q372_REVELATION_NPCS),
        (372, "genealogy") => MidEventNpcs::One(Q372_HOLLY),
        (372, "ancient_epic") => MidEventNpcs::One(Q372_PATRIN),
        (375, "start" | "finish" | "quit") => MidEventNpcs::One(Q375_MANAKIA),
        (376, "start" | "quit" | "book_med" | "book_arch" | "book_golem" | "book_magic") => {
            MidEventNpcs::One(Q376_SOBLING)
        }
        (376, "translate_book") => MidEventNpcs::One(Q376_CLIFF),
        (377, "start" | "quit" | "book_sci" | "book_culture") => MidEventNpcs::One(Q377_SOBLING),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if ctx.is_started() {
        return true;
    }
    match id {
        358 => ctx.level >= Q358_MIN_LEVEL,
        372 => ctx.level >= Q372_MIN_LEVEL,
        375 => ctx.level >= Q375_MIN_LEVEL && ctx.has(Q375_MYSTERIOUS_STONE),
        376 => ctx.level >= Q376_MIN_LEVEL,
        377 => ctx.level >= Q377_MIN_LEVEL && ctx.has(Q377_DICT_INTERMEDIATE),
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match id {
        358 => q358_on_talk(ctx, npc_id),
        372 => q372_on_talk(ctx, npc_id),
        375 => q375_on_talk(ctx, npc_id),
        376 => q376_on_talk(ctx, npc_id),
        377 => q377_on_talk(ctx, npc_id),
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
        358 => q358_on_event(ctx, event, rng),
        372 => q372_on_event(ctx, event, rng),
        375 => q375_on_event(ctx, event, rng),
        376 => q376_on_event(ctx, event, rng),
        377 => q377_on_event(ctx, event, rng),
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
        358 => q358_on_kill(ctx, npc_id, rng),
        372 => q372_on_kill(ctx, npc_id, rng),
        375 => q375_on_kill(ctx, npc_id, rng),
        376 => q376_on_kill(ctx, npc_id, rng),
        377 => q377_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let Some(m) = meta(id) else {
        return MidQuestOutcome::none();
    };
    let mut out = MidQuestOutcome::none();
    out.abandon(m.quest_items);
    out
}

/// Returns the deduplicated catalog of non-quest reward item IDs granted by `id`.
pub fn reward_items(id: i32) -> Vec<i32> {
    let mut items = Vec::new();
    match id {
        358 => items.extend_from_slice(Q358_REWARDS),
        372 => {
            items.push(ADENA_ITEM_ID);
            for &(_, _, bp, gp, hp, br, gr, hr) in Q372_BLUEPRINT_SETS {
                items.extend_from_slice(&[bp, gp, hp, br, gr, hr]);
            }
        }
        375 => items.extend_from_slice(Q375_REWARDS),
        376 => {
            for &(_, _, _, rewards) in Q376_BOOKS {
                items.extend_from_slice(rewards);
            }
        }
        377 => {
            for &(_, _, _, rewards) in Q377_BOOKS {
                items.extend_from_slice(rewards);
            }
        }
        _ => {}
    }
    items.sort_unstable();
    items.dedup();
    items
}

/// Minimum player level required to start `id`.
pub fn min_level(id: i32) -> Option<i32> {
    match id {
        358 => Some(Q358_MIN_LEVEL),
        372 => Some(Q372_MIN_LEVEL),
        375 => Some(Q375_MIN_LEVEL),
        376 => Some(Q376_MIN_LEVEL),
        377 => Some(Q377_MIN_LEVEL),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mid_quest::MidQuestAction;

    fn fixed_rng(val: f64) -> impl FnMut() -> f64 {
        move || val
    }

    fn started_ctx(level: i32, npc: i32, cond: i32) -> MidQuestContext {
        let mut vars = BTreeMap::new();
        vars.insert("cond".to_owned(), cond.to_string());
        MidQuestContext {
            status: QuestStatus::Started,
            variables: vars,
            level,
            active_npc_talk_id: npc,
            quest_adena_rate: 1.0,
            ..Default::default()
        }
    }

    fn assert_cond_in_set(outcome: &MidQuestOutcome, allowed: &[i32]) {
        for action in &outcome.actions {
            if let MidQuestAction::ApplyStep(spec) = action {
                if spec.status == QuestStatus::Started {
                    let c: i32 = spec
                        .variables
                        .get("cond")
                        .expect("started step must set cond")
                        .parse()
                        .expect("numeric cond");
                    assert!(
                        allowed.contains(&c),
                        "cond {c} not in NA C4 allowed set {allowed:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn all_five_quests_expose_valid_meta_and_strict_event_npcs() {
        assert_eq!(IDS, &[358, 372, 375, 376, 377]);
        for &id in IDS {
            let m = meta(id).expect("meta must exist");
            assert_eq!(m.id, id);
            assert!(!m.name.is_empty());
            assert!(!m.npcs.is_empty());
            assert!(!m.start_npcs.is_empty());
            assert!(!m.kill_npcs.is_empty());
            assert!(m.has_on_kill && m.has_on_abort);
        }
        assert_eq!(event_npcs(372, "bp_dc"), MidEventNpcs::One(7844));
        assert_eq!(event_npcs(372, "rev_seals"), MidEventNpcs::Many(&[8001, 7855]));
        assert_eq!(event_npcs(372, "genealogy"), MidEventNpcs::One(7839));
        assert_eq!(event_npcs(372, "ancient_epic"), MidEventNpcs::One(7929));
        assert_eq!(event_npcs(372, "forged"), MidEventNpcs::None);
        assert_eq!(event_npcs(376, "translate_book"), MidEventNpcs::One(7182));
        assert_eq!(event_npcs(376, "book_med"), MidEventNpcs::One(8147));
    }

    #[test]
    fn q358_lifecycle_conds_rewards_and_abort() {
        assert!(!can_talk(358, &MidQuestContext { level: 62, ..Default::default() }));
        assert!(can_talk(358, &MidQuestContext { level: 63, ..Default::default() }));

        let low = MidQuestContext { level: 62, active_npc_talk_id: 7862, ..Default::default() };
        assert!(on_event(358, &low, "start", &mut fixed_rng(0.0)).actions.is_empty());

        let ready_start = MidQuestContext { level: 63, active_npc_talk_id: 7862, ..Default::default() };
        let start = on_event(358, &ready_start, "start", &mut fixed_rng(0.0));
        assert_cond_in_set(&start, &[1, 2]);
        assert!(start.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Started)));

        let mut c = started_ctx(63, 7862, 1);
        c.item_counts.insert(5868, 107);
        // Miss roll at 0.99 on Trives (710/1000) and Falibati (740/1000).
        assert!(on_kill(358, &c, 672, &mut fixed_rng(0.99)).actions.is_empty());
        assert!(on_kill(358, &c, 673, &mut fixed_rng(0.99)).actions.is_empty());
        // Wrong mob ignored.
        assert!(on_kill(358, &c, 624, &mut fixed_rng(0.0)).actions.is_empty());
        // 108th scale advances cond to 2.
        let k = on_kill(358, &c, 673, &mut fixed_rng(0.73));
        assert_cond_in_set(&k, &[1, 2]);
        assert!(k.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.gives == vec![(5868, 1)] && s.variables.get("cond").map(String::as_str) == Some("2")
        )));
        // Refuses early turn-in with 107.
        assert!(on_event(358, &c, "finish", &mut fixed_rng(0.0)).actions.is_empty());
        // Over cap stops dropping.
        c.item_counts.insert(5868, 108);
        assert!(on_kill(358, &c, 672, &mut fixed_rng(0.0)).actions.is_empty());
        // Turn-in hits every recipe in Q358_REWARDS and resets to Created (repeatable).
        for (idx, &expected_recipe) in Q358_REWARDS.iter().enumerate() {
            let roll = (idx as f64 + 0.1) / (Q358_REWARDS.len() as f64);
            let fin = on_event(358, &c, "finish", &mut fixed_rng(roll));
            assert!(fin.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.status == QuestStatus::Created
                        && s.takes == vec![(5868, 108)]
                        && s.gives == vec![(expected_recipe, 1)]
            )));
        }
        // Abort strips 5868.
        let ab = on_abort(358, &c);
        assert!(ab.actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if quest_items == &[5868])));
    }

    #[test]
    fn q372_drops_extractable_sets_and_multi_npc_turn_ins() {
        assert!(!can_talk(372, &MidQuestContext { level: 58, ..Default::default() }));
        assert!(can_talk(372, &MidQuestContext { level: 59, ..Default::default() }));

        let start = on_event(
            372,
            &MidQuestContext { level: 59, active_npc_talk_id: 7844, ..Default::default() },
            "start",
            &mut fixed_rng(0.0),
        );
        assert_cond_in_set(&start, &[1, 2]);

        let c = started_ctx(65, 7844, 1);
        for (mob, expected_papyrus) in [
            (817, 5966),
            (821, 5966),
            (825, 5966),
            (829, 5967),
            (1069, 5968),
            (1062, 5969),
            (1063, 5969),
        ] {
            let k = on_kill(372, &c, mob, &mut fixed_rng(0.0));
            assert_cond_in_set(&k, &[1, 2]);
            assert!(k.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.gives == vec![(expected_papyrus, 1)]
                        && s.variables.get("cond").map(String::as_str) == Some("2")
            )));
        }

        // Walderal blueprint turn-in covers parts, bundle, and all 3 60% recipes.
        let mut bp = started_ctx(65, 7844, 2);
        for &id in Q372_BLUEPRINTS {
            bp.item_counts.insert(id, 1);
        }
        assert!(on_event(372, &bp, "bp_dc", &mut fixed_rng(0.05)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5496, 1)] && s.takes.len() == 13
        )));
        assert!(on_event(372, &bp, "bp_dc", &mut fixed_rng(0.35)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5496, 1), (5508, 1), (5525, 1)]
        )));
        assert!(on_event(372, &bp, "bp_tallum", &mut fixed_rng(0.45)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5370, 1)]
        )));
        assert!(on_event(372, &bp, "bp_nm", &mut fixed_rng(0.65)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5404, 1)]
        )));
        assert!(on_event(372, &bp, "bp_mj", &mut fixed_rng(0.95)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5432, 1)]
        )));
        // Missing one blueprint refuses turn-in.
        bp.item_counts.remove(&6001);
        assert!(on_event(372, &bp, "bp_dc", &mut fixed_rng(0.5)).actions.is_empty());

        // Collector turn-ins (Claudia, Desmond, Holly, Patrin) enforce NPC identity and grant 4,000 Adena + part.
        let mut col = started_ctx(65, 8001, 2);
        for &id in Q372_REVELATION {
            col.item_counts.insert(id, 1);
        }
        assert!(on_event(372, &col, "rev_seals", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5502, 1), (57, 4_000)] && s.takes.len() == 7
        )));
        col.active_npc_talk_id = 7855;
        col.quest_adena_rate = 2.0;
        assert!(on_event(372, &col, "rev_seals", &mut fixed_rng(0.9)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5528, 1), (57, 8_000)]
        )));
        // Wrong NPC blocked even with items.
        col.active_npc_talk_id = 7844;
        assert!(on_event(372, &col, "rev_seals", &mut fixed_rng(0.0)).actions.is_empty());

        let mut holly = started_ctx(65, 7839, 2);
        for &id in Q372_GENEALOGY {
            holly.item_counts.insert(id, 1);
        }
        assert!(on_event(372, &holly, "genealogy", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5496, 1), (57, 4_000)] && s.takes.len() == 5
        )));

        let mut patrin = started_ctx(65, 7929, 2);
        for &id in Q372_ANCIENT_EPIC {
            patrin.item_counts.insert(id, 1);
        }
        assert!(on_event(372, &patrin, "ancient_epic", &mut fixed_rng(0.5)).actions.iter().any(|a| matches!(
            a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5509, 1), (57, 4_000)] && s.takes.len() == 5
        )));

        // Abort preserves tradeable papyri and pages.
        assert!(on_abort(372, &c).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if quest_items.is_empty())));
    }

    #[test]
    fn q375_requires_stone_preserves_it_and_only_emits_cond_1() {
        assert!(!can_talk(375, &MidQuestContext { level: 60, ..Default::default() }));
        let mut eligible = MidQuestContext { level: 59, active_npc_talk_id: 7515, ..Default::default() };
        eligible.item_counts.insert(5887, 1);
        assert!(!can_talk(375, &eligible));
        eligible.level = 60;
        assert!(can_talk(375, &eligible));

        let start = on_event(375, &eligible, "start", &mut fixed_rng(0.0));
        assert_cond_in_set(&start, &[1]);

        let mut c = started_ctx(60, 7515, 1);
        c.item_counts.insert(5887, 1);
        c.item_counts.insert(5888, 99);
        c.item_counts.insert(5889, 99);
        assert!(on_kill(375, &c, 624, &mut fixed_rng(0.95)).actions.is_empty());
        let k_horn = on_kill(375, &c, 629, &mut fixed_rng(0.99));
        assert_cond_in_set(&k_horn, &[1]);
        assert!(k_horn.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5888, 1)])));

        c.item_counts.insert(5888, 100);
        let k_skull = on_kill(375, &c, 624, &mut fixed_rng(0.5));
        assert_cond_in_set(&k_skull, &[1]);
        assert!(k_skull.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5889, 1)])));

        c.item_counts.insert(5889, 100);
        for (idx, &expected) in Q375_REWARDS.iter().enumerate() {
            let roll = (idx as f64 + 0.1) / (Q375_REWARDS.len() as f64);
            let fin = on_event(375, &c, "finish", &mut fixed_rng(roll));
            assert_cond_in_set(&fin, &[1]);
            assert!(fin.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.status == QuestStatus::Started
                        && s.takes == vec![(5888, 100), (5889, 100)]
                        && s.gives == vec![(expected, 1)]
            )));
        }
        // Abort strips horns/skulls while preserving Mysterious Stone (5887).
        assert!(on_abort(375, &c).actions.iter().any(|a| matches!(
            a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&5887) && quest_items.contains(&5888) && quest_items.contains(&5889)
        )));
    }

    #[test]
    fn q376_and_q377_dictionary_progression_conds_and_book_rewards() {
        assert!(!can_talk(376, &MidQuestContext { level: 50, ..Default::default() }));
        assert!(can_talk(376, &MidQuestContext { level: 51, ..Default::default() }));

        let start376 = on_event(
            376,
            &MidQuestContext { level: 51, active_npc_talk_id: 8147, ..Default::default() },
            "start",
            &mut fixed_rng(0.0),
        );
        assert_cond_in_set(&start376, &[1, 2, 3]);
        assert!(start376.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5891, 1)])));

        // Kill drops parchment + Mysterious Book -> cond 2.
        let mut c376 = started_ctx(55, 8147, 1);
        c376.item_counts.insert(5891, 1);
        let drop_both = on_kill(376, &c376, 650, &mut fixed_rng(0.0));
        assert_cond_in_set(&drop_both, &[1, 2, 3]);
        assert!(drop_both.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.gives == vec![(5944, 1), (5890, 1)]
                    && s.variables.get("cond").map(String::as_str) == Some("2")
        )));

        // Cliff translates Mysterious Book (5890) -> Intermediate Dict (5892) and cond 3.
        c376.item_counts.insert(5890, 1);
        c376.active_npc_talk_id = 7182;
        let trans = on_event(376, &c376, "translate_book", &mut fixed_rng(0.0));
        assert_cond_in_set(&trans, &[1, 2, 3]);
        assert!(trans.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.takes == vec![(5890, 1), (5891, 1)]
                    && s.gives == vec![(5892, 1)]
                    && s.variables.get("cond").map(String::as_str) == Some("3")
        )));

        // Sobling trades each Q376 5-chapter set while keeping cond = 3.
        let mut t376 = started_ctx(55, 8147, 3);
        t376.item_counts.insert(5892, 1);
        for &(ev, _, chapters, rewards) in Q376_BOOKS {
            for &ch in chapters {
                t376.item_counts.insert(ch, 1);
            }
            let out = on_event(376, &t376, ev, &mut fixed_rng(0.0));
            assert_cond_in_set(&out, &[1, 2, 3]);
            assert!(out.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.takes.len() == 5
                        && s.gives == vec![(rewards[0], 1)]
                        && s.variables.get("cond").map(String::as_str) == Some("3")
            )));
            for &ch in chapters {
                t376.item_counts.remove(&ch);
            }
        }
        // Abort Q376 strips only 5890 (preserves dictionaries 5891/5892).
        assert!(on_abort(376, &t376).actions.iter().any(|a| matches!(
            a, MidQuestAction::Abandon { quest_items } if quest_items == &[5890]
        )));

        // Q377 requires Lv57 AND Intermediate Dictionary (5892).
        assert!(!can_talk(377, &MidQuestContext { level: 57, ..Default::default() }));
        let mut e377 = MidQuestContext { level: 56, active_npc_talk_id: 8147, ..Default::default() };
        e377.item_counts.insert(5892, 1);
        assert!(!can_talk(377, &e377));
        e377.level = 57;
        assert!(can_talk(377, &e377));

        let start377 = on_event(377, &e377, "start", &mut fixed_rng(0.0));
        assert_cond_in_set(&start377, &[1]);

        let mut c377 = started_ctx(58, 8147, 1);
        c377.item_counts.insert(5892, 1);
        for mob in [654, 656, 657, 658] {
            let k = on_kill(377, &c377, mob, &mut fixed_rng(0.0));
            assert_cond_in_set(&k, &[1]);
            assert!(k.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5955, 1)])));
        }
        for &(ev, _, chapters, rewards) in Q377_BOOKS {
            for &ch in chapters {
                c377.item_counts.insert(ch, 1);
            }
            let out = on_event(377, &c377, ev, &mut fixed_rng(0.99));
            assert_cond_in_set(&out, &[1]);
            assert!(out.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.takes.len() == 5
                        && s.gives == vec![(rewards[1], 1)]
                        && s.variables.get("cond").map(String::as_str) == Some("1")
            )));
            for &ch in chapters {
                c377.item_counts.remove(&ch);
            }
        }
        assert!(on_abort(377, &c377).actions.iter().any(|a| matches!(
            a, MidQuestAction::Abandon { quest_items } if quest_items.is_empty()
        )));
    }

    #[test]
    fn generated_html_is_ascii_balanced_and_c4_clean() {
        let samples = [
            on_talk(358, &MidQuestContext { level: 63, ..Default::default() }, 7862).html.unwrap(),
            on_talk(372, &MidQuestContext { level: 59, ..Default::default() }, 7844).html.unwrap(),
            on_talk(375, &started_ctx(60, 7515, 1), 7515).html.unwrap(),
            on_talk(376, &started_ctx(55, 7182, 2), 7182).html.unwrap_or_default(),
            on_talk(377, &MidQuestContext { level: 57, ..Default::default() }, 8147).html.unwrap(),
        ];
        for h in samples {
            if h.is_empty() {
                continue;
            }
            assert!(h.is_ascii(), "non-ASCII HTML: {h}");
            assert!(!h.contains("<br/>") && !h.contains("<hr/>"), "XHTML tag in: {h}");
            assert!(h.starts_with("<html><body>") && h.ends_with("</body></html>"));
            assert!(h.len() * 2 <= 8_192);
        }
    }
}
