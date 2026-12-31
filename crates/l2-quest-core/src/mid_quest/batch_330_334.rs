//! Pure-safe Rust mid-level quests `Q330`, `Q333`, `Q334`.

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_index, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome,
    MidStepSpec, ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[330, 333, 334];

const SOUND_JACKPOT: &str = "ItemSound.quest_jackpot";
const SOUND_FAILED: &str = "ItemSound.quest_failed";

fn step(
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

fn vars_with(ctx: &MidQuestContext, key: &str, value: impl Into<String>) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert(key.to_owned(), value.into());
    vars
}

fn pick(list: &[i32], rng: &mut impl FnMut() -> f64) -> i32 {
    list.get(rng_index(list.len(), rng())).copied().unwrap_or(0)
}

fn any_held(ctx: &MidQuestContext, ids: &[i32]) -> bool {
    ids.iter().any(|&id| ctx.has(id))
}

fn sum_counts(ctx: &MidQuestContext, ids: &[i32]) -> i64 {
    ids.iter()
        .fold(0_i64, |acc, &id| acc.saturating_add(ctx.count(id)))
}

// =========================================================================
// Q330: Adept Of Taste
// =========================================================================

mod q330 {
    use super::*;

    pub const MIRIEN: i32 = 7469;
    pub const JONAS: i32 = 7461;
    pub const SONIA: i32 = 7062;
    pub const JAYCUBS: i32 = 7073;
    pub const PANOS: i32 = 7078;
    pub const GLYVKAS: i32 = 7067;
    pub const ROLANT: i32 = 7069;

    const LIST: i32 = 1420;
    const SONIA_BOOK: i32 = 1421;
    const RED_ROOT: i32 = 1422;
    const WHITE_ROOT: i32 = 1423;
    const RED_SAP: i32 = 1424;
    const WHITE_SAP: i32 = 1425;
    const JAYCUBS_BOOK: i32 = 1426;
    const NECTAR: i32 = 1427;
    const JELLY: i32 = 1428;
    const HONEY: i32 = 1429;
    const GOLDEN_HONEY: i32 = 1430;
    const PANOS_CONTRACT: i32 = 1431;
    const AMULET: i32 = 1432;
    const POTATO: i32 = 1433;
    const GLYVKAS_BOOK: i32 = 1434;
    const GREEN_MOSS: i32 = 1435;
    const BROWN_MOSS: i32 = 1436;
    const GREEN_BUNDLE: i32 = 1437;
    const BROWN_BUNDLE: i32 = 1438;
    const ROLANT_BOOK: i32 = 1439;
    const EYE_BODY: i32 = 1440;
    const EYE_MEAT: i32 = 1441;

    const DISHES: [i32; 5] = [1442, 1443, 1444, 1445, 1446];
    const REVIEWS: [i32; 5] = [1447, 1448, 1449, 1450, 1451];
    const COOK_TAKES: [i32; 8] = [
        RED_SAP,
        WHITE_SAP,
        HONEY,
        GOLDEN_HONEY,
        POTATO,
        GREEN_BUNDLE,
        BROWN_BUNDLE,
        EYE_MEAT,
    ];
    const SPECIALS: [i32; 3] = [WHITE_SAP, GOLDEN_HONEY, BROWN_BUNDLE];
    const INGREDIENTS: [i32; 8] = [
        RED_SAP,
        HONEY,
        POTATO,
        GREEN_BUNDLE,
        EYE_MEAT,
        WHITE_SAP,
        GOLDEN_HONEY,
        BROWN_BUNDLE,
    ];

    pub const META: MidQuestMeta = MidQuestMeta {
        id: 330,
        name: "Adept Of Taste",
        npcs: &[MIRIEN, JONAS, SONIA, JAYCUBS, PANOS, GLYVKAS, ROLANT],
        start_npcs: &[MIRIEN],
        kill_npcs: &[147, 154, 155, 156, 204, 223, 226, 228, 229, 265, 266],
        quest_items: &[
            1420, 1421, 1422, 1423, 1424, 1425, 1426, 1427, 1428, 1429, 1430, 1431, 1432, 1433,
            1434, 1435, 1436, 1437, 1438, 1439, 1440, 1441, 1442, 1443, 1444, 1445, 1446, 1447,
            1448, 1449, 1450, 1451,
        ],
        quest_spawns: &[],
        has_on_kill: true,
        has_on_abort: false,
        needs_adena_rate: true,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: false,
        needs_owned_spawns: false,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    };

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        match event {
            "start" => MidEventNpcs::One(MIRIEN),
            "sonia" => MidEventNpcs::One(SONIA),
            "jaycubs" => MidEventNpcs::One(JAYCUBS),
            "glyvkas" => MidEventNpcs::One(GLYVKAS),
            _ => MidEventNpcs::None,
        }
    }

    fn review_pay(review_id: i32) -> (i64, i32, i64) {
        match review_id {
            1447 => (7500, 0, 6000),
            1448 => (9000, 0, 7000),
            1449 => (5800, 1455, 9000),
            1450 => (6800, 1456, 10500),
            1451 => (7800, 1457, 12000),
            _ => (0, 0, 0),
        }
    }

    fn cook(ctx: &MidQuestContext, rng: &mut impl FnMut() -> f64) -> MidQuestOutcome {
        let special = sum_counts(ctx, &SPECIALS);
        let upgraded = rng_int(10, rng()) < 1;
        let tier_raw = special.saturating_add(if upgraded { 1 } else { 0 });
        let tier = tier_raw.clamp(0, 4) as usize;
        let dish = DISHES.get(tier).copied().unwrap_or(1446);
        let mut takes = vec![(LIST, 1)];
        for &id in &COOK_TAKES {
            let n = ctx.count(id).min(1);
            if n > 0 {
                takes.push((id, n));
            }
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step(
            takes,
            vec![(dish, 1)],
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ));
        out.sound(if tier == 4 {
            SOUND_JACKPOT
        } else {
            SOUND_MIDDLE
        });
        let text = if upgraded {
            "A dish comes off the fire - better than promised!"
        } else {
            "A dish comes off the fire."
        };
        out.with_html(page("Mirien", text, ""))
    }

    pub fn on_talk(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            if npc_id != MIRIEN {
                return MidQuestOutcome::none();
            }
            if ctx.level < 24 {
                return MidQuestOutcome::html_only(page(
                    "Mirien",
                    "Cooking is not a game for children. Come back when you are level 24.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Mirien",
                "Chef Jonas needs market ingredients for his famous steaks. Visit Sonia, Jacob, Pano, Glyvka and Rollant - each supplies one ingredient. Bring me five and I will cook.",
                &link(330, "start", "Accept."),
            ));
        }

        if ctx.cond() == 0 {
            return MidQuestOutcome::none();
        }
        let ing = sum_counts(ctx, &INGREDIENTS);
        let has_list = ctx.has(LIST);
        let dishes = sum_counts(ctx, &DISHES);
        let reviews = sum_counts(ctx, &REVIEWS);

        if npc_id == MIRIEN {
            if has_list && ing < 5 {
                return MidQuestOutcome::html_only(page(
                    "Mirien",
                    "Five ingredients, then we cook. Red sap or white sap, honey or golden honey, Dionian potato, a moss bundle, and monster eye meat.",
                    "",
                ));
            }
            if has_list && ing >= 5 {
                return cook(ctx, rng);
            }
            if !has_list && ing == 0 && dishes > 0 && reviews == 0 {
                return MidQuestOutcome::html_only(page(
                    "Mirien",
                    "The dish is done - take it to Chef Jonas himself and hear his review.",
                    "",
                ));
            }
            if !has_list && ing == 0 && dishes == 0 && reviews > 0 {
                if let Some(review) = REVIEWS.iter().copied().find(|&id| ctx.has(id)) {
                    let (fee, extra, exp) = review_pay(review);
                    let mut gives = vec![(ADENA_ITEM_ID, ctx.scaled_adena(fee))];
                    if extra != 0 {
                        gives.push((extra, 1));
                    }
                    let mut takes = vec![(review, 1)];
                    for id in 1420..=1451 {
                        if id != review {
                            let n = ctx.count(id);
                            if n > 0 {
                                takes.push((id, n));
                            }
                        }
                    }
                    let mut out = MidQuestOutcome::none();
                    out.apply_step(step(
                        takes,
                        gives,
                        exp,
                        QuestStatus::Created,
                        BTreeMap::new(),
                    ));
                    out.sound(SOUND_FINISH);
                    return out.with_html(page(
                        "Mirien",
                        "Jonas was delighted with the dish. Here is your payment - and a recipe to keep.",
                        "",
                    ));
                }
            }
            return MidQuestOutcome::html_only(page("Mirien", "Five ingredients first.", ""));
        }

        if npc_id == JONAS {
            if has_list {
                return MidQuestOutcome::html_only(page(
                    "Chef Jonas",
                    "Mirien is cooking for me? Good. I am waiting for the result.",
                    "",
                ));
            }
            if !has_list && ing == 0 && dishes > 0 && reviews == 0 {
                if let Some((dish, review)) = DISHES
                    .iter()
                    .copied()
                    .zip(REVIEWS.iter().copied())
                    .find(|&(d, _)| ctx.has(d))
                {
                    let mut out = MidQuestOutcome::none();
                    out.apply_step(step(
                        vec![(dish, 1)],
                        vec![(review, 1)],
                        0,
                        QuestStatus::Started,
                        ctx.variables.clone(),
                    ));
                    return out.with_html(page(
                        "Chef Jonas",
                        "Exquisite. Here - write up my review and claim your fee from Mirien.",
                        "",
                    ));
                }
            }
            if !has_list && ing == 0 && dishes == 0 && reviews > 0 {
                return MidQuestOutcome::html_only(page(
                    "Chef Jonas",
                    "My review? Take it to Mirien, she settles the accounts.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page("Chef Jonas", "Nothing for me yet.", ""));
        }

        if npc_id == SONIA && has_list && ing < 5 {
            if !ctx.has(SONIA_BOOK) && !ctx.has(RED_SAP) && !ctx.has(WHITE_SAP) {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(SONIA_BOOK, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                return out.with_html(page(
                    "Trader Sonia",
                    "Mandragora roots grow on the northern roads - take my botany book and gather 40 of either colour.",
                    "",
                ));
            }
            if ctx.has(SONIA_BOOK) && !ctx.has(RED_SAP) && !ctx.has(WHITE_SAP) {
                let red = ctx.count(RED_ROOT);
                let white = ctx.count(WHITE_ROOT);
                if red.saturating_add(white) < 40 {
                    return MidQuestOutcome::html_only(page(
                        "Trader Sonia",
                        "Both kinds of mandragora root, 40 of a colour. Sonia pays nothing for laziness.",
                        "",
                    ));
                }
                if white < 40 {
                    return MidQuestOutcome::html_only(page(
                        "Trader Sonia",
                        "Bring me 40 red roots and the book, and I will press the sap.",
                        &link(330, "sonia", "Hand over the red roots."),
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![
                        (SONIA_BOOK, ctx.count(SONIA_BOOK)),
                        (RED_ROOT, red),
                        (WHITE_ROOT, white),
                    ],
                    vec![(WHITE_SAP, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_MIDDLE);
                return out.with_html(page(
                    "Trader Sonia",
                    "Red and white pressed together - white sap, the finest.",
                    "",
                ));
            }
            if !ctx.has(SONIA_BOOK) && (ctx.has(RED_SAP) || ctx.has(WHITE_SAP)) {
                return MidQuestOutcome::html_only(page(
                    "Trader Sonia",
                    "You already have my sap. Off you go.",
                    "",
                ));
            }
        }

        if npc_id == JAYCUBS && has_list && ing < 5 {
            if !ctx.has(JAYCUBS_BOOK) && !ctx.has(HONEY) && !ctx.has(GOLDEN_HONEY) {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(JAYCUBS_BOOK, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                return out.with_html(page(
                    "Beekeeper Jacob",
                    "Take my insect book and gather 20 nectar and 10 royal jelly from the forest bugs.",
                    "",
                ));
            }
            if ctx.has(JAYCUBS_BOOK) {
                if ctx.count(NECTAR) < 20 {
                    return MidQuestOutcome::html_only(page(
                        "Beekeeper Jacob",
                        "Nectar! 20 jars of it.",
                        "",
                    ));
                }
                if ctx.count(JELLY) < 10 {
                    return MidQuestOutcome::html_only(page(
                        "Beekeeper Jacob",
                        "Nectar enough - now 10 royal jelly, and I will render the honey.",
                        &link(330, "jaycubs", "Render common honey."),
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![
                        (JAYCUBS_BOOK, ctx.count(JAYCUBS_BOOK)),
                        (NECTAR, ctx.count(NECTAR)),
                        (JELLY, ctx.count(JELLY)),
                    ],
                    vec![(GOLDEN_HONEY, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_MIDDLE);
                return out.with_html(page(
                    "Beekeeper Jacob",
                    "Golden honey - the pride of my hives!",
                    "",
                ));
            }
            if ctx.count(HONEY).saturating_add(ctx.count(GOLDEN_HONEY)) == 1 {
                return MidQuestOutcome::html_only(page(
                    "Beekeeper Jacob",
                    "My honey is not for resale. Keep it for the pot.",
                    "",
                ));
            }
        }

        if npc_id == PANOS && has_list && ing < 5 {
            if !ctx.has(PANOS_CONTRACT) && !ctx.has(POTATO) {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(PANOS_CONTRACT, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                return out.with_html(page(
                    "Farmer Pano",
                    "Sign my contract and bring me 30 amulets off the hobgoblins to the west. Then the secret Dionian potato is yours.",
                    "",
                ));
            }
            if ctx.has(PANOS_CONTRACT) {
                if ctx.count(AMULET) < 30 {
                    return MidQuestOutcome::html_only(page(
                        "Farmer Pano",
                        "30 hobgoblin amulets. Count them yourself.",
                        "",
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![
                        (PANOS_CONTRACT, ctx.count(PANOS_CONTRACT)),
                        (AMULET, ctx.count(AMULET)),
                    ],
                    vec![(POTATO, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_MIDDLE);
                return out.with_html(page(
                    "Farmer Pano",
                    "A fine potato. The stew will sing.",
                    "",
                ));
            }
            if ctx.has(POTATO) {
                return MidQuestOutcome::html_only(page(
                    "Farmer Pano",
                    "That potato is already yours, friend.",
                    "",
                ));
            }
        }

        if npc_id == GLYVKAS && has_list && ing < 5 {
            if !ctx.has(GLYVKAS_BOOK) && !ctx.has(GREEN_BUNDLE) && !ctx.has(BROWN_BUNDLE) {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(GLYVKAS_BOOK, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                return out.with_html(page(
                    "Glyvka",
                    "My book knows every moss. Gather 20 green and 20 brown marsh moss for me.",
                    "",
                ));
            }
            if ctx.has(GLYVKAS_BOOK) {
                let green = ctx.count(GREEN_MOSS);
                let brown = ctx.count(BROWN_MOSS);
                if green.saturating_add(brown) < 20 {
                    return MidQuestOutcome::html_only(page(
                        "Glyvka",
                        "The marsh grows both green and brown moss. 20 of each, no less.",
                        "",
                    ));
                }
                if brown < 20 {
                    return MidQuestOutcome::html_only(page(
                        "Glyvka",
                        "Bring the mosses with my book and I will bind a bundle.",
                        &link(330, "glyvkas", "Bind the green bundle."),
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![
                        (GLYVKAS_BOOK, ctx.count(GLYVKAS_BOOK)),
                        (GREEN_MOSS, green),
                        (BROWN_MOSS, brown),
                    ],
                    vec![(BROWN_BUNDLE, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_MIDDLE);
                return out.with_html(page(
                    "Glyvka",
                    "A brown bundle - bitter, but rare.",
                    "",
                ));
            }
            if ctx
                .count(GREEN_BUNDLE)
                .saturating_add(ctx.count(BROWN_BUNDLE))
                == 1
            {
                return MidQuestOutcome::html_only(page(
                    "Glyvka",
                    "One bundle is enough per cook, traveller.",
                    "",
                ));
            }
        }

        if npc_id == ROLANT && has_list && ing < 5 {
            if !ctx.has(ROLANT_BOOK) && !ctx.has(EYE_MEAT) {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(ROLANT_BOOK, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                return out.with_html(page(
                    "Rollant",
                    "Monster eyes, 30 of them, from the fungi of the south. My creature book shows where.",
                    "",
                ));
            }
            if ctx.has(ROLANT_BOOK) {
                if ctx.count(EYE_BODY) < 30 {
                    return MidQuestOutcome::html_only(page(
                        "Rollant",
                        "30 eye bodies. The fungi are plentiful enough.",
                        "",
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![
                        (ROLANT_BOOK, ctx.count(ROLANT_BOOK)),
                        (EYE_BODY, ctx.count(EYE_BODY)),
                    ],
                    vec![(EYE_MEAT, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_MIDDLE);
                return out.with_html(page(
                    "Rollant",
                    "Eye meat - the secret of the steak, eh?",
                    "",
                ));
            }
            if ctx.count(EYE_MEAT) == 1 {
                return MidQuestOutcome::html_only(page(
                    "Rollant",
                    "A single serving of eye meat is all any cook needs.",
                    "",
                ));
            }
        }

        MidQuestOutcome::html_only(page("Mirien", "The kitchen never sleeps.", ""))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if event == "start" {
            if ctx.is_started() || ctx.is_completed() || ctx.level < 24 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                vec![(LIST, 1)],
                0,
                QuestStatus::Started,
                vars_with(ctx, "cond", "1"),
            ));
            out.sound(SOUND_ACCEPT);
            return out.with_html(page(
                "Mirien",
                "The ingredient list is in your hands now. Five ingredients, any five.",
                "",
            ));
        }
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let ing = sum_counts(ctx, &INGREDIENTS);
        if event == "sonia" {
            if !ctx.has(LIST) || ing >= 5 || !ctx.has(SONIA_BOOK) {
                return MidQuestOutcome::none();
            }
            let red = ctx.count(RED_ROOT);
            let white = ctx.count(WHITE_ROOT);
            if red.saturating_add(white) < 40 || red < 40 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                vec![
                    (SONIA_BOOK, ctx.count(SONIA_BOOK)),
                    (RED_ROOT, red),
                    (WHITE_ROOT, white),
                ],
                vec![(RED_SAP, 1)],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            out.sound(SOUND_ITEMGET);
            return out.with_html(page(
                "Trader Sonia",
                "Red mandragora sap - take it and go.",
                "",
            ));
        }
        if event == "jaycubs" {
            if !ctx.has(LIST) || ing >= 5 || !ctx.has(JAYCUBS_BOOK) {
                return MidQuestOutcome::none();
            }
            let nectar = ctx.count(NECTAR);
            let jelly = ctx.count(JELLY);
            if nectar < 20 || jelly < 10 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                vec![
                    (JAYCUBS_BOOK, ctx.count(JAYCUBS_BOOK)),
                    (NECTAR, nectar),
                    (JELLY, jelly),
                ],
                vec![(HONEY, 1)],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            out.sound(SOUND_ITEMGET);
            return out.with_html(page("Beekeeper Jacob", "Plain honey, honest work.", ""));
        }
        if event == "glyvkas" {
            if !ctx.has(LIST) || ing >= 5 || !ctx.has(GLYVKAS_BOOK) {
                return MidQuestOutcome::none();
            }
            let green = ctx.count(GREEN_MOSS);
            let brown = ctx.count(BROWN_MOSS);
            if green.saturating_add(brown) < 20 || green < 20 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                vec![
                    (GLYVKAS_BOOK, ctx.count(GLYVKAS_BOOK)),
                    (GREEN_MOSS, green),
                    (BROWN_MOSS, brown),
                ],
                vec![(GREEN_BUNDLE, 1)],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            out.sound(SOUND_ITEMGET);
            return out.with_html(page("Glyvka", "A green bundle, bound tight.", ""));
        }
        MidQuestOutcome::none()
    }

    fn give_capped(
        ctx: &MidQuestContext,
        item: i32,
        amount: i64,
        middle_at: i64,
    ) -> MidQuestOutcome {
        let held = ctx.count(item);
        let final_amt = amount.min(middle_at.saturating_sub(held));
        if final_amt <= 0 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step(
            Vec::new(),
            vec![(item, final_amt)],
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ));
        out.sound(if held.saturating_add(final_amt) == middle_at {
            SOUND_MIDDLE
        } else {
            SOUND_ITEMGET
        });
        out
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started()
            || ctx.cond() == 0
            || !ctx.has(LIST)
            || sum_counts(ctx, &INGREDIENTS) >= 5
        {
            return MidQuestOutcome::none();
        }
        let roll = rng_int(100, rng());
        match npc_id {
            223 | 154 | 155 | 156 => {
                if !ctx.has(SONIA_BOOK) || ctx.has(RED_SAP) || ctx.has(WHITE_SAP) {
                    return MidQuestOutcome::none();
                }
                let (red_at, white_at) = match npc_id {
                    223 => (67, 93),
                    154 => (74, 92),
                    155 => (80, 91),
                    _ => (90, 90),
                };
                if roll < red_at {
                    give_capped(ctx, RED_ROOT, 1, 40)
                } else if (npc_id == 156 && roll >= 90) || (npc_id != 156 && roll > white_at) {
                    give_capped(ctx, WHITE_ROOT, 1, 40)
                } else {
                    MidQuestOutcome::none()
                }
            }
            226 | 228 => {
                if !ctx.has(GLYVKAS_BOOK) {
                    return MidQuestOutcome::none();
                }
                let green_chance = if npc_id == 226 { 90 } else { 88 };
                if roll < green_chance {
                    give_capped(ctx, GREEN_MOSS, 1, 20)
                } else {
                    give_capped(ctx, BROWN_MOSS, 1, 20)
                }
            }
            147 => {
                if !ctx.has(PANOS_CONTRACT) || ctx.count(AMULET) >= 30 {
                    return MidQuestOutcome::none();
                }
                give_capped(ctx, AMULET, 1, 30)
            }
            204 | 229 => {
                if !ctx.has(JAYCUBS_BOOK) {
                    return MidQuestOutcome::none();
                }
                let nectar_chance = if npc_id == 204 { 80 } else { 92 };
                if roll < nectar_chance {
                    give_capped(ctx, NECTAR, 1, 20)
                } else if npc_id != 204 || roll > 95 {
                    give_capped(ctx, JELLY, 1, 10)
                } else {
                    MidQuestOutcome::none()
                }
            }
            265 => {
                if !ctx.has(ROLANT_BOOK) || ctx.count(EYE_BODY) >= 30 {
                    return MidQuestOutcome::none();
                }
                if roll < 75 || ctx.count(EYE_BODY) == 29 {
                    give_capped(ctx, EYE_BODY, 1, 30)
                } else {
                    give_capped(ctx, EYE_BODY, 2, 30)
                }
            }
            266 => {
                if !ctx.has(ROLANT_BOOK) || ctx.count(EYE_BODY) >= 30 {
                    return MidQuestOutcome::none();
                }
                let ten = rng_int(10, rng());
                if ten < 7 || ctx.count(EYE_BODY) == 29 {
                    give_capped(ctx, EYE_BODY, 1, 30)
                } else {
                    give_capped(ctx, EYE_BODY, 2, 30)
                }
            }
            _ => MidQuestOutcome::none(),
        }
    }
}

// =========================================================================
// Q333: Black Lion Hunt
// =========================================================================

mod q333 {
    use super::*;

    pub const SOPHIA: i32 = 7735;
    pub const REDFOOT: i32 = 7736;
    pub const RUPIO: i32 = 7471;
    pub const UNDIRAS: i32 = 7130;
    pub const LOCKIRIN: i32 = 7531;
    pub const MORGAN: i32 = 7737;

    const MARK: i32 = 1369;
    const CARGO_BOX: i32 = 3440;
    const GUILD_COIN: i32 = 3677;
    const CLAW: i32 = 3675;
    const EYE: i32 = 3676;
    const OPEN_BOX_PRICE: i64 = 650;

    const STATUE_PIECES: [i32; 4] = [3457, 3458, 3459, 3460];
    const TABLET_PIECES: [i32; 4] = [3462, 3463, 3464, 3465];
    const COMPLETE_STATUE: i32 = 3461;
    const COMPLETE_TABLET: i32 = 3466;

    const PRIZE_IDS: [i32; 5] = [735, 1463, 736, 2510, 1061];

    const BOX_TABLE: [(i32, i32); 13] = [
        (21, 3444),
        (41, 3445),
        (61, 3446),
        (74, 3447),
        (86, 3448),
        (98, 3449),
        (99, 3450),
        (109, 3451),
        (119, 3452),
        (123, 3453),
        (127, 3454),
        (131, 3455),
        (132, 3456),
    ];

    const NEWS: [&str; 20] = [
        "Dwarven first elders are searching for scrolls covered in giant hieroglyphs - some secret of giant engineering.",
        "The Dark Elves worship Shilen, and the Abyssal Celebrants gather fragments of her statue from everywhere.",
        "A pet handler called Cooper is said to know how to raise a hatchling as a companion.",
        "Sir Kristof von Ilten in Giran and Sir Tet Nathani in Oren support small clans - for a price.",
        "A society of ancient coin collectors pays dearly for rare coins; ask the dwarf Beo about it.",
        "A fake alchemist near the Ivory Tower sells wishes that sometimes even come true.",
        "A gem called the imperial diamond was stolen from a cargo wagon between Giran and Dion.",
        "Antharas has awakened. A woman called Marquise Antonette is gathering an army that cannot possibly win.",
        "A young chef called Jonas is gathering exotic ingredients for a culinary competition.",
        "Belton, a guard in Giran, makes revenge arrows against Antharas and pays for raw materials.",
        "Grocer Pico in Floran and Grocer Rona in the Dark Forest trade with outlaws.",
        "Farmer Peter in northern Gludio hires mercenaries against Turek Orcs, and old relics surface on his land.",
        "The Aden Trading Guild copies the dwarven trade halls, but the guilds keep losing cargo to raiders.",
        "The Dark Elves worship Shilen, and her stolen temple statues fetch a high price.",
        "Cooper is said to raise hatchlings - baby dragons make fine pets.",
        "Sir Kristof and Sir Tet Nathani back small clans for their own reasons.",
        "The ancient coin collectors want Beo introduced to anyone with a rare coin.",
        "The Ivory Tower alchemist grants wishes - very, very rarely real ones.",
        "Redfoot himself, at your service.",
        "Antharas walks in rumour only, for now. Keep your steel close.",
    ];

    pub const META: MidQuestMeta = MidQuestMeta {
        id: 333,
        name: "Black Lion Hunt",
        npcs: &[SOPHIA, REDFOOT, RUPIO, UNDIRAS, LOCKIRIN, MORGAN],
        start_npcs: &[SOPHIA],
        kill_npcs: &[
            157, 160, 171, 197, 198, 200, 201, 202, 207, 208, 209, 210, 211, 230, 232, 234, 251,
            252, 253, 781, 5151, 5152,
        ],
        quest_items: &[],
        quest_spawns: &[],
        has_on_kill: true,
        has_on_abort: false,
        needs_adena_rate: true,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: false,
        needs_owned_spawns: false,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    };

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        match event {
            "start" | "p1t" | "p2t" | "p3t" | "p4t" | "continue" | "leave" | "exit" => {
                MidEventNpcs::One(SOPHIA)
            }
            "openBox" | "moreHelp" | "news" => MidEventNpcs::One(REDFOOT),
            "assembleStatue" | "assembleTablet" => MidEventNpcs::One(RUPIO),
            "giveStatue" => MidEventNpcs::One(UNDIRAS),
            "giveTablet" => MidEventNpcs::One(LOCKIRIN),
            "giveBox" => MidEventNpcs::One(MORGAN),
            _ => MidEventNpcs::None,
        }
    }

    fn part_proof_item(part: i32) -> i32 {
        match part {
            1 => 3848,
            2 => 3849,
            3 => 3850,
            4 => 3851,
            _ => 0,
        }
    }

    fn part_letter(part: i32) -> i32 {
        match part {
            1 => 3671,
            2 => 3672,
            3 => 3673,
            4 => 3674,
            _ => 0,
        }
    }

    // (wanted_part, allow_drop, proof_percent, box_percent, proof_item)
    fn droplist(npc_id: i32) -> Option<(i32, bool, i32, i32, i32)> {
        match npc_id {
            160 => Some((1, true, 67, 29, 3848)),
            171 => Some((1, true, 76, 31, 3848)),
            197 => Some((1, true, 89, 25, 3848)),
            200 => Some((1, true, 60, 28, 3848)),
            201 => Some((1, true, 70, 29, 3848)),
            202 => Some((1, false, 60, 24, 3848)),
            198 => Some((1, true, 60, 35, 3848)),
            207 => Some((2, true, 69, 29, 3849)),
            208 => Some((2, true, 67, 32, 3849)),
            209 => Some((2, true, 62, 33, 3849)),
            210 => Some((2, true, 78, 23, 3849)),
            211 => Some((2, true, 71, 22, 3849)),
            251 => Some((3, true, 70, 30, 3850)),
            252 => Some((3, true, 67, 28, 3850)),
            253 => Some((3, true, 65, 26, 3850)),
            781 => Some((3, false, 69, 31, 3850)),
            157 => Some((4, true, 66, 32, 3851)),
            230 => Some((4, true, 68, 26, 3851)),
            232 => Some((4, true, 67, 28, 3851)),
            234 => Some((4, true, 69, 32, 3851)),
            _ => None,
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if !ctx.is_started() {
            if npc_id != SOPHIA {
                return MidQuestOutcome::none();
            }
            if ctx.has(MARK) {
                if ctx.level <= 24 {
                    return MidQuestOutcome::html_only(page(
                        "Sophya",
                        "The Black Lion Hunt needs seasoned fighters. Level 25 and the mark of the troop.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    "Sophya",
                    "A brother of the black lions! Our mission is to drive the evil spirits from this area, and our ranks are thin. Fight with us.",
                    &link(333, "start", "Join the fight."),
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Sophya",
                "Mercenary work begins with a test. See Castellan Marcius in Gludin and bring back the mark of the black lions.",
                "",
            ));
        }

        match npc_id {
            SOPHIA => {
                let p = ctx.get_int("part");
                if p == 0 {
                    let actions = format!(
                        "{}<br>{}<br>{}<br>{}<br>{}",
                        link(333, "p1t", "Clean out the undead at the Execution Ground."),
                        link(333, "p2t", "Drive the ol mahum from the Partisan Hideaway."),
                        link(333, "p3t", "Break the delu lizardmen on the southern shore."),
                        link(
                            333,
                            "p4t",
                            "Smash the marsh stakato in the Cruma Marshlands."
                        ),
                        link(333, "exit", "Leave the mercenaries."),
                    );
                    return MidQuestOutcome::html_only(page(
                        "Sophya",
                        "The war with the evil spirits has already started!",
                        &actions,
                    ));
                }
                let proof = part_proof_item(p);
                let held = if proof > 0 { ctx.count(proof) } else { 0 };
                let boxes = ctx.count(CARGO_BOX);
                let mut takes = Vec::new();
                let mut gives = Vec::new();
                let body = if held > 0 {
                    let claws = if held >= 100 {
                        3
                    } else if held >= 50 {
                        2
                    } else if held >= 20 {
                        1
                    } else {
                        0
                    };
                    let gold = 35_i64.saturating_mul(held);
                    gives.push((ADENA_ITEM_ID, ctx.scaled_adena(gold)));
                    takes.push((proof, held));
                    if claws > 0 {
                        gives.push((CLAW, claws));
                    }
                    if claws > 0 {
                        format!(
                            "Sophya pays {gold} gold for your proofs and counts you {claws} lion claw(s)."
                        )
                    } else {
                        format!("Sophya pays {gold} gold for your proofs.")
                    }
                } else if boxes > 0 {
                    "A cargo box? The trading companies would rather not see it again. Redfoot opens boxes, quietly.".to_owned()
                } else {
                    "Back already, without proofs of victory? The battlefield is that way."
                        .to_owned()
                };

                let mut out = MidQuestOutcome::none();
                if !takes.is_empty() || !gives.is_empty() {
                    out.apply_step(step(
                        takes,
                        gives,
                        0,
                        QuestStatus::Started,
                        ctx.variables.clone(),
                    ));
                }
                let actions = format!(
                    "{}<br>{}<br>{}<br>{}<br>{}<br>{}<br>{}",
                    link(333, "p1t", "Execution Ground."),
                    link(333, "p2t", "Partisan Hideaway."),
                    link(333, "p3t", "Southern shore."),
                    link(333, "p4t", "Cruma Marshlands."),
                    link(333, "continue", "Exchange claws for lion eyes."),
                    link(333, "leave", "Step down from this mission."),
                    link(333, "exit", "Leave the mercenaries."),
                );
                out.with_html(page("Sophya", &body, &actions))
            }
            REDFOOT => {
                if ctx.has(CARGO_BOX) {
                    MidQuestOutcome::html_only(page(
                        "Redfoot",
                        &format!(
                            "A trading company cargo box - {OPEN_BOX_PRICE} gold to open it and keep my mouth shut."
                        ),
                        &link(333, "openBox", "Open a cargo box."),
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "Redfoot",
                        "On active duty, are we? I have information, for friends of the troop.",
                        &link(333, "news", "Any useful information?"),
                    ))
                }
            }
            RUPIO => {
                if any_held(ctx, &STATUE_PIECES) || any_held(ctx, &TABLET_PIECES) {
                    let actions = format!(
                        "{}<br>{}",
                        link(333, "assembleStatue", "Restore the statue pieces."),
                        link(333, "assembleTablet", "Restore the tablet fragments."),
                    );
                    MidQuestOutcome::html_only(page(
                        "Blacksmith Rupio",
                        "Relic restoration is my hobby - but a missing piece spoils everything.",
                        &actions,
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "Blacksmith Rupio",
                        "Weapon work keeps my forge busy. Relics are a different trade.",
                        "",
                    ))
                }
            }
            UNDIRAS => {
                if ctx.has(COMPLETE_STATUE) {
                    MidQuestOutcome::html_only(page(
                        "Abyssal Celebrant Undrias",
                        "A statue of Shilen! The temple lost so many. Surrender it and receive a great reward.",
                        &link(333, "giveStatue", "Hand over the statue."),
                    ))
                } else if any_held(ctx, &STATUE_PIECES) {
                    MidQuestOutcome::html_only(page(
                        "Abyssal Celebrant Undrias",
                        "That piece came from a stolen temple statue. Gather the rest and return it complete.",
                        "",
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "Abyssal Celebrant Undrias",
                        "Human hands robbed our goddess. Restored statues are rewarded handsomely.",
                        "",
                    ))
                }
            }
            LOCKIRIN => {
                if ctx.has(COMPLETE_TABLET) {
                    MidQuestOutcome::html_only(page(
                        "First Elder Lockirin",
                        "Titan writing! I will pay any price - the guild federation thanks you.",
                        &link(333, "giveTablet", "Hand over the tablet."),
                    ))
                } else if any_held(ctx, &TABLET_PIECES) {
                    MidQuestOutcome::html_only(page(
                        "First Elder Lockirin",
                        "A single fragment of a titan tablet! Assemble all four and I will thank you greatly.",
                        "",
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "First Elder Lockirin",
                        "Ancient clay tablets are found in the Dion wilds. Bring me one and name no price.",
                        "",
                    ))
                }
            }
            MORGAN => {
                if ctx.has(CARGO_BOX) {
                    MidQuestOutcome::html_only(page(
                        "Guild Member Morgan",
                        "A cargo box from our caravans! The trading company rewards its defenders.",
                        &link(333, "giveBox", "Hand over the cargo box."),
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "Guild Member Morgan",
                        "Our wagons are raided constantly. Recovered cargo is rewarded, with guild coins on top.",
                        "",
                    ))
                }
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if event == "start" {
            if ctx.is_started() || ctx.is_completed() || !ctx.has(MARK) || ctx.level <= 24 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                Vec::new(),
                0,
                QuestStatus::Started,
                vars_with(ctx, "cond", "1"),
            ));
            out.sound(SOUND_ACCEPT);
            return out.with_html(page("Sophya", "Four fronts: choose your battlefield.", ""));
        }
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let p = ctx.get_int("part");
        match event {
            "p1t" | "p2t" | "p3t" | "p4t" => {
                let wanted = match event {
                    "p1t" => 1,
                    "p2t" => 2,
                    "p3t" => 3,
                    _ => 4,
                };
                if p != 0 && p != wanted {
                    return MidQuestOutcome::html_only(page(
                        "Sophya",
                        "Finish the mission in hand before taking another.",
                        "",
                    ));
                }
                let letter = part_letter(wanted);
                let mut gives = Vec::new();
                if !ctx.has(letter) {
                    gives.push((letter, 1));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    gives,
                    0,
                    QuestStatus::Started,
                    vars_with(ctx, "part", wanted.to_string()),
                ));
                out.with_html(page(
                    "Sophya",
                    "The order is written down. Bring back the proofs of victory and they will be paid per piece.",
                    "",
                ))
            }
            "continue" => {
                // Bound per-request exchange iterations so extreme FFI item counts
                // cannot stall the event loop synchronously.
                const MAX_CLAW_SETS: i64 = 10_000;
                let claw_sets = (ctx.count(CLAW) / 10).min(MAX_CLAW_SETS);
                if claw_sets <= 0 {
                    return MidQuestOutcome::html_only(page(
                        "Sophya",
                        "Ten lion claws make one lion eye. Bring me ten.",
                        "",
                    ));
                }
                let eyes_before = ctx.count(EYE);
                let eyes = eyes_before.saturating_add(claw_sets);
                let tier = if eyes > 9 {
                    [4_i64, 400, 30, 200, 50]
                } else if eyes > 4 {
                    [3_i64, 200, 20, 100, 25]
                } else {
                    [3_i64, 100, 20, 50, 20]
                };
                let mut tally: BTreeMap<i32, i64> = BTreeMap::new();
                for _ in 0..claw_sets {
                    let idx = rng_index(PRIZE_IDS.len(), rng());
                    let id = PRIZE_IDS.get(idx).copied().unwrap_or(735);
                    let qty = tier.get(idx).copied().unwrap_or(0);
                    let entry = tally.entry(id).or_insert(0);
                    *entry = entry.saturating_add(qty);
                }
                let mut gives = Vec::with_capacity(1 + tally.len());
                gives.push((EYE, claw_sets));
                for (id, qty) in tally {
                    if qty > 0 {
                        gives.push((id, qty));
                    }
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(CLAW, claw_sets.saturating_mul(10))],
                    gives,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_ITEMGET);
                let text = if eyes_before > 0 {
                    format!(
                        "The mark of the lion's eye - {claw_sets} exchanged, and new supplies issued."
                    )
                } else {
                    "The mark of the lion's eye is awarded to you. New supplies have been issued."
                        .to_owned()
                };
                out.with_html(page("Sophya", &text, ""))
            }
            "leave" => {
                let letter = part_letter(p);
                let mut takes = Vec::new();
                if letter > 0 && ctx.has(letter) {
                    takes.push((letter, 1));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    Vec::new(),
                    0,
                    QuestStatus::Started,
                    vars_with(ctx, "part", "0"),
                ));
                out.with_html(page(
                    "Sophya",
                    "Even a lion needs a break. Rest, or take up a fresh mission.",
                    "",
                ))
            }
            "exit" => {
                let mut takes = Vec::new();
                if ctx.has(MARK) {
                    takes.push((MARK, 1));
                }
                let claws = ctx.count(CLAW);
                if claws > 0 {
                    takes.push((CLAW, claws));
                }
                let eyes = ctx.count(EYE);
                if eyes > 0 {
                    takes.push((EYE, eyes));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    Vec::new(),
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ));
                out.sound(SOUND_FINISH);
                out.with_html(page(
                    "Sophya",
                    "So the black lions lose a brother. Take discharge pay... no, merely our regards. The mark stays with the troop.",
                    "",
                ))
            }
            "news" => {
                let told = ctx.get_int("newsTold");
                if told >= 4 {
                    return MidQuestOutcome::html_only(page(
                        "Redfoot",
                        "No news today. Come by later.",
                        "",
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    Vec::new(),
                    0,
                    QuestStatus::Started,
                    vars_with(ctx, "newsTold", told.saturating_add(1).to_string()),
                ));
                let msg = NEWS
                    .get(rng_index(NEWS.len(), rng()))
                    .copied()
                    .unwrap_or("");
                out.with_html(page("Redfoot", msg, ""))
            }
            "openBox" => {
                if !ctx.has(CARGO_BOX) {
                    return MidQuestOutcome::html_only(page(
                        "Redfoot",
                        "You do not even have a cargo box.",
                        "",
                    ));
                }
                let cost = ctx.scaled_adena(OPEN_BOX_PRICE);
                if ctx.count(ADENA_ITEM_ID) < cost {
                    return MidQuestOutcome::html_only(page(
                        "Redfoot",
                        "That is not enough money! Opening boxes and keeping quiet both cost.",
                        "",
                    ));
                }
                let random = rng_int(162, rng());
                let reward_item = if let Some(&(_, item)) =
                    BOX_TABLE.iter().find(|&&(edge, _)| random < edge)
                {
                    item
                } else if random < 147 {
                    pick(&STATUE_PIECES, rng)
                } else {
                    pick(&TABLET_PIECES, rng)
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(CARGO_BOX, 1), (ADENA_ITEM_ID, cost)],
                    vec![(reward_item, 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_ITEMGET);
                let text = if reward_item == 3450 {
                    "Hmm. Alexandrite - the cat's eye glitters."
                } else {
                    "The box is open - the contents are yours."
                };
                out.with_html(page("Redfoot", text, ""))
            }
            "assembleStatue" | "assembleTablet" => {
                let (pieces, result) = if event == "assembleStatue" {
                    (&STATUE_PIECES, COMPLETE_STATUE)
                } else {
                    (&TABLET_PIECES, COMPLETE_TABLET)
                };
                let held = pieces.iter().filter(|&&id| ctx.has(id)).count();
                if held == 0 {
                    return MidQuestOutcome::html_only(page(
                        "Blacksmith Rupio",
                        "You bring me nothing to restore.",
                        "",
                    ));
                }
                if held < 4 {
                    return MidQuestOutcome::html_only(page(
                        "Blacksmith Rupio",
                        "Not a single piece may be missing.",
                        "",
                    ));
                }
                let success = rng_int(2, rng()) == 1;
                let takes = pieces.iter().map(|&id| (id, 1)).collect();
                let gives = if success {
                    vec![(result, 1)]
                } else {
                    Vec::new()
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    gives,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(if success { SOUND_ITEMGET } else { SOUND_FAILED });
                let text = if success {
                    "It is finished! The joints still show, but it is a beauty."
                } else {
                    "The old relic just crumbled in my hands... forgive me."
                };
                out.with_html(page("Blacksmith Rupio", text, ""))
            }
            "giveStatue" => {
                if !ctx.has(COMPLETE_STATUE) {
                    return MidQuestOutcome::none();
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(COMPLETE_STATUE, 1)],
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(30000))],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page(
                    "Abyssal Celebrant Undrias",
                    "The goddess comes home. Here is the promised reward.",
                    "",
                ))
            }
            "giveTablet" => {
                if !ctx.has(COMPLETE_TABLET) {
                    return MidQuestOutcome::none();
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(COMPLETE_TABLET, 1)],
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(30000))],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page(
                    "First Elder Lockirin",
                    "Titan script at last! The guild federation is in your debt.",
                    "",
                ))
            }
            "giveBox" => {
                if !ctx.has(CARGO_BOX) {
                    return MidQuestOutcome::none();
                }
                let coins = ctx.count(GUILD_COIN);
                let bonus = (coins / 40).min(2);
                let adena_amt = ctx.scaled_adena(1_i64.saturating_add(bonus).saturating_mul(100));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(CARGO_BOX, 1)],
                    vec![(GUILD_COIN, 1), (ADENA_ITEM_ID, adena_amt)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_ITEMGET);
                out.with_html(page(
                    "Guild Member Morgan",
                    "Recovered cargo, and a guild coin for your trouble. Keep the good work up.",
                    "",
                ))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        // Special quest champions: Delu Lizardman Headhunter (5151) grants 4 proofs for part 3;
        // Marsh Stakato Marquess (5152) grants 8 proofs for part 4.
        if let Some((part, proof_item, qty)) = match npc_id {
            5151 => Some((3, 3850, 4)),
            5152 => Some((4, 3851, 8)),
            _ => None,
        } {
            if ctx.get_int("part") != part {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                vec![(proof_item, qty)],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            out.sound(SOUND_ITEMGET);
            return out;
        }
        let Some((wanted, allow, proof_chance, box_chance, proof_item)) = droplist(npc_id) else {
            return MidQuestOutcome::none();
        };
        if !allow || ctx.get_int("part") != wanted {
            return MidQuestOutcome::none();
        }
        let scale = if ctx.level.saturating_sub(ctx.kill_npc_level) > 8 {
            1.0 / 3.0
        } else {
            1.0
        };
        let roll1 = f64::from(rng_int(101, rng()));
        let roll2 = f64::from(rng_int(101, rng()));
        let mut gives = Vec::new();
        if roll1 < f64::from(proof_chance) * scale {
            gives.push((proof_item, 1));
        }
        if roll2 < f64::from(box_chance) * scale {
            gives.push((CARGO_BOX, 1));
        }
        if gives.is_empty() {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step(
            Vec::new(),
            gives,
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ));
        out.sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q334: The Wishing Potion
// =========================================================================

mod q334 {
    use super::*;

    pub const MATILD: i32 = 7738;
    pub const TORAI: i32 = 7557;
    pub const RUPINA: i32 = 7742;
    pub const WISDOM_CHEST: i32 = 7743;

    const SECRET_KEEPER_TREE: i32 = 5139;
    const GRIMA: i32 = 5135;
    const SUCCUBUS: i32 = 5136;
    const GREAT_DEMON_KING: i32 = 5138;
    const SANCHES: i32 = 5153;
    const BONAPARTERIUS: i32 = 5154;
    const RAMSEBALIUS: i32 = 5155;

    const ALCHEMY_TEXT: i32 = 3678;
    const SECRET_BOOK: i32 = 3679;
    const RECIPE_1: i32 = 3680;
    const RECIPE_2: i32 = 3681;
    const MATILDS_ORB: i32 = 3682;
    const FORBIDDEN_LOVE_SCROLL: i32 = 3683;
    const WISH_POTION: i32 = 3467;
    const ANCIENT_CROWN: i32 = 3468;
    const CERTIFICATE_OF_ROYALTY: i32 = 3469;
    const NECKLACE_OF_GRACE: i32 = 931;
    const HEART_OF_PAAGRIO: i32 = 3943;

    const INGREDIENTS: [i32; 8] = [3684, 3685, 3686, 3687, 3688, 3689, 3690, 3691];

    const R1: [i32; 34] = [
        3081, 3076, 3075, 3074, 4917, 3077, 3080, 3079, 3078, 4928, 4931, 4932, 5013, 3067, 3064,
        3061, 3062, 3058, 4206, 3065, 3060, 3063, 4208, 3057, 3059, 3066, 4911, 4918, 3092, 3039,
        4922, 3091, 3093, 3431,
    ];
    const R2: [i32; 34] = [
        3430, 3429, 3073, 3941, 3071, 3069, 3072, 4200, 3068, 3070, 4912, 3100, 3101, 3098, 3094,
        3102, 4913, 3095, 3096, 3097, 3099, 3085, 3086, 3082, 4907, 3088, 4207, 3087, 3084, 3083,
        4929, 4933, 4919, 3045,
    ];
    const R3: [i32; 33] = [
        4923, 4201, 4914, 3942, 3090, 4909, 3089, 4930, 4934, 4920, 3041, 4924, 3114, 3105, 3110,
        3104, 3113, 3103, 4204, 3108, 4926, 3112, 3107, 4205, 3109, 3111, 3106, 4925, 3117, 3115,
        3118, 3116, 4927,
    ];
    const R4: [i32; 4] = [1979, 1980, 2952, 2953];

    const MIN_LEVEL: i32 = 30;
    const MATERIAL_TIME: i32 = 200_000;
    const FAIRY_TIME: i32 = 120_000;
    const CHAIN_TIME: i32 = 600_000;

    pub const META: MidQuestMeta = MidQuestMeta {
        id: 334,
        name: "The Wishing Potion",
        npcs: &[MATILD, TORAI, RUPINA, WISDOM_CHEST],
        start_npcs: &[MATILD],
        kill_npcs: &[
            SECRET_KEEPER_TREE,
            78,
            87,
            88,
            168,
            192,
            193,
            199,
            227,
            248,
            249,
            250,
            SUCCUBUS,
            GRIMA,
            SANCHES,
            BONAPARTERIUS,
            RAMSEBALIUS,
            GREAT_DEMON_KING,
        ],
        quest_items: &[
            3678, 3679, 3680, 3681, 3682, 3684, 3685, 3686, 3687, 3688, 3689, 3690, 3691,
        ],
        quest_spawns: &[
            SUCCUBUS,
            GRIMA,
            RUPINA,
            WISDOM_CHEST,
            SANCHES,
            BONAPARTERIUS,
            RAMSEBALIUS,
            GREAT_DEMON_KING,
        ],
        has_on_kill: true,
        has_on_abort: false,
        needs_adena_rate: true,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: false,
        needs_owned_spawns: true,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    };

    fn droplist(npc_id: i32) -> Option<(i32, i32)> {
        match npc_id {
            199 => Some((3684, 15)),
            78 => Some((3685, 20)),
            250 => Some((3686, 35)),
            227 => Some((3687, 15)),
            168 => Some((3688, 30)),
            87 | 88 => Some((3689, 40)),
            192 | 193 => Some((3690, 50)),
            248 | 249 => Some((3691, 25)),
            _ => None,
        }
    }

    fn exact_ingredients(ctx: &MidQuestContext) -> bool {
        INGREDIENTS.iter().all(|&id| ctx.count(id) == 1)
    }

    fn quest_owned(ctx: &MidQuestContext) -> Vec<(i32, i64)> {
        let mut out = Vec::new();
        for id in [
            ALCHEMY_TEXT,
            SECRET_BOOK,
            RECIPE_1,
            RECIPE_2,
            MATILDS_ORB,
            3684,
            3685,
            3686,
            3687,
            3688,
            3689,
            3690,
            3691,
        ] {
            let n = ctx.count(id);
            if n > 0 {
                out.push((id, n));
            }
        }
        out
    }

    pub fn on_talk(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if npc_id == TORAI {
            if !ctx.is_started() || !ctx.has(FORBIDDEN_LOVE_SCROLL) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                vec![(FORBIDDEN_LOVE_SCROLL, 1)],
                vec![(ADENA_ITEM_ID, ctx.scaled_adena(500_000))],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            return out.with_html(page(
                "Torai",
                "A forbidden love scroll! My thanks - take this and speak of it to no one.",
                "",
            ));
        }

        if npc_id == RUPINA {
            if !ctx.is_started() {
                return MidQuestOutcome::none();
            }
            let has_rupina = ctx.has_owned_spawn(RUPINA);
            let lucky = rng_int(100, rng()) <= 4;
            let gift = if lucky {
                vec![(NECKLACE_OF_GRACE, 1)]
            } else {
                vec![(pick(&R4, rng), 1)]
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                gift,
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            if has_rupina {
                out.despawn_owned(RUPINA);
            }
            let text = if lucky {
                "Take this pendant - it will help you find your soul mate."
            } else {
                "Love is such a lovely thing. Lovers love loving. Love each other!"
            };
            return out.with_html(page("Fairy Rupina", text, ""));
        }

        if npc_id == WISDOM_CHEST {
            if !ctx.is_started() {
                return MidQuestOutcome::none();
            }
            let has_chest = ctx.has_owned_spawn(WISDOM_CHEST);
            let mut gives = vec![
                (pick(&R1, rng), 1),
                (pick(&R2, rng), 1),
                (pick(&R3, rng), 1),
                (4409, 1),
                (4408, 1),
            ];
            if rng_int(3, rng()) == 0 {
                gives.push((HEART_OF_PAAGRIO, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                gives,
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            if has_chest {
                out.despawn_owned(WISDOM_CHEST);
            }
            return out.with_html(page(
                "Chest of Wisdom",
                "(A voice comes out of the chest.) They are magic scrolls that contain the wisdom of sages!",
                "",
            ));
        }

        if ctx.level < MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Alchemist Matild",
                "Many people have their eyes on the secrets of alchemy. You don't look strong enough to protect those secrets. Come back at level 30.",
                "",
            ));
        }

        let cond = ctx.cond();
        if cond == 5 && ctx.has(MATILDS_ORB) {
            let actions = format!(
                "{}<br>{}",
                link(334, "take_potion", "I want the wish potion."),
                link(334, "start", "I will gather the ingredients again."),
            );
            return MidQuestOutcome::html_only(page(
                "Alchemist Matild",
                "Ah, you there! Do you remember? You made a promise to me. Are you here for the wish potion, or will you gather ingredients for another?",
                &actions,
            ));
        }
        if cond == 4 && exact_ingredients(ctx) {
            return MidQuestOutcome::html_only(page(
                "Alchemist Matild",
                "Umm... you have collected all the ingredients. You have done a great job. Shall we start?",
                &link(334, "brew", "Make the wish potion."),
            ));
        }
        if cond == 3 && !exact_ingredients(ctx) {
            return MidQuestOutcome::html_only(page(
                "Alchemist Matild",
                "I'm sorry to say this, but we are still short on ingredients. I can't start the work until every one is here.",
                "",
            ));
        }
        if cond == 2 || (ctx.has(ALCHEMY_TEXT) && ctx.has(SECRET_BOOK)) {
            return MidQuestOutcome::html_only(page(
                "Alchemist Matild",
                "You brought the secret book! But while you were away I spent my last adena on precious ingredients. The recipe is in this book - here, take the two lists and gather what is still missing.",
                &link(334, "recipe", "Take the ingredient lists."),
            ));
        }
        if cond == 1 || (ctx.has(ALCHEMY_TEXT) && !ctx.has(SECRET_BOOK)) {
            return MidQuestOutcome::html_only(page(
                "Alchemist Matild",
                "Is the work of finding the secret book progressing well? Not finished yet? Then hurry, please.",
                "",
            ));
        }
        MidQuestOutcome::html_only(page(
            "Alchemist Matild",
            "For twenty years I have brewed the finest potions, but the wish potion of ancient lore still eludes me. A clue sits hidden in a book. Go, bring it to me.",
            &link(334, "start", "How can I help?"),
        ))
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if event == "start" {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::none();
            }
            let text = ctx.count(ALCHEMY_TEXT);
            let takes = if text > 1 {
                vec![(ALCHEMY_TEXT, text)]
            } else {
                Vec::new()
            };
            let gives = if text == 0 {
                vec![(ALCHEMY_TEXT, 1)]
            } else {
                Vec::new()
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                takes,
                gives,
                0,
                QuestStatus::Started,
                vars_with(ctx, "cond", "1"),
            ));
            out.sound(SOUND_ACCEPT);
            return out.with_html(page(
                "Alchemist Matild",
                "This alchemy textbook tells where the book of secrets is hidden. Find it, and hurry.",
                "",
            ));
        }
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        if event == "recipe" {
            if ctx.has(WISH_POTION) {
                return MidQuestOutcome::html_only(page(
                    "Alchemist Matild",
                    "Huh? You already have a wish potion. What a greedy person - drink that one first.",
                    "",
                ));
            }
            let mut takes = Vec::new();
            let text_count = ctx.count(ALCHEMY_TEXT);
            if text_count > 0 {
                takes.push((ALCHEMY_TEXT, text_count));
            }
            let book_count = ctx.count(SECRET_BOOK);
            if book_count > 0 {
                takes.push((SECRET_BOOK, book_count));
            }
            let mut gives = Vec::new();
            for id in [RECIPE_1, RECIPE_2] {
                let n = ctx.count(id);
                if n >= 2 {
                    takes.push((id, n));
                } else if n == 1 {
                    continue;
                }
                gives.push((id, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                takes,
                gives,
                0,
                QuestStatus::Started,
                vars_with(ctx, "cond", "3"),
            ));
            out.sound(SOUND_ACCEPT);
            let text = if ctx.has(MATILDS_ORB) {
                "OK, just like last time, gather the ingredients written here. No long explanations needed, I hope."
            } else {
                "Done deal! Here is the ingredient list - go and get what is written on it. Please!"
            };
            return out.with_html(page("Alchemist Matild", text, ""));
        }
        if event == "brew" {
            if !exact_ingredients(ctx) {
                return MidQuestOutcome::none();
            }
            let mut gives = Vec::new();
            if !ctx.has(MATILDS_ORB) {
                gives.push((MATILDS_ORB, 1));
            }
            gives.push((WISH_POTION, 1));
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                quest_owned(ctx),
                gives,
                0,
                QuestStatus::Started,
                vars_with(ctx, "cond", "5"),
            ));
            out.sound(SOUND_FINISH);
            return out.with_html(page(
                "Alchemist Matild",
                "The potion is done - Matild's Orb is your proof, and the Wish Potion is yours. Choose your wish when you drink it.",
                "",
            ));
        }
        if event == "take_potion" {
            if ctx.has(WISH_POTION) {
                let actions = format!(
                    "{}<br>{}<br>{}<br>{}",
                    link(334, "wish_love", "Make me loving."),
                    link(334, "wish_riches", "Make me rich."),
                    link(334, "wish_king", "Make me a king."),
                    link(334, "wish_wisdom", "Make me the wisest."),
                );
                return MidQuestOutcome::html_only(page(
                    "Alchemist Matild",
                    "Normally you may ask for one of four wishes. Take a look at the card and choose.",
                    &actions,
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Alchemist Matild",
                "Umm... I am sure you have not made any more wish potion since your last wish...",
                "",
            ));
        }

        let wish = match event {
            "wish_love" => 1,
            "wish_riches" => 2,
            "wish_king" => 3,
            "wish_wisdom" => 4,
            _ => return MidQuestOutcome::none(),
        };
        if !ctx.has(WISH_POTION) {
            return MidQuestOutcome::none();
        }
        let roll = rng_int(100, rng());
        let mut gives = Vec::new();
        let mut out = MidQuestOutcome::none();
        let ceremony = match wish {
            1 => {
                if roll <= 50 {
                    for _ in 0..3 {
                        out.spawn_at_actor(SUCCUBUS, MATERIAL_TIME);
                    }
                } else {
                    out.spawn_at_actor(RUPINA, FAIRY_TIME);
                }
                "Apply blood of crow, shake wing of fairy three times... the ceremony begins..."
            }
            2 => {
                if roll <= 33 {
                    for _ in 0..3 {
                        out.spawn_at_actor(GRIMA, MATERIAL_TIME);
                    }
                } else {
                    gives.push((ADENA_ITEM_ID, ctx.scaled_adena(10_000)));
                }
                "Apply blood of crow, shake leaf of timitran three times... the ceremony begins..."
            }
            3 => {
                if roll <= 33 {
                    gives.push((CERTIFICATE_OF_ROYALTY, 1));
                } else if roll >= 66 {
                    gives.push((ANCIENT_CROWN, 1));
                } else {
                    out.spawn_at_actor(SANCHES, MATERIAL_TIME);
                }
                "Apply blood of crow, put the crown of glory on your head... the ceremony begins..."
            }
            _ => {
                if roll <= 33 {
                    gives.push((pick(&R1, rng), 1));
                    gives.push((pick(&R2, rng), 1));
                    gives.push((pick(&R3, rng), 1));
                    if rng_int(3, rng()) == 0 {
                        gives.push((HEART_OF_PAAGRIO, 1));
                    }
                } else {
                    out.spawn_at_actor(WISDOM_CHEST, FAIRY_TIME);
                }
                "Apply blood of crow, hit your head three times with a sage's staff. Bang! Bang! The ceremony begins..."
            }
        };
        out.apply_step(step(
            vec![(WISH_POTION, 1)],
            gives,
            0,
            QuestStatus::Started,
            vars_with(ctx, "wish", wish.to_string()),
        ));
        out.with_html(page(
            "Alchemist Matild",
            &format!("{ceremony} One! Two! May your dreams come true!"),
            "",
        ))
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let cond = ctx.cond();
        let roll = rng_int(100, rng());
        if npc_id == SECRET_KEEPER_TREE {
            if cond != 1 || ctx.has(SECRET_BOOK) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                vec![(SECRET_BOOK, 1)],
                0,
                QuestStatus::Started,
                vars_with(ctx, "cond", "2"),
            ));
            out.sound(SOUND_ITEMGET);
            return out;
        }
        if cond == 3 {
            if let Some((item, percent)) = droplist(npc_id) {
                if roll <= percent && !ctx.has(item) {
                    let done = INGREDIENTS
                        .iter()
                        .all(|&id| id == item || ctx.count(id) == 1);
                    let vars = if done {
                        vars_with(ctx, "cond", "4")
                    } else {
                        ctx.variables.clone()
                    };
                    let mut out = MidQuestOutcome::none();
                    out.apply_step(step(
                        Vec::new(),
                        vec![(item, 1)],
                        0,
                        QuestStatus::Started,
                        vars,
                    ));
                    out.sound(if done { SOUND_MIDDLE } else { SOUND_ITEMGET });
                    return out;
                }
                return MidQuestOutcome::none();
            }
        }
        if npc_id == SUCCUBUS {
            if roll > 3 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                vec![(FORBIDDEN_LOVE_SCROLL, 1)],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            out.sound(SOUND_ITEMGET);
            return out;
        }
        if npc_id == GRIMA {
            if roll >= 4 {
                return MidQuestOutcome::none();
            }
            let purse = if rng_int(1000, rng()) == 0 {
                100_000_000
            } else {
                900_000
            };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                vec![(ADENA_ITEM_ID, ctx.scaled_adena(purse))],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            out.sound(SOUND_ITEMGET);
            return out;
        }
        if matches!(npc_id, SANCHES | BONAPARTERIUS | RAMSEBALIUS) {
            let successor = match npc_id {
                SANCHES => BONAPARTERIUS,
                BONAPARTERIUS => RAMSEBALIUS,
                _ => GREAT_DEMON_KING,
            };
            let mut out = MidQuestOutcome::none();
            if roll <= 50 {
                out.spawn_at_actor(successor, CHAIN_TIME);
            } else {
                out.apply_step(step(
                    Vec::new(),
                    vec![(pick(&R4, rng), 1)],
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.sound(SOUND_ITEMGET);
            }
            return out;
        }
        if npc_id == GREAT_DEMON_KING {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step(
                Vec::new(),
                vec![(ADENA_ITEM_ID, ctx.scaled_adena(1_412_965))],
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
            ));
            out.sound(SOUND_ITEMGET);
            return out;
        }
        MidQuestOutcome::none()
    }
}

// =========================================================================
// Public Dispatcher
// =========================================================================

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        330 => Some(q330::META),
        333 => Some(q333::META),
        334 => Some(q334::META),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        330 => q330::event_npcs(event),
        333 => q333::event_npcs(event),
        334 => MidEventNpcs::One(q334::MATILD),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, _ctx: &MidQuestContext) -> bool {
    matches!(id, 330 | 333 | 334)
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        330 => q330::on_event(ctx, event),
        333 => q333::on_event(ctx, event, rng),
        334 => q334::on_event(ctx, event, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_talk(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        330 => q330::on_talk(ctx, npc_id, rng),
        333 => q333::on_talk(ctx, npc_id),
        334 => q334::on_talk(ctx, npc_id, rng),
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
        330 => q330::on_kill(ctx, npc_id, rng),
        333 => q333::on_kill(ctx, npc_id, rng),
        334 => q334::on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(_id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    MidQuestOutcome::none()
}
