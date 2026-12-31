//! Pure-safe Rust mid/high C4 quests: `Q385`, `Q419`, `Q422`, `Q634`, `Q635`.

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::json::{encode_u32_array, parse_json, JsonValue};
use crate::mid_quest::{
    link, page, rng_index, rng_int, wolf_quiz_data, MidEventNpcs, MidQuestContext, MidQuestMeta,
    MidQuestOutcome, MidStepSpec, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[385, 419, 422, 634, 635];

// =========================================================================
// Shared Seven Signs Dungeon NPCs & Helpers
// =========================================================================

const DIMENSION_KEEPERS: &[i32] = &[
    8494, 8495, 8496, 8497, 8498, 8499, 8500, 8501, 8502, 8503, 8504, 8505, 8506, 8507,
];

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
    pk: Option<(i32, i32)>,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp: 0,
        sp: 0,
        status,
        variables,
        preserve_live_vars: false,
        pk,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

fn with_var(ctx: &MidQuestContext, key: &str, value: String) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert(key.to_owned(), value);
    vars
}

// =========================================================================
// Q385: Yoke of the Past
// =========================================================================

const Q385_ANCIENT_SCROLL: i32 = 5902;
const Q385_BLANK_SCROLL: i32 = 5965;
const Q385_MIN_LEVEL: i32 = 20;

const Q385_GATEKEEPERS: &[i32] = &[
    8095, 8103, 8096, 8104, 8097, 8105, 8098, 8106, 8099, 8107, 8100, 8108, 8101, 8109, 8102, 8110,
    8114, 8120, 8115, 8121, 8116, 8122, 8117, 8123, 8118, 8124, 8119, 8125,
];

const Q385_QUEST_ITEMS: &[i32] = &[Q385_ANCIENT_SCROLL];

const Q385_KILL_NPCS: &[i32] = &[
    1144, 1156, 1208, 1209, 1210, 1211, 1213, 1214, 1215, 1217, 1218, 1219, 1221, 1222, 1223, 1224,
    1225, 1226, 1227, 1228, 1229, 1230, 1231, 1236, 1237, 1238, 1239, 1240, 1241, 1242, 1243, 1244,
    1245, 1246, 1247, 1248, 1249, 1250, 1251, 1252, 1253, 1254, 1255,
];

fn q385_chance(npc_id: i32) -> Option<f64> {
    match npc_id {
        1144 => Some(0.16),
        1156 => Some(0.53),
        1208 => Some(0.07),
        1209 => Some(0.08),
        1210 | 1211 => Some(0.11),
        1213 => Some(0.14),
        1214 | 1215 => Some(0.19),
        1217 => Some(0.24),
        1218 | 1219 => Some(0.3),
        1221 => Some(0.37),
        1222 => Some(0.46),
        1223 => Some(0.45),
        1224 => Some(0.5),
        1225 => Some(0.54),
        1226 => Some(0.66),
        1227 => Some(0.64),
        1228 => Some(0.7),
        1229 => Some(0.75),
        1230 => Some(0.91),
        1231 => Some(0.86),
        1236 => Some(0.12),
        1237 => Some(0.14),
        1238 | 1239 => Some(0.19),
        1240 => Some(0.22),
        1241 => Some(0.24),
        1242 | 1243 => Some(0.3),
        1244 => Some(0.34),
        1245 => Some(0.37),
        1246 => Some(0.46),
        1247 => Some(0.45),
        1248 => Some(0.5),
        1249 => Some(0.54),
        1250 => Some(0.66),
        1251 => Some(0.64),
        1252 => Some(0.7),
        1253 => Some(0.75),
        1254 => Some(0.91),
        1255 => Some(0.86),
        _ => None,
    }
}

fn q385_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if !Q385_GATEKEEPERS.contains(&ctx.active_npc_talk_id) {
        return MidQuestOutcome::none();
    }
    if event == "start" {
        if ctx.is_started() || ctx.level < Q385_MIN_LEVEL {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            with_var(ctx, "cond", "1".to_owned()),
            None,
        ))
        .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Gatekeeper Ziggurat",
            "Bring me the Scrolls of Ancient Magic the dead still carry.",
            "",
        ));
    }
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    if event == "exchange" {
        let scrolls = ctx.count(Q385_ANCIENT_SCROLL);
        if scrolls <= 0 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q385_ANCIENT_SCROLL, scrolls)],
            vec![(Q385_BLANK_SCROLL, scrolls)],
            QuestStatus::Started,
            ctx.variables.clone(),
            None,
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Gatekeeper Ziggurat",
            "The magic is drawn out. These blanks are yours.",
            "",
        ));
    }
    if event == "quit" {
        let mut out = MidQuestOutcome::none();
        out.abandon(Q385_QUEST_ITEMS).sound(SOUND_FINISH);
        return out.with_html(page(
            "Gatekeeper Ziggurat",
            "Then the past keeps its own.",
            "",
        ));
    }
    MidQuestOutcome::none()
}

fn q385_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q385_GATEKEEPERS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q385_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Gatekeeper Ziggurat",
                &format!("The dead will not speak to anyone below level {Q385_MIN_LEVEL}."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Gatekeeper Ziggurat",
            "The catacombs are full of magic nobody living can read.",
            &link(385, "start", "Offer to bring the scrolls out."),
        ));
    }
    let scrolls = ctx.count(Q385_ANCIENT_SCROLL);
    if scrolls <= 0 {
        return MidQuestOutcome::html_only(page(
            "Gatekeeper Ziggurat",
            "Scroll of Ancient Magic: 0.",
            &link(385, "quit", "End this task."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Gatekeeper Ziggurat",
        &format!("Scroll of Ancient Magic: {scrolls}."),
        &format!(
            "{}<br>{}",
            link(385, "exchange", "Hand over the scrolls."),
            link(385, "quit", "End this task.")
        ),
    ))
}

fn q385_on_kill(ctx: &MidQuestContext, npc_id: i32, rng: &mut impl FnMut() -> f64) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let Some(chance) = q385_chance(npc_id) else {
        return MidQuestOutcome::none();
    };
    if rng() >= chance {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q385_ANCIENT_SCROLL, 1)],
        QuestStatus::Started,
        ctx.variables.clone(),
        None,
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q419: Get a Pet
// =========================================================================

const Q419_MARTIN: i32 = 7731;

struct Q419Tutor {
    npc_id: i32,
    name: &'static str,
    bit: i32,
    intro: &'static str,
}

const Q419_TUTORS: &[Q419Tutor] = &[
    Q419Tutor {
        npc_id: 7256,
        name: "Bella",
        bit: 1,
        intro: "Wolves live in packs, led by the strongest pair. Learn how they communicate and hunt.",
    },
    Q419Tutor {
        npc_id: 7091,
        name: "Ellie",
        bit: 2,
        intro: "A pet needs food, equipment and care. Keep food in its inventory and resurrect it promptly if it dies.",
    },
    Q419Tutor {
        npc_id: 7072,
        name: "Metty",
        bit: 4,
        intro: "Wolves live in several regions of Aden. A pet earns combat experience through its contribution.",
    },
];

// `Object.keys(tutors).map(Number)` iterates numeric keys in ascending order.
const Q419_NPCS: &[i32] = &[Q419_MARTIN, 7072, 7091, 7256];
const Q419_START_NPCS: &[i32] = &[Q419_MARTIN];
const Q419_QUEST_ITEMS: &[i32] = &[3417, 3418, 3419, 3420, 3421, 3422, 3423, 3424, 3425, 3426, 3427];
const Q419_KILL_NPCS: &[i32] = &[103, 106, 108, 460, 308, 466, 25, 105, 34, 474, 476, 478, 403, 508];

fn q419_race_mobs(race: i32) -> Option<&'static [i32]> {
    match race {
        0 => Some(&[103, 106, 108]),
        1 => Some(&[460, 308, 466]),
        2 => Some(&[25, 105, 34]),
        3 => Some(&[474, 476, 478]),
        4 => Some(&[403, 508]),
        _ => None,
    }
}

fn q419_tutor(npc_id: i32) -> Option<&'static Q419Tutor> {
    Q419_TUTORS.iter().find(|t| t.npc_id == npc_id)
}

fn q419_page(text: &str) -> String {
    format!("<html><body>Pet Manager Martin:<br>{text}</body></html>")
}

fn q419_parse_quiz_ids(raw: Option<&str>) -> Vec<i32> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    let Ok(JsonValue::Array(items)) = parse_json(raw) else {
        return Vec::new();
    };
    items.iter().filter_map(JsonValue::as_i32_exact).collect()
}

fn q419_encode_quiz_ids(ids: &[i32]) -> String {
    let mut u32s = Vec::with_capacity(ids.len());
    for &id in ids {
        let Ok(v) = u32::try_from(id) else {
            return JsonValue::Array(
                ids.iter()
                    .map(|&x| JsonValue::Number(f64::from(x)))
                    .collect(),
            )
            .to_json_string();
        };
        u32s.push(v);
    }
    encode_u32_array(&u32s)
}

fn q419_quiz_page(quiz: &[i32], index: i32) -> String {
    let target_id = usize::try_from(index)
        .ok()
        .and_then(|pos| quiz.get(pos))
        .copied();
    let question = target_id.and_then(|qid| {
        wolf_quiz_data().and_then(|data| data.questions.iter().find(|q| q.id == qid))
    });
    let Some(question) = question else {
        return q419_page("Speak to the animal lovers before taking the test.");
    };
    let answers_html = question
        .answers
        .iter()
        .enumerate()
        .map(|(i, answer)| link(419, &format!("answer_{index}_{}_{i}", question.id), &answer.text))
        .collect::<Vec<_>>()
        .join("<br>");
    q419_page(&format!("{}{answers_html}", question.text))
}

fn q419_parse_ascii_digits(raw: &str) -> Option<&str> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        None
    } else {
        Some(raw)
    }
}

fn q419_parse_answer_event(event: &str) -> Option<(i32, i32, usize)> {
    let rest = event.strip_prefix("answer_")?;
    let mut parts = rest.split('_');
    let p_str = q419_parse_ascii_digits(parts.next()?)?;
    let id_str = q419_parse_ascii_digits(parts.next()?)?;
    let opt_str = q419_parse_ascii_digits(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    let pos = p_str.parse::<i32>().ok()?;
    let id = id_str.parse::<i32>().ok()?;
    let opt = opt_str.parse::<usize>().ok()?;
    Some((pos, id, opt))
}

fn q419_is_answer_event(event: &str) -> bool {
    let Some(rest) = event.strip_prefix("answer_") else {
        return false;
    };
    let mut parts = rest.split('_');
    matches!(
        (
            parts.next().and_then(q419_parse_ascii_digits),
            parts.next().and_then(q419_parse_ascii_digits),
            parts.next().and_then(q419_parse_ascii_digits),
            parts.next()
        ),
        (Some(_), Some(_), Some(_), None)
    )
}

fn q419_event_npcs(event: &str) -> MidEventNpcs {
    if let Some(rest) = event.strip_prefix("learn_") {
        if rest.is_empty() {
            return MidEventNpcs::One(0);
        }
        return match rest.parse::<i32>() {
            Ok(id) => MidEventNpcs::One(id),
            Err(_) => MidEventNpcs::None,
        };
    }
    if matches!(event, "start" | "proof" | "quiz") || q419_is_answer_event(event) {
        MidEventNpcs::One(Q419_MARTIN)
    } else {
        MidEventNpcs::None
    }
}

fn q419_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if let Some(tutor) = q419_tutor(npc_id) {
        return MidQuestOutcome::html_only(if ctx.cond() == 2 {
            format!(
                "<html><body>{}:<br>{}<br>{}</body></html>",
                tutor.name,
                tutor.intro,
                link(419, &format!("learn_{npc_id}"), "Continue learning about pets.")
            )
        } else {
            q419_page("Speak to Martin in Gludin.")
        });
    }
    if !ctx.is_started() {
        return MidQuestOutcome::html_only(q419_page(if ctx.level >= 15 {
            link(419, "start", "I would like to raise a wolf.")
        } else {
            "Come back at level 15.".to_owned()
        }
        .as_str()));
    }
    if ctx.cond() == 1 {
        return MidQuestOutcome::html_only(q419_page(&format!(
            "Collect 50 proofs from the creatures on your Animal Slayer List.<br>{}",
            link(419, "proof", "I have brought the proofs.")
        )));
    }
    if ctx.cond() == 2 {
        return MidQuestOutcome::html_only(q419_page(&format!(
            "Visit Bella in Gludio, Ellie in Giran and Metty in Dion, then answer ten questions correctly.<br>{}",
            link(419, "quiz", "I am ready for the test.")
        )));
    }
    let quiz = q419_parse_quiz_ids(ctx.get("quiz"));
    MidQuestOutcome::html_only(q419_quiz_page(&quiz, ctx.get_int("answers")))
}

fn q419_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if q419_race_mobs(ctx.race).is_none() {
        return MidQuestOutcome::none();
    }
    let race = ctx.race;
    if event == "start" && !ctx.is_started() && ctx.level >= 15 {
        let mut out = MidQuestOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_var_int("cond", 1)
            .give_item(3418 + race, 1);
        return out.with_html(q419_page(
            "Collect 50 proofs from the creatures on your Animal Slayer List.",
        ));
    }
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    if event == "proof" && ctx.cond() == 1 && ctx.count(3423 + race) >= 50 {
        let mut out = MidQuestOutcome::none();
        out.take_item(3423 + race, 50, true)
            .take_item(3418 + race, 1, false)
            .give_item(3417, 1)
            .set_var_int("visits", 0)
            .set_var_int("cond", 2);
        return out.with_html(q419_page(
            "Visit Bella in Gludio, Ellie in Giran and Metty in Dion.",
        ));
    }
    if let Some(rest) = event.strip_prefix("learn_") {
        if ctx.cond() != 2 {
            return MidQuestOutcome::none();
        }
        let Ok(tutor_id) = rest.parse::<i32>() else {
            return MidQuestOutcome::none();
        };
        let Some(tutor) = q419_tutor(tutor_id) else {
            return MidQuestOutcome::none();
        };
        let visits = ctx.get_int("visits") | tutor.bit;
        let tutorial = wolf_quiz_data()
            .and_then(|data| data.tutorials.get(&tutor_id))
            .map(String::as_str)
            .unwrap_or("");
        let mut out = MidQuestOutcome::none();
        out.set_var_int("visits", visits);
        return out.with_html(format!(
            "<html><body>{}:<br>{}<br>Return to Martin after visiting all three animal lovers.</body></html>",
            tutor.name, tutorial
        ));
    }
    if event == "quiz" && ctx.cond() == 2 && ctx.get_int("visits") == 7 {
        let mut pool: Vec<i32> = wolf_quiz_data()
            .map(|data| data.questions.iter().map(|q| q.id).collect())
            .unwrap_or_default();
        for i in (1..pool.len()).rev() {
            let j = rng_index(i + 1, rng());
            pool.swap(i, j);
        }
        let chosen: Vec<i32> = pool.into_iter().take(10).collect();
        let encoded = q419_encode_quiz_ids(&chosen);
        let mut out = MidQuestOutcome::none();
        out.set_var_str("quiz", encoded)
            .set_var_int("answers", 0)
            .set_var_int("cond", 3);
        return out.with_html(q419_quiz_page(&chosen, 0));
    }
    if ctx.cond() == 3 {
        let Some((position, id, option)) = q419_parse_answer_event(event) else {
            return MidQuestOutcome::none();
        };
        let quiz = q419_parse_quiz_ids(ctx.get("quiz"));
        let expected_id = usize::try_from(position)
            .ok()
            .and_then(|pos| quiz.get(pos))
            .copied();
        if position != ctx.get_int("answers") || expected_id != Some(id) {
            return MidQuestOutcome::none();
        }
        let chosen = wolf_quiz_data().and_then(|data| {
            data.questions
                .iter()
                .find(|q| q.id == id)
                .and_then(|q| q.answers.get(option))
        });
        let Some(chosen) = chosen else {
            return MidQuestOutcome::none();
        };
        if !chosen.correct {
            let mut out = MidQuestOutcome::none();
            out.set_var_int("visits", 0).set_var_int("cond", 2);
            return out.with_html(q419_page(
                "That answer was incorrect. Visit the three animal lovers again before another test.",
            ));
        }
        if position == 9 {
            let mut out = MidQuestOutcome::none();
            out.complete_wolf_quest().sound(SOUND_FINISH);
            return out.with_html(q419_page(
                "Here is your Wolf Collar. Keep food in your wolf's inventory, and take good care of it.",
            ));
        }
        let next_pos = position.saturating_add(1);
        let mut out = MidQuestOutcome::none();
        out.set_var_int("answers", next_pos);
        return out.with_html(q419_quiz_page(&quiz, next_pos));
    }
    MidQuestOutcome::none()
}

fn q419_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let Some(mobs) = q419_race_mobs(ctx.race) else {
        return MidQuestOutcome::none();
    };
    if !mobs.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    let item_id = 3423 + ctx.race;
    if ctx.count(item_id) >= 50 {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.give_quest_drop(item_id, 1, 50);
    out
}

// =========================================================================
// Q422: Repent Your Sins
// =========================================================================

const Q422_BLACK_JUDGE: i32 = 7981;
const Q422_KATARI: i32 = 7668;
const Q422_PIOTUR: i32 = 7597;
const Q422_CASIAN: i32 = 7612;
const Q422_JOAN: i32 = 7718;
const Q422_PUSHKIN: i32 = 7300;

const Q422_RATMAN_SKULL: i32 = 4326;
const Q422_WAR_HOUND_TAIL: i32 = 4327;
const Q422_KINGPIN_HEART: i32 = 4328;
const Q422_VENOM_SAC: i32 = 4329;
const Q422_CRAFTED_MANACLES: i32 = 4330;
const Q422_MANUAL_OF_MANACLES: i32 = 4331;
const Q422_PENITENT_MANACLES: i32 = 4425;
const Q422_LEFTOVER_MANACLES: i32 = 4426;

const Q422_MAX_PK_REMOVED: i32 = 10;

const Q422_FORGE_COST: &[(i32, i64)] = &[
    (1873, 10),
    (1877, 2),
    (1879, 10),
    (1880, 5),
    (1892, 1),
];

const Q422_NPCS: &[i32] = &[
    Q422_BLACK_JUDGE,
    Q422_KATARI,
    Q422_PIOTUR,
    Q422_CASIAN,
    Q422_JOAN,
    Q422_PUSHKIN,
];
const Q422_START_NPCS: &[i32] = &[Q422_BLACK_JUDGE];
const Q422_KILL_NPCS: &[i32] = &[39, 494, 193, 561];
const Q422_QUEST_ITEMS: &[i32] = &[
    Q422_RATMAN_SKULL,
    Q422_WAR_HOUND_TAIL,
    Q422_KINGPIN_HEART,
    Q422_VENOM_SAC,
    Q422_CRAFTED_MANACLES,
    Q422_MANUAL_OF_MANACLES,
    Q422_PENITENT_MANACLES,
];

struct Q422Sentence {
    band: i32,
    npc: i32,
    name: &'static str,
    hunting: i32,
    done: i32,
    target: i32,
    item: i32,
    required: i64,
}

const Q422_SENTENCES: &[Q422Sentence] = &[
    Q422Sentence {
        band: 2,
        npc: Q422_KATARI,
        name: "Katari",
        hunting: 6,
        done: 10,
        target: 39,
        item: Q422_RATMAN_SKULL,
        required: 10,
    },
    Q422Sentence {
        band: 3,
        npc: Q422_PIOTUR,
        name: "Piotur",
        hunting: 7,
        done: 11,
        target: 494,
        item: Q422_WAR_HOUND_TAIL,
        required: 10,
    },
    Q422Sentence {
        band: 4,
        npc: Q422_CASIAN,
        name: "Casian",
        hunting: 8,
        done: 12,
        target: 193,
        item: Q422_KINGPIN_HEART,
        required: 1,
    },
    Q422Sentence {
        band: 5,
        npc: Q422_JOAN,
        name: "Joan",
        hunting: 9,
        done: 13,
        target: 561,
        item: Q422_VENOM_SAC,
        required: 3,
    },
];

fn q422_band_for(level: i32) -> i32 {
    if level <= 20 {
        2
    } else if level <= 30 {
        3
    } else if level <= 40 {
        4
    } else {
        5
    }
}

fn q422_sentence_for(cond: i32) -> Option<&'static Q422Sentence> {
    Q422_SENTENCES
        .iter()
        .find(|s| s.band == cond || s.hunting == cond || s.done == cond)
}

fn q422_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if event == "start" {
        if ctx.is_started() || ctx.pk_count < 1 || ctx.has(Q422_LEFTOVER_MANACLES) {
            return MidQuestOutcome::none();
        }
        let band = q422_band_for(ctx.level);
        let seek_name = Q422_SENTENCES
            .iter()
            .find(|s| s.band == band)
            .map(|s| s.name)
            .unwrap_or("");
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            with_var(ctx, "cond", band.to_string()),
            None,
        ))
        .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Black Judge",
            "Your sentence is set. Go and hear it.",
            &format!("Seek out {seek_name}."),
        ));
    }

    if event == "reissue" {
        if (ctx.is_started() && ctx.cond() != 16)
            || ctx.has(Q422_PENITENT_MANACLES)
            || !ctx.has(Q422_LEFTOVER_MANACLES)
            || ctx.pk_count < 1
        {
            return MidQuestOutcome::none();
        }
        let mut vars = ctx.variables.clone();
        vars.insert("cond".to_owned(), "16".to_owned());
        vars.insert("level".to_owned(), ctx.level.to_string());
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q422_LEFTOVER_MANACLES, 1)],
            vec![(Q422_PENITENT_MANACLES, 1)],
            QuestStatus::Started,
            vars,
            None,
        ))
        .sound(SOUND_ITEMGET);
        return out.with_html(page(
            "Black Judge",
            "Take them up again, and let the Sin Eater grow.",
            "",
        ));
    }

    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();

    if event == "manacles" {
        let crafted = ctx.count(Q422_CRAFTED_MANACLES);
        if cond != 15 || crafted <= 0 {
            return MidQuestOutcome::none();
        }
        let mut vars = ctx.variables.clone();
        vars.insert("cond".to_owned(), "16".to_owned());
        vars.insert("level".to_owned(), ctx.level.to_string());
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q422_CRAFTED_MANACLES, crafted)],
            vec![(Q422_PENITENT_MANACLES, 1)],
            QuestStatus::Started,
            vars,
            None,
        ))
        .sound(SOUND_ITEMGET);
        return out.with_html(page(
            "Black Judge",
            "Summon what these call, and feed it your sins.",
            "",
        ));
    }

    if event == "repent" {
        let collars = ctx.count(Q422_PENITENT_MANACLES);
        if cond != 16 || collars <= 0 {
            return MidQuestOutcome::none();
        }
        if ctx.sin_eater_summoned {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "Send it away first. I will not speak over it.",
                "",
            ));
        }
        if ctx.sin_eater_level <= ctx.get_int("level") {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "It has eaten nothing since I gave it to you.",
                "",
            ));
        }
        let removed = 1 + rng_int(Q422_MAX_PK_REMOVED, rng());
        let carried = ctx.pk_count;
        let cleared = carried <= removed;
        let next_pk = if cleared {
            0
        } else {
            carried.saturating_sub(removed)
        };
        let vars = if cleared {
            BTreeMap::new()
        } else {
            let mut v = ctx.variables.clone();
            v.insert("cond".to_owned(), "16".to_owned());
            v.insert("level".to_owned(), ctx.level.to_string());
            v
        };
        let status = if cleared {
            QuestStatus::Created
        } else {
            QuestStatus::Started
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q422_PENITENT_MANACLES, collars)],
            vec![(Q422_LEFTOVER_MANACLES, 1)],
            status,
            vars,
            Some((carried, next_pk)),
        ))
        .sound(if cleared { SOUND_FINISH } else { SOUND_MIDDLE });
        let text = if cleared {
            "Your slate is clean. Do not come back to me.".to_owned()
        } else {
            format!("It ate {removed} of your sins. {next_pk} remain.")
        };
        return out.with_html(page("Black Judge", &text, ""));
    }

    if event == "quit" {
        let mut out = MidQuestOutcome::none();
        out.abandon(Q422_QUEST_ITEMS).sound(SOUND_FINISH);
        return out.with_html(page("Black Judge", "Then carry your sins yourself.", ""));
    }

    MidQuestOutcome::none()
}

fn q422_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q422_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if npc_id != Q422_BLACK_JUDGE {
            return MidQuestOutcome::none();
        }
        if ctx.has(Q422_LEFTOVER_MANACLES) {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "You still carry the spent pair.",
                &format!(
                    "{}<br>{}",
                    link(422, "reissue", "Ask for them to be renewed."),
                    link(422, "quit", "Be done with this.")
                ),
            ));
        }
        if ctx.pk_count < 1 {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "You have no blood on you. I have nothing to judge.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Black Judge",
            "Sin is a weight. I know something that eats it.",
            &link(422, "start", "Accept the sentence."),
        ));
    }

    let cond = ctx.cond();

    if npc_id == Q422_PUSHKIN {
        if cond != 14 || !ctx.has(Q422_MANUAL_OF_MANACLES) {
            return MidQuestOutcome::html_only(page("Pushkin", "I have no work from you.", ""));
        }
        let missing = Q422_FORGE_COST
            .iter()
            .any(|&(id, amount)| ctx.count(id) < amount);
        if missing {
            let list = Q422_FORGE_COST
                .iter()
                .map(|&(id, amount)| format!("{}/{amount} of item {id}", ctx.count(id)))
                .collect::<Vec<_>>()
                .join("<br>");
            return MidQuestOutcome::html_only(page("Pushkin", &list, ""));
        }
        let mut takes = Vec::with_capacity(1 + Q422_FORGE_COST.len());
        takes.push((Q422_MANUAL_OF_MANACLES, 1));
        takes.extend_from_slice(Q422_FORGE_COST);
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            takes,
            vec![(Q422_CRAFTED_MANACLES, 1)],
            QuestStatus::Started,
            with_var(ctx, "cond", "15".to_owned()),
            None,
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Pushkin",
            "Heavy work. Take them back to the Black Judge.",
            "",
        ));
    }

    if npc_id == Q422_BLACK_JUDGE {
        if cond <= 9 {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "Your sentence is not served yet.",
                "",
            ));
        }
        if (10..=13).contains(&cond) {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(Q422_MANUAL_OF_MANACLES, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "14".to_owned()),
                None,
            ))
            .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Black Judge",
                "Take this to Pushkin and have the manacles made.",
                "",
            ));
        }
        if cond == 14 {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "Pushkin is waiting for the manual.",
                "",
            ));
        }
        if cond == 15 {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "You have the manacles.",
                &link(422, "manacles", "Hand them over."),
            ));
        }
        if !ctx.has(Q422_PENITENT_MANACLES) && ctx.has(Q422_LEFTOVER_MANACLES) {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "You still carry the spent pair.",
                &link(422, "reissue", "Ask for them to be renewed."),
            ));
        }
        if !ctx.has(Q422_PENITENT_MANACLES) {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "You have lost what I gave you.",
                &link(422, "quit", "Be done with this."),
            ));
        }
        if ctx.sin_eater_summoned {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                "Send the Sin Eater away before we speak.",
                "",
            ));
        }
        let saved_level = ctx.get_int("level");
        if ctx.sin_eater_level <= saved_level {
            return MidQuestOutcome::html_only(page(
                "Black Judge",
                &format!("The Sin Eater must grow past level {saved_level}."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Black Judge",
            "It has fed well.",
            &format!(
                "{}<br>{}",
                link(422, "repent", "Let it take your sins."),
                link(422, "quit", "Be done with this.")
            ),
        ));
    }

    let Some(sentence) = Q422_SENTENCES.iter().find(|s| s.npc == npc_id) else {
        return MidQuestOutcome::html_only(page(
            "Quest",
            "That is not the sentence you were given.",
            "",
        ));
    };
    if q422_sentence_for(cond).map(|s| s.npc) != Some(sentence.npc) {
        return MidQuestOutcome::html_only(page(
            "Quest",
            "That is not the sentence you were given.",
            "",
        ));
    }
    if cond == sentence.band {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            with_var(ctx, "cond", sentence.hunting.to_string()),
            None,
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            sentence.name,
            &format!("Bring me {} of what the beasts carry.", sentence.required),
            "",
        ));
    }
    if cond == sentence.done {
        return MidQuestOutcome::html_only(page(
            sentence.name,
            "Your sentence is served. Go to the Black Judge.",
            "",
        ));
    }
    let held = ctx.count(sentence.item);
    if held < sentence.required {
        return MidQuestOutcome::html_only(page(
            sentence.name,
            &format!("{held}/{}.", sentence.required),
            "",
        ));
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        vec![(sentence.item, held)],
        Vec::new(),
        QuestStatus::Started,
        with_var(ctx, "cond", sentence.done.to_string()),
        None,
    ))
    .sound(SOUND_MIDDLE);
    out.with_html(page(
        sentence.name,
        "That will do. The Black Judge will hear of it.",
        "",
    ))
}

fn q422_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    let Some(sentence) = Q422_SENTENCES
        .iter()
        .find(|s| s.hunting == cond && s.target == npc_id)
    else {
        return MidQuestOutcome::none();
    };
    let held = ctx.count(sentence.item);
    if held >= sentence.required {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(sentence.item, 1)],
        QuestStatus::Started,
        ctx.variables.clone(),
        None,
    ))
    .sound(if held.saturating_add(1) >= sentence.required {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    });
    out
}

// =========================================================================
// Q634: In Search of Fragments of the Dimension
// =========================================================================

const Q634_DIMENSION_FRAGMENT: i32 = 7079;
const Q634_MIN_LEVEL: i32 = 20;
const Q634_DROP_CHANCE: f64 = 0.08;

const Q634_TARGETS: &[i32] = &[
    1144, 1156, 1208, 1209, 1210, 1211, 1213, 1214, 1215, 1217, 1218, 1219, 1221, 1222, 1223, 1224,
    1225, 1226, 1227, 1228, 1229, 1230, 1231, 1236, 1237, 1238, 1239, 1240, 1241, 1242, 1243, 1244,
    1245, 1246, 1247, 1248, 1249, 1250, 1251, 1252, 1253, 1254, 1255,
];

fn q634_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if !DIMENSION_KEEPERS.contains(&ctx.active_npc_talk_id) {
        return MidQuestOutcome::none();
    }
    if event == "start" {
        if ctx.is_started() || ctx.level < Q634_MIN_LEVEL {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            with_var(ctx, "cond", "1".to_owned()),
            None,
        ))
        .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Dimension Keeper",
            "Gather the fragments the dead leave behind. They are yours to keep.",
            "",
        ));
    }
    if event == "quit" && ctx.is_started() {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Created,
            BTreeMap::new(),
            None,
        ))
        .sound(SOUND_FINISH);
        return out.with_html(page(
            "Dimension Keeper",
            "Come back when the rift calls you again.",
            "",
        ));
    }
    MidQuestOutcome::none()
}

fn q634_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !DIMENSION_KEEPERS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q634_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Dimension Keeper",
                &format!("The rift will not open for anyone below level {Q634_MIN_LEVEL}."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Dimension Keeper",
            "The dimension bleeds through the dead of this place.",
            &link(634, "start", "Offer to gather the fragments."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Dimension Keeper",
        &format!("Fragment of Dimension: {}.", ctx.count(Q634_DIMENSION_FRAGMENT)),
        &link(634, "quit", "End this task."),
    ))
}

fn q634_on_kill(ctx: &MidQuestContext, npc_id: i32, rng: &mut impl FnMut() -> f64) -> MidQuestOutcome {
    if !ctx.is_started() || !Q634_TARGETS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if rng() >= Q634_DROP_CHANCE {
        return MidQuestOutcome::none();
    }
    let amount = ((f64::from(ctx.kill_npc_level) * 0.15) + 2.6).floor() as i64;
    if amount <= 0 {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q634_DIMENSION_FRAGMENT, amount)],
        QuestStatus::Started,
        ctx.variables.clone(),
        None,
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q635: In the Dimensional Rift
// =========================================================================

const Q635_RIFT_POST: &[i32] = &[8488, 8489, 8490, 8491, 8492, 8493];
const Q635_START_NPCS: &[i32] = &[
    8494, 8495, 8496, 8497, 8498, 8499, 8500, 8501, 8502, 8503, 8504, 8505, 8506, 8507,
    8127, 8128, 8129, 8130, 8131, 8137, 8138, 8139, 8140, 8141,
];
const Q635_NPCS: &[i32] = &[
    8494, 8495, 8496, 8497, 8498, 8499, 8500, 8501, 8502, 8503, 8504, 8505, 8506, 8507,
    8127, 8128, 8129, 8130, 8131, 8137, 8138, 8139, 8140, 8141,
    8488, 8489, 8490, 8491, 8492, 8493,
];
const Q635_DIMENSION_FRAGMENT: i32 = 7079;
const Q635_MIN_LEVEL: i32 = 21;
const Q635_MAX_ACTIVE_QUESTS: i32 = 23;
const Q635_OUTPOST: (i32, i32, i32) = (-114790, -180576, -6781);

struct Q635Destination {
    x: i32,
    y: i32,
    z: i32,
    name: &'static str,
}

const Q635_DESTINATIONS: &[Q635Destination] = &[
    Q635Destination { x: -41572, y: 209731, z: -5087, name: "Necropolis of Sacrifice" },
    Q635Destination { x: 43050, y: 143933, z: -5383, name: "Catacomb of the Heretic" },
    Q635Destination { x: 45256, y: 123906, z: -5411, name: "Pilgrim's Necropolis" },
    Q635Destination { x: 46192, y: 170290, z: -4981, name: "Catacomb of the Branded" },
    Q635Destination { x: 111273, y: 174015, z: -5437, name: "Necropolis of Worship" },
    Q635Destination { x: 78042, y: 78404, z: -5128, name: "Catacomb of the Apostate" },
    Q635Destination { x: -21726, y: 77385, z: -5171, name: "Patriot's Necropolis" },
    Q635Destination { x: 140405, y: 79679, z: -5427, name: "Catacomb of the Witch" },
    Q635Destination { x: -52366, y: 79097, z: -4741, name: "Necropolis of Devotion" },
    Q635Destination { x: 118311, y: 132797, z: -4829, name: "Necropolis of Martyrdom" },
    Q635Destination { x: 172185, y: -17602, z: -4901, name: "Disciple's Necropolis" },
    Q635Destination { x: 83000, y: 209213, z: -5439, name: "Saint's Necropolis" },
    Q635Destination { x: -19500, y: 13508, z: -4901, name: "Catacomb of Dark Omens" },
    Q635Destination { x: 113865, y: 84543, z: -6545, name: "Catacomb of the Forbidden Path" },
    Q635Destination { x: -79184, y: 111952, z: -4897, name: "Oracle of Dawn" },
    Q635Destination { x: -76176, y: 112560, z: -4897, name: "Oracle of Dawn" },
    Q635Destination { x: -75072, y: 111968, z: -4897, name: "Oracle of Dawn" },
    Q635Destination { x: -75920, y: 111376, z: -4897, name: "Oracle of Dawn" },
    Q635Destination { x: -78928, y: 110768, z: -4897, name: "Oracle of Dawn" },
    Q635Destination { x: -80208, y: 87120, z: -5153, name: "Oracle of Dusk" },
    Q635Destination { x: -77200, y: 87728, z: -5153, name: "Oracle of Dusk" },
    Q635Destination { x: -76096, y: 87136, z: -5153, name: "Oracle of Dusk" },
    Q635Destination { x: -76944, y: 86544, z: -5153, name: "Oracle of Dusk" },
    Q635Destination { x: -79968, y: 85936, z: -5153, name: "Oracle of Dusk" },
];

fn q635_keeper_page(ctx: &MidQuestContext) -> String {
    if ctx.is_started() {
        return page(
            "Dimension Keeper",
            "You are already through. The outpost will send you back.",
            "",
        );
    }
    if ctx.level < Q635_MIN_LEVEL {
        return page(
            "Dimension Keeper",
            &format!("The rift will not hold anyone below level {Q635_MIN_LEVEL}."),
            "",
        );
    }
    if ctx.active_quest_count > Q635_MAX_ACTIVE_QUESTS {
        return page(
            "Dimension Keeper",
            "You are carrying too many errands to keep your bearing.",
            "",
        );
    }
    if !ctx.has(Q635_DIMENSION_FRAGMENT) {
        return page(
            "Dimension Keeper",
            "Without a Fragment of Dimension the rift would unmake you.",
            "",
        );
    }
    page(
        "Dimension Keeper",
        "The rift will take you, and remember where you came from.",
        &link(635, "passage", "Step through."),
    )
}

fn q635_destination(ctx: &MidQuestContext) -> Option<&'static Q635Destination> {
    usize::try_from(ctx.get_int("keeper"))
        .ok()
        .and_then(|idx| Q635_DESTINATIONS.get(idx))
}

fn q635_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let npc_id = ctx.active_npc_talk_id;
    if event == "start" {
        if !Q635_START_NPCS.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        return MidQuestOutcome::html_only(q635_keeper_page(ctx));
    }
    if event == "passage" {
        if ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let Some(keeper_idx) = Q635_START_NPCS.iter().position(|&id| id == npc_id) else {
            return MidQuestOutcome::none();
        };
        if ctx.level < Q635_MIN_LEVEL
            || ctx.active_quest_count > Q635_MAX_ACTIVE_QUESTS
            || !ctx.has(Q635_DIMENSION_FRAGMENT)
        {
            return MidQuestOutcome::none();
        }
        let mut vars = ctx.variables.clone();
        vars.insert("cond".to_owned(), "1".to_owned());
        vars.insert("keeper".to_owned(), keeper_idx.to_string());
        vars.insert(
            "crossings".to_owned(),
            ctx.get_int("crossings").saturating_add(1).to_string(),
        );
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            vars,
            None,
        ))
        .sound(SOUND_ACCEPT)
        .teleport(Q635_OUTPOST.0, Q635_OUTPOST.1, Q635_OUTPOST.2);
        return out.with_html(page(
            "Dimension Keeper",
            "Step through. The rift outpost will send you back.",
            "",
        ));
    }
    if event == "enter" {
        if !ctx.is_started() || !Q635_RIFT_POST.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        let Some(dest) = q635_destination(ctx) else {
            return MidQuestOutcome::none();
        };
        let mut vars = BTreeMap::new();
        vars.insert(
            "crossings".to_owned(),
            ctx.get("crossings").unwrap_or("0").to_owned(),
        );
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Created,
            vars,
            None,
        ))
        .sound(SOUND_FINISH)
        .teleport(dest.x, dest.y, dest.z);
        return out.with_html(page(
            "Rift Post",
            &format!("The way back to the {} is open.", dest.name),
            "",
        ));
    }
    MidQuestOutcome::none()
}

fn q635_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q635_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if Q635_RIFT_POST.contains(&npc_id) {
        if !ctx.is_started() {
            return MidQuestOutcome::html_only(page(
                "Rift Post",
                "You did not come through the rift.",
                "",
            ));
        }
        let Some(dest) = q635_destination(ctx) else {
            return MidQuestOutcome::html_only(page(
                "Rift Post",
                "The rift has lost your bearing.",
                "",
            ));
        };
        return MidQuestOutcome::html_only(page(
            "Rift Post",
            &format!("You came from the {}.", dest.name),
            &link(635, "enter", "Ask to be sent back."),
        ));
    }
    MidQuestOutcome::html_only(q635_keeper_page(ctx))
}

// =========================================================================
// Public Batch Dispatch
// =========================================================================

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        385 => Some(MidQuestMeta {
            id: 385,
            name: "Yoke of the Past",
            npcs: Q385_GATEKEEPERS,
            start_npcs: Q385_GATEKEEPERS,
            kill_npcs: Q385_KILL_NPCS,
            quest_items: Q385_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: true,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        419 => Some(MidQuestMeta {
            id: 419,
            name: "Get a Pet",
            npcs: Q419_NPCS,
            start_npcs: Q419_START_NPCS,
            kill_npcs: Q419_KILL_NPCS,
            quest_items: Q419_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        422 => Some(MidQuestMeta {
            id: 422,
            name: "Repent Your Sins",
            npcs: Q422_NPCS,
            start_npcs: Q422_START_NPCS,
            kill_npcs: Q422_KILL_NPCS,
            quest_items: Q422_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: true,
            needs_active_quest_count: false,
        }),
        634 => Some(MidQuestMeta {
            id: 634,
            name: "In Search of Fragments of the Dimension",
            npcs: DIMENSION_KEEPERS,
            start_npcs: DIMENSION_KEEPERS,
            kill_npcs: Q634_TARGETS,
            quest_items: &[],
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        635 => Some(MidQuestMeta {
            id: 635,
            name: "In the Dimensional Rift",
            npcs: Q635_NPCS,
            start_npcs: Q635_START_NPCS,
            kill_npcs: &[],
            quest_items: &[],
            quest_spawns: &[],
            has_on_kill: false,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: true,
        }),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        385 => MidEventNpcs::Many(Q385_GATEKEEPERS),
        419 => q419_event_npcs(event),
        422 => MidEventNpcs::One(Q422_BLACK_JUDGE),
        634 => MidEventNpcs::Many(DIMENSION_KEEPERS),
        635 => {
            if event == "enter" {
                MidEventNpcs::Many(Q635_RIFT_POST)
            } else {
                MidEventNpcs::Many(Q635_START_NPCS)
            }
        }
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        385 | 422 | 634 | 635 => true,
        419 => ctx.is_started() || ctx.level >= 15,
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
        385 => q385_on_event(ctx, event),
        419 => q419_on_event(ctx, event, rng),
        422 => q422_on_event(ctx, event, rng),
        634 => q634_on_event(ctx, event),
        635 => q635_on_event(ctx, event),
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
        385 => q385_on_talk(ctx, npc_id),
        419 => q419_on_talk(ctx, npc_id),
        422 => q422_on_talk(ctx, npc_id),
        634 => q634_on_talk(ctx, npc_id),
        635 => q635_on_talk(ctx, npc_id),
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
        385 => q385_on_kill(ctx, npc_id, rng),
        419 => q419_on_kill(ctx, npc_id),
        422 => q422_on_kill(ctx, npc_id),
        634 => q634_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(_id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    MidQuestOutcome::none()
}
