//! Pure-safe Rust repeatable hunting quests for Chronicle 4 (`600-699` series):
//! `Q601`, `Q602`, `Q617`, `Q618`, `Q623`, `Q624`, `Q626`, `Q627`, `Q632`, `Q633`.
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_index, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome,
    MidStepSpec, ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[601, 602, 617, 618, 623, 624, 626, 627, 632, 633];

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

fn with_var(ctx: &MidQuestContext, key: &str, value: &str) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert(key.to_owned(), value.to_owned());
    vars
}

fn accept_quest(title: &str, text: &str) -> MidQuestOutcome {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), "1".to_owned());
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, vars))
        .sound(SOUND_ACCEPT);
    out.with_html(page(title, text, ""))
}

fn finish_reset(
    title: &str,
    text: &str,
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
) -> MidQuestOutcome {
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(takes, gives, exp, sp, QuestStatus::Created, BTreeMap::new()))
        .sound(SOUND_FINISH);
    out.with_html(page(title, text, ""))
}

fn give_capped_drop(
    ctx: &MidQuestContext,
    item_id: i32,
    current: i64,
    cap: i64,
    next_cond: Option<&str>,
) -> MidQuestOutcome {
    if current >= cap {
        return MidQuestOutcome::none();
    }
    let next_count = current + 1;
    let reached = next_count >= cap;
    let vars = if reached {
        if let Some(c) = next_cond {
            with_var(ctx, "cond", c)
        } else {
            ctx.variables.clone()
        }
    } else {
        ctx.variables.clone()
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), vec![(item_id, 1)], 0, 0, QuestStatus::Started, vars))
        .sound(if reached { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

// =========================================================================
// Q601: Watching Eyes (Eye of Argos, 8683)
// =========================================================================

const Q601_NPC: i32 = 8683;
const Q601_ITEM: i32 = 7188;
const Q601_MOBS: &[i32] = &[1306, 1308, 1309, 1310, 1311];
const Q601_MIN_LEVEL: i32 = 71;
const Q601_CAP: i64 = 100;
const Q601_REWARDS: &[(i32, i64, i32, i32)] = &[
    (6699, 90_000, 0, 19),
    (6698, 80_000, 20, 39),
    (6700, 40_000, 40, 49),
    (0, 230_000, 50, 100),
];

fn q601_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q601_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q601_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Eye of Argos",
                "Only warriors of level 71 or higher may take on this vengeance.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "Bring me 100 Proofs of Avenger from the apostles of the Wall of Argos.",
            &link(601, "start", "Accept Watching Eyes."),
        ));
    }
    if ctx.count(Q601_ITEM) >= Q601_CAP {
        return MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "You have gathered the 100 Proofs of Avenger.",
            &link(601, "reward", "Receive your reward."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Eye of Argos",
        &format!("Proof of Avenger: {}/{Q601_CAP}.", ctx.count(Q601_ITEM)),
        &link(601, "quit", "Quit quest."),
    ))
}

fn q601_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q601_MIN_LEVEL => accept_quest(
            "Eye of Argos",
            "Hunt the Wall of Argos monsters and collect 100 Proofs of Avenger.",
        ),
        "reward" if ctx.is_started() && ctx.count(Q601_ITEM) >= Q601_CAP => {
            let roll = rng_int(100, rng());
            let &(item, adena, _, _) = Q601_REWARDS
                .iter()
                .find(|&&(_, _, lo, hi)| roll >= lo && roll <= hi)
                .unwrap_or(&Q601_REWARDS[3]);
            let mut gives = vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))];
            let (exp, sp) = if item != 0 {
                gives.push((item, 5));
                (120_000, 10_000)
            } else {
                (0, 0)
            };
            finish_reset(
                "Eye of Argos",
                "My gaze is avenged. Take your reward.",
                vec![(Q601_ITEM, ctx.count(Q601_ITEM))],
                gives,
                exp,
                sp,
            )
        }
        "quit" if ctx.is_started() => {
            let takes = if ctx.count(Q601_ITEM) > 0 {
                vec![(Q601_ITEM, ctx.count(Q601_ITEM))]
            } else {
                Vec::new()
            };
            finish_reset(
                "Eye of Argos",
                "Return when you are ready to finish the hunt.",
                takes,
                Vec::new(),
                0,
                0,
            )
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q601_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 || !Q601_MOBS.contains(&npc_id) || rng() >= 0.50 {
        return MidQuestOutcome::none();
    }
    give_capped_drop(ctx, Q601_ITEM, ctx.count(Q601_ITEM), Q601_CAP, Some("2"))
}

// =========================================================================
// Q602: Shadow of Light (Eye of Argos, 8683)
// =========================================================================

const Q602_NPC: i32 = 8683;
const Q602_ITEM: i32 = 7189;
const Q602_MOBS: &[i32] = &[1299, 1304];
const Q602_MIN_LEVEL: i32 = 68;
const Q602_CAP: i64 = 100;
const Q602_REWARDS: &[(i32, i64, i64, i64, i32, i32)] = &[
    (6699, 40_000, 120_000, 20_000, 0, 19),
    (6698, 60_000, 110_000, 15_000, 20, 39),
    (6700, 40_000, 150_000, 10_000, 40, 49),
    (0, 100_000, 140_000, 11_250, 50, 100),
];

fn q602_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q602_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q602_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Eye of Argos",
                "Come back once you have reached level 68.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "Collect 100 Eyes of Darkness from the Buffalo and Grendel guardians.",
            &link(602, "start", "Accept Shadow of Light."),
        ));
    }
    if ctx.count(Q602_ITEM) >= Q602_CAP {
        return MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "You have collected all 100 Eyes of Darkness.",
            &link(602, "reward", "Claim your reward."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Eye of Argos",
        &format!("Eye of Darkness: {}/{Q602_CAP}.", ctx.count(Q602_ITEM)),
        &link(602, "quit", "Quit quest."),
    ))
}

fn q602_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q602_MIN_LEVEL => accept_quest(
            "Eye of Argos",
            "Hunt Buffalo and Grendel to gather 100 Eyes of Darkness.",
        ),
        "reward" if ctx.is_started() && ctx.count(Q602_ITEM) >= Q602_CAP => {
            let roll = rng_int(100, rng());
            let &(item, adena, exp, sp, _, _) = Q602_REWARDS
                .iter()
                .find(|&&(_, _, _, _, lo, hi)| roll >= lo && roll <= hi)
                .unwrap_or(&Q602_REWARDS[3]);
            let mut gives = vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))];
            if item != 0 {
                gives.push((item, 3));
            }
            finish_reset(
                "Eye of Argos",
                "The darkness recedes. Take this reward.",
                vec![(Q602_ITEM, ctx.count(Q602_ITEM))],
                gives,
                exp,
                sp,
            )
        }
        "quit" if ctx.is_started() => {
            let takes = if ctx.count(Q602_ITEM) > 0 {
                vec![(Q602_ITEM, ctx.count(Q602_ITEM))]
            } else {
                Vec::new()
            };
            finish_reset("Eye of Argos", "Farewell.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q602_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        1304 => 0.50,
        1299 => 0.45,
        _ => return MidQuestOutcome::none(),
    };
    if rng() >= chance {
        return MidQuestOutcome::none();
    }
    give_capped_drop(ctx, Q602_ITEM, ctx.count(Q602_ITEM), Q602_CAP, Some("2"))
}

// =========================================================================
// Q617: Gather the Flames (Vulcan, 8539)
// =========================================================================

const Q617_NPC: i32 = 8539;
const Q617_ITEM: i32 = 7264;
const Q617_MIN_LEVEL: i32 = 74;
const Q617_COST: i64 = 1_000;
const Q617_MOBS: &[i32] = &[
    1376, 1377, 1378, 1379, 1380, 1381, 1382, 1383, 1384, 1385, 1386, 1387, 1388, 1389, 1390, 1391,
    1392, 1393, 1394, 1395, 1652, 1653, 1654, 1655, 1656, 1657,
];
const Q617_RECIPES_60: &[i32] = &[6881, 6883, 6885, 6887, 6891, 6893, 6895, 6897, 6899, 7580];

fn q617_drop_chance(npc_id: i32) -> Option<f64> {
    let pct = match npc_id {
        1376 | 1377 => 48,
        1378 | 1380 | 1652 => 49,
        1381 | 1383 | 1394 | 1653 => 51,
        1385 | 1386 | 1654 => 52,
        1387 | 1388 | 1655 => 53,
        1389 | 1391 => 55,
        1390 | 1392 | 1395 => 56,
        1657 => 57,
        1393 => 58,
        1379 => 59,
        1382 => 60,
        1384 => 64,
        1656 => 69,
        _ => return None,
    };
    Some(f64::from(pct) / 100.0)
}

fn q617_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q617_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q617_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Vulcan",
                "Only adventurers of level 74 or above can survive the Forge of the Gods.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Vulcan",
            "Bring me 1000 Torches from the Forge of the Gods and I will trade you an S-grade recipe.",
            &link(617, "start", "Accept Gather the Flames."),
        ));
    }
    let torches = ctx.count(Q617_ITEM);
    if torches >= Q617_COST {
        return MidQuestOutcome::html_only(page(
            "Vulcan",
            &format!("You hold {torches} Torches. Trade 1000 for a random S-grade weapon recipe?"),
            &format!(
                "{}<br>{}",
                link(617, "reward", "Trade 1000 Torches."),
                link(617, "quit", "Quit quest."),
            ),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Vulcan",
        &format!("Torches collected: {torches}/{Q617_COST}."),
        &link(617, "quit", "Quit quest."),
    ))
}

fn q617_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q617_MIN_LEVEL => accept_quest(
            "Vulcan",
            "Gather 1000 Torches from the creatures of the Forge of the Gods.",
        ),
        "reward" if ctx.is_started() && ctx.count(Q617_ITEM) >= Q617_COST => {
            let recipe = Q617_RECIPES_60[rng_index(Q617_RECIPES_60.len(), rng())];
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q617_ITEM, Q617_COST)],
                vec![(recipe, 1)],
                0,
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page(
                "Vulcan",
                "Here is your S-grade weapon recipe. Bring more Torches anytime.",
                "",
            ))
        }
        "quit" if ctx.is_started() => {
            let takes = if ctx.count(Q617_ITEM) > 0 {
                vec![(Q617_ITEM, ctx.count(Q617_ITEM))]
            } else {
                Vec::new()
            };
            finish_reset("Vulcan", "Return whenever you crave the fire.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q617_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let Some(chance) = q617_drop_chance(npc_id) else {
        return MidQuestOutcome::none();
    };
    if rng() >= chance {
        return MidQuestOutcome::none();
    }
    let next_count = ctx.count(Q617_ITEM) + 1;
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q617_ITEM, 1)],
        0,
        0,
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(if next_count % Q617_COST == 0 {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    });
    out
}

// =========================================================================
// Q618: Into the Flame (Klein 8540, Hilda 8271)
// =========================================================================

const Q618_KLEIN: i32 = 8540;
const Q618_HILDA: i32 = 8271;
const Q618_VACUALITE_ORE: i32 = 7265;
const Q618_VACUALITE: i32 = 7266;
const Q618_FLOATING_STONE: i32 = 7267;
const Q618_MIN_LEVEL: i32 = 60;
const Q618_ORE_CAP: i64 = 50;
const Q618_MOBS: &[i32] = &[
    1274, 1275, 1276, 1277, 1282, 1283, 1284, 1285, 1290, 1291, 1292, 1293,
];

fn q618_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    let cond = ctx.cond();
    match npc_id {
        Q618_KLEIN => {
            if !ctx.is_started() {
                if ctx.level < Q618_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        "Klein",
                        "Return when you are at least level 60.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    "Klein",
                    "I can grant you a Floating Stone to enter the Hall of Flames, if you forge Vacualite for me.",
                    &link(618, "start", "Accept Into the Flame."),
                ));
            }
            if cond == 4 && ctx.has(Q618_VACUALITE) {
                return MidQuestOutcome::html_only(page(
                    "Klein",
                    "You brought the Vacualite!",
                    &link(618, "finish", "Exchange for Floating Stone."),
                ));
            }
            MidQuestOutcome::html_only(page(
                "Klein",
                "Speak with Blacksmith Hilda in Goddard to prepare the Vacualite.",
                &link(618, "quit", "Quit quest."),
            ))
        }
        Q618_HILDA if ctx.is_started() => {
            if cond == 1 {
                return MidQuestOutcome::html_only(page(
                    "Hilda",
                    "Gather 50 Vacualite Ores from the beasts of the Garden of Beasts.",
                    &link(618, "hilda_accept", "I will gather the ores."),
                ));
            }
            if cond == 3 && ctx.count(Q618_VACUALITE_ORE) >= Q618_ORE_CAP {
                return MidQuestOutcome::html_only(page(
                    "Hilda",
                    "You have all 50 Vacualite Ores. Shall I refine them?",
                    &link(618, "refine", "Refine into Vacualite."),
                ));
            }
            MidQuestOutcome::html_only(page(
                "Hilda",
                &format!("Vacualite Ore: {}/{Q618_ORE_CAP}.", ctx.count(Q618_VACUALITE_ORE)),
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q618_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q618_MIN_LEVEL => {
            accept_quest("Klein", "Seek out Blacksmith Hilda in Goddard Town.")
        }
        "hilda_accept" if ctx.is_started() && cond == 1 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_var(ctx, "cond", "2"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Hilda", "Bring me 50 Vacualite Ores.", ""))
        }
        "refine"
            if ctx.is_started() && cond == 3 && ctx.count(Q618_VACUALITE_ORE) >= Q618_ORE_CAP =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q618_VACUALITE_ORE, ctx.count(Q618_VACUALITE_ORE))],
                vec![(Q618_VACUALITE, 1)],
                0,
                0,
                QuestStatus::Started,
                with_var(ctx, "cond", "4"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Hilda", "Take this Vacualite back to Klein.", ""))
        }
        "finish" if ctx.is_started() && cond == 4 && ctx.has(Q618_VACUALITE) => finish_reset(
            "Klein",
            "Here is your Floating Stone.",
            vec![(Q618_VACUALITE, 1)],
            vec![(Q618_FLOATING_STONE, 1)],
            0,
            0,
        ),
        "quit" if ctx.is_started() => {
            let mut takes = Vec::new();
            if ctx.count(Q618_VACUALITE_ORE) > 0 {
                takes.push((Q618_VACUALITE_ORE, ctx.count(Q618_VACUALITE_ORE)));
            }
            if ctx.count(Q618_VACUALITE) > 0 {
                takes.push((Q618_VACUALITE, ctx.count(Q618_VACUALITE)));
            }
            finish_reset("Klein", "Farewell.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q618_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 2 || !Q618_MOBS.contains(&npc_id) || rng() >= 0.50 {
        return MidQuestOutcome::none();
    }
    give_capped_drop(
        ctx,
        Q618_VACUALITE_ORE,
        ctx.count(Q618_VACUALITE_ORE),
        Q618_ORE_CAP,
        Some("3"),
    )
}

// =========================================================================
// Q623: The Finest Food (Jeremy, 8521)
// =========================================================================

const Q623_NPC: i32 = 8521;
const Q623_LEAF: i32 = 7199;
const Q623_MEAT: i32 = 7200;
const Q623_HORN: i32 = 7201;
const Q623_MOBS: &[i32] = &[1315, 1316, 1318];
const Q623_MIN_LEVEL: i32 = 71;
const Q623_CAP: i64 = 100;
const Q623_REWARDS: &[(i32, i64, i32, i32)] = &[
    (6849, 25_000, 0, 11),
    (6847, 65_000, 12, 23),
    (6851, 25_000, 24, 33),
    (0, 73_000, 34, 100),
];

fn q623_done(ctx: &MidQuestContext) -> bool {
    ctx.count(Q623_LEAF) >= Q623_CAP
        && ctx.count(Q623_MEAT) >= Q623_CAP
        && ctx.count(Q623_HORN) >= Q623_CAP
}

fn q623_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q623_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q623_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Jeremy",
                "This task requires level 71 or higher.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Jeremy",
            "Bring me 100 Leaves of Flava, 100 Buffalo Meats, and 100 Antelope Horns.",
            &link(623, "start", "Accept The Finest Food."),
        ));
    }
    if q623_done(ctx) {
        return MidQuestOutcome::html_only(page(
            "Jeremy",
            "Wonderful! Hand over those ingredients.",
            &link(623, "reward", "Turn in ingredients."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Jeremy",
        &format!(
            "Leaf: {}/{Q623_CAP}, Meat: {}/{Q623_CAP}, Horn: {}/{Q623_CAP}.",
            ctx.count(Q623_LEAF),
            ctx.count(Q623_MEAT),
            ctx.count(Q623_HORN),
        ),
        &link(623, "quit", "Quit quest."),
    ))
}

fn q623_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q623_MIN_LEVEL => {
            accept_quest("Jeremy", "Gather 100 of each Hot Springs ingredient.")
        }
        "reward" if ctx.is_started() && q623_done(ctx) => {
            let roll = rng_int(100, rng());
            let &(item, adena, _, _) = Q623_REWARDS
                .iter()
                .find(|&&(_, _, lo, hi)| roll >= lo && roll <= hi)
                .unwrap_or(&Q623_REWARDS[3]);
            let mut gives = vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))];
            if item != 0 {
                gives.push((item, 1));
            }
            finish_reset(
                "Jeremy",
                "Magnificent! Enjoy your reward.",
                vec![
                    (Q623_LEAF, ctx.count(Q623_LEAF)),
                    (Q623_MEAT, ctx.count(Q623_MEAT)),
                    (Q623_HORN, ctx.count(Q623_HORN)),
                ],
                gives,
                230_000,
                18_250,
            )
        }
        "quit" if ctx.is_started() => {
            let mut takes = Vec::new();
            for iid in [Q623_LEAF, Q623_MEAT, Q623_HORN] {
                if ctx.count(iid) > 0 {
                    takes.push((iid, ctx.count(iid)));
                }
            }
            finish_reset("Jeremy", "Maybe another time.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q623_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 || rng() >= 0.99 {
        return MidQuestOutcome::none();
    }
    let item_id = match npc_id {
        1315 => Q623_MEAT,
        1316 => Q623_LEAF,
        1318 => Q623_HORN,
        _ => return MidQuestOutcome::none(),
    };
    let cur = ctx.count(item_id);
    if cur >= Q623_CAP {
        return MidQuestOutcome::none();
    }
    let leaf_after = ctx.count(Q623_LEAF) + i64::from(item_id == Q623_LEAF);
    let meat_after = ctx.count(Q623_MEAT) + i64::from(item_id == Q623_MEAT);
    let horn_after = ctx.count(Q623_HORN) + i64::from(item_id == Q623_HORN);
    let all_done = leaf_after >= Q623_CAP && meat_after >= Q623_CAP && horn_after >= Q623_CAP;
    let vars = if all_done {
        with_var(ctx, "cond", "2")
    } else {
        ctx.variables.clone()
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), vec![(item_id, 1)], 0, 0, QuestStatus::Started, vars))
        .sound(if all_done { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

// =========================================================================
// Q624: The Finest Ingredients - Part 1 (Jeremy, 8521)
// =========================================================================

const Q624_NPC: i32 = 8521;
const Q624_TRUNK: i32 = 7202;
const Q624_FOOT: i32 = 7203;
const Q624_SPICE: i32 = 7204;
const Q624_SAUCE: i32 = 7205;
const Q624_CRYOLITE: i32 = 7080;
const Q624_MOBS: &[i32] = &[1314, 1317, 1319, 1321];
const Q624_MIN_LEVEL: i32 = 73;
const Q624_CAP: i64 = 50;

fn q624_done(ctx: &MidQuestContext) -> bool {
    ctx.count(Q624_TRUNK) >= Q624_CAP
        && ctx.count(Q624_FOOT) >= Q624_CAP
        && ctx.count(Q624_SPICE) >= Q624_CAP
}

fn q624_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q624_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q624_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Jeremy",
                "Come back at level 73 or higher.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Jeremy",
            "Gather 50 Trunks of Nepenthes, 50 Feet of Bandersnatchling, and 50 Secret Spices.",
            &link(624, "start", "Accept The Finest Ingredients - Part 1."),
        ));
    }
    if q624_done(ctx) {
        return MidQuestOutcome::html_only(page(
            "Jeremy",
            "Perfect! Let me prepare the Soy Sauce Jar and Cryolite.",
            &link(624, "reward", "Receive Soy Sauce Jar and Cryolite."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Jeremy",
        &format!(
            "Trunk: {}/{Q624_CAP}, Foot: {}/{Q624_CAP}, Spice: {}/{Q624_CAP}.",
            ctx.count(Q624_TRUNK),
            ctx.count(Q624_FOOT),
            ctx.count(Q624_SPICE),
        ),
        &link(624, "quit", "Quit quest."),
    ))
}

fn q624_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q624_MIN_LEVEL => {
            accept_quest("Jeremy", "Bring back 50 of each rare Hot Springs ingredient.")
        }
        "reward" if ctx.is_started() && q624_done(ctx) => finish_reset(
            "Jeremy",
            "Here are your Soy Sauce Jar and Cryolite.",
            vec![
                (Q624_TRUNK, ctx.count(Q624_TRUNK)),
                (Q624_FOOT, ctx.count(Q624_FOOT)),
                (Q624_SPICE, ctx.count(Q624_SPICE)),
            ],
            vec![(Q624_SAUCE, 1), (Q624_CRYOLITE, 1)],
            0,
            0,
        ),
        "quit" if ctx.is_started() => {
            let mut takes = Vec::new();
            for iid in [Q624_TRUNK, Q624_FOOT, Q624_SPICE] {
                if ctx.count(iid) > 0 {
                    takes.push((iid, ctx.count(iid)));
                }
            }
            finish_reset("Jeremy", "Return anytime.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q624_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let item_id = match npc_id {
        1321 | 1317 => Q624_SPICE,
        1314 => Q624_FOOT,
        1319 => Q624_TRUNK,
        _ => return MidQuestOutcome::none(),
    };
    let cur = ctx.count(item_id);
    if cur >= Q624_CAP {
        return MidQuestOutcome::none();
    }
    let trunk_after = ctx.count(Q624_TRUNK) + i64::from(item_id == Q624_TRUNK);
    let foot_after = ctx.count(Q624_FOOT) + i64::from(item_id == Q624_FOOT);
    let spice_after = ctx.count(Q624_SPICE) + i64::from(item_id == Q624_SPICE);
    let all_done = trunk_after >= Q624_CAP && foot_after >= Q624_CAP && spice_after >= Q624_CAP;
    let vars = if all_done {
        with_var(ctx, "cond", "3")
    } else {
        ctx.variables.clone()
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), vec![(item_id, 1)], 0, 0, QuestStatus::Started, vars))
        .sound(if all_done { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

// =========================================================================
// Q626: A Dark Twilight (Hierarch, 8517)
// =========================================================================

const Q626_NPC: i32 = 8517;
const Q626_ITEM: i32 = 7169;
const Q626_MIN_LEVEL: i32 = 60;
const Q626_CAP: i64 = 300;
const Q626_MOBS: &[i32] = &[
    1520, 1521, 1522, 1523, 1524, 1525, 1526, 1527, 1528, 1529, 1530, 1531, 1532, 1533, 1534, 1535,
    1536, 1537, 1538, 1539, 1540, 1658,
];

fn q626_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q626_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q626_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Hierarch",
                "Only adventurers of level 60 or higher may tread the Valley of Saints.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Hierarch",
            "Collect 300 vials of Blood of Saint from the fallen angels of the Valley of Saints.",
            &link(626, "start", "Accept A Dark Twilight."),
        ));
    }
    if ctx.count(Q626_ITEM) >= Q626_CAP {
        return MidQuestOutcome::html_only(page(
            "Hierarch",
            "Choose your reward for the 300 Blood of Saint:",
            &format!(
                "{}<br>{}",
                link(626, "reward_exp", "Receive EXP and SP."),
                link(626, "reward_adena", "Receive 100,000 Adena."),
            ),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Hierarch",
        &format!("Blood of Saint: {}/{Q626_CAP}.", ctx.count(Q626_ITEM)),
        &link(626, "quit", "Quit quest."),
    ))
}

fn q626_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q626_MIN_LEVEL => {
            accept_quest("Hierarch", "Gather 300 Blood of Saint in the Valley of Saints.")
        }
        "reward_exp" if ctx.is_started() && ctx.count(Q626_ITEM) >= Q626_CAP => finish_reset(
            "Hierarch",
            "May the saints guide your path.",
            vec![(Q626_ITEM, ctx.count(Q626_ITEM))],
            Vec::new(),
            162_773,
            12_500,
        ),
        "reward_adena" if ctx.is_started() && ctx.count(Q626_ITEM) >= Q626_CAP => finish_reset(
            "Hierarch",
            "Take this Adena with my gratitude.",
            vec![(Q626_ITEM, ctx.count(Q626_ITEM))],
            vec![(ADENA_ITEM_ID, ctx.scaled_adena(100_000))],
            0,
            0,
        ),
        "quit" if ctx.is_started() => {
            let takes = if ctx.count(Q626_ITEM) > 0 {
                vec![(Q626_ITEM, ctx.count(Q626_ITEM))]
            } else {
                Vec::new()
            };
            finish_reset("Hierarch", "Farewell.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q626_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 || !Q626_MOBS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    give_capped_drop(ctx, Q626_ITEM, ctx.count(Q626_ITEM), Q626_CAP, Some("2"))
}

// =========================================================================
// Q627: Heart in Search of Power (Mysterious Necromancer 8518, Enfeux 8519)
// =========================================================================

const Q627_NECRO: i32 = 8518;
const Q627_ENFEUX: i32 = 8519;
const Q627_SEAL_OF_LIGHT: i32 = 7170;
const Q627_BEAD: i32 = 7171;
const Q627_GEM_OF_SAINTS: i32 = 7172;
const Q627_MIN_LEVEL: i32 = 60;
const Q627_CAP: i64 = 300;
const Q627_MOBS: &[i32] = Q626_MOBS;

fn q627_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q627_NECRO => {
            if !ctx.is_started() {
                if ctx.level < Q627_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        "Mysterious Necromancer",
                        "Come back when you reach level 60.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    "Mysterious Necromancer",
                    "Collect 300 Beads of Obedience from the Valley of Saints.",
                    &link(627, "start", "Accept Heart in Search of Power."),
                ));
            }
            if ctx.has(Q627_GEM_OF_SAINTS) {
                return MidQuestOutcome::html_only(page(
                    "Mysterious Necromancer",
                    "Choose your reward for the Gem of Saints:",
                    &format!(
                        "{}<br>{}<br>{}<br>{}<br>{}",
                        link(627, "reward_adena", "100,000 Adena"),
                        link(627, "reward_asofe", "13 Asofe"),
                        link(627, "reward_thons", "13 Thons"),
                        link(627, "reward_enria", "6 Enria"),
                        link(627, "reward_mold", "6 Mold Hardener"),
                    ),
                ));
            }
            if ctx.count(Q627_BEAD) >= Q627_CAP {
                return MidQuestOutcome::html_only(page(
                    "Mysterious Necromancer",
                    "Take this Seal of Light to Enfeux to obtain the Gem of Saints.",
                    &link(627, "seal", "Receive Seal of Light."),
                ));
            }
            MidQuestOutcome::html_only(page(
                "Mysterious Necromancer",
                &format!("Bead of Obedience: {}/{Q627_CAP}.", ctx.count(Q627_BEAD)),
                &link(627, "quit", "Quit quest."),
            ))
        }
        Q627_ENFEUX if ctx.is_started() && ctx.has(Q627_SEAL_OF_LIGHT) => {
            MidQuestOutcome::html_only(page(
                "Enfeux",
                "Offer the Seal of Light to awaken the Gem of Saints?",
                &link(627, "enfeux", "Claim Gem of Saints."),
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q627_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q627_MIN_LEVEL => {
            accept_quest("Mysterious Necromancer", "Gather 300 Beads of Obedience.")
        }
        "seal" if ctx.is_started() && ctx.count(Q627_BEAD) >= Q627_CAP => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q627_BEAD, Q627_CAP)],
                vec![(Q627_SEAL_OF_LIGHT, 1)],
                0,
                0,
                QuestStatus::Started,
                with_var(ctx, "cond", "3"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Mysterious Necromancer",
                "Bring the Seal of Light to Enfeux.",
                "",
            ))
        }
        "enfeux" if ctx.is_started() && ctx.has(Q627_SEAL_OF_LIGHT) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q627_SEAL_OF_LIGHT, 1)],
                vec![(Q627_GEM_OF_SAINTS, 1)],
                0,
                0,
                QuestStatus::Started,
                with_var(ctx, "cond", "4"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Enfeux",
                "Deliver the Gem of Saints to the Mysterious Necromancer.",
                "",
            ))
        }
        "reward_adena" | "reward_asofe" | "reward_thons" | "reward_enria" | "reward_mold"
            if ctx.is_started() && ctx.has(Q627_GEM_OF_SAINTS) =>
        {
            let gives = match event {
                "reward_adena" => vec![(ADENA_ITEM_ID, ctx.scaled_adena(100_000))],
                "reward_asofe" => vec![(4043, 13)],
                "reward_thons" => vec![(4044, 13)],
                "reward_enria" => vec![(4042, 6)],
                _ => vec![(4041, 6)],
            };
            finish_reset(
                "Mysterious Necromancer",
                "Our pact is fulfilled.",
                vec![(Q627_GEM_OF_SAINTS, 1)],
                gives,
                0,
                0,
            )
        }
        "quit" if ctx.is_started() => {
            let mut takes = Vec::new();
            for iid in [Q627_BEAD, Q627_SEAL_OF_LIGHT, Q627_GEM_OF_SAINTS] {
                if ctx.count(iid) > 0 {
                    takes.push((iid, ctx.count(iid)));
                }
            }
            finish_reset("Mysterious Necromancer", "Begone.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q627_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 || !Q627_MOBS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    give_capped_drop(ctx, Q627_BEAD, ctx.count(Q627_BEAD), Q627_CAP, Some("2"))
}

// =========================================================================
// Q632: Necromancer's Request (Mysterious Wizard, 8522)
// =========================================================================

const Q632_NPC: i32 = 8522;
const Q632_HEART: i32 = 7542;
const Q632_BRAIN: i32 = 7543;
const Q632_MIN_LEVEL: i32 = 63;
const Q632_CAP: i64 = 200;
const Q632_VAMPIRES: &[i32] = &[
    1568, 1569, 1573, 1582, 1585, 1586, 1587, 1588, 1589, 1590, 1591, 1592, 1593, 1594, 1595,
];
const Q632_UNDEADS: &[i32] = &[
    1547, 1548, 1549, 1550, 1551, 1552, 1555, 1556, 1562, 1571, 1576, 1577, 1579,
];
const Q632_ALL_MOBS: &[i32] = &[
    1547, 1548, 1549, 1550, 1551, 1552, 1555, 1556, 1562, 1568, 1569, 1571, 1573, 1576, 1577, 1579,
    1582, 1585, 1586, 1587, 1588, 1589, 1590, 1591, 1592, 1593, 1594, 1595,
];

fn q632_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q632_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q632_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Mysterious Wizard",
                "This task requires level 63 or higher.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Mysterious Wizard",
            "Bring me 200 Vampire's Hearts from the Forest of the Dead for 120,000 Adena.",
            &link(632, "start", "Accept Necromancer's Request."),
        ));
    }
    if ctx.count(Q632_HEART) >= Q632_CAP {
        return MidQuestOutcome::html_only(page(
            "Mysterious Wizard",
            "You have 200 Vampire's Hearts. Exchange them for 120,000 Adena?",
            &format!(
                "{}<br>{}",
                link(632, "reward", "Exchange 200 Vampire's Hearts."),
                link(632, "quit", "Quit quest."),
            ),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Mysterious Wizard",
        &format!("Vampire's Heart: {}/{Q632_CAP}.", ctx.count(Q632_HEART)),
        &link(632, "quit", "Quit quest."),
    ))
}

fn q632_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q632_MIN_LEVEL => accept_quest(
            "Mysterious Wizard",
            "Collect 200 Vampire's Hearts from the Forest of the Dead.",
        ),
        "reward" if ctx.is_started() && ctx.count(Q632_HEART) >= Q632_CAP => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q632_HEART, Q632_CAP)],
                vec![(ADENA_ITEM_ID, ctx.scaled_adena(120_000))],
                0,
                0,
                QuestStatus::Started,
                with_var(ctx, "cond", "1"),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Mysterious Wizard",
                "Take your 120,000 Adena. Bring more whenever you wish.",
                "",
            ))
        }
        "quit" if ctx.is_started() => {
            let mut takes = Vec::new();
            for iid in [Q632_HEART, Q632_BRAIN] {
                if ctx.count(iid) > 0 {
                    takes.push((iid, ctx.count(iid)));
                }
            }
            finish_reset("Mysterious Wizard", "Farewell.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q632_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    if Q632_UNDEADS.contains(&npc_id) {
        if rng() >= 0.33 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(Q632_BRAIN, 1)],
            0,
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ))
        .sound(SOUND_ITEMGET);
        return out;
    }
    if Q632_VAMPIRES.contains(&npc_id) && ctx.cond() == 1 && rng() < 0.50 {
        return give_capped_drop(ctx, Q632_HEART, ctx.count(Q632_HEART), Q632_CAP, Some("2"));
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Q633: In the Forgotten Village (Mina, 8388)
// =========================================================================

const Q633_NPC: i32 = 8388;
const Q633_RIB_BONE: i32 = 7544;
const Q633_LIVER: i32 = 7545;
const Q633_MIN_LEVEL: i32 = 65;
const Q633_CAP: i64 = 200;
const Q633_ALL_MOBS: &[i32] = &[
    1553, 1554, 1557, 1558, 1559, 1560, 1561, 1563, 1564, 1565, 1566, 1567, 1570, 1572, 1574, 1575,
    1578, 1580, 1581, 1583, 1584, 1596, 1597, 1598, 1599, 1600, 1601,
];

fn q633_rib_chance(npc_id: i32) -> Option<f64> {
    let per_mille = match npc_id {
        1557 | 1558 => 328,
        1559 | 1560 => 337,
        1563 => 342,
        1564 => 348,
        1565 => 351,
        1566 | 1567 => 359,
        1572 => 365,
        1574 | 1575 => 383,
        1580 => 385,
        1581 => 395,
        1583 => 397,
        1584 => 401,
        _ => return None,
    };
    Some(f64::from(per_mille) / 1000.0)
}

fn q633_liver_chance(npc_id: i32) -> Option<f64> {
    let per_mille = match npc_id {
        1553 | 1554 => 347,
        1596 => 359,
        1597 => 370,
        1599 => 395,
        1570 => 405,
        1600 => 408,
        1601 => 411,
        1598 => 441,
        1561 => 450,
        1578 => 501,
        _ => return None,
    };
    Some(f64::from(per_mille) / 1000.0)
}

fn q633_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q633_NPC {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q633_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Mina",
                "Only adventurers of level 65 or above should enter the Forgotten Village.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Mina",
            "Collect 200 Rib Bones of a Black Magus for 25,000 Adena and 305,235 EXP.",
            &link(633, "start", "Accept In the Forgotten Village."),
        ));
    }
    if ctx.count(Q633_RIB_BONE) >= Q633_CAP {
        return MidQuestOutcome::html_only(page(
            "Mina",
            "You gathered 200 Rib Bones. Claim your reward?",
            &format!(
                "{}<br>{}",
                link(633, "reward", "Claim 25,000 Adena and EXP."),
                link(633, "quit", "Quit quest."),
            ),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Mina",
        &format!("Rib Bone of a Black Magus: {}/{Q633_CAP}.", ctx.count(Q633_RIB_BONE)),
        &link(633, "quit", "Quit quest."),
    ))
}

fn q633_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q633_MIN_LEVEL => {
            accept_quest("Mina", "Bring me 200 Rib Bones of a Black Magus.")
        }
        "reward" if ctx.is_started() && ctx.count(Q633_RIB_BONE) >= Q633_CAP => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q633_RIB_BONE, Q633_CAP)],
                vec![(ADENA_ITEM_ID, ctx.scaled_adena(25_000))],
                305_235,
                0,
                QuestStatus::Started,
                with_var(ctx, "cond", "1"),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page("Mina", "Thank you. Here is your reward.", ""))
        }
        "quit" if ctx.is_started() => {
            let mut takes = Vec::new();
            for iid in [Q633_RIB_BONE, Q633_LIVER] {
                if ctx.count(iid) > 0 {
                    takes.push((iid, ctx.count(iid)));
                }
            }
            finish_reset("Mina", "Farewell.", takes, Vec::new(), 0, 0)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q633_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    if let Some(chance) = q633_liver_chance(npc_id) {
        if rng() >= chance {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(Q633_LIVER, 1)],
            0,
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ))
        .sound(SOUND_ITEMGET);
        return out;
    }
    if let Some(chance) = q633_rib_chance(npc_id)
        && ctx.cond() == 1
        && rng() < chance
    {
        return give_capped_drop(ctx, Q633_RIB_BONE, ctx.count(Q633_RIB_BONE), Q633_CAP, Some("2"));
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Dispatch
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        627 => vec![ADENA_ITEM_ID, 4041, 4042, 4043, 4044],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    Some(match id {
        601 => MidQuestMeta {
            id: 601,
            name: "Watching Eyes",
            npcs: &[Q601_NPC],
            start_npcs: &[Q601_NPC],
            kill_npcs: Q601_MOBS,
            quest_items: &[Q601_ITEM],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        602 => MidQuestMeta {
            id: 602,
            name: "Shadow of Light",
            npcs: &[Q602_NPC],
            start_npcs: &[Q602_NPC],
            kill_npcs: Q602_MOBS,
            quest_items: &[Q602_ITEM],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        617 => MidQuestMeta {
            id: 617,
            name: "Gather the Flames",
            npcs: &[Q617_NPC],
            start_npcs: &[Q617_NPC],
            kill_npcs: Q617_MOBS,
            quest_items: &[Q617_ITEM],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        618 => MidQuestMeta {
            id: 618,
            name: "Into the Flame",
            npcs: &[Q618_KLEIN, Q618_HILDA],
            start_npcs: &[Q618_KLEIN],
            kill_npcs: Q618_MOBS,
            quest_items: &[Q618_VACUALITE_ORE, Q618_VACUALITE],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        623 => MidQuestMeta {
            id: 623,
            name: "The Finest Food",
            npcs: &[Q623_NPC],
            start_npcs: &[Q623_NPC],
            kill_npcs: Q623_MOBS,
            quest_items: &[Q623_LEAF, Q623_MEAT, Q623_HORN],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        624 => MidQuestMeta {
            id: 624,
            name: "The Finest Ingredients - Part 1",
            npcs: &[Q624_NPC],
            start_npcs: &[Q624_NPC],
            kill_npcs: Q624_MOBS,
            quest_items: &[Q624_TRUNK, Q624_FOOT, Q624_SPICE],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        626 => MidQuestMeta {
            id: 626,
            name: "A Dark Twilight",
            npcs: &[Q626_NPC],
            start_npcs: &[Q626_NPC],
            kill_npcs: Q626_MOBS,
            quest_items: &[Q626_ITEM],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        627 => MidQuestMeta {
            id: 627,
            name: "Heart in Search of Power",
            npcs: &[Q627_NECRO, Q627_ENFEUX],
            start_npcs: &[Q627_NECRO],
            kill_npcs: Q627_MOBS,
            quest_items: &[Q627_BEAD, Q627_SEAL_OF_LIGHT, Q627_GEM_OF_SAINTS],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        632 => MidQuestMeta {
            id: 632,
            name: "Necromancer's Request",
            npcs: &[Q632_NPC],
            start_npcs: &[Q632_NPC],
            kill_npcs: Q632_ALL_MOBS,
            quest_items: &[Q632_HEART, Q632_BRAIN],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        633 => MidQuestMeta {
            id: 633,
            name: "In the Forgotten Village",
            npcs: &[Q633_NPC],
            start_npcs: &[Q633_NPC],
            kill_npcs: Q633_ALL_MOBS,
            quest_items: &[Q633_RIB_BONE, Q633_LIVER],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        },
        _ => return None,
    })
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match (id, event) {
        (601, "start" | "reward" | "quit") => MidEventNpcs::One(Q601_NPC),
        (602, "start" | "reward" | "quit") => MidEventNpcs::One(Q602_NPC),
        (617, "start" | "reward" | "quit") => MidEventNpcs::One(Q617_NPC),
        (618, "start" | "finish" | "quit") => MidEventNpcs::One(Q618_KLEIN),
        (618, "hilda_accept" | "refine") => MidEventNpcs::One(Q618_HILDA),
        (623, "start" | "reward" | "quit") => MidEventNpcs::One(Q623_NPC),
        (624, "start" | "reward" | "quit") => MidEventNpcs::One(Q624_NPC),
        (626, "start" | "reward_exp" | "reward_adena" | "quit") => MidEventNpcs::One(Q626_NPC),
        (
            627,
            "start" | "seal" | "reward_adena" | "reward_asofe" | "reward_thons" | "reward_enria"
            | "reward_mold" | "quit",
        ) => MidEventNpcs::One(Q627_NECRO),
        (627, "enfeux") => MidEventNpcs::One(Q627_ENFEUX),
        (632, "start" | "reward" | "quit") => MidEventNpcs::One(Q632_NPC),
        (633, "start" | "reward" | "quit") => MidEventNpcs::One(Q633_NPC),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if ctx.is_started() {
        return true;
    }
    match id {
        601 => ctx.level >= Q601_MIN_LEVEL,
        602 => ctx.level >= Q602_MIN_LEVEL,
        617 => ctx.level >= Q617_MIN_LEVEL,
        618 => ctx.level >= Q618_MIN_LEVEL,
        623 => ctx.level >= Q623_MIN_LEVEL,
        624 => ctx.level >= Q624_MIN_LEVEL,
        626 => ctx.level >= Q626_MIN_LEVEL,
        627 => ctx.level >= Q627_MIN_LEVEL,
        632 => ctx.level >= Q632_MIN_LEVEL,
        633 => ctx.level >= Q633_MIN_LEVEL,
        _ => false,
    }
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        601 => q601_on_event(ctx, event, rng),
        602 => q602_on_event(ctx, event, rng),
        617 => q617_on_event(ctx, event, rng),
        618 => q618_on_event(ctx, event),
        623 => q623_on_event(ctx, event, rng),
        624 => q624_on_event(ctx, event),
        626 => q626_on_event(ctx, event),
        627 => q627_on_event(ctx, event),
        632 => q632_on_event(ctx, event),
        633 => q633_on_event(ctx, event),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_talk(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    _rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        601 => q601_on_talk(ctx, npc_id),
        602 => q602_on_talk(ctx, npc_id),
        617 => q617_on_talk(ctx, npc_id),
        618 => q618_on_talk(ctx, npc_id),
        623 => q623_on_talk(ctx, npc_id),
        624 => q624_on_talk(ctx, npc_id),
        626 => q626_on_talk(ctx, npc_id),
        627 => q627_on_talk(ctx, npc_id),
        632 => q632_on_talk(ctx, npc_id),
        633 => q633_on_talk(ctx, npc_id),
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
        601 => q601_on_kill(ctx, npc_id, rng),
        602 => q602_on_kill(ctx, npc_id, rng),
        617 => q617_on_kill(ctx, npc_id, rng),
        618 => q618_on_kill(ctx, npc_id, rng),
        623 => q623_on_kill(ctx, npc_id, rng),
        624 => q624_on_kill(ctx, npc_id),
        626 => q626_on_kill(ctx, npc_id),
        627 => q627_on_kill(ctx, npc_id),
        632 => q632_on_kill(ctx, npc_id, rng),
        633 => q633_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(_id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    MidQuestOutcome::none()
}
