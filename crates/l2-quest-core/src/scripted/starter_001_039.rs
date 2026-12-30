//! Starter and errand quests (`Q001..Q019`, `Q031`, `Q032`, `Q038`, `Q039`).

use crate::declarative::QuestStatus;
use crate::scripted::{
    link, page, quest_drop_amount, ScriptedContext, ScriptedMeta, ScriptedOutcome, COND_ONLY,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 31, 32, 38, 39,
];

// Q001 — Letters of Love
const Q001_DARIN: i32 = 7048;
const Q001_ROXXY: i32 = 7006;
const Q001_BAULRO: i32 = 7033;
const Q001_LETTER: i32 = 687;
const Q001_KERCHIEF: i32 = 688;
const Q001_RECEIPT: i32 = 1079;
const Q001_POTION: i32 = 1080;
const Q001_NECKLACE: i32 = 906;

// Q002 — What Women Want
const Q002_ARUJIEN: i32 = 7223;
const Q002_MIRABEL: i32 = 7146;
const Q002_HERBIEL: i32 = 7150;
const Q002_GREENIS: i32 = 7157;
const Q002_LETTER_1: i32 = 1092;
const Q002_LETTER_2: i32 = 1093;
const Q002_LETTER_3: i32 = 1094;
const Q002_POETRY_BOOK: i32 = 689;
const Q002_GREENIS_LETTER: i32 = 693;
const Q002_MAGE_EARRING: i32 = 113;

// Q003 — Will the Seal be Broken?
const Q003_TALLOTH: i32 = 7141;
const Q003_EYE: i32 = 1081;
const Q003_STONE: i32 = 1082;
const Q003_BLOOD: i32 = 1083;
const Q003_ENCHANT_ARMOR_D: i32 = 956;

// Q004 — Long Live the Pa'agrio Lord!
const Q004_NAKUSIN: i32 = 7578;
const Q004_GIFTS: &[(i32, i32)] = &[
    (7585, 1542), // Tataru Zu Hestui: Bear Fur Cloak
    (7566, 1541), // Varkees: Honey Khandar
    (7562, 1543), // Grookin: Bloody Axe
    (7560, 1544), // Uska: Ancestor Skull
    (7559, 1545), // Kunai: Spider Dust
    (7587, 1546), // Gantaki Zu Urutu: Deep Sea Orb
];
const Q004_CLUB: i32 = 4;

// Q005 — Miner's Favor
const Q005_BOLTER: i32 = 7554;
const Q005_SHARI: i32 = 7517;
const Q005_GARITA: i32 = 7518;
const Q005_REED: i32 = 7520;
const Q005_BRUNON: i32 = 7526;
const Q005_LIST: i32 = 1547;
const Q005_BOOTS: i32 = 1548;
const Q005_PICK: i32 = 1549;
const Q005_POWDER: i32 = 1550;
const Q005_BEER: i32 = 1551;
const Q005_SOCKS: i32 = 1552;
const Q005_NECKLACE: i32 = 906;
const Q005_REQUIRED: &[i32] = &[Q005_BOOTS, Q005_PICK, Q005_POWDER, Q005_BEER];

// Q006 — Step into the Future
const Q006_ROXXY: i32 = 7006;
const Q006_BAULRO: i32 = 7033;
const Q006_SIR_COLLIN: i32 = 7311;
const Q006_BAULRO_LETTER: i32 = 7571;
const Q006_MARK_OF_TRAVELER: i32 = 7570;
const Q006_SOE_GIRAN: i32 = 7559;

// Q007 — A Trip Begins
const Q007_MIRABEL: i32 = 7146;
const Q007_ARIEL: i32 = 7148;
const Q007_ASTERIOS: i32 = 7154;
const Q007_ARIEL_RECOMMENDATION: i32 = 7572;
const Q007_MARK_OF_TRAVELER: i32 = 7570;
const Q007_SOE_GIRAN: i32 = 7559;

// Q008 — An Adventure Begins
const Q008_JASMINE: i32 = 7134;
const Q008_ROSELYN: i32 = 7355;
const Q008_HARNE: i32 = 7144;
const Q008_ROSELYN_NOTE: i32 = 7573;
const Q008_MARK_OF_TRAVELER: i32 = 7570;
const Q008_SOE_GIRAN: i32 = 7559;

// Q009 — Into the City of Humans
const Q009_PETUKAI: i32 = 7583;
const Q009_TANAPI: i32 = 7571;
const Q009_TAMIL: i32 = 7576;
const Q009_MARK_OF_TRAVELER: i32 = 7570;
const Q009_SOE_GIRAN: i32 = 7126;

// Q010 — Into the World
const Q010_BALANKI: i32 = 7533;
const Q010_REED: i32 = 7520;
const Q010_GERALD: i32 = 7650;
const Q010_NECKLACE: i32 = 7574;
const Q010_SOE_GIRAN: i32 = 7559;
const Q010_MARK_OF_TRAVELER: i32 = 7570;

// Q011 — Secret Meeting With Ketra Orcs
const Q011_CADMON: i32 = 8296;
const Q011_LEON: i32 = 8256;
const Q011_WAHKAN: i32 = 8371;
const Q011_MUNITIONS_BOX: i32 = 7231;

// Q012 — Secret Meeting With Varka Silenos
const Q012_CADMON: i32 = 8296;
const Q012_HELMUT: i32 = 8258;
const Q012_NARAN_ASHANUK: i32 = 8378;
const Q012_MUNITIONS_BOX: i32 = 7232;

// Q013 — Parcel Delivery
const Q013_FUNDIN: i32 = 8274;
const Q013_VULCAN: i32 = 8539;
const Q013_PACKAGE: i32 = 7263;

// Q014 — Whereabouts of the Archaeologist
const Q014_LIESEL: i32 = 8263;
const Q014_GHOST_OF_ADVENTURER: i32 = 8538;
const Q014_LETTER: i32 = 7253;

// Q015 — Sweet Whispers
const Q015_VLADIMIR: i32 = 8302;
const Q015_HIERARCH: i32 = 8517;
const Q015_MYSTERIOUS_NECRO: i32 = 8518;

// Q016 — The Coming Darkness
const Q016_HIERARCH: i32 = 8517;
const Q016_ALTARS: &[i32] = &[8512, 8513, 8514, 8515, 8516];
const Q016_CRYSTAL: i32 = 7167;

// Q017 — Light and Darkness
const Q017_HIERARCH: i32 = 8517;
const Q017_ALTARS: &[i32] = &[8508, 8509, 8510, 8511];
const Q017_BLOOD: i32 = 7168;

// Q018 — Meeting with the Golden Ram
const Q018_DONAL: i32 = 8314;
const Q018_DAISY: i32 = 8315;
const Q018_ABERCROMBIE: i32 = 8555;
const Q018_SUPPLY_BOX: i32 = 7245;

// Q019 — Go to the Pastureland!
const Q019_VLADIMIR: i32 = 8302;
const Q019_TUNATUN: i32 = 8537;
const Q019_MEAT: i32 = 7547;

// Q031 — Secret Buried in the Swamp
const Q031_ABERCROMBIE: i32 = 8555;
const Q031_MONUMENTS: &[i32] = &[8661, 8662, 8663, 8664];
const Q031_CORPSE_OF_DWARF: i32 = 8665;
const Q031_KRORIN_JOURNAL: i32 = 7252;

// Q032 — An Obvious Lie
const Q032_MAXIMILIAN: i32 = 7120;
const Q032_GENTLER: i32 = 7094;
const Q032_MIKI: i32 = 8706;
const Q032_ALLIGATOR: i32 = 135;
const Q032_MAP: i32 = 7165;
const Q032_HERB: i32 = 7166;
const Q032_SUEDE: i32 = 1866;
const Q032_THREAD: i32 = 1868;
const Q032_SPIRIT_ORE: i32 = 3031;

// Q038 — Dragon Fangs
const Q038_LUIS: i32 = 7386;
const Q038_IRIS: i32 = 7034;
const Q038_ROHMER: i32 = 7344;
const Q038_FEATHER: i32 = 7173;
const Q038_TOOTH: i32 = 7174;
const Q038_DRAGON_TOOTH: i32 = 7175;
const Q038_LETTER_IRIS: i32 = 7176;
const Q038_LETTER_ROHMER: i32 = 7177;

// Q039 — Red-Eyed Invaders
const Q039_BABENCO: i32 = 7334;
const Q039_BATHIS: i32 = 7332;
const Q039_BLACK_NECKLACE: i32 = 7178;
const Q039_RED_NECKLACE: i32 = 7179;
const Q039_INCENSE: i32 = 7180;
const Q039_GEM: i32 = 7181;

const fn starter_meta(
    id: i32,
    name: &'static str,
    npcs: &'static [i32],
    start_npcs: &'static [i32],
    kill_npcs: &'static [i32],
    quest_items: &'static [i32],
    relevant_items: &'static [i32],
) -> ScriptedMeta {
    ScriptedMeta {
        id,
        name,
        npcs,
        start_npcs,
        kill_npcs,
        quest_items,
        quest_spawns: &[],
        relevant_items,
        var_keys: COND_ONLY,
        has_can_talk: false,
        has_on_kill: !kill_npcs.is_empty(),
        has_on_abort: false,
        needs_formal_cond: false,
        needs_equipped_weapon: false,
    }
}

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        32 => vec![6843, 7680, 7683],
        38 => vec![45, 57, 605, 627, 1123],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    match id {
        1 => Some(starter_meta(
            1,
            "Letters of Love",
            &[Q001_DARIN, Q001_ROXXY, Q001_BAULRO],
            &[Q001_DARIN],
            &[],
            &[Q001_LETTER, Q001_KERCHIEF, Q001_RECEIPT, Q001_POTION],
            &[],
        )),
        2 => Some(starter_meta(
            2,
            "What Women Want",
            &[Q002_ARUJIEN, Q002_MIRABEL, Q002_HERBIEL, Q002_GREENIS],
            &[Q002_ARUJIEN],
            &[],
            &[
                Q002_LETTER_1,
                Q002_LETTER_2,
                Q002_LETTER_3,
                Q002_POETRY_BOOK,
                Q002_GREENIS_LETTER,
            ],
            &[],
        )),
        3 => Some(starter_meta(
            3,
            "Will the Seal be Broken?",
            &[Q003_TALLOTH],
            &[Q003_TALLOTH],
            &[31, 41, 46, 48, 52, 57],
            &[Q003_EYE, Q003_STONE, Q003_BLOOD],
            &[Q003_EYE, Q003_STONE, Q003_BLOOD],
        )),
        4 => Some(starter_meta(
            4,
            "Long Live the Pa'agrio Lord!",
            &[Q004_NAKUSIN, 7585, 7566, 7562, 7560, 7559, 7587],
            &[Q004_NAKUSIN],
            &[],
            &[1541, 1542, 1543, 1544, 1545, 1546],
            &[1541, 1542, 1543, 1544, 1545, 1546],
        )),
        5 => Some(starter_meta(
            5,
            "Miner's Favor",
            &[
                Q005_BOLTER,
                Q005_SHARI,
                Q005_GARITA,
                Q005_REED,
                Q005_BRUNON,
            ],
            &[Q005_BOLTER],
            &[],
            &[
                Q005_LIST,
                Q005_BOOTS,
                Q005_PICK,
                Q005_POWDER,
                Q005_BEER,
                Q005_SOCKS,
            ],
            &[
                Q005_LIST,
                Q005_BOOTS,
                Q005_PICK,
                Q005_POWDER,
                Q005_BEER,
                Q005_SOCKS,
            ],
        )),
        6 => Some(starter_meta(
            6,
            "Step into the Future",
            &[Q006_ROXXY, Q006_BAULRO, Q006_SIR_COLLIN],
            &[Q006_ROXXY],
            &[],
            &[Q006_BAULRO_LETTER],
            &[Q006_BAULRO_LETTER],
        )),
        7 => Some(starter_meta(
            7,
            "A Trip Begins",
            &[Q007_MIRABEL, Q007_ARIEL, Q007_ASTERIOS],
            &[Q007_MIRABEL],
            &[],
            &[Q007_ARIEL_RECOMMENDATION],
            &[Q007_ARIEL_RECOMMENDATION],
        )),
        8 => Some(starter_meta(
            8,
            "An Adventure Begins",
            &[Q008_JASMINE, Q008_ROSELYN, Q008_HARNE],
            &[Q008_JASMINE],
            &[],
            &[Q008_ROSELYN_NOTE],
            &[Q008_ROSELYN_NOTE],
        )),
        9 => Some(starter_meta(
            9,
            "Into the City of Humans",
            &[Q009_PETUKAI, Q009_TANAPI, Q009_TAMIL],
            &[Q009_PETUKAI],
            &[],
            &[],
            &[Q009_MARK_OF_TRAVELER, Q009_SOE_GIRAN],
        )),
        10 => Some(starter_meta(
            10,
            "Into the World",
            &[Q010_BALANKI, Q010_REED, Q010_GERALD],
            &[Q010_BALANKI],
            &[],
            &[Q010_NECKLACE],
            &[],
        )),
        11 => Some(starter_meta(
            11,
            "Secret Meeting With Ketra Orcs",
            &[Q011_CADMON, Q011_LEON, Q011_WAHKAN],
            &[Q011_CADMON],
            &[],
            &[],
            &[],
        )),
        12 => Some(starter_meta(
            12,
            "Secret Meeting With Varka Silenos",
            &[Q012_CADMON, Q012_HELMUT, Q012_NARAN_ASHANUK],
            &[Q012_CADMON],
            &[],
            &[],
            &[],
        )),
        13 => Some(starter_meta(
            13,
            "Parcel Delivery",
            &[Q013_FUNDIN, Q013_VULCAN],
            &[Q013_FUNDIN],
            &[],
            &[],
            &[],
        )),
        14 => Some(starter_meta(
            14,
            "Whereabouts of the Archaeologist",
            &[Q014_LIESEL, Q014_GHOST_OF_ADVENTURER],
            &[Q014_LIESEL],
            &[],
            &[],
            &[],
        )),
        15 => Some(starter_meta(
            15,
            "Sweet Whispers",
            &[Q015_VLADIMIR, Q015_HIERARCH, Q015_MYSTERIOUS_NECRO],
            &[Q015_VLADIMIR],
            &[],
            &[],
            &[],
        )),
        16 => Some(starter_meta(
            16,
            "The Coming Darkness",
            &[Q016_HIERARCH, 8512, 8513, 8514, 8515, 8516],
            &[Q016_HIERARCH],
            &[],
            &[],
            &[],
        )),
        17 => Some(starter_meta(
            17,
            "Light and Darkness",
            &[Q017_HIERARCH, 8508, 8509, 8510, 8511],
            &[Q017_HIERARCH],
            &[],
            &[],
            &[],
        )),
        18 => Some(starter_meta(
            18,
            "Meeting with the Golden Ram",
            &[Q018_DONAL, Q018_DAISY, Q018_ABERCROMBIE],
            &[Q018_DONAL],
            &[],
            &[],
            &[],
        )),
        19 => Some(starter_meta(
            19,
            "Go to the Pastureland!",
            &[Q019_VLADIMIR, Q019_TUNATUN],
            &[Q019_VLADIMIR],
            &[],
            &[],
            &[],
        )),
        31 => Some(starter_meta(
            31,
            "Secret Buried in the Swamp",
            &[Q031_ABERCROMBIE, Q031_CORPSE_OF_DWARF, 8661, 8662, 8663, 8664],
            &[Q031_ABERCROMBIE],
            &[],
            &[],
            &[],
        )),
        32 => Some(starter_meta(
            32,
            "An Obvious Lie",
            &[Q032_MAXIMILIAN, Q032_GENTLER, Q032_MIKI],
            &[Q032_MAXIMILIAN],
            &[Q032_ALLIGATOR],
            &[],
            &[Q032_HERB, Q032_SPIRIT_ORE, Q032_SUEDE, Q032_THREAD],
        )),
        38 => Some(starter_meta(
            38,
            "Dragon Fangs",
            &[Q038_LUIS, Q038_IRIS, Q038_ROHMER],
            &[Q038_LUIS],
            &[1100, 357, 1101, 356],
            &[],
            &[Q038_FEATHER, Q038_DRAGON_TOOTH],
        )),
        39 => Some(starter_meta(
            39,
            "Red-Eyed Invaders",
            &[Q039_BABENCO, Q039_BATHIS],
            &[Q039_BABENCO],
            &[919, 920, 921, 925],
            &[],
            &[
                Q039_BLACK_NECKLACE,
                Q039_RED_NECKLACE,
                Q039_INCENSE,
                Q039_GEM,
            ],
        )),
        _ => None,
    }
}

pub fn event_npc(id: i32, event: &str) -> Option<i32> {
    match id {
        1 => match event {
            "start" => Some(Q001_DARIN),
            _ => None,
        },
        2 => match event {
            "start" | "poetry" | "reward" => Some(Q002_ARUJIEN),
            _ => None,
        },
        3 => match event {
            "start" => Some(Q003_TALLOTH),
            _ => None,
        },
        4 => match event {
            "start" => Some(Q004_NAKUSIN),
            _ => None,
        },
        5 => match event {
            "start" => Some(Q005_BOLTER),
            "pick" => Some(Q005_BRUNON),
            _ => None,
        },
        6 => match event {
            "start" | "reward" => Some(Q006_ROXXY),
            "letter" => Some(Q006_BAULRO),
            "deliver" => Some(Q006_SIR_COLLIN),
            _ => None,
        },
        7 => match event {
            "start" | "reward" => Some(Q007_MIRABEL),
            "recommendation" => Some(Q007_ARIEL),
            "deliver" => Some(Q007_ASTERIOS),
            _ => None,
        },
        8 => match event {
            "start" | "reward" => Some(Q008_JASMINE),
            "note" => Some(Q008_ROSELYN),
            "deliver" => Some(Q008_HARNE),
            _ => None,
        },
        9 => match event {
            "start" => Some(Q009_PETUKAI),
            "council" => Some(Q009_TANAPI),
            "reward" => Some(Q009_TAMIL),
            _ => None,
        },
        10 => match event {
            "start" | "reward" => Some(Q010_BALANKI),
            "necklace" | "report" => Some(Q010_REED),
            "appraise" => Some(Q010_GERALD),
            _ => None,
        },
        11 => match event {
            "start" => Some(Q011_CADMON),
            "supplies" => Some(Q011_LEON),
            "reward" => Some(Q011_WAHKAN),
            _ => None,
        },
        12 => match event {
            "start" => Some(Q012_CADMON),
            "supplies" => Some(Q012_HELMUT),
            "reward" => Some(Q012_NARAN_ASHANUK),
            _ => None,
        },
        13 => match event {
            "start" => Some(Q013_FUNDIN),
            "reward" => Some(Q013_VULCAN),
            _ => None,
        },
        14 => match event {
            "start" => Some(Q014_LIESEL),
            "reward" => Some(Q014_GHOST_OF_ADVENTURER),
            _ => None,
        },
        15 => match event {
            "start" => Some(Q015_VLADIMIR),
            "message" => Some(Q015_MYSTERIOUS_NECRO),
            "reward" => Some(Q015_HIERARCH),
            _ => None,
        },
        16 => match event {
            "start" | "reward" => Some(Q016_HIERARCH),
            _ => parse_q16_altar(event).and_then(|step| Q016_ALTARS.get(step.saturating_sub(1)).copied()),
        },
        17 => match event {
            "start" => Some(Q017_HIERARCH),
            _ => parse_q17_altar(event).and_then(|step| Q017_ALTARS.get(step.saturating_sub(1)).copied()),
        },
        18 => match event {
            "start" => Some(Q018_DONAL),
            "supplies" => Some(Q018_DAISY),
            "reward" => Some(Q018_ABERCROMBIE),
            _ => None,
        },
        19 => match event {
            "start" => Some(Q019_VLADIMIR),
            "reward" => Some(Q019_TUNATUN),
            _ => None,
        },
        31 => match event {
            "start" | "report" | "reward" => Some(Q031_ABERCROMBIE),
            "journal" => Some(Q031_CORPSE_OF_DWARF),
            _ => parse_q31_monument(event)
                .and_then(|step| Q031_MONUMENTS.get(step.saturating_sub(1)).copied()),
        },
        32 => match event {
            "start" => Some(Q032_MAXIMILIAN),
            "map" | "herbs" | "ore" | "return" | "cat" | "racoon" | "rabbit" => Some(Q032_GENTLER),
            "miki" | "message" => Some(Q032_MIKI),
            _ => None,
        },
        38 => match event {
            "start" | "feathers" => Some(Q038_LUIS),
            "iris" | "returnIris" | "reward" => Some(Q038_IRIS),
            "rohmer" => Some(Q038_ROHMER),
            _ => None,
        },
        39 => match event {
            "start" => Some(Q039_BABENCO),
            "bathis" | "necklaces" | "finish" => Some(Q039_BATHIS),
            _ => None,
        },
        _ => None,
    }
}

pub fn on_event(
    id: i32,
    ctx: &ScriptedContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    match id {
        1 => q01_on_event(ctx, event),
        2 => q02_on_event(ctx, event),
        3 => q03_on_event(ctx, event),
        4 => q04_on_event(ctx, event),
        5 => q05_on_event(ctx, event),
        6 => q06_on_event(ctx, event),
        7 => q07_on_event(ctx, event),
        8 => q08_on_event(ctx, event),
        9 => q09_on_event(ctx, event),
        10 => q10_on_event(ctx, event),
        11 => q11_on_event(ctx, event),
        12 => q12_on_event(ctx, event),
        13 => q13_on_event(ctx, event),
        14 => q14_on_event(ctx, event),
        15 => q15_on_event(ctx, event),
        16 => q16_on_event(ctx, event),
        17 => q17_on_event(ctx, event),
        18 => q18_on_event(ctx, event),
        19 => q19_on_event(ctx, event),
        31 => q31_on_event(ctx, event),
        32 => q32_on_event(ctx, event),
        38 => q38_on_event(ctx, event, rng),
        39 => q39_on_event(ctx, event),
        _ => ScriptedOutcome::none(),
    }
}

pub fn on_talk(id: i32, ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    match id {
        1 => q01_on_talk(ctx, npc_id),
        2 => q02_on_talk(ctx, npc_id),
        3 => q03_on_talk(ctx),
        4 => q04_on_talk(ctx, npc_id),
        5 => q05_on_talk(ctx, npc_id),
        6 => q06_on_talk(ctx, npc_id),
        7 => q07_on_talk(ctx, npc_id),
        8 => q08_on_talk(ctx, npc_id),
        9 => q09_on_talk(ctx, npc_id),
        10 => q10_on_talk(ctx, npc_id),
        11 => q11_on_talk(ctx, npc_id),
        12 => q12_on_talk(ctx, npc_id),
        13 => q13_on_talk(ctx, npc_id),
        14 => q14_on_talk(ctx, npc_id),
        15 => q15_on_talk(ctx, npc_id),
        16 => q16_on_talk(ctx, npc_id),
        17 => q17_on_talk(ctx, npc_id),
        18 => q18_on_talk(ctx, npc_id),
        19 => q19_on_talk(ctx, npc_id),
        31 => q31_on_talk(ctx, npc_id),
        32 => q32_on_talk(ctx, npc_id),
        38 => q38_on_talk(ctx, npc_id),
        39 => q39_on_talk(ctx, npc_id),
        _ => ScriptedOutcome::none(),
    }
}

pub fn on_kill(
    id: i32,
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    match id {
        3 => q03_on_kill(ctx, npc_id),
        32 => q32_on_kill(ctx),
        38 => q38_on_kill(ctx, npc_id, rng),
        39 => q39_on_kill(ctx, npc_id, rng),
        _ => ScriptedOutcome::none(),
    }
}

fn completed_html() -> ScriptedOutcome {
    ScriptedOutcome::html_only(page("Quest", "You have already completed this quest.", ""))
}

fn wrong_npc_html() -> ScriptedOutcome {
    ScriptedOutcome::html_only(page(
        "Quest",
        "You are not on a quest that involves this NPC.",
        "",
    ))
}

fn parse_q16_altar(event: &str) -> Option<usize> {
    match event {
        "altar1" => Some(1),
        "altar2" => Some(2),
        "altar3" => Some(3),
        "altar4" => Some(4),
        "altar5" => Some(5),
        _ => None,
    }
}

fn parse_q17_altar(event: &str) -> Option<usize> {
    match event {
        "altar1" => Some(1),
        "altar2" => Some(2),
        "altar3" => Some(3),
        "altar4" => Some(4),
        _ => None,
    }
}

fn parse_q31_monument(event: &str) -> Option<usize> {
    match event {
        "monument1" => Some(1),
        "monument2" => Some(2),
        "monument3" => Some(3),
        "monument4" => Some(4),
        _ => None,
    }
}

// --- Q001: Letters of Love ---

fn q01_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_completed() || ctx.is_started() || ctx.level < 2 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT)
        .give(Q001_LETTER, 1);
    out.with_html(page(
        "Darin",
        "Please deliver this letter to Gatekeeper Roxxy.",
        "",
    ))
}

fn q01_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q001_DARIN {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level < 2 {
            page("Darin", "Come back after reaching level 2.", "")
        } else {
            page(
                "Darin",
                "Could you help me deliver a letter?",
                &link(1, "start", "I will deliver the letter."),
            )
        });
    }

    let cond = ctx.cond();
    if npc_id == Q001_ROXXY {
        if cond == 1 {
            let mut out = ScriptedOutcome::none();
            out.take(Q001_LETTER)
                .give(Q001_KERCHIEF, 1)
                .set_cond(2)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Roxxy",
                "Please give this handkerchief to Darin.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Roxxy", "Please return to Darin.", ""));
    }
    if npc_id == Q001_DARIN {
        return match cond {
            1 => ScriptedOutcome::html_only(page(
                "Darin",
                "Please deliver my letter to Roxxy.",
                "",
            )),
            2 => {
                let mut out = ScriptedOutcome::none();
                out.take(Q001_KERCHIEF)
                    .give(Q001_RECEIPT, 1)
                    .set_cond(3)
                    .sound(SOUND_MIDDLE);
                out.with_html(page("Darin", "Please take this receipt to Baulro.", ""))
            }
            3 => ScriptedOutcome::html_only(page("Darin", "Please see Baulro.", "")),
            4 => {
                let mut out = ScriptedOutcome::none();
                out.take(Q001_POTION)
                    .give(Q001_NECKLACE, 1)
                    .sound(SOUND_FINISH)
                    .exit(false);
                out.with_html(page(
                    "Darin",
                    "Thank you. Please accept this Necklace of Knowledge.",
                    "",
                ))
            }
            _ => ScriptedOutcome::none(),
        };
    }
    if npc_id == Q001_BAULRO {
        if cond == 3 {
            let mut out = ScriptedOutcome::none();
            out.take(Q001_RECEIPT)
                .give(Q001_POTION, 1)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Baulro",
                "Please take this potion back to Darin.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Baulro",
            "Please deliver the potion to Darin.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

// --- Q002: What Women Want ---

fn q02_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 2 || !matches!(ctx.race, 0 | 1) {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT)
            .give(Q002_LETTER_1, 1);
        return out.with_html(page("Arujien", "Please ask Mirabel about Greenis.", ""));
    }
    if event == "poetry" && ctx.cond() == 3 {
        let mut out = ScriptedOutcome::none();
        out.set_cond(4)
            .take(Q002_LETTER_3)
            .give(Q002_POETRY_BOOK, 1)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Arujien",
            "Please deliver this poetry book to Greenis.",
            "",
        ));
    }
    if event == "reward" && ctx.cond() == 3 {
        let mut out = ScriptedOutcome::none();
        out.take(Q002_LETTER_3)
            .reward_adena(450)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Arujien", "Thank you for your help.", ""));
    }
    ScriptedOutcome::none()
}

fn q02_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q002_ARUJIEN {
            return wrong_npc_html();
        }
        if !matches!(ctx.race, 0 | 1) {
            return ScriptedOutcome::html_only(page(
                "Arujien",
                "I only need the help of a Human or an Elf.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 2 {
            page("Arujien", "Come back after reaching level 2.", "")
        } else {
            page(
                "Arujien",
                "I need help with a delicate matter.",
                &link(2, "start", "I will help you."),
            )
        });
    }

    let cond = ctx.cond();
    if npc_id == Q002_MIRABEL {
        if cond == 1 {
            let mut out = ScriptedOutcome::none();
            out.take(Q002_LETTER_1)
                .give(Q002_LETTER_2, 1)
                .set_cond(2)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Mirabel", "Herbiel may know where Greenis is.", ""));
        }
        return ScriptedOutcome::html_only(page("Mirabel", "Please continue your errand.", ""));
    }
    if npc_id == Q002_HERBIEL {
        if cond == 2 {
            let mut out = ScriptedOutcome::none();
            out.take(Q002_LETTER_2)
                .give(Q002_LETTER_3, 1)
                .set_cond(3)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Herbiel", "Take this reply back to Arujien.", ""));
        }
        return ScriptedOutcome::html_only(page("Herbiel", "Please return to Arujien.", ""));
    }
    if npc_id == Q002_GREENIS {
        if cond == 4 {
            let mut out = ScriptedOutcome::none();
            out.take(Q002_POETRY_BOOK)
                .give(Q002_GREENIS_LETTER, 1)
                .set_cond(5)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Greenis", "Please take my letter to Arujien.", ""));
        }
        return ScriptedOutcome::html_only(page("Greenis", "I cannot help you yet.", ""));
    }
    if npc_id == Q002_ARUJIEN {
        return match cond {
            1 => ScriptedOutcome::html_only(page("Arujien", "Please speak with Mirabel.", "")),
            2 => ScriptedOutcome::html_only(page("Arujien", "Please speak with Herbiel.", "")),
            3 => {
                let actions = format!(
                    "{}<br>{}",
                    link(2, "poetry", "Give him the poetry book."),
                    link(2, "reward", "Give him the reply and finish.")
                );
                ScriptedOutcome::html_only(page("Arujien", "What did Herbiel say?", &actions))
            }
            4 => ScriptedOutcome::html_only(page(
                "Arujien",
                "Please deliver the poetry book to Greenis.",
                "",
            )),
            5 => {
                let mut out = ScriptedOutcome::none();
                out.take(Q002_GREENIS_LETTER)
                    .give(Q002_MAGE_EARRING, 1)
                    .sound(SOUND_FINISH)
                    .exit(false);
                out.with_html(page(
                    "Arujien",
                    "Thank you. Please accept this Mage's Earring.",
                    "",
                ))
            }
            _ => ScriptedOutcome::none(),
        };
    }
    ScriptedOutcome::none()
}

// --- Q003: Will the Seal be Broken? ---

fn q03_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start"
        || ctx.is_started()
        || ctx.is_completed()
        || ctx.race != 2
        || ctx.level < 16
    {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page(
        "Talloth",
        "Bring me an Onyx Beast Eye, a Taint Stone, and Succubus Blood.",
        "",
    ))
}

fn q03_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if ctx.race != 2 {
            return ScriptedOutcome::html_only(page(
                "Talloth",
                "This task is for Dark Elves only.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 16 {
            page("Talloth", "Come back after reaching level 16.", "")
        } else {
            page(
                "Talloth",
                "Will the seal be broken?",
                &link(3, "start", "Accept the task."),
            )
        });
    }
    if ctx.cond() == 1 {
        return ScriptedOutcome::html_only(page(
            "Talloth",
            "Keep hunting until you have all three ritual ingredients.",
            "",
        ));
    }
    let has_all = [Q003_EYE, Q003_STONE, Q003_BLOOD]
        .iter()
        .all(|&id| ctx.count(id) >= 1);
    if !has_all {
        return ScriptedOutcome::html_only(page(
            "Talloth",
            "You must bring all three ritual ingredients before I can reward you.",
            "",
        ));
    }
    let mut out = ScriptedOutcome::none();
    out.take(Q003_EYE)
        .take(Q003_STONE)
        .take(Q003_BLOOD)
        .give(Q003_ENCHANT_ARMOR_D, 1)
        .sound(SOUND_FINISH)
        .exit(false);
    out.with_html(page(
        "Talloth",
        "The seal has been broken. You receive a Scroll: Enchant Armor (Grade D).",
        "",
    ))
}

fn q03_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let item_id = if npc_id == 31 {
        Q003_EYE
    } else if matches!(npc_id, 41 | 46) {
        Q003_STONE
    } else {
        Q003_BLOOD
    };
    let current = ctx.count(item_id);
    let amount = quest_drop_amount(1, 1, current);
    let mut out = ScriptedOutcome::none();
    if amount > 0 {
        out.give(item_id, amount);
    }
    let complete = [Q003_EYE, Q003_STONE, Q003_BLOOD].iter().all(|&id| {
        let after = if id == item_id {
            ctx.count(id).saturating_add(amount)
        } else {
            ctx.count(id)
        };
        after >= 1
    });
    if amount > 0 {
        out.sound(if complete {
            SOUND_MIDDLE
        } else {
            SOUND_ITEMGET
        });
    }
    if complete {
        out.set_cond(2);
    }
    out
}

// --- Q004: Long Live the Pa'agrio Lord! ---

fn q04_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 3 || ctx.level < 2
    {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page(
        "Nakusin",
        "Visit the six elders and collect their gifts for Lord Pa’agrio.",
        "",
    ))
}

fn q04_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q004_NAKUSIN {
            return wrong_npc_html();
        }
        if ctx.race != 3 {
            return ScriptedOutcome::html_only(page(
                "Nakusin",
                "This duty is for Orcs only.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 2 {
            page("Nakusin", "Come back after reaching level 2.", "")
        } else {
            page(
                "Nakusin",
                "Will you bring the six gifts for Lord Pa’agrio?",
                &link(4, "start", "I will gather the six gifts."),
            )
        });
    }

    if npc_id == Q004_NAKUSIN {
        if ctx.cond() == 1 {
            return ScriptedOutcome::html_only(page("Nakusin", "Bring me all six gifts.", ""));
        }
        let mut out = ScriptedOutcome::none();
        out.give(Q004_CLUB, 1);
        for &(_, item_id) in Q004_GIFTS {
            let amt = ctx.count(item_id);
            if amt > 0 {
                out.take_qty(item_id, amt);
            }
        }
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page(
            "Nakusin",
            "You have served Lord Pa’agrio well. Please accept this Club.",
            "",
        ));
    }

    let Some(&(_, gift)) = Q004_GIFTS.iter().find(|&&(elder, _)| elder == npc_id) else {
        return ScriptedOutcome::none();
    };
    if ctx.has(gift) {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "You have already received this elder’s gift.",
            "",
        ));
    }

    let mut out = ScriptedOutcome::none();
    out.give(gift, 1);
    let total_gifts = Q004_GIFTS
        .iter()
        .map(|&(_, id)| ctx.count(id))
        .fold(1i64, i64::saturating_add);
    if total_gifts >= Q004_GIFTS.len() as i64 {
        out.set_cond(2).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out.with_html(page(
        "Quest",
        "You received an elder’s gift. Return to Nakusin after collecting all six.",
        "",
    ))
}

// --- Q005: Miner's Favor ---

fn q05_grant_supply(out: &mut ScriptedOutcome, ctx: &ScriptedContext, item_id: i32) {
    out.give(item_id, 1);
    let has_all = Q005_REQUIRED
        .iter()
        .all(|&req| req == item_id || ctx.has(req));
    if has_all {
        out.set_cond(2).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
}

fn q05_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 2 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT)
            .give(Q005_LIST, 1)
            .give(Q005_SOCKS, 1);
        return out.with_html(page(
            "Bolter",
            "Bring me mining boots, a miner’s pick, boomboom powder, and Redstone beer.",
            "",
        ));
    }
    if event == "pick"
        && ctx.is_started()
        && ctx.cond() == 1
        && ctx.has(Q005_SOCKS)
        && !ctx.has(Q005_PICK)
    {
        let mut out = ScriptedOutcome::none();
        out.take(Q005_SOCKS);
        q05_grant_supply(&mut out, ctx, Q005_PICK);
        return out.with_html(page(
            "Brunon",
            "These socks are unbearable. Take this miner’s pick.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

fn q05_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q005_BOLTER {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level < 2 {
            page("Bolter", "Come back after reaching level 2.", "")
        } else {
            page(
                "Bolter",
                "I need a miner’s favor.",
                &link(5, "start", "I will collect the supplies."),
            )
        });
    }

    let cond = ctx.cond();
    if npc_id == Q005_BOLTER {
        if cond == 1 {
            return ScriptedOutcome::html_only(page(
                "Bolter",
                "Please bring the four mining supplies.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        for item_id in [Q005_LIST, Q005_BOOTS, Q005_PICK, Q005_POWDER, Q005_BEER] {
            let amt = ctx.count(item_id);
            if amt > 0 {
                out.take_qty(item_id, amt);
            }
        }
        out.give(Q005_NECKLACE, 1).sound(SOUND_FINISH).exit(false);
        return out.with_html(page(
            "Bolter",
            "Thank you. Please accept this Necklace of Knowledge.",
            "",
        ));
    }
    if cond != 1 {
        return ScriptedOutcome::html_only(page("Quest", "Return to Bolter.", ""));
    }

    if npc_id == Q005_SHARI {
        if ctx.has(Q005_POWDER) {
            return ScriptedOutcome::html_only(page(
                "Shari",
                "You already have the boomboom powder.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        q05_grant_supply(&mut out, ctx, Q005_POWDER);
        return out.with_html(page("Shari", "Here is the boomboom powder.", ""));
    }
    if npc_id == Q005_GARITA {
        if ctx.has(Q005_BOOTS) {
            return ScriptedOutcome::html_only(page(
                "Garita",
                "You already have the mining boots.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        q05_grant_supply(&mut out, ctx, Q005_BOOTS);
        return out.with_html(page("Garita", "Here are the mining boots.", ""));
    }
    if npc_id == Q005_REED {
        if ctx.has(Q005_BEER) {
            return ScriptedOutcome::html_only(page(
                "Reed",
                "You already have the Redstone beer.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        q05_grant_supply(&mut out, ctx, Q005_BEER);
        return out.with_html(page("Reed", "Here is the Redstone beer.", ""));
    }
    if npc_id == Q005_BRUNON {
        return ScriptedOutcome::html_only(if ctx.has(Q005_PICK) {
            page("Brunon", "You already have the miner’s pick.", "")
        } else {
            page(
                "Brunon",
                "I will trade a miner’s pick for Bolter’s smelly socks.",
                &link(5, "pick", "Give him the socks."),
            )
        });
    }
    ScriptedOutcome::none()
}

// --- Q006: Step into the Future ---

fn q06_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.race != 0 || ctx.level < 3 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Roxxy",
            "Speak with Magister Baulro about your journey.",
            "",
        ));
    }
    if event == "letter"
        && ctx.is_started()
        && (ctx.cond() == 1 || (ctx.cond() == 2 && !ctx.has(Q006_BAULRO_LETTER)))
    {
        let mut out = ScriptedOutcome::none();
        if !ctx.has(Q006_BAULRO_LETTER) {
            out.give(Q006_BAULRO_LETTER, 1);
        }
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Baulro",
            "Deliver this letter to Sir Collin in Giran.",
            "",
        ));
    }
    if event == "deliver" && ctx.is_started() && ctx.cond() == 2 {
        if !ctx.has(Q006_BAULRO_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Sir Collin",
                "You do not have Baulro’s letter.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.take(Q006_BAULRO_LETTER)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Sir Collin", "Return to Roxxy.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 3 {
        let mut out = ScriptedOutcome::none();
        out.give(Q006_MARK_OF_TRAVELER, 1)
            .give(Q006_SOE_GIRAN, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Roxxy", "You are ready to step into the future.", ""));
    }
    ScriptedOutcome::none()
}

fn q06_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q006_ROXXY {
            return wrong_npc_html();
        }
        if ctx.race != 0 || ctx.level < 3 {
            return ScriptedOutcome::html_only(page(
                "Roxxy",
                "This journey is for Humans of level 3 or higher.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Roxxy",
            "Would you like to begin your journey?",
            &link(6, "start", "Begin."),
        ));
    }

    let cond = ctx.cond();
    if npc_id == Q006_ROXXY {
        if cond < 3 {
            return ScriptedOutcome::html_only(page(
                "Roxxy",
                "Please speak with Baulro and Sir Collin.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Roxxy",
            "Welcome back.",
            &link(6, "reward", "Receive the traveler’s mark."),
        ));
    }
    if npc_id == Q006_BAULRO {
        return ScriptedOutcome::html_only(
            if cond == 1 || (cond == 2 && !ctx.has(Q006_BAULRO_LETTER)) {
                page(
                    "Baulro",
                    "I have a letter for Sir Collin.",
                    &link(6, "letter", "Take the letter."),
                )
            } else {
                page("Baulro", "Please continue to Sir Collin.", "")
            },
        );
    }
    if npc_id == Q006_SIR_COLLIN {
        return ScriptedOutcome::html_only(if cond == 2 {
            page(
                "Sir Collin",
                "Do you have Baulro’s letter?",
                &link(6, "deliver", "Deliver the letter."),
            )
        } else {
            page("Sir Collin", "Return to Roxxy.", "")
        });
    }
    ScriptedOutcome::none()
}

// --- Q007: A Trip Begins ---

fn q07_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.race != 1 || ctx.level < 3 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Mirabel",
            "Speak with Ariel before you begin your journey.",
            "",
        ));
    }
    if event == "recommendation"
        && ctx.is_started()
        && (ctx.cond() == 1 || (ctx.cond() == 2 && !ctx.has(Q007_ARIEL_RECOMMENDATION)))
    {
        let mut out = ScriptedOutcome::none();
        if !ctx.has(Q007_ARIEL_RECOMMENDATION) {
            out.give(Q007_ARIEL_RECOMMENDATION, 1);
        }
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Ariel",
            "Take this recommendation to Asterios.",
            "",
        ));
    }
    if event == "deliver" && ctx.is_started() && ctx.cond() == 2 {
        if !ctx.has(Q007_ARIEL_RECOMMENDATION) {
            return ScriptedOutcome::html_only(page(
                "Asterios",
                "You do not have Ariel’s recommendation.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.take(Q007_ARIEL_RECOMMENDATION)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Asterios", "Return to Mirabel.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 3 {
        let mut out = ScriptedOutcome::none();
        out.give(Q007_MARK_OF_TRAVELER, 1)
            .give(Q007_SOE_GIRAN, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Mirabel", "Your journey may now begin.", ""));
    }
    ScriptedOutcome::none()
}

fn q07_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q007_MIRABEL {
            return wrong_npc_html();
        }
        if ctx.race != 1 {
            return ScriptedOutcome::html_only(page(
                "Mirabel",
                "This journey is for Elves only.",
                "",
            ));
        }
        if ctx.level < 3 {
            return ScriptedOutcome::html_only(page(
                "Mirabel",
                "Come back after reaching level 3.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Mirabel",
            "Would you like to begin your journey?",
            &link(7, "start", "Begin."),
        ));
    }

    let cond = ctx.cond();
    if npc_id == Q007_MIRABEL {
        if cond < 3 {
            return ScriptedOutcome::html_only(page(
                "Mirabel",
                "Please speak with Ariel and Asterios.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Mirabel",
            "Welcome back.",
            &link(7, "reward", "Receive the traveler’s mark."),
        ));
    }
    if npc_id == Q007_ARIEL {
        return ScriptedOutcome::html_only(
            if cond == 1 || (cond == 2 && !ctx.has(Q007_ARIEL_RECOMMENDATION)) {
                page(
                    "Ariel",
                    "I can prepare a recommendation for Asterios.",
                    &link(7, "recommendation", "Take the recommendation."),
                )
            } else {
                page("Ariel", "Please continue to Asterios.", "")
            },
        );
    }
    if npc_id == Q007_ASTERIOS {
        return ScriptedOutcome::html_only(if cond == 2 {
            page(
                "Asterios",
                "Do you have Ariel’s recommendation?",
                &link(7, "deliver", "Deliver the recommendation."),
            )
        } else {
            page("Asterios", "Return to Mirabel.", "")
        });
    }
    ScriptedOutcome::none()
}

// --- Q008: An Adventure Begins ---

fn q08_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.race != 2 || ctx.level < 3 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Jasmine",
            "Speak with Roselyn before your adventure begins.",
            "",
        ));
    }
    if event == "note"
        && ctx.is_started()
        && (ctx.cond() == 1 || (ctx.cond() == 2 && !ctx.has(Q008_ROSELYN_NOTE)))
    {
        let mut out = ScriptedOutcome::none();
        if !ctx.has(Q008_ROSELYN_NOTE) {
            out.give(Q008_ROSELYN_NOTE, 1);
        }
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page("Roselyn", "Deliver this note to Harne.", ""));
    }
    if event == "deliver" && ctx.is_started() && ctx.cond() == 2 {
        if !ctx.has(Q008_ROSELYN_NOTE) {
            return ScriptedOutcome::html_only(page(
                "Harne",
                "You do not have Roselyn’s note.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.take(Q008_ROSELYN_NOTE)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Harne", "Return to Jasmine.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 3 {
        let mut out = ScriptedOutcome::none();
        out.give(Q008_MARK_OF_TRAVELER, 1)
            .give(Q008_SOE_GIRAN, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Jasmine", "Your adventure may now begin.", ""));
    }
    ScriptedOutcome::none()
}

fn q08_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q008_JASMINE {
            return wrong_npc_html();
        }
        if ctx.race != 2 || ctx.level < 3 {
            return ScriptedOutcome::html_only(page(
                "Jasmine",
                "This adventure is for Dark Elves of level 3 or higher.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Jasmine",
            "Would you like to begin your adventure?",
            &link(8, "start", "Begin."),
        ));
    }

    let cond = ctx.cond();
    if npc_id == Q008_JASMINE {
        if cond < 3 {
            return ScriptedOutcome::html_only(page(
                "Jasmine",
                "Please speak with Roselyn and Harne.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Jasmine",
            "Welcome back.",
            &link(8, "reward", "Receive the traveler’s mark."),
        ));
    }
    if npc_id == Q008_ROSELYN {
        return ScriptedOutcome::html_only(
            if cond == 1 || (cond == 2 && !ctx.has(Q008_ROSELYN_NOTE)) {
                page(
                    "Roselyn",
                    "I can prepare a note for Harne.",
                    &link(8, "note", "Take the note."),
                )
            } else {
                page("Roselyn", "Please continue to Harne.", "")
            },
        );
    }
    if npc_id == Q008_HARNE {
        return ScriptedOutcome::html_only(if cond == 2 {
            page(
                "Harne",
                "Do you have Roselyn’s note?",
                &link(8, "deliver", "Deliver the note."),
            )
        } else {
            page("Harne", "Return to Jasmine.", "")
        });
    }
    ScriptedOutcome::none()
}

// --- Q009: Into the City of Humans ---

fn q09_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.race != 3 || ctx.level < 3 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Petukai",
            "Seek Tanapi’s counsel before travelling to the City of Humans.",
            "",
        ));
    }
    if event == "council" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page("Tanapi", "Speak with TAmil about your journey.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 2 {
        let mut out = ScriptedOutcome::none();
        for item_id in [Q009_MARK_OF_TRAVELER, Q009_SOE_GIRAN] {
            if ctx.count(item_id) < 1 {
                out.give(item_id, 1);
            }
        }
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page("TAmil", "May Pa’agrio watch over your travels.", ""));
    }
    ScriptedOutcome::none()
}

fn q09_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q009_PETUKAI {
            return wrong_npc_html();
        }
        if ctx.race != 3 || ctx.level < 3 {
            return ScriptedOutcome::html_only(page(
                "Petukai",
                "This journey is for Orcs of level 3 or higher.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Petukai",
            "Would you like to begin your journey?",
            &link(9, "start", "Begin."),
        ));
    }
    let cond = ctx.cond();
    if npc_id == Q009_PETUKAI {
        return ScriptedOutcome::html_only(page("Petukai", "Seek Tanapi’s counsel.", ""));
    }
    if npc_id == Q009_TANAPI {
        return ScriptedOutcome::html_only(if cond == 1 {
            page(
                "Tanapi",
                "I will advise you.",
                &link(9, "council", "Receive Tanapi’s counsel."),
            )
        } else {
            page("Tanapi", "Continue to TAmil.", "")
        });
    }
    if npc_id == Q009_TAMIL {
        return ScriptedOutcome::html_only(if cond == 2 {
            page(
                "TAmil",
                "You are ready to travel.",
                &link(9, "reward", "Receive the traveler’s mark."),
            )
        } else {
            page("TAmil", "Speak with Tanapi first.", "")
        });
    }
    ScriptedOutcome::none()
}

// --- Q010: Into the World ---

fn q10_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.race != 4 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Balanki", "Take the necklace to Reed.", ""));
    }
    if event == "necklace" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.give(Q010_NECKLACE, 1).set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Warehouse Chief Reed",
            "Ask Gerald to appraise this necklace.",
            "",
        ));
    }
    if event == "appraise" && ctx.is_started() && ctx.cond() == 2 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q010_NECKLACE)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Gerald", "Return to Reed with my appraisal.", ""));
    }
    if event == "report" && ctx.is_started() && ctx.cond() == 3 {
        let mut out = ScriptedOutcome::none();
        out.set_cond(4);
        return out.with_html(page("Warehouse Chief Reed", "Report back to Balanki.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 4 {
        let mut out = ScriptedOutcome::none();
        out.give(Q010_SOE_GIRAN, 1)
            .give(Q010_MARK_OF_TRAVELER, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page(
            "Balanki",
            "Your journey into the world begins now.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

fn q10_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q010_BALANKI {
            return wrong_npc_html();
        }
        if ctx.race != 4 {
            return ScriptedOutcome::html_only(page("Balanki", "This errand is for Dwarves.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Balanki",
            "Would you carry out a small errand?",
            &link(10, "start", "Accept."),
        ));
    }
    let cond = ctx.cond();
    if npc_id == Q010_BALANKI {
        return ScriptedOutcome::html_only(if cond == 4 {
            page(
                "Balanki",
                "You have returned.",
                &link(10, "reward", "Receive the traveler’s mark."),
            )
        } else {
            page("Balanki", "Speak with Reed.", "")
        });
    }
    if npc_id == Q010_REED {
        if cond == 1 {
            return ScriptedOutcome::html_only(page(
                "Warehouse Chief Reed",
                "Here is the necklace. Take it to Gerald.",
                &link(10, "necklace", "Receive the necklace."),
            ));
        }
        if cond == 3 {
            return ScriptedOutcome::html_only(page(
                "Warehouse Chief Reed",
                "I have the appraisal.",
                &link(10, "report", "Report Gerald’s appraisal."),
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Warehouse Chief Reed",
            "Take the necklace to Gerald.",
            "",
        ));
    }
    if npc_id == Q010_GERALD {
        return ScriptedOutcome::html_only(if cond == 2 {
            page(
                "Gerald",
                "I can appraise it.",
                &link(10, "appraise", "Receive Gerald’s appraisal."),
            )
        } else {
            page("Gerald", "Bring me the necklace first.", "")
        });
    }
    ScriptedOutcome::none()
}

// --- Q011: Secret Meeting With Ketra Orcs ---

fn q11_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 74 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Cadmon", "Meet Leon to collect the munitions.", ""));
    }
    if event == "supplies" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.give(Q011_MUNITIONS_BOX, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Leon", "Deliver the box to Wahkan.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 2 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q011_MUNITIONS_BOX)
            // C4: 22,787 EXP (issue 218 audit and public L2InfoHub); legacy paid 79,787.
            .reward_exp_sp(22787, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Wahkan", "The Ketra Orcs thank you.", ""));
    }
    ScriptedOutcome::none()
}

fn q11_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q011_CADMON {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 74 {
            page(
                "Cadmon",
                "I need a discreet courier.",
                &link(11, "start", "Accept."),
            )
        } else {
            page(
                "Cadmon",
                "This task is for adventurers of level 74 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q011_CADMON {
        return ScriptedOutcome::html_only(page("Cadmon", "Meet Leon.", ""));
    }
    if npc_id == Q011_LEON {
        return ScriptedOutcome::html_only(if cond == 1 {
            page(
                "Leon",
                "Take this munitions box.",
                &link(11, "supplies", "Receive the box."),
            )
        } else {
            page("Leon", "Deliver it to Wahkan.", "")
        });
    }
    ScriptedOutcome::html_only(if cond == 2 {
        page(
            "Wahkan",
            "Have you brought the box?",
            &link(11, "reward", "Deliver the box."),
        )
    } else {
        page("Wahkan", "Speak with Leon first.", "")
    })
}

// --- Q012: Secret Meeting With Varka Silenos ---

fn q12_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 74 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Cadmon", "Meet Helmut to collect the munitions.", ""));
    }
    if event == "supplies" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.give(Q012_MUNITIONS_BOX, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Helmut", "Deliver the box to Naran Ashanuk.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 2 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q012_MUNITIONS_BOX)
            .reward_exp_sp(79761, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Naran Ashanuk", "The Varka Silenos thank you.", ""));
    }
    ScriptedOutcome::none()
}

fn q12_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q012_CADMON {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 74 {
            page(
                "Cadmon",
                "I need a discreet courier.",
                &link(12, "start", "Accept."),
            )
        } else {
            page(
                "Cadmon",
                "This task is for adventurers of level 74 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q012_CADMON {
        return ScriptedOutcome::html_only(page("Cadmon", "Meet Helmut.", ""));
    }
    if npc_id == Q012_HELMUT {
        return ScriptedOutcome::html_only(if cond == 1 {
            page(
                "Helmut",
                "Take this munitions box.",
                &link(12, "supplies", "Receive the box."),
            )
        } else {
            page("Helmut", "Deliver it to Naran Ashanuk.", "")
        });
    }
    ScriptedOutcome::html_only(if cond == 2 {
        page(
            "Naran Ashanuk",
            "Have you brought the box?",
            &link(12, "reward", "Deliver the box."),
        )
    } else {
        page("Naran Ashanuk", "Speak with Helmut first.", "")
    })
}

// --- Q013: Parcel Delivery ---

fn q13_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 74 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q013_PACKAGE, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Fundin", "Deliver this parcel to Vulcan.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q013_PACKAGE)
            .reward_adena(82656)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Vulcan", "The parcel has arrived.", ""));
    }
    ScriptedOutcome::none()
}

fn q13_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q013_FUNDIN {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 74 {
            page(
                "Fundin",
                "Will you deliver a parcel?",
                &link(13, "start", "Accept."),
            )
        } else {
            page(
                "Fundin",
                "This task is for adventurers of level 74 or higher.",
                "",
            )
        });
    }
    ScriptedOutcome::html_only(if npc_id == Q013_FUNDIN {
        page("Fundin", "Deliver the parcel to Vulcan.", "")
    } else {
        page(
            "Vulcan",
            "Have you brought Fundin’s parcel?",
            &link(13, "reward", "Deliver the parcel."),
        )
    })
}

// --- Q014: Whereabouts of the Archaeologist ---

fn q14_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 74 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q014_LETTER, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Liesel",
            "Take this letter to the Ghost of an Adventurer.",
            "",
        ));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q014_LETTER)
            .reward_adena(113228)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page(
            "Ghost of an Adventurer",
            "Thank you for the letter.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

fn q14_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q014_LIESEL {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 74 {
            page(
                "Liesel",
                "Will you carry a letter?",
                &link(14, "start", "Accept."),
            )
        } else {
            page(
                "Liesel",
                "This task is for adventurers of level 74 or higher.",
                "",
            )
        });
    }
    ScriptedOutcome::html_only(if npc_id == Q014_LIESEL {
        page("Liesel", "Find the Ghost of an Adventurer.", "")
    } else {
        page(
            "Ghost of an Adventurer",
            "Do you have Liesel’s letter?",
            &link(14, "reward", "Deliver the letter."),
        )
    })
}

// --- Q015: Sweet Whispers ---

fn q15_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 60 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Vladimir", "Find the Mysterious Necromancer.", ""));
    }
    if event == "message" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Mysterious Necromancer",
            "Deliver my message to the Hierarch.",
            "",
        ));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 2 {
        let mut out = ScriptedOutcome::none();
        out.reward_exp_sp(60217, 0).sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Hierarch", "Your message has been received.", ""));
    }
    ScriptedOutcome::none()
}

fn q15_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q015_VLADIMIR {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 60 {
            page(
                "Vladimir",
                "A message must be delivered.",
                &link(15, "start", "Accept."),
            )
        } else {
            page(
                "Vladimir",
                "This task is for adventurers of level 60 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q015_VLADIMIR {
        return ScriptedOutcome::html_only(page(
            "Vladimir",
            "Find the Mysterious Necromancer.",
            "",
        ));
    }
    if npc_id == Q015_MYSTERIOUS_NECRO {
        return ScriptedOutcome::html_only(if cond == 1 {
            page(
                "Mysterious Necromancer",
                "I have a message.",
                &link(15, "message", "Receive the message."),
            )
        } else {
            page(
                "Mysterious Necromancer",
                "Take the message to the Hierarch.",
                "",
            )
        });
    }
    ScriptedOutcome::html_only(if cond == 2 {
        page(
            "Hierarch",
            "Do you bring a message?",
            &link(15, "reward", "Deliver the message."),
        )
    } else {
        page("Hierarch", "Speak with the Necromancer first.", "")
    })
}

// --- Q016: The Coming Darkness ---

fn q16_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 62 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q016_CRYSTAL, 5)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Hierarch", "Purify the five Evil Altars in order.", ""));
    }
    if let Some(step) = parse_q16_altar(event) {
        let step_i32 = step as i32;
        if ctx.is_started() && ctx.cond() == step_i32 {
            let mut out = ScriptedOutcome::none();
            out.take_or_none(Q016_CRYSTAL)
                .set_cond(step_i32.saturating_add(1))
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                &format!("Evil Altar {step}"),
                "The seal has been purified.",
                "",
            ));
        }
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 6 {
        let mut out = ScriptedOutcome::none();
        out.reward_exp_sp(221958, 0).sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Hierarch", "The darkness has receded.", ""));
    }
    ScriptedOutcome::none()
}

fn q16_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q016_HIERARCH {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 62 {
            page(
                "Hierarch",
                "Will you confront the coming darkness?",
                &link(16, "start", "Accept."),
            )
        } else {
            page(
                "Hierarch",
                "This task is for adventurers of level 62 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q016_HIERARCH {
        return ScriptedOutcome::html_only(if cond == 6 {
            page(
                "Hierarch",
                "All five altars are purified.",
                &link(16, "reward", "Report success."),
            )
        } else {
            page("Hierarch", "Continue to the next Evil Altar.", "")
        });
    }
    let step = Q016_ALTARS
        .iter()
        .position(|&id| id == npc_id)
        .map_or(0, |i| (i as i32).saturating_add(1));
    let title = format!("Evil Altar {step}");
    if cond == step {
        let ev = format!("altar{step}");
        return ScriptedOutcome::html_only(page(
            &title,
            "Use a Crystal of Seal.",
            &link(16, &ev, "Purify the altar."),
        ));
    }
    ScriptedOutcome::html_only(page(
        &title,
        if cond > step {
            "This altar is already purified."
        } else {
            "Purify the previous altar first."
        },
        "",
    ))
}

// --- Q017: Light and Darkness ---

fn q17_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 61 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q017_BLOOD, 4)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Hierarch",
            "Consecrate the four Saint Altars in order.",
            "",
        ));
    }
    if let Some(step) = parse_q17_altar(event) {
        let step_i32 = step as i32;
        if ctx.is_started() && ctx.cond() == step_i32 {
            let mut out = ScriptedOutcome::none();
            out.take_or_none(Q017_BLOOD)
                .set_cond(step_i32.saturating_add(1))
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                &format!("Saint Altar {step}"),
                "The altar has been consecrated.",
                "",
            ));
        }
    }
    ScriptedOutcome::none()
}

fn q17_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q017_HIERARCH {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 61 {
            page(
                "Hierarch",
                "Will you bring light to the Saint Altars?",
                &link(17, "start", "Accept."),
            )
        } else {
            page(
                "Hierarch",
                "This task is for adventurers of level 61 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q017_HIERARCH {
        if cond != 5 {
            return ScriptedOutcome::html_only(page(
                "Hierarch",
                "Continue to the next Saint Altar.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.reward_exp_sp(105527, 0).sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Hierarch", "The Saint Altars shine again.", ""));
    }
    let step = Q017_ALTARS
        .iter()
        .position(|&id| id == npc_id)
        .map_or(0, |i| (i as i32).saturating_add(1));
    let title = format!("Saint Altar {step}");
    if cond == step {
        let ev = format!("altar{step}");
        return ScriptedOutcome::html_only(page(
            &title,
            "Offer the Blood of a Saint.",
            &link(17, &ev, "Consecrate the altar."),
        ));
    }
    ScriptedOutcome::html_only(page(
        &title,
        if cond > step {
            "This altar is already consecrated."
        } else {
            "Consecrate the previous altar first."
        },
        "",
    ))
}

// --- Q018: Meeting with the Golden Ram ---

fn q18_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 66 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Donal", "Meet Daisy for supplies.", ""));
    }
    if event == "supplies" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.give(Q018_SUPPLY_BOX, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Daisy", "Deliver the supply box to Abercrombie.", ""));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 2 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q018_SUPPLY_BOX)
            .reward_adena(15000)
            .reward_exp_sp(50000, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Abercrombie", "Welcome to the Golden Ram.", ""));
    }
    ScriptedOutcome::none()
}

fn q18_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q018_DONAL {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 66 {
            page(
                "Donal",
                "Will you meet the Golden Ram?",
                &link(18, "start", "Accept."),
            )
        } else {
            page(
                "Donal",
                "This task is for adventurers of level 66 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q018_DONAL {
        return ScriptedOutcome::html_only(page("Donal", "Speak with Daisy.", ""));
    }
    if npc_id == Q018_DAISY {
        return ScriptedOutcome::html_only(if cond == 1 {
            page(
                "Daisy",
                "Take this supply box.",
                &link(18, "supplies", "Receive the box."),
            )
        } else {
            page("Daisy", "Deliver it to Abercrombie.", "")
        });
    }
    ScriptedOutcome::html_only(if cond == 2 {
        page(
            "Abercrombie",
            "Have you brought the supplies?",
            &link(18, "reward", "Deliver the supplies."),
        )
    } else {
        page("Abercrombie", "Speak with Daisy first.", "")
    })
}

// --- Q019: Go to the Pastureland! ---

fn q19_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 63 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q019_MEAT, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Vladimir",
            "Take the young wild beast meat to Tunatun.",
            "",
        ));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q019_MEAT)
            .reward_adena(30000)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Tunatun", "The meat is exactly what I needed.", ""));
    }
    ScriptedOutcome::none()
}

fn q19_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q019_VLADIMIR {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 63 {
            page(
                "Vladimir",
                "Will you travel to the pastureland?",
                &link(19, "start", "Accept."),
            )
        } else {
            page(
                "Vladimir",
                "This task is for adventurers of level 63 or higher.",
                "",
            )
        });
    }
    ScriptedOutcome::html_only(if npc_id == Q019_VLADIMIR {
        page("Vladimir", "Take the meat to Tunatun.", "")
    } else {
        page(
            "Tunatun",
            "Have you brought the young wild beast meat?",
            &link(19, "reward", "Deliver the meat."),
        )
    })
}

// --- Q031: Secret Buried in the Swamp ---

fn q31_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 66 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Abercrombie",
            "Examine the Dwarf’s corpse in the swamp.",
            "",
        ));
    }
    if event == "journal" && ctx.is_started() && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.give(Q031_KRORIN_JOURNAL, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Corpse of a Dwarf", "You find Krorin’s journal.", ""));
    }
    if event == "report" && ctx.is_started() && ctx.cond() == 2 {
        let mut out = ScriptedOutcome::none();
        out.set_cond(3).sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Abercrombie",
            "Follow the four forgotten monuments in order.",
            "",
        ));
    }
    if let Some(step) = parse_q31_monument(event) {
        let step_i32 = step as i32;
        if ctx.is_started() && ctx.cond() == step_i32.saturating_add(2) {
            let mut out = ScriptedOutcome::none();
            out.set_cond(step_i32.saturating_add(3)).sound(SOUND_MIDDLE);
            return out.with_html(page(
                &format!("Forgotten Monument {step}"),
                "The inscription reveals another part of the secret.",
                "",
            ));
        }
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 7 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(Q031_KRORIN_JOURNAL)
            .reward_adena(40000)
            .reward_exp_sp(130000, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page(
            "Abercrombie",
            "The secret of the swamp is safe again.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

fn q31_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q031_ABERCROMBIE {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 66 {
            page(
                "Abercrombie",
                "There is a secret buried in the swamp.",
                &link(31, "start", "Accept."),
            )
        } else {
            page(
                "Abercrombie",
                "This task is for adventurers of level 66 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q031_ABERCROMBIE {
        if cond == 2 {
            return ScriptedOutcome::html_only(page(
                "Abercrombie",
                "Show me the journal.",
                &link(31, "report", "Report your discovery."),
            ));
        }
        if cond == 7 {
            return ScriptedOutcome::html_only(page(
                "Abercrombie",
                "You have followed every monument.",
                &link(31, "reward", "Receive the reward."),
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Abercrombie",
            if cond == 1 {
                "Examine the Dwarf’s corpse."
            } else {
                "Continue to the next forgotten monument."
            },
            "",
        ));
    }
    if npc_id == Q031_CORPSE_OF_DWARF {
        return ScriptedOutcome::html_only(if cond == 1 {
            page(
                "Corpse of a Dwarf",
                "There is a journal in its hand.",
                &link(31, "journal", "Take the journal."),
            )
        } else {
            page(
                "Corpse of a Dwarf",
                "You have already examined the corpse.",
                "",
            )
        });
    }
    let step = Q031_MONUMENTS
        .iter()
        .position(|&id| id == npc_id)
        .map_or(0, |i| (i as i32).saturating_add(1));
    let title = format!("Forgotten Monument {step}");
    let target_cond = step.saturating_add(2);
    if cond == target_cond {
        let ev = format!("monument{step}");
        return ScriptedOutcome::html_only(page(
            &title,
            "Read the inscription.",
            &link(31, &ev, "Examine the monument."),
        ));
    }
    ScriptedOutcome::html_only(page(
        &title,
        if cond > target_cond {
            "You have already examined this monument."
        } else {
            "Examine the previous monument first."
        },
        "",
    ))
}

// --- Q032: An Obvious Lie ---

fn q32_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 45 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Maximilian", "Visit Gentler in Giran.", ""));
    }
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    match (event, ctx.cond()) {
        ("map", 1) => {
            let mut out = ScriptedOutcome::none();
            out.give(Q032_MAP, 1).set_cond(2).sound(SOUND_MIDDLE);
            out.with_html(page("Gentler", "Take this map to Miki the Cat.", ""))
        }
        ("miki", 2) => {
            let mut out = ScriptedOutcome::none();
            out.take_or_none(Q032_MAP).set_cond(3).sound(SOUND_MIDDLE);
            out.with_html(page(
                "Miki the Cat",
                "Gather 20 medicinal herbs from Alligators.",
                "",
            ))
        }
        ("herbs", 4) => {
            let mut out = ScriptedOutcome::none();
            out.take_qty_or_none(Q032_HERB, 20)
                .set_cond(5)
                .sound(SOUND_MIDDLE);
            out.with_html(page("Gentler", "Bring me 500 Spirit Ore.", ""))
        }
        ("ore", 5) => {
            if ctx.count(Q032_SPIRIT_ORE) < 500 {
                return ScriptedOutcome::html_only(page(
                    "Gentler",
                    "You still need 500 Spirit Ore.",
                    "",
                ));
            }
            let mut out = ScriptedOutcome::none();
            out.take_qty(Q032_SPIRIT_ORE, 500)
                .set_cond(6)
                .sound(SOUND_MIDDLE);
            out.with_html(page("Gentler", "Return to Miki the Cat.", ""))
        }
        ("message", 6) => {
            let mut out = ScriptedOutcome::none();
            out.set_cond(7).sound(SOUND_MIDDLE);
            out.with_html(page("Miki the Cat", "Take my message back to Gentler.", ""))
        }
        ("return", 7) => {
            let mut out = ScriptedOutcome::none();
            out.set_cond(8).sound(SOUND_MIDDLE);
            out.with_html(page("Gentler", "Choose the ears you would like made.", ""))
        }
        (ear @ ("cat" | "racoon" | "rabbit"), 8) => {
            if ctx.count(Q032_SUEDE) < 500 || ctx.count(Q032_THREAD) < 1000 {
                return ScriptedOutcome::html_only(page(
                    "Gentler",
                    "You need 500 Suede and 1,000 Thread.",
                    "",
                ));
            }
            let reward_id = match ear {
                "cat" => 6843,
                "racoon" => 7680,
                _ => 7683,
            };
            let mut out = ScriptedOutcome::none();
            out.take_qty(Q032_SUEDE, 500)
                .take_qty(Q032_THREAD, 1000)
                .give(reward_id, 1)
                .sound(SOUND_FINISH)
                .exit(false);
            out.with_html(page("Gentler", "Your custom ears are ready.", ""))
        }
        _ => ScriptedOutcome::none(),
    }
}

fn q32_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        if npc_id != Q032_MAXIMILIAN {
            return wrong_npc_html();
        }
        return ScriptedOutcome::html_only(if ctx.level >= 45 {
            page(
                "Maximilian",
                "Will you investigate an obvious lie?",
                &link(32, "start", "Accept."),
            )
        } else {
            page(
                "Maximilian",
                "This task is for adventurers of level 45 or higher.",
                "",
            )
        });
    }
    let cond = ctx.cond();
    if npc_id == Q032_MAXIMILIAN {
        return ScriptedOutcome::html_only(page("Maximilian", "Speak with Gentler.", ""));
    }
    if npc_id == Q032_MIKI {
        if cond == 2 {
            return ScriptedOutcome::html_only(page(
                "Miki the Cat",
                "You brought Gentler’s map.",
                &link(32, "miki", "Give Miki the map."),
            ));
        }
        if cond == 6 {
            return ScriptedOutcome::html_only(page(
                "Miki the Cat",
                "I have a message for Gentler.",
                &link(32, "message", "Receive Miki’s message."),
            ));
        }
        return ScriptedOutcome::html_only(if cond == 3 {
            let herbs = ctx.count(Q032_HERB);
            page(
                "Miki the Cat",
                &format!("Keep gathering herbs ({herbs}/20)."),
                "",
            )
        } else {
            page("Miki the Cat", "Return to Gentler.", "")
        });
    }
    ScriptedOutcome::html_only(match cond {
        1 => page(
            "Gentler",
            "Take this map to Miki.",
            &link(32, "map", "Receive the map."),
        ),
        4 => {
            let herbs = ctx.count(Q032_HERB);
            page(
                "Gentler",
                &format!("You have {herbs}/20 herbs."),
                &link(32, "herbs", "Hand over the herbs."),
            )
        }
        5 => {
            let ore = ctx.count(Q032_SPIRIT_ORE);
            page(
                "Gentler",
                &format!("You have {ore}/500 Spirit Ore."),
                &link(32, "ore", "Hand over the ore."),
            )
        }
        7 => page(
            "Gentler",
            "What did Miki say?",
            &link(32, "return", "Deliver Miki’s message."),
        ),
        8 => {
            let actions = format!(
                "{}<br>{}<br>{}",
                link(32, "cat", "Cat ears."),
                link(32, "racoon", "Racoon ears."),
                link(32, "rabbit", "Rabbit ears.")
            );
            page("Gentler", "Which ears would you like?", &actions)
        }
        _ => page("Gentler", "Continue your errand for Miki.", ""),
    })
}

fn q32_on_kill(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.cond() != 3 {
        return ScriptedOutcome::none();
    }
    let current = ctx.count(Q032_HERB);
    let amount = quest_drop_amount(1, 20, current);
    if amount <= 0 {
        return ScriptedOutcome::none();
    }
    let done = current.saturating_add(amount) >= 20;
    let mut out = ScriptedOutcome::none();
    out.give(Q032_HERB, amount).sound(if done {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    });
    if done {
        out.set_cond(4);
    }
    out
}

// --- Q038: Dragon Fangs ---

fn q38_on_event(
    ctx: &ScriptedContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() {
        if ctx.is_completed() || ctx.level < 19 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started).set_cond(1);
        return out.with_html(page("Luis", "Collect 100 Feather Ornaments.", ""));
    }
    match (event, ctx.cond()) {
        ("feathers", 2) => {
            let mut out = ScriptedOutcome::none();
            out.take_qty(Q038_FEATHER, 100)
                .give(Q038_TOOTH, 1)
                .set_cond(3);
            out.with_html(page("Luis", "Take the totem tooth to Iris.", ""))
        }
        ("iris", 3) => {
            let mut out = ScriptedOutcome::none();
            out.take(Q038_TOOTH).give(Q038_LETTER_IRIS, 1).set_cond(4);
            out.with_html(page("Iris", "Take this to Rohmer.", ""))
        }
        ("rohmer", 4) => {
            let mut out = ScriptedOutcome::none();
            out.take(Q038_LETTER_IRIS)
                .give(Q038_LETTER_ROHMER, 1)
                .set_cond(5);
            out.with_html(page("Rohmer", "Return to Iris.", ""))
        }
        ("returnIris", 5) => {
            let mut out = ScriptedOutcome::none();
            out.take(Q038_LETTER_ROHMER).set_cond(6);
            out.with_html(page("Iris", "Collect 50 dragon teeth.", ""))
        }
        ("reward", 7) => {
            let raw = (rng() * 4.0).floor();
            let idx = if raw.is_finite() && raw >= 0.0 {
                (raw as usize).min(3)
            } else {
                0
            };
            let (item_id, adena) = match idx {
                0 => (45, 5200),
                1 => (627, 1500),
                2 => (1123, 3200),
                _ => (605, 3200),
            };
            let mut out = ScriptedOutcome::none();
            out.take_qty(Q038_DRAGON_TOOTH, 50)
                .give(item_id, 1)
                .reward_adena(adena)
                .exit(false);
            out.with_html(page("Iris", "Your reward.", ""))
        }
        _ => ScriptedOutcome::none(),
    }
}

fn q38_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == Q038_LUIS && ctx.level >= 19 {
            page("Luis", "Will you help gather the ornaments?", &link(38, "start", "Accept."))
        } else {
            page("Luis", "Come back at level 19.", "")
        });
    }
    let ev = match (npc_id, ctx.cond()) {
        (Q038_LUIS, 2) => Some("feathers"),
        (Q038_IRIS, 3) => Some("iris"),
        (Q038_ROHMER, 4) => Some("rohmer"),
        (Q038_IRIS, 5) => Some("returnIris"),
        (Q038_IRIS, 7) => Some("reward"),
        _ => None,
    };
    ScriptedOutcome::html_only(match ev {
        Some(e) => page("Quest", &link(38, e, "Continue."), ""),
        None => page("Quest", "Continue.", ""),
    })
}

fn q38_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    let cond = ctx.cond();
    if cond == 1 && matches!(npc_id, 1100 | 357) && ctx.count(Q038_FEATHER) < 100 {
        out.give(Q038_FEATHER, 1);
        if ctx.count(Q038_FEATHER).saturating_add(1) >= 100 {
            out.set_cond(2);
        }
    }
    if cond == 6
        && matches!(npc_id, 1101 | 356)
        && rng() < 0.5
        && ctx.count(Q038_DRAGON_TOOTH) < 50
    {
        out.give(Q038_DRAGON_TOOTH, 1);
        if ctx.count(Q038_DRAGON_TOOTH).saturating_add(1) >= 50 {
            out.set_cond(7);
        }
    }
    out
}

// --- Q039: Red-Eyed Invaders ---

fn q39_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() {
        if ctx.is_completed() || ctx.level < 20 {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started).set_cond(1);
        return out.with_html(page("Babenco", "Speak with Bathis.", ""));
    }
    match (event, ctx.cond()) {
        ("bathis", 1) => {
            let mut out = ScriptedOutcome::none();
            out.set_cond(2);
            out.with_html(page("Bathis", "Collect 100 necklaces.", ""))
        }
        ("necklaces", 3) => {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q039_BLACK_NECKLACE)
                .take_all(Q039_RED_NECKLACE)
                .set_cond(4);
            out.with_html(page("Bathis", "Collect incense and gems.", ""))
        }
        ("finish", 5) => {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q039_INCENSE)
                .take_all(Q039_GEM)
                .give(6521, 60)
                .give(6529, 1)
                .give(6535, 500)
                .exit(false);
            out.with_html(page("Bathis", "The invaders are defeated.", ""))
        }
        _ => ScriptedOutcome::none(),
    }
}

fn q39_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return completed_html();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == Q039_BABENCO && ctx.level >= 20 {
            page("Babenco", "Will you help against the invaders?", &link(39, "start", "Accept."))
        } else {
            page("Babenco", "Come back at level 20.", "")
        });
    }
    let ev = match ctx.cond() {
        1 => Some("bathis"),
        3 => Some("necklaces"),
        5 => Some("finish"),
        _ => None,
    };
    if let (Q039_BATHIS, Some(e)) = (npc_id, ev) {
        return ScriptedOutcome::html_only(page("Bathis", &link(39, e, "Continue."), ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue.", ""))
}

fn q39_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    let cond = ctx.cond();
    if cond == 2 && npc_id != 925 && rng() < 0.5 {
        let item_id = if npc_id == 921 {
            Q039_RED_NECKLACE
        } else {
            Q039_BLACK_NECKLACE
        };
        out.give(item_id, 1);
        let total = ctx
            .count(Q039_BLACK_NECKLACE)
            .saturating_add(ctx.count(Q039_RED_NECKLACE))
            .saturating_add(1);
        if total >= 100 {
            out.set_cond(3);
        }
    }
    if cond == 4 && npc_id != 919 {
        let drop = match npc_id {
            925 => Some((Q039_GEM, Q039_INCENSE, 0.5)),
            921 => Some((Q039_INCENSE, Q039_GEM, 0.3)),
            920 => Some((Q039_INCENSE, Q039_GEM, 0.25)),
            _ => None,
        };
        if let Some((drop_item, other_item, chance)) = drop {
            if rng() < chance {
                out.give(drop_item, 1);
                if ctx.count(drop_item).saturating_add(1) >= 30 && ctx.count(other_item) >= 30 {
                    out.set_cond(5);
                }
            }
        }
    }
    out
}
