//! Pure-safe Rust engines for the Chronicle 4 epic boss access quests:
//! - `Q337`: Audience with the Land Dragon (Gabrielle, Lv 50+, Portal Stone `3865` for Antharas)
//! - `Q348`: An Arrogant Search (Hanellin, Lv 60+, Blooded Fabric `4295` for Baium & Q234 Kaspar)
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_index, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome,
    MidStepSpec, ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[337, 348];

const SPAWN_TTL_MS: i32 = 180_000;

// =========================================================================
// Q337: Audience with the Land Dragon
// =========================================================================

const Q337_MIN_LEVEL: i32 = 50;

const GABRIELLE: i32 = 7753;
const KAIENA: i32 = 7720;
const ORVEN: i32 = 7857;
const KENDRA: i32 = 7851;
const CHAKIRIS: i32 = 7705;
const MOKE: i32 = 7498;
const HELTON: i32 = 7678;
const GILMORE: i32 = 7754;
const THEODRIC: i32 = 7755;

const Q337_START_NPCS: &[i32] = &[GABRIELLE];
const Q337_NPCS: &[i32] = &[
    GABRIELLE, KAIENA, ORVEN, KENDRA, CHAKIRIS, MOKE, HELTON, GILMORE, THEODRIC,
];

const MARSH_STALKER: i32 = 679;
const MARSH_DRAKE: i32 = 680;
const HAMRUT: i32 = 649;
const KRANROT: i32 = 650;
const HARIT_SHAMAN: i32 = 644;
const HARIT_MATRIARCH: i32 = 645;
const BLOODY_QUEEN: i32 = 12079;
const CAVE_MAIDEN: i32 = 134;
const CAVE_KEEPER: i32 = 246;
const ABYSSAL_JEWEL_1: i32 = 5165;
const ABYSSAL_JEWEL_2: i32 = 5166;
const ABYSSAL_JEWEL_3: i32 = 5167;
const GUARDIAN_MARA: i32 = 5168;
const GUARDIAN_MUSFEL: i32 = 5169;
const GUARDIAN_PYTON: i32 = 5170;
const SACRIFICE_OF_SACRIFICED: i32 = 5171;
const HARIT_ZEALOT: i32 = 5172;

const CAVE_KEEPER_HOLD: i32 = 277;
const CAVE_MAIDEN_HOLD: i32 = 287;
const Q337_KILL_NPCS: &[i32] = &[
    MARSH_STALKER,
    MARSH_DRAKE,
    HAMRUT,
    KRANROT,
    HARIT_SHAMAN,
    HARIT_MATRIARCH,
    BLOODY_QUEEN,
    CAVE_MAIDEN,
    CAVE_KEEPER,
    CAVE_KEEPER_HOLD,
    CAVE_MAIDEN_HOLD,
    ABYSSAL_JEWEL_1,
    ABYSSAL_JEWEL_2,
    ABYSSAL_JEWEL_3,
    GUARDIAN_MARA,
    GUARDIAN_MUSFEL,
    GUARDIAN_PYTON,
    SACRIFICE_OF_SACRIFICED,
    HARIT_ZEALOT,
];
const Q337_ATTACK_NPCS: &[i32] = &[
    BLOODY_QUEEN,
    ABYSSAL_JEWEL_1,
    ABYSSAL_JEWEL_2,
    ABYSSAL_JEWEL_3,
];
const Q337_QUEST_SPAWNS: &[i32] = &[
    ABYSSAL_JEWEL_3,
    GUARDIAN_MARA,
    GUARDIAN_MUSFEL,
    GUARDIAN_PYTON,
    SACRIFICE_OF_SACRIFICED,
    HARIT_ZEALOT,
];

const FEATHER_OF_GABRIELLE: i32 = 3852;
const MARSH_STALKER_HORN: i32 = 3853;
const MARSH_DRAKE_TALONS: i32 = 3854;
const KRANROT_SKIN: i32 = 3855;
const HAMRUT_LEG: i32 = 3856;
const REMAINS_OF_SACRIFICED: i32 = 3857;
const TOTEM_OF_LAND_DRAGON: i32 = 3858;
const FRAGMENT_ABYSS_1: i32 = 3859;
const FRAGMENT_ABYSS_2: i32 = 3860;
const FRAGMENT_ABYSS_3: i32 = 3861;
const MARA_FANG: i32 = 3862;
const MUSFEL_FANG: i32 = 3863;
const MARK_OF_WATCHMAN: i32 = 3864;
const PORTAL_STONE: i32 = 3865;

// `PORTAL_STONE` (3865) is the permanent Antharas Lair entry item; never strip on abort.
const Q337_QUEST_ITEMS: &[i32] = &[
    FEATHER_OF_GABRIELLE,
    MARSH_STALKER_HORN,
    MARSH_DRAKE_TALONS,
    KRANROT_SKIN,
    HAMRUT_LEG,
    REMAINS_OF_SACRIFICED,
    TOTEM_OF_LAND_DRAGON,
    FRAGMENT_ABYSS_1,
    FRAGMENT_ABYSS_2,
    FRAGMENT_ABYSS_3,
    MARA_FANG,
    MUSFEL_FANG,
    MARK_OF_WATCHMAN,
];

// =========================================================================
// Q348: An Arrogant Search
// =========================================================================

const Q348_MIN_LEVEL: i32 = 60;

const HANELLIN: i32 = 7864;
const CLAUDIA_ATHEBALT: i32 = 8001;
const MARTIEN: i32 = 7645;
const HARNE: i32 = 7144;
const HOLY_ARK_1: i32 = 7977;
const HOLY_ARK_2: i32 = 7978;
const HOLY_ARK_3: i32 = 7979;
const ARK_GUARDIAN_CORPSE: i32 = 7980;

const Q348_START_NPCS: &[i32] = &[HANELLIN];
const Q348_NPCS: &[i32] = &[
    HANELLIN,
    CLAUDIA_ATHEBALT,
    MARTIEN,
    HARNE,
    HOLY_ARK_1,
    HOLY_ARK_2,
    HOLY_ARK_3,
    ARK_GUARDIAN_CORPSE,
];

const LESSER_GIANT_MAGE: i32 = 657;
const LESSER_GIANT_ELDER: i32 = 658;
const ARK_GUARDIAN_ELBEROTH: i32 = 5182;
const ARK_GUARDIAN_SHADOWFANG: i32 = 5183;
const ANGEL_KILLER: i32 = 5184;
const PLATINUM_SHAMAN: i32 = 828;
const PLATINUM_OVERLORD: i32 = 829;
const GUARDIAN_ANGEL: i32 = 830;
const SEAL_ANGEL: i32 = 831;

const SEAL_ANGEL_R: i32 = 860;
const Q348_KILL_NPCS: &[i32] = &[
    LESSER_GIANT_MAGE,
    LESSER_GIANT_ELDER,
    ARK_GUARDIAN_ELBEROTH,
    ARK_GUARDIAN_SHADOWFANG,
    ANGEL_KILLER,
    PLATINUM_SHAMAN,
    PLATINUM_OVERLORD,
    GUARDIAN_ANGEL,
    SEAL_ANGEL,
    SEAL_ANGEL_R,
];
const Q348_ATTACK_NPCS: &[i32] = &[
    PLATINUM_SHAMAN,
    PLATINUM_OVERLORD,
    GUARDIAN_ANGEL,
    SEAL_ANGEL,
    SEAL_ANGEL_R,
];
// Optional Hanellin bonus materials / B-grade weapon parts awarded on the money branch.
const Q348_BONUS_REWARDS: &[(i32, i64)] = &[
    (1872, 10),
    (1874, 5),
    (1879, 5),
    (1881, 5),
    (1887, 3),
    (1888, 3),
    (4042, 1),
    (4104, 1),
    (4105, 1),
    (4106, 1),
    (4107, 1),
    (4108, 1),
    (4109, 1),
    (4110, 1),
    (4111, 1),
    (4112, 1),
    (4113, 1),
    (4114, 1),
    (4115, 1),
    (4117, 1),
    (4118, 1),
    (4119, 1),
    (4120, 1),
    (4121, 1),
];
const Q348_QUEST_SPAWNS: &[i32] = &[
    ARK_GUARDIAN_ELBEROTH,
    ARK_GUARDIAN_SHADOWFANG,
    ANGEL_KILLER,
];

const TITANS_POWERSTONE: i32 = 4287;
const HANELLIN_LETTER_1: i32 = 4288;
const HANELLIN_LETTER_2: i32 = 4289;
const HANELLIN_LETTER_3: i32 = 4290;
const ARK_KEY_1: i32 = 4291;
const ARK_KEY_2: i32 = 4292;
const ARK_KEY_3: i32 = 4293;
const WHITE_FABRIC: i32 = 4294;
const BLOODED_FABRIC: i32 = 4295;
const BOOK_OF_SAINT: i32 = 4397;
const BLOOD_OF_SAINT: i32 = 4398;
const BOUGH_OF_SAINT: i32 = 4399;
const GREATER_HEALING_POTION: i32 = 1539;
const ANTIDOTE: i32 = 1831;

const Q348_MONEY_ADENA: i64 = 49_000;

// `BLOODED_FABRIC` (4295) is the permanent Baium entry / Q234 trade token; never strip on abort.
const Q348_QUEST_ITEMS: &[i32] = &[
    TITANS_POWERSTONE,
    HANELLIN_LETTER_1,
    HANELLIN_LETTER_2,
    HANELLIN_LETTER_3,
    ARK_KEY_1,
    ARK_KEY_2,
    ARK_KEY_3,
    WHITE_FABRIC,
    BOOK_OF_SAINT,
    BLOOD_OF_SAINT,
    BOUGH_OF_SAINT,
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

fn with_cond(ctx: &MidQuestContext, cond: i32) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn with_flag(ctx: &MidQuestContext, key: &str, val: &str) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert(key.to_owned(), val.to_owned());
    vars
}

fn flag_set(ctx: &MidQuestContext, key: &str) -> bool {
    ctx.get_int(key) > 0
}

// =========================================================================
// Q337 Logic
// =========================================================================

fn q337_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Audience with the Land Dragon",
            "You already possess the Portal Stone granted by Antharas Watchman Theodric.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != GABRIELLE {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q337_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Gabrielle",
                "Only seasoned warriors of level 50 or higher may seek an audience with Antharas.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Gabrielle",
            "Gather the four Marks of Watchman from Kaiena, Orven, Kendra, and Chakiris to prove your resolve.",
            &link(337, "start", "Accept Audience with the Land Dragon"),
        ));
    }

    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, KAIENA) if !flag_set(ctx, "kaiena_done") => {
            if ctx.has(MARSH_STALKER_HORN) && ctx.has(MARSH_DRAKE_TALONS) {
                MidQuestOutcome::html_only(page(
                    "Magister Kaiena",
                    "You brought both the Marsh Stalker Horn and Marsh Drake Talons.",
                    &link(337, "kaiena_mark", "Claim Mark of Watchman"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Magister Kaiena",
                    "Hunt Marsh Stalkers and Marsh Drakes in the Blazing Swamp for a horn and talons.",
                    "",
                ))
            }
        }
        (1, ORVEN) if !flag_set(ctx, "orven_done") => {
            if ctx.has(REMAINS_OF_SACRIFICED) {
                MidQuestOutcome::html_only(page(
                    "High Priest Orven",
                    "You laid the sacrificed spirits to rest.",
                    &link(337, "orven_mark", "Claim Mark of Watchman"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "High Priest Orven",
                    "Defeat the Bloody Queens at the Forbidden Gateway and their Sacrifice of Sacrificed spirits.",
                    "",
                ))
            }
        }
        (1, KENDRA) if !flag_set(ctx, "kendra_done") => {
            if ctx.has(TOTEM_OF_LAND_DRAGON) {
                MidQuestOutcome::html_only(page(
                    "Master Kendra",
                    "You seized the Totem of Land Dragon.",
                    &link(337, "kendra_mark", "Claim Mark of Watchman"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Master Kendra",
                    "Defeat Harit Lizardman Shamans or Matriarchs in the Forest of Mirrors and slay the Harit Lizardman Zealot.",
                    "",
                ))
            }
        }
        (1, CHAKIRIS) if !flag_set(ctx, "chakiris_done") => {
            if ctx.has(KRANROT_SKIN) && ctx.has(HAMRUT_LEG) {
                MidQuestOutcome::html_only(page(
                    "Prefect Chakiris",
                    "You returned with Kranrot Skin and Hamrut Leg.",
                    &link(337, "chakiris_mark", "Claim Mark of Watchman"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Prefect Chakiris",
                    "Hunt Kranrots and Hamruts inside the Giant's Cave.",
                    "",
                ))
            }
        }
        (1, GABRIELLE) if ctx.count(MARK_OF_WATCHMAN) >= 4 => MidQuestOutcome::html_only(page(
            "Gabrielle",
            "All four watchmen vouch for you. Now help Moke in Gludin and Helton in Oren shatter the first two Abyssal Jewels.",
            &link(337, "phase_2", "Present the four Marks of Watchman"),
        )),
        (2, MOKE) if !flag_set(ctx, "moke_done") => {
            if ctx.has(FRAGMENT_ABYSS_1) && ctx.has(MARA_FANG) {
                MidQuestOutcome::html_only(page(
                    "Warehouse Chief Moke",
                    "You broke Abyssal Jewel 1 and recovered Mara Fang.",
                    &link(337, "moke_mark", "Claim Mark of Watchman"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Warehouse Chief Moke",
                    "Strike Abyssal Jewel 1 north of Gludin for its fragment and slay Jewel Guardian Mara for a Mara Fang.",
                    "",
                ))
            }
        }
        (2, HELTON) if !flag_set(ctx, "helton_done") => {
            if ctx.has(FRAGMENT_ABYSS_2) && ctx.has(MUSFEL_FANG) {
                MidQuestOutcome::html_only(page(
                    "Blacksmith Helton",
                    "You broke Abyssal Jewel 2 and recovered Musfel Fang.",
                    &link(337, "helton_mark", "Claim Mark of Watchman"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Blacksmith Helton",
                    "Strike Abyssal Jewel 2 in the Sea of Spores for its fragment and slay Jewel Guardian Musfel for a Musfel Fang.",
                    "",
                ))
            }
        }
        (2, GABRIELLE) if ctx.count(MARK_OF_WATCHMAN) >= 2 && flag_set(ctx, "moke_done") && flag_set(ctx, "helton_done") => {
            MidQuestOutcome::html_only(page(
                "Gabrielle",
                "Only the final seal remains. Seek Antharas Watchman Gilmore at the entrance to Dragon Valley.",
                &link(337, "phase_3", "Present Moke's and Helton's Marks"),
            ))
        }
        (3, GILMORE) => MidQuestOutcome::html_only(page(
            "Antharas Watchman Gilmore",
            "Hunt Cave Maidens and Cave Keepers in Dragon Valley to draw out Abyssal Jewel 3, then bring its fragment to Theodric.",
            &link(337, "gilmore_go", "Proceed to the third Abyssal Jewel"),
        )),
        (4, THEODRIC) if ctx.has(FRAGMENT_ABYSS_3) => MidQuestOutcome::html_only(page(
            "Antharas Watchman Theodric",
            "You bear the third fragment and the resolve of all watchmen. Take this Portal Stone to challenge Antharas.",
            &link(337, "finish", "Receive the Portal Stone"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Audience with the Land Dragon",
            "Complete the remaining Seal Watchman tasks to claim your Portal Stone.",
            "",
        )),
    }
}

fn q337_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q337_MIN_LEVEL && npc == GABRIELLE => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(FEATHER_OF_GABRIELLE, 1)],
                QuestStatus::Started,
                with_cond(ctx, 1),
            ))
            .sound(SOUND_ACCEPT);
            out.with_html(page("Gabrielle", "Show the Feather of Gabrielle to Kaiena, Orven, Kendra, and Chakiris.", ""))
        }
        "kaiena_mark"
            if ctx.is_started()
                && cond == 1
                && npc == KAIENA
                && !flag_set(ctx, "kaiena_done")
                && ctx.has(MARSH_STALKER_HORN)
                && ctx.has(MARSH_DRAKE_TALONS) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(MARSH_STALKER_HORN, 1), (MARSH_DRAKE_TALONS, 1)],
                vec![(MARK_OF_WATCHMAN, 1)],
                QuestStatus::Started,
                with_flag(ctx, "kaiena_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Magister Kaiena", "Take my Mark of Watchman.", ""))
        }
        "orven_mark"
            if ctx.is_started()
                && cond == 1
                && npc == ORVEN
                && !flag_set(ctx, "orven_done")
                && ctx.has(REMAINS_OF_SACRIFICED) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(REMAINS_OF_SACRIFICED, 1)],
                vec![(MARK_OF_WATCHMAN, 1)],
                QuestStatus::Started,
                with_flag(ctx, "orven_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("High Priest Orven", "Take my Mark of Watchman.", ""))
        }
        "kendra_mark"
            if ctx.is_started()
                && cond == 1
                && npc == KENDRA
                && !flag_set(ctx, "kendra_done")
                && ctx.has(TOTEM_OF_LAND_DRAGON) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(TOTEM_OF_LAND_DRAGON, 1)],
                vec![(MARK_OF_WATCHMAN, 1)],
                QuestStatus::Started,
                with_flag(ctx, "kendra_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Master Kendra", "Take my Mark of Watchman.", ""))
        }
        "chakiris_mark"
            if ctx.is_started()
                && cond == 1
                && npc == CHAKIRIS
                && !flag_set(ctx, "chakiris_done")
                && ctx.has(KRANROT_SKIN)
                && ctx.has(HAMRUT_LEG) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(KRANROT_SKIN, 1), (HAMRUT_LEG, 1)],
                vec![(MARK_OF_WATCHMAN, 1)],
                QuestStatus::Started,
                with_flag(ctx, "chakiris_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Prefect Chakiris", "Take my Mark of Watchman.", ""))
        }
        "phase_2" if ctx.is_started() && cond == 1 && npc == GABRIELLE && ctx.count(MARK_OF_WATCHMAN) >= 4 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(MARK_OF_WATCHMAN, ctx.count(MARK_OF_WATCHMAN))],
                Vec::new(),
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Gabrielle", "Visit Warehouse Chief Moke in Gludin and Blacksmith Helton in Oren.", ""))
        }
        "moke_mark"
            if ctx.is_started()
                && cond == 2
                && npc == MOKE
                && !flag_set(ctx, "moke_done")
                && ctx.has(FRAGMENT_ABYSS_1)
                && ctx.has(MARA_FANG) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(FRAGMENT_ABYSS_1, 1), (MARA_FANG, 1)],
                vec![(MARK_OF_WATCHMAN, 1)],
                QuestStatus::Started,
                with_flag(ctx, "moke_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Warehouse Chief Moke", "Take my Mark of Watchman.", ""))
        }
        "helton_mark"
            if ctx.is_started()
                && cond == 2
                && npc == HELTON
                && !flag_set(ctx, "helton_done")
                && ctx.has(FRAGMENT_ABYSS_2)
                && ctx.has(MUSFEL_FANG) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(FRAGMENT_ABYSS_2, 1), (MUSFEL_FANG, 1)],
                vec![(MARK_OF_WATCHMAN, 1)],
                QuestStatus::Started,
                with_flag(ctx, "helton_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Blacksmith Helton", "Take my Mark of Watchman.", ""))
        }
        "phase_3"
            if ctx.is_started()
                && cond == 2
                && npc == GABRIELLE
                && flag_set(ctx, "moke_done")
                && flag_set(ctx, "helton_done")
                && ctx.count(MARK_OF_WATCHMAN) >= 2 =>
        {
            let mut takes = vec![(MARK_OF_WATCHMAN, ctx.count(MARK_OF_WATCHMAN))];
            if ctx.has(FEATHER_OF_GABRIELLE) {
                takes.push((FEATHER_OF_GABRIELLE, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(takes, Vec::new(), QuestStatus::Started, with_cond(ctx, 3)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Gabrielle", "Speak with Antharas Watchman Gilmore at Dragon Valley.", ""))
        }
        "gilmore_go" if ctx.is_started() && cond == 3 && npc == GILMORE => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), QuestStatus::Started, with_cond(ctx, 4)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Antharas Watchman Gilmore", "Hunt Cave Maidens and Cave Keepers to reveal Abyssal Jewel 3.", ""))
        }
        "finish" if ctx.is_started() && cond == 4 && npc == THEODRIC && ctx.has(FRAGMENT_ABYSS_3) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(FRAGMENT_ABYSS_3, 1)],
                vec![(PORTAL_STONE, 1)],
                QuestStatus::Completed,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Antharas Watchman Theodric",
                "The Portal Stone is yours. Present it to the Heart of Warding when you are ready to enter Antharas' Lair.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q337_give_item_once(ctx: &MidQuestContext, item_id: i32) -> MidQuestOutcome {
    if ctx.has(item_id) {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(item_id, 1)],
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_ITEMGET);
    out
}

fn q337_on_attack(
    ctx: &MidQuestContext,
    npc_id: i32,
    damage: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || damage <= 0 {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, BLOODY_QUEEN) if !flag_set(ctx, "orven_done") && !ctx.has(REMAINS_OF_SACRIFICED) => {
            if !ctx.has_owned_spawn(SACRIFICE_OF_SACRIFICED) && rng() < 0.25 {
                let mut out = MidQuestOutcome::none();
                out.spawn_at_npc(SACRIFICE_OF_SACRIFICED, SPAWN_TTL_MS);
                return out;
            }
            MidQuestOutcome::none()
        }
        (2, ABYSSAL_JEWEL_1) if !flag_set(ctx, "moke_done") => {
            // C4 spawns Abyssal Jewel guardians at <= 80% HP and awards the fragment at <= 50% HP (or on kill).
            let hp = ctx.target_hp_pct;
            let can_spawn_guardian = hp.is_none_or(|p| p <= 0.80);
            let can_grant_fragment = hp.is_none_or(|p| p <= 0.50);
            let mut out = MidQuestOutcome::none();
            if can_spawn_guardian && !ctx.has(MARA_FANG) && !ctx.has_owned_spawn(GUARDIAN_MARA) {
                out.spawn_at_npc(GUARDIAN_MARA, SPAWN_TTL_MS);
            }
            if can_grant_fragment && !ctx.has(FRAGMENT_ABYSS_1) {
                out.apply_step(step_spec(
                    Vec::new(),
                    vec![(FRAGMENT_ABYSS_1, 1)],
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ITEMGET);
            }
            out
        }
        (2, ABYSSAL_JEWEL_2) if !flag_set(ctx, "helton_done") => {
            let hp = ctx.target_hp_pct;
            let can_spawn_guardian = hp.is_none_or(|p| p <= 0.80);
            let can_grant_fragment = hp.is_none_or(|p| p <= 0.50);
            let mut out = MidQuestOutcome::none();
            if can_spawn_guardian && !ctx.has(MUSFEL_FANG) && !ctx.has_owned_spawn(GUARDIAN_MUSFEL) {
                out.spawn_at_npc(GUARDIAN_MUSFEL, SPAWN_TTL_MS);
            }
            if can_grant_fragment && !ctx.has(FRAGMENT_ABYSS_2) {
                out.apply_step(step_spec(
                    Vec::new(),
                    vec![(FRAGMENT_ABYSS_2, 1)],
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ITEMGET);
            }
            out
        }
        (4, ABYSSAL_JEWEL_3) if !ctx.has(FRAGMENT_ABYSS_3) => {
            let hp = ctx.target_hp_pct;
            let can_spawn_guardian = hp.is_none_or(|p| p <= 0.80);
            let can_grant_fragment = hp.is_none_or(|p| p <= 0.50);
            let mut out = MidQuestOutcome::none();
            if can_spawn_guardian && !ctx.has_owned_spawn(GUARDIAN_PYTON) {
                out.spawn_at_npc(GUARDIAN_PYTON, SPAWN_TTL_MS);
            }
            if can_grant_fragment {
                out.apply_step(step_spec(
                    Vec::new(),
                    vec![(FRAGMENT_ABYSS_3, 1)],
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ITEMGET);
            }
            out
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q337_on_kill(ctx: &MidQuestContext, npc_id: i32, rng: &mut impl FnMut() -> f64) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    match (ctx.cond(), npc_id) {
        (1, MARSH_STALKER) if !flag_set(ctx, "kaiena_done") && rng() < 0.2 => {
            q337_give_item_once(ctx, MARSH_STALKER_HORN)
        }
        (1, MARSH_DRAKE) if !flag_set(ctx, "kaiena_done") && rng() < 0.2 => {
            q337_give_item_once(ctx, MARSH_DRAKE_TALONS)
        }
        (1, KRANROT) if !flag_set(ctx, "chakiris_done") && rng() < 0.2 => {
            q337_give_item_once(ctx, KRANROT_SKIN)
        }
        (1, HAMRUT) if !flag_set(ctx, "chakiris_done") && rng() < 0.2 => {
            q337_give_item_once(ctx, HAMRUT_LEG)
        }
        (1, BLOODY_QUEEN)
            if !flag_set(ctx, "orven_done")
                && !ctx.has(REMAINS_OF_SACRIFICED)
                && !ctx.has_owned_spawn(SACRIFICE_OF_SACRIFICED) =>
        {
            let mut out = MidQuestOutcome::none();
            out.spawn_at_npc(SACRIFICE_OF_SACRIFICED, SPAWN_TTL_MS);
            out
        }
        (1, SACRIFICE_OF_SACRIFICED) if !flag_set(ctx, "orven_done") => {
            q337_give_item_once(ctx, REMAINS_OF_SACRIFICED)
        }
        (1, HARIT_SHAMAN | HARIT_MATRIARCH)
            if !flag_set(ctx, "kendra_done")
                && !ctx.has(TOTEM_OF_LAND_DRAGON)
                && !ctx.has_owned_spawn(HARIT_ZEALOT)
                && rng() < 0.25 =>
        {
            let mut out = MidQuestOutcome::none();
            out.spawn_at_npc(HARIT_ZEALOT, SPAWN_TTL_MS);
            out
        }
        (1, HARIT_ZEALOT) if !flag_set(ctx, "kendra_done") => {
            q337_give_item_once(ctx, TOTEM_OF_LAND_DRAGON)
        }
        (2, ABYSSAL_JEWEL_1) if !flag_set(ctx, "moke_done") => q337_give_item_once(ctx, FRAGMENT_ABYSS_1),
        (2, GUARDIAN_MARA) if !flag_set(ctx, "moke_done") => q337_give_item_once(ctx, MARA_FANG),
        (2, ABYSSAL_JEWEL_2) if !flag_set(ctx, "helton_done") => q337_give_item_once(ctx, FRAGMENT_ABYSS_2),
        (2, GUARDIAN_MUSFEL) if !flag_set(ctx, "helton_done") => q337_give_item_once(ctx, MUSFEL_FANG),
        (4, CAVE_MAIDEN | CAVE_KEEPER | CAVE_MAIDEN_HOLD | CAVE_KEEPER_HOLD)
            if !ctx.has(FRAGMENT_ABYSS_3)
                && !ctx.has_owned_spawn(ABYSSAL_JEWEL_3)
                && rng() < 0.15 =>
        {
            let mut out = MidQuestOutcome::none();
            out.spawn_at_npc(ABYSSAL_JEWEL_3, SPAWN_TTL_MS);
            out
        }
        (4, ABYSSAL_JEWEL_3 | GUARDIAN_PYTON) => q337_give_item_once(ctx, FRAGMENT_ABYSS_3),
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q348 Logic
// =========================================================================

fn q348_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        if npc_id != HANELLIN {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q348_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Magister Hanellin",
                "Come back once you have reached level 60.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Magister Hanellin",
            "Bring me a Titan's Powerstone from the Lesser Giant Mages and Elders in Giant's Cave.",
            &link(348, "start", "Accept An Arrogant Search"),
        ));
    }

    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, HANELLIN) => MidQuestOutcome::html_only(page(
            "Magister Hanellin",
            "Hunt Lesser Giant Mages and Lesser Giant Elders for a Titan's Powerstone.",
            "",
        )),
        (2, HANELLIN) if ctx.has(TITANS_POWERSTONE) => MidQuestOutcome::html_only(page(
            "Magister Hanellin",
            "Deliver my three letters to Claudia Athebaldt, Martien, and Magister Harne to retrieve the three relics of Saint Solina.",
            &link(348, "take_letters", "Hand over Titan's Powerstone"),
        )),
        (4, CLAUDIA_ATHEBALT) if ctx.has(HANELLIN_LETTER_1) => MidQuestOutcome::html_only(page(
            "Claudia Athebaldt",
            "The Book of Saint lies inside Holy Ark of Secrecy 2 near the Cemetery.",
            &link(348, "claudia_ack", "Hand over Hanellin's 1st Letter"),
        )),
        (4, HOLY_ARK_2) if !ctx.has(BOOK_OF_SAINT) => {
            if ctx.has(ARK_KEY_2) {
                MidQuestOutcome::html_only(page(
                    "Holy Ark of Secrecy 2",
                    "Use the 2nd Key of Ark to claim the Book of Saint.",
                    &link(348, "open_ark_2", "Unlock Holy Ark of Secrecy 2"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Holy Ark of Secrecy 2",
                    "A guardian watches over this sealed ark.",
                    &link(348, "spawn_elberoth", "Disturb the seal"),
                ))
            }
        }
        (4, MARTIEN) if ctx.has(HANELLIN_LETTER_2) => MidQuestOutcome::html_only(page(
            "Martien",
            "The Bough of Saint rests inside Holy Ark of Secrecy 3 above Tanor Canyon.",
            &link(348, "martien_ack", "Hand over Hanellin's 2nd Letter"),
        )),
        (4, HOLY_ARK_3) if !ctx.has(BOUGH_OF_SAINT) => {
            if ctx.has(ARK_KEY_3) {
                MidQuestOutcome::html_only(page(
                    "Holy Ark of Secrecy 3",
                    "Use the 3rd Key of Ark to claim the Bough of Saint.",
                    &link(348, "open_ark_3", "Unlock Holy Ark of Secrecy 3"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Holy Ark of Secrecy 3",
                    "A fierce archer guards this ark.",
                    &link(348, "spawn_shadowfang", "Disturb the seal"),
                ))
            }
        }
        (4, HARNE) if ctx.has(HANELLIN_LETTER_3) => MidQuestOutcome::html_only(page(
            "Magister Harne",
            "Inspect the Ark Guardian's Corpse in the Dark Elf hills to find the key for Holy Ark of Secrecy 1.",
            &link(348, "harne_ack", "Hand over Hanellin's 3rd Letter"),
        )),
        (4, ARK_GUARDIAN_CORPSE) if !ctx.has(ARK_KEY_1) && !ctx.has(BLOOD_OF_SAINT) => {
            if flag_set(ctx, "angel_killer_dead") {
                MidQuestOutcome::html_only(page(
                    "Ark Guardian's Corpse",
                    "The fallen guardian's hand clenches the 1st Key of Ark.",
                    &link(348, "take_key_1", "Take the 1st Key of Ark"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Ark Guardian's Corpse",
                    "Something undead stirs beside the corpse.",
                    &link(348, "spawn_angel_killer", "Search the corpse"),
                ))
            }
        }
        (4, HOLY_ARK_1) if !ctx.has(BLOOD_OF_SAINT) && ctx.has(ARK_KEY_1) => MidQuestOutcome::html_only(page(
            "Holy Ark of Secrecy 1",
            "Use the 1st Key of Ark to claim the Blood of Saint.",
            &link(348, "open_ark_1", "Unlock Holy Ark of Secrecy 1"),
        )),
        (4, HANELLIN)
            if ctx.has(BOOK_OF_SAINT) && ctx.has(BLOOD_OF_SAINT) && ctx.has(BOUGH_OF_SAINT) =>
        {
            MidQuestOutcome::html_only(page(
                "Magister Hanellin",
                "Bring me 1 Greater Healing Potion and 5 Antidotes to finish preparing the White Fabric.",
                &link(348, "deliver_relics", "Hand over the three relics"),
            ))
        }
        (22, HANELLIN) => {
            if ctx.count(GREATER_HEALING_POTION) >= 1 && ctx.count(ANTIDOTE) >= 5 {
                MidQuestOutcome::html_only(page(
                    "Magister Hanellin",
                    "How do you wish to be repaid?",
                    &format!(
                        "{}<br>{}",
                        link(348, "branch_emperor", "Meet the Emperor (1 fabric)"),
                        link(348, "branch_money", "Make some money (1 + 9 fabrics)"),
                    ),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Magister Hanellin",
                    "I still need 1 Greater Healing Potion and 5 Antidotes.",
                    "",
                ))
            }
        }
        (24, HANELLIN) => MidQuestOutcome::html_only(page(
            "Magister Hanellin",
            "Soak the White Fabric in the blood of Platinum Tribe Shamans or Overlords on the 7th floor of the Tower of Insolence.",
            "",
        )),
        (25, HANELLIN) if ctx.has(BLOODED_FABRIC) => {
            if ctx.get_int("path") == 2 {
                MidQuestOutcome::html_only(page(
                    "Magister Hanellin",
                    "Bring me nine more Blooded Fabrics from the Guardian Angels and Seal Angels on the 10th floor.",
                    &link(348, "take_nine_fabrics", "Exchange 1 Blooded Fabric for 9 White Fabrics"),
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Magister Hanellin",
                    "The Emperor awaits. Keep your Blooded Fabric to pass the Angelic Vortex.",
                    &link(348, "finish_emperor", "Complete the audience preparation"),
                ))
            }
        }
        (26, HANELLIN) => MidQuestOutcome::html_only(page(
            "Magister Hanellin",
            "Soak your remaining White Fabrics in the blood of Guardian Angels and Seal Angels on the 10th floor of the Tower of Insolence.",
            "",
        )),
        (27, HANELLIN) if ctx.has(BLOODED_FABRIC) => MidQuestOutcome::html_only(page(
            "Magister Hanellin",
            "All nine fabrics are bloodied. Keep them for Baium or Master Kaspar, and conclude your contract.",
            &link(348, "finish_money", "Conclude the contract (keep Blooded Fabrics)"),
        )),
        (27, HANELLIN) => MidQuestOutcome::html_only(page(
            "Magister Hanellin",
            "Return with your Blooded Fabric to conclude the contract.",
            "",
        )),
        _ => MidQuestOutcome::html_only(page(
            "An Arrogant Search",
            "Follow Hanellin's instructions to soak the White Fabric into Blooded Fabric.",
            "",
        )),
    }
}

fn q348_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q348_MIN_LEVEL && npc == HANELLIN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Magister Hanellin", "Hunt Lesser Giant Mages and Elders in Giant's Cave for a Titan's Powerstone.", ""))
        }
        "take_letters"
            if ctx.is_started() && cond == 2 && npc == HANELLIN && ctx.has(TITANS_POWERSTONE) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(TITANS_POWERSTONE, 1)],
                vec![
                    (HANELLIN_LETTER_1, 1),
                    (HANELLIN_LETTER_2, 1),
                    (HANELLIN_LETTER_3, 1),
                ],
                QuestStatus::Started,
                with_cond(ctx, 4),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Magister Hanellin", "Seek Claudia Athebaldt, Martien, and Magister Harne.", ""))
        }
        "claudia_ack" if ctx.is_started() && cond == 4 && npc == CLAUDIA_ATHEBALT && ctx.has(HANELLIN_LETTER_1) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(HANELLIN_LETTER_1, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_flag(ctx, "claudia_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Claudia Athebaldt", "Open Holy Ark of Secrecy 2 near the Cemetery.", ""))
        }
        "spawn_elberoth" if ctx.is_started() && cond == 4 && npc == HOLY_ARK_2 && !ctx.has(ARK_KEY_2) && !ctx.has(BOOK_OF_SAINT) => {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(ARK_GUARDIAN_ELBEROTH) {
                out.spawn_at_npc(ARK_GUARDIAN_ELBEROTH, SPAWN_TTL_MS);
            }
            out.with_html(page("Holy Ark of Secrecy 2", "Ark Guardian Elberoth attacks!", ""))
        }
        "open_ark_2" if ctx.is_started() && cond == 4 && npc == HOLY_ARK_2 && ctx.has(ARK_KEY_2) && !ctx.has(BOOK_OF_SAINT) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(ARK_KEY_2, 1)],
                vec![(BOOK_OF_SAINT, 1)],
                QuestStatus::Started,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Holy Ark of Secrecy 2", "You recovered the Book of Saint.", ""))
        }
        "martien_ack" if ctx.is_started() && cond == 4 && npc == MARTIEN && ctx.has(HANELLIN_LETTER_2) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(HANELLIN_LETTER_2, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_flag(ctx, "martien_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Martien", "Open Holy Ark of Secrecy 3 above Tanor Canyon.", ""))
        }
        "spawn_shadowfang" if ctx.is_started() && cond == 4 && npc == HOLY_ARK_3 && !ctx.has(ARK_KEY_3) && !ctx.has(BOUGH_OF_SAINT) => {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(ARK_GUARDIAN_SHADOWFANG) {
                out.spawn_at_npc(ARK_GUARDIAN_SHADOWFANG, SPAWN_TTL_MS);
            }
            out.with_html(page("Holy Ark of Secrecy 3", "Ark Guardian Shadowfang attacks!", ""))
        }
        "open_ark_3" if ctx.is_started() && cond == 4 && npc == HOLY_ARK_3 && ctx.has(ARK_KEY_3) && !ctx.has(BOUGH_OF_SAINT) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(ARK_KEY_3, 1)],
                vec![(BOUGH_OF_SAINT, 1)],
                QuestStatus::Started,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Holy Ark of Secrecy 3", "You recovered the Bough of Saint.", ""))
        }
        "harne_ack" if ctx.is_started() && cond == 4 && npc == HARNE && ctx.has(HANELLIN_LETTER_3) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(HANELLIN_LETTER_3, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_flag(ctx, "harne_done", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Magister Harne", "Search the Ark Guardian's Corpse for the key to Holy Ark of Secrecy 1.", ""))
        }
        "spawn_angel_killer" if ctx.is_started() && cond == 4 && npc == ARK_GUARDIAN_CORPSE && !flag_set(ctx, "angel_killer_dead") => {
            let mut out = MidQuestOutcome::none();
            if !ctx.has_owned_spawn(ANGEL_KILLER) {
                out.spawn_at_npc(ANGEL_KILLER, SPAWN_TTL_MS);
            }
            out.with_html(page("Ark Guardian's Corpse", "Angel Killer rises to defend the corpse!", ""))
        }
        "take_key_1" if ctx.is_started() && cond == 4 && npc == ARK_GUARDIAN_CORPSE && flag_set(ctx, "angel_killer_dead") && !ctx.has(ARK_KEY_1) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(ARK_KEY_1, 1)],
                QuestStatus::Started,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Ark Guardian's Corpse", "Use the 1st Key of Ark on Holy Ark of Secrecy 1.", ""))
        }
        "open_ark_1" if ctx.is_started() && cond == 4 && npc == HOLY_ARK_1 && ctx.has(ARK_KEY_1) && !ctx.has(BLOOD_OF_SAINT) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(ARK_KEY_1, 1)],
                vec![(BLOOD_OF_SAINT, 1)],
                QuestStatus::Started,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page("Holy Ark of Secrecy 1", "You recovered the Blood of Saint.", ""))
        }
        "deliver_relics"
            if ctx.is_started()
                && cond == 4
                && npc == HANELLIN
                && ctx.has(BOOK_OF_SAINT)
                && ctx.has(BLOOD_OF_SAINT)
                && ctx.has(BOUGH_OF_SAINT) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(BOOK_OF_SAINT, 1), (BLOOD_OF_SAINT, 1), (BOUGH_OF_SAINT, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_cond(ctx, 22),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Magister Hanellin", "Bring me 1 Greater Healing Potion and 5 Antidotes.", ""))
        }
        "branch_emperor" | "branch_money"
            if ctx.is_started()
                && cond == 22
                && npc == HANELLIN
                && ctx.count(GREATER_HEALING_POTION) >= 1
                && ctx.count(ANTIDOTE) >= 5 =>
        {
            let path = if event == "branch_emperor" { "1" } else { "2" };
            let mut vars = with_cond(ctx, 24);
            vars.insert("path".to_owned(), path.to_owned());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(GREATER_HEALING_POTION, 1), (ANTIDOTE, 5)],
                vec![(WHITE_FABRIC, 1)],
                QuestStatus::Started,
                vars,
            ))
            .sound(SOUND_ITEMGET);
            out.with_html(page(
                "Magister Hanellin",
                "Take this White Fabric to the 7th floor of the Tower of Insolence and soak it on Platinum Tribe Shamans or Overlords.",
                "",
            ))
        }
        "take_nine_fabrics"
            if ctx.is_started()
                && cond == 25
                && npc == HANELLIN
                && ctx.get_int("path") == 2
                && ctx.has(BLOODED_FABRIC) =>
        {
            let mut vars = with_cond(ctx, 26);
            vars.insert("path".to_owned(), "3".to_owned());
            let adena = ctx.scaled_adena(Q348_MONEY_ADENA);
            let mut gives = vec![(WHITE_FABRIC, 9)];
            if adena > 0 {
                gives.push((ADENA_ITEM_ID, adena));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(BLOODED_FABRIC, 1)],
                gives,
                QuestStatus::Started,
                vars,
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Magister Hanellin",
                "Take these 9 White Fabrics to the 10th floor and soak them on Guardian Angels or Seal Angels.",
                "",
            ))
        }
        "finish_emperor"
            if ctx.is_started()
                && cond == 25
                && npc == HANELLIN
                && ctx.get_int("path") != 2
                && ctx.has(BLOODED_FABRIC) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                QuestStatus::Created,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Magister Hanellin",
                "Keep your Blooded Fabric to approach Baium. You may repeat this contract whenever you need more.",
                "",
            ))
        }
        "finish_money" if ctx.is_started() && cond == 27 && npc == HANELLIN && ctx.has(BLOODED_FABRIC) => {
            let bonus = Q348_BONUS_REWARDS[rng_index(Q348_BONUS_REWARDS.len(), rng())];
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![bonus],
                QuestStatus::Created,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Magister Hanellin",
                "Our business is complete. Keep your Blooded Fabrics for Baium or Master Kaspar, and take this bonus.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q348_soak_fabric(ctx: &MidQuestContext, target_cond: i32, advance_when_last: bool) -> MidQuestOutcome {
    let white_count = ctx.count(WHITE_FABRIC);
    if white_count <= 0 {
        return MidQuestOutcome::none();
    }
    let vars = if advance_when_last && white_count == 1 {
        with_cond(ctx, target_cond)
    } else {
        ctx.variables.clone()
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        vec![(WHITE_FABRIC, 1)],
        vec![(BLOODED_FABRIC, 1)],
        QuestStatus::Started,
        vars,
    ))
    .sound(if advance_when_last && white_count == 1 {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    });
    out
}

fn q348_on_attack(
    ctx: &MidQuestContext,
    npc_id: i32,
    damage: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || damage <= 0 || !ctx.has(WHITE_FABRIC) {
        return MidQuestOutcome::none();
    }
    match (ctx.cond(), npc_id) {
        (24, PLATINUM_SHAMAN | PLATINUM_OVERLORD) if rng() < 0.05 => {
            q348_soak_fabric(ctx, 25, true)
        }
        (26, GUARDIAN_ANGEL | SEAL_ANGEL | SEAL_ANGEL_R) if rng() < 0.05 => {
            q348_soak_fabric(ctx, 27, true)
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q348_on_kill(ctx: &MidQuestContext, npc_id: i32, rng: &mut impl FnMut() -> f64) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    match (ctx.cond(), npc_id) {
        (1, LESSER_GIANT_MAGE | LESSER_GIANT_ELDER)
            if !ctx.has(TITANS_POWERSTONE) && rng() < 0.25 =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(TITANS_POWERSTONE, 1)],
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_ITEMGET);
            out
        }
        (4, ARK_GUARDIAN_ELBEROTH) if !ctx.has(ARK_KEY_2) && !ctx.has(BOOK_OF_SAINT) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(ARK_KEY_2, 1)],
                QuestStatus::Started,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            out
        }
        (4, ARK_GUARDIAN_SHADOWFANG) if !ctx.has(ARK_KEY_3) && !ctx.has(BOUGH_OF_SAINT) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(ARK_KEY_3, 1)],
                QuestStatus::Started,
                ctx.variables.clone(),
            ))
            .sound(SOUND_ITEMGET);
            out
        }
        (4, ANGEL_KILLER) if !flag_set(ctx, "angel_killer_dead") => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                QuestStatus::Started,
                with_flag(ctx, "angel_killer_dead", "1"),
            ))
            .sound(SOUND_MIDDLE);
            out
        }
        (24, PLATINUM_SHAMAN | PLATINUM_OVERLORD) if rng() < 0.35 => {
            q348_soak_fabric(ctx, 25, true)
        }
        (26, GUARDIAN_ANGEL | SEAL_ANGEL | SEAL_ANGEL_R) if rng() < 0.35 => {
            q348_soak_fabric(ctx, 27, true)
        }
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Dispatch & Metadata
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        348 => {
            let mut items = Vec::with_capacity(1 + Q348_BONUS_REWARDS.len());
            items.push(ADENA_ITEM_ID);
            items.extend(Q348_BONUS_REWARDS.iter().map(|&(item_id, _)| item_id));
            items
        }
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        337 => Some(MidQuestMeta {
            id: 337,
            name: "Audience with the Land Dragon",
            npcs: Q337_NPCS,
            start_npcs: Q337_START_NPCS,
            kill_npcs: Q337_KILL_NPCS,
            quest_items: Q337_QUEST_ITEMS,
            quest_spawns: Q337_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        348 => Some(MidQuestMeta {
            id: 348,
            name: "An Arrogant Search",
            npcs: Q348_NPCS,
            start_npcs: Q348_START_NPCS,
            kill_npcs: Q348_KILL_NPCS,
            quest_items: Q348_QUEST_ITEMS,
            quest_spawns: Q348_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        _ => None,
    }
}

pub fn attack_npcs(id: i32) -> &'static [i32] {
    match id {
        337 => Q337_ATTACK_NPCS,
        348 => Q348_ATTACK_NPCS,
        _ => &[],
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match (id, event) {
        (337, "start" | "phase_2" | "phase_3") => MidEventNpcs::One(GABRIELLE),
        (337, "kaiena_mark") => MidEventNpcs::One(KAIENA),
        (337, "orven_mark") => MidEventNpcs::One(ORVEN),
        (337, "kendra_mark") => MidEventNpcs::One(KENDRA),
        (337, "chakiris_mark") => MidEventNpcs::One(CHAKIRIS),
        (337, "moke_mark") => MidEventNpcs::One(MOKE),
        (337, "helton_mark") => MidEventNpcs::One(HELTON),
        (337, "gilmore_go") => MidEventNpcs::One(GILMORE),
        (337, "finish") => MidEventNpcs::One(THEODRIC),

        (348, "start" | "take_letters" | "deliver_relics" | "branch_emperor" | "branch_money" | "take_nine_fabrics" | "finish_emperor" | "finish_money") => {
            MidEventNpcs::One(HANELLIN)
        }
        (348, "claudia_ack") => MidEventNpcs::One(CLAUDIA_ATHEBALT),
        (348, "spawn_elberoth" | "open_ark_2") => MidEventNpcs::One(HOLY_ARK_2),
        (348, "martien_ack") => MidEventNpcs::One(MARTIEN),
        (348, "spawn_shadowfang" | "open_ark_3") => MidEventNpcs::One(HOLY_ARK_3),
        (348, "harne_ack") => MidEventNpcs::One(HARNE),
        (348, "spawn_angel_killer" | "take_key_1") => MidEventNpcs::One(ARK_GUARDIAN_CORPSE),
        (348, "open_ark_1") => MidEventNpcs::One(HOLY_ARK_1),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        337 => !ctx.is_completed() && (ctx.is_started() || ctx.level >= Q337_MIN_LEVEL),
        348 => ctx.is_started() || ctx.level >= Q348_MIN_LEVEL,
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match id {
        337 => q337_on_talk(ctx, npc_id),
        348 => q348_on_talk(ctx, npc_id),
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
        337 => q337_on_event(ctx, event),
        348 => q348_on_event(ctx, event, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_attack(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    damage: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        337 => q337_on_attack(ctx, npc_id, damage, rng),
        348 => q348_on_attack(ctx, npc_id, damage, rng),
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
        337 => q337_on_kill(ctx, npc_id, rng),
        348 => q348_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let items: &[i32] = match id {
        337 => Q337_QUEST_ITEMS,
        348 => Q348_QUEST_ITEMS,
        _ => return MidQuestOutcome::none(),
    };
    let mut out = MidQuestOutcome::none();
    out.abandon(items);
    out
}
